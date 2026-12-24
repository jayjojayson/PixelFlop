//! Liest Dokumente von Paint.NET: eine .NET-Objektliste, dahinter die Pixel in gepackten Stücken.

use super::{Error, Note, Opened, Result};
use crate::blend::BlendMode;
use crate::buffer::PixelBuf;
use crate::document::{Document, Layer, size_ok};
use flate2::read::GzDecoder;
use rayon::prelude::*;
use std::collections::HashMap;
use std::io::Read;

pub const MAGIC: &[u8] = b"PDN3";

#[derive(Clone, Debug)]
enum Val {
    Null,
    Int(i64),
    Num(f64),
    Text(String),
    /// Verweis auf ein Objekt der Liste
    Obj(i32),
}
impl Val {
    fn int(&self) -> Option<i64> {
        match self {
            Val::Int(i) => Some(*i),
            Val::Num(f) => Some(*f as i64),
            _ => None,
        }
    }
}
#[derive(Clone, Default, Debug)]
struct Obj {
    class: String,
    fields: HashMap<String, Val>,
    items: Vec<Val>,
}
/// Aufbau einer Klasse: Name, Felder und deren Arten.
#[derive(Clone)]
struct Class {
    name: String,
    fields: Vec<(String, Kind)>,
}
#[derive(Clone, Copy)]
enum Kind {
    Plain(u8),
    Record,
}

struct In<'a> {
    d: &'a [u8],
    at: usize,
    objs: HashMap<i32, Obj>,
    texts: HashMap<i32, String>,
    classes: HashMap<i32, Class>,
}
/// Ergebnis eines Datensatzes; leere Stellen in Listen können mehrere Plätze füllen.
enum Rec {
    One(Val),
    Nulls(usize),
    Skip,
    End,
}

impl In<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let v = self.d.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(v)
    }
    fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    fn i32(&mut self) -> Option<i32> {
        Some(i32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn text(&mut self) -> Option<String> {
        let (mut n, mut shift) = (0usize, 0);
        loop {
            let b = self.u8()?;
            n |= (b as usize & 127) << shift;
            shift += 7;
            if b < 128 {
                break;
            }
            if shift > 28 {
                return None;
            }
        }
        Some(String::from_utf8_lossy(self.take(n)?).into_owned())
    }
    fn plain(&mut self, kind: u8) -> Option<Val> {
        let int = |b: &[u8], signed: bool| {
            let mut v = [0u8; 8];
            v[..b.len()].copy_from_slice(b);
            let u = u64::from_le_bytes(v);
            let s = 64 - b.len() as u32 * 8;
            if signed { ((u << s) as i64) >> s } else { u as i64 }
        };
        Some(match kind {
            1 | 2 => Val::Int(self.u8()? as i64),
            3 => {
                let b = self.u8()?;
                let n = if b < 0x80 { 0 } else if b < 0xe0 { 1 } else { 2 };
                self.take(n)?;
                Val::Int(b as i64)
            }
            5 | 18 => Val::Text(self.text()?),
            6 => Val::Num(f64::from_le_bytes(self.take(8)?.try_into().ok()?)),
            7 => Val::Int(int(self.take(2)?, true)),
            8 => Val::Int(int(self.take(4)?, true)),
            9 | 12 | 13 => Val::Int(int(self.take(8)?, true)),
            10 => Val::Int(int(self.take(1)?, true)),
            11 => Val::Num(f32::from_le_bytes(self.take(4)?.try_into().ok()?) as f64),
            14 => Val::Int(int(self.take(2)?, false)),
            15 => Val::Int(int(self.take(4)?, false)),
            16 => Val::Int(int(self.take(8)?, false)),
            17 => Val::Null,
            _ => return None,
        })
    }
    /// Zusatzangaben zu einer Feldart.
    fn kind(&mut self, t: u8) -> Option<Kind> {
        Some(match t {
            0 => Kind::Plain(self.u8()?),
            3 => {
                self.text()?;
                Kind::Record
            }
            4 => {
                self.text()?;
                self.i32()?;
                Kind::Record
            }
            7 => {
                self.u8()?;
                Kind::Record
            }
            1 | 2 | 5 | 6 => Kind::Record,
            _ => return None,
        })
    }
    fn class(&mut self, typed: bool, library: bool) -> Option<(i32, Class)> {
        let id = self.i32()?;
        let name = self.text()?;
        let n = usize::try_from(self.i32()?).ok().filter(|n| *n < 10_000)?;
        let names: Vec<String> = (0..n).map(|_| self.text()).collect::<Option<_>>()?;
        let kinds = if typed {
            let t = self.take(n)?.to_vec();
            t.into_iter().map(|t| self.kind(t)).collect::<Option<_>>()?
        } else {
            vec![Kind::Record; n]
        };
        if library {
            self.i32()?;
        }
        Some((id, Class { name, fields: names.into_iter().zip(kinds).collect() }))
    }
    fn members(&mut self, id: i32, c: Class, deep: usize) -> Option<Rec> {
        let mut o = Obj { class: c.name.clone(), ..Default::default() };
        for (n, k) in &c.fields {
            let v = match k {
                Kind::Plain(p) => self.plain(*p)?,
                Kind::Record => self.value(deep)?,
            };
            o.fields.insert(n.clone(), v);
        }
        self.classes.insert(id, c);
        self.objs.insert(id, o);
        Some(Rec::One(Val::Obj(id)))
    }
    fn value(&mut self, deep: usize) -> Option<Val> {
        loop {
            match self.record(deep + 1)? {
                Rec::One(v) => return Some(v),
                Rec::Nulls(1) => return Some(Val::Null),
                Rec::Skip => {}
                _ => return None,
            }
        }
    }
    fn items(&mut self, n: usize, k: Kind, deep: usize) -> Option<Vec<Val>> {
        let mut v = vec![];
        while v.len() < n {
            match k {
                Kind::Plain(p) => v.push(self.plain(p)?),
                Kind::Record => match self.record(deep + 1)? {
                    Rec::One(x) => v.push(x),
                    Rec::Nulls(m) if v.len() + m <= n => v.resize(v.len() + m, Val::Null),
                    Rec::Skip => {}
                    _ => return None,
                },
            }
        }
        Some(v)
    }
    fn record(&mut self, deep: usize) -> Option<Rec> {
        if deep > 100 {
            return None;
        }
        let len = |r: &mut Self| usize::try_from(r.i32()?).ok().filter(|n| *n <= r.d.len());
        match self.u8()? {
            0 => {
                self.take(16)?;
                Some(Rec::Skip)
            }
            1 => {
                let (id, like) = (self.i32()?, self.i32()?);
                let c = self.classes.get(&like)?.clone();
                self.members(id, c, deep)
            }
            t @ 2..=5 => {
                let (id, c) = self.class(t >= 4, t % 2 == 1)?;
                // Schon vor dem Inhalt bekannt machen, Felder dürfen dieselbe Klasse enthalten.
                self.classes.insert(id, c.clone());
                self.members(id, c, deep)
            }
            6 => {
                let (id, s) = (self.i32()?, self.text()?);
                self.texts.insert(id, s.clone());
                Some(Rec::One(Val::Text(s)))
            }
            7 => {
                let id = self.i32()?;
                let form = self.u8()?;
                let rank = usize::try_from(self.i32()?).ok().filter(|r| (1..=8).contains(r))?;
                let mut n = 1usize;
                for _ in 0..rank {
                    n = n.checked_mul(len(self)?)?;
                }
                if form >= 3 {
                    self.take(rank * 4)?;
                }
                let t = self.u8()?;
                let k = self.kind(t)?;
                let items = self.items(n, k, deep)?;
                self.objs.insert(id, Obj { items, ..Default::default() });
                Some(Rec::One(Val::Obj(id)))
            }
            8 => {
                let k = self.u8()?;
                Some(Rec::One(self.plain(k)?))
            }
            9 => Some(Rec::One(Val::Obj(self.i32()?))),
            10 => Some(Rec::Nulls(1)),
            11 => Some(Rec::End),
            12 => {
                self.i32()?;
                self.text()?;
                Some(Rec::Skip)
            }
            13 => Some(Rec::Nulls(self.u8()? as usize)),
            14 => Some(Rec::Nulls(len(self)?)),
            t @ 15..=17 => {
                let (id, n) = (self.i32()?, len(self)?);
                let k = if t == 15 { Kind::Plain(self.u8()?) } else { Kind::Record };
                let items = self.items(n, k, deep)?;
                self.objs.insert(id, Obj { items, ..Default::default() });
                Some(Rec::One(Val::Obj(id)))
            }
            _ => None,
        }
    }
    fn get<'b>(&'b self, o: &'b Obj, field: &str) -> Option<&'b Val> {
        // Geerbte Felder heißen „Klasse+Feld“.
        o.fields.get(field).or_else(|| o.fields.iter().find(|(k, _)| k.rsplit('+').next() == Some(field)).map(|f| f.1))
    }
    fn obj<'b>(&'b self, o: &'b Obj, field: &str) -> Option<&'b Obj> {
        match self.get(o, field)? {
            Val::Obj(i) => self.objs.get(i),
            _ => None,
        }
    }
    fn int(&self, o: &Obj, field: &str) -> Option<i64> {
        self.get(o, field)?.int()
    }
    fn string(&self, o: &Obj, field: &str) -> Option<String> {
        match self.get(o, field)? {
            Val::Text(s) => Some(s.clone()),
            Val::Obj(i) => self.texts.get(i).cloned(),
            _ => None,
        }
    }
    /// Pixel einer Ebene. Die Stücke stehen in beliebiger Reihenfolge.
    fn block(&mut self, len: usize) -> Option<Vec<u8>> {
        let packed = self.u8()? == 0;
        let big = |r: &mut Self| Some(u32::from_be_bytes(r.take(4)?.try_into().ok()?) as usize);
        let size = big(self).filter(|s| *s > 0)?;
        let n = len.div_ceil(size);
        let mut parts: Vec<Option<(usize, usize)>> = vec![None; n];
        for _ in 0..n {
            let (i, m) = (big(self)?, big(self)?);
            let at = self.at;
            self.take(m)?;
            *parts.get_mut(i)? = Some((at, m));
        }
        let mut out = vec![0; len];
        let d = self.d;
        let ok = out.par_chunks_mut(size).zip(&parts).all(|(o, p)| {
            let Some((at, m)) = p else { return false };
            let raw = &d[*at..at + m];
            if packed {
                return GzDecoder::new(raw).read_exact(o).is_ok();
            }
            raw.len() == o.len() && {
                o.copy_from_slice(raw);
                true
            }
        });
        ok.then_some(out)
    }
}

fn blend(name: &str, id: i64) -> (BlendMode, bool) {
    use BlendMode::*;
    // Reihenfolge der Mischmodi in Paint.NET.
    const LIST: [(&str, BlendMode, bool); 14] = [
        ("Normal", Normal, true),
        ("Multiply", Multiply, true),
        ("Additive", LinearDodge, true),
        ("ColorBurn", ColorBurn, true),
        ("ColorDodge", ColorDodge, true),
        ("Reflect", ColorDodge, false),
        ("Glow", ColorDodge, false),
        ("Overlay", Overlay, true),
        ("Difference", Difference, true),
        ("Negation", Exclusion, false),
        ("Lighten", Lighten, true),
        ("Darken", Darken, true),
        ("Screen", Screen, true),
        ("Xor", Difference, false),
    ];
    let hit = LIST.iter().find(|m| name.ends_with(&format!("{}BlendOp", m.0))).or(LIST.get(id as usize));
    hit.map_or((Normal, true), |m| (m.1, m.2))
}

pub fn decode(data: &[u8]) -> Result<Opened> {
    read(data).unwrap_or(Err(Error::Damaged("PDN")))
}
fn read(data: &[u8]) -> Option<Result<Opened>> {
    let head = u32::from_le_bytes([*data.get(4)?, *data.get(5)?, *data.get(6)?, 0]) as usize;
    let at = 7 + head;
    // Ganz alte Dateien sind ab hier als Ganzes gepackt; die kennt auch Paint.NET kaum noch.
    if data.get(at..at + 2)? != [0, 1] {
        return Some(Err(Error::Unsupported("PDN 1 und 2".into())));
    }
    let mut r = In { d: data, at: at + 2, objs: HashMap::new(), texts: HashMap::new(), classes: HashMap::new() };
    let root = {
        // Der Kopf nennt die Nummer des Dokuments.
        let id = i32::from_le_bytes(data.get(at + 3..at + 7)?.try_into().ok()?);
        while !matches!(r.record(0)?, Rec::End) {}
        r.objs.get(&id)?.clone()
    };
    let (w, h) = (u32::try_from(r.int(&root, "width")?).ok()?, u32::try_from(r.int(&root, "height")?).ok()?);
    if !size_ok(w, h) {
        return Some(Err(Error::TooLarge));
    }
    let list = r.obj(&root, "layers")?.clone();
    let count = usize::try_from(r.int(&list, "_size")?).ok()?;
    let items = r.obj(&list, "_items")?.items.clone();
    let (mut layers, mut notes) = (vec![], vec![]);
    for v in items.iter().take(count) {
        let Val::Obj(id) = v else { return None };
        let l = r.objs.get(id)?.clone();
        // Zwei Felder heißen „properties“: die der Ebene und die der Pixelebene.
        let props: Vec<Obj> = l.fields.iter().filter(|(k, _)| k.rsplit('+').next() == Some("properties")).filter_map(|(_, v)| if let Val::Obj(i) = v { r.objs.get(i).cloned() } else { None }).collect();
        let main = props.iter().find(|p| r.get(p, "name").is_some())?;
        let surface = r.obj(&l, "surface")?.clone();
        let stride = usize::try_from(r.int(&surface, "stride")?).ok()?;
        let len = usize::try_from(r.obj(&surface, "scan0").and_then(|m| r.int(m, "length64").or(r.int(m, "length")))?).ok()?;
        let px = stride / w as usize;
        if !(3..=4).contains(&px) || len < stride * h as usize || len > stride * h as usize + 64 {
            return None;
        }
        let op = props.iter().find_map(|p| r.obj(p, "blendOp")).map(|o| o.class.clone()).unwrap_or_default();
        let id = r.obj(main, "blendMode").and_then(|m| r.int(m, "value__")).unwrap_or(0);
        let (mode, exact) = blend(&op, id);
        if !exact && !notes.contains(&Note::BlendChanged) {
            notes.push(Note::BlendChanged);
        }
        let (name, visible, opacity) = (r.string(main, "name").unwrap_or_default(), r.int(main, "visible") != Some(0), r.int(main, "opacity").unwrap_or(255));
        let raw = r.block(len)?;
        let mut p = PixelBuf::new(w, h);
        p.rows(|y, row| {
            for x in 0..row.len() {
                let c = &raw[y * stride + x * px..];
                row.put(x, [c[2] as f32, c[1] as f32, c[0] as f32, if px == 4 { c[3] as f32 } else { 255.0 }]);
            }
        });
        let mut o = Layer::raster(name, p, 0, 0);
        (o.visible, o.opacity, o.blend) = (visible, opacity.clamp(0, 255) as f32 / 255.0, mode);
        layers.push(o);
    }
    if layers.is_empty() {
        return None;
    }
    Some(Ok(Opened { doc: Document::from_layers(w, h, 96.0, layers), notes }))
}
