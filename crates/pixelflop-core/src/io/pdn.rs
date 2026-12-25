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

// ---- Schreiben ----

/// Paint.NET verlangt bei jeder Klasse eine Bibliothek; die Fassung spielt beim Lesen keine Rolle.
const LIBS: [&str; 2] = ["PaintDotNet.Data, Version=3.511.4977.23448, Culture=neutral, PublicKeyToken=null", "PaintDotNet.Core, Version=3.511.4977.23446, Culture=neutral, PublicKeyToken=null"];
const PAIRS: &str = "System.Collections.Generic.KeyValuePair`2[[System.String, mscorlib, Version=2.0.0.0, Culture=neutral, PublicKeyToken=b77a5c561934e089],[System.String, mscorlib, Version=2.0.0.0, Culture=neutral, PublicKeyToken=b77a5c561934e089]]";
/// Nummern der beiden Bibliotheken in der Objektliste.
const DATA: i32 = 2;
const CORE: i32 = 3;

#[derive(Clone)]
enum Put {
    Bool(bool),
    Byte(u8),
    Int(i32),
    Long(i64),
    Ref(i32),
    /// Text mit eigener Nummer
    Text(i32, String),
}
#[derive(Default)]
struct Out(Vec<u8>);
impl Out {
    fn i(&mut self, v: i32) {
        self.0.extend(v.to_le_bytes());
    }
    fn s(&mut self, s: &str) {
        let mut n = s.len();
        while n > 127 {
            self.0.push(n as u8 | 128);
            n >>= 7;
        }
        self.0.push(n as u8);
        self.0.extend(s.as_bytes());
    }
    fn put(&mut self, v: &Put) {
        match v {
            Put::Bool(b) => self.0.push(*b as u8),
            Put::Byte(b) => self.0.push(*b),
            Put::Int(i) => self.i(*i),
            Put::Long(i) => self.0.extend(i.to_le_bytes()),
            Put::Ref(i) => {
                self.0.push(9);
                self.i(*i);
            }
            Put::Text(id, s) => {
                self.0.push(6);
                self.i(*id);
                self.s(s);
            }
        }
    }
    /// Objekt mit vollständiger Beschreibung seiner Klasse; `lib` 0 steht für die Grundbibliothek von .NET.
    fn class(&mut self, id: i32, lib: i32, name: &str, fields: &[(&str, Put)]) {
        self.0.push(if lib == 0 { 4 } else { 5 });
        self.i(id);
        self.s(name);
        self.i(fields.len() as i32);
        fields.iter().for_each(|f| self.s(f.0));
        // Art jedes Felds: einfacher Wert, Text oder beliebiges Objekt.
        self.0.extend(fields.iter().map(|f| match f.1 {
            Put::Ref(_) => 2,
            Put::Text(..) => 1,
            _ => 0,
        }));
        self.0.extend(fields.iter().filter_map(|f| match f.1 {
            Put::Bool(_) => Some(1),
            Put::Byte(_) => Some(2),
            Put::Int(_) => Some(8),
            Put::Long(_) => Some(9),
            _ => None,
        }));
        if lib != 0 {
            self.i(lib);
        }
        fields.iter().for_each(|f| self.put(&f.1));
    }
}

/// Ebenen von unten nach oben ohne Gruppen. Was sich nicht auflösen lässt, ohne das Bild zu ändern, wird vorher zusammengefasst.
pub(super) fn unfold(doc: &Document, notes: &mut Vec<Note>) -> Result<(Document, PixelBuf, Vec<Layer>)> {
    let (d, whole, n) = super::plain::plain(doc, &super::plain::Can { cmyk: false, masks: false, group_masks: false })?;
    notes.extend(n);
    let comp = crate::compose::Compositor::default();
    fn list(ls: &[Layer], d: &Document, comp: &crate::compose::Compositor, notes: &mut Vec<Note>, out: &mut Vec<Layer>) {
        for l in ls {
            let crate::document::LayerKind::Group { children, .. } = &l.kind else {
                out.push(l.clone());
                continue;
            };
            let plain = l.opacity >= 1.0 && l.visible && (l.blend == BlendMode::PassThrough || l.blend == BlendMode::Normal && children.iter().all(|c| c.blend == BlendMode::Normal));
            if plain {
                list(children, d, comp, notes, out);
                continue;
            }
            if !notes.contains(&Note::Merged) {
                notes.push(Note::Merged);
            }
            let mut g = l.clone();
            (g.visible, g.opacity, g.blend) = (true, 1.0, BlendMode::Normal);
            let mut o = Layer::raster(l.name.clone(), comp.render_layers(d, &[g], d.rect()), 0, 0);
            (o.visible, o.opacity) = (l.visible, l.opacity);
            o.blend = if l.blend == BlendMode::PassThrough { BlendMode::Normal } else { l.blend };
            out.push(o);
        }
    }
    let mut out = vec![];
    list(&d.layers, &d, &comp, notes, &mut out);
    if out.is_empty() {
        out.push(Layer::raster("", PixelBuf::new(0, 0), 0, 0));
    }
    Ok((d, whole, out))
}

pub fn encode(doc: &Document) -> Result<(Vec<u8>, Vec<Note>)> {
    use base64::Engine;
    let mut notes = vec![];
    let (d, whole, layers) = unfold(doc, &mut notes)?;
    let (w, h) = (d.width as i32, d.height as i32);
    let mut o = Out::default();
    o.0.push(0);
    [1, -1, 1, 0].into_iter().for_each(|v| o.i(v));
    for (i, l) in LIBS.iter().enumerate() {
        o.0.push(12);
        o.i(DATA + i as i32);
        o.s(l);
    }
    // Feste Nummern: 1 Dokument, 4 Liste, 5 Fassung, 6 leere Angaben, 7 Einträge der Liste, ab 20 je Ebene zehn.
    let at = |i: usize, k: i32| 20 + i as i32 * 10 + k;
    use Put::*;
    o.class(1, DATA, "PaintDotNet.Document", &[("isDisposed", Bool(false)), ("layers", Ref(4)), ("width", Int(w)), ("height", Int(h)), ("savedWith", Ref(5)), ("userMetadataItems", Ref(6))]);
    o.class(4, DATA, "PaintDotNet.LayerList", &[("parent", Ref(1)), ("ArrayList+_items", Ref(7)), ("ArrayList+_size", Int(layers.len() as i32)), ("ArrayList+_version", Int(layers.len() as i32))]);
    o.class(5, 0, "System.Version", &[("_Major", Int(3)), ("_Minor", Int(511)), ("_Build", Int(4977)), ("_Revision", Int(23448))]);
    o.0.push(7);
    o.i(6);
    o.0.push(0);
    o.i(1);
    o.i(0);
    o.0.push(3);
    o.s(PAIRS);
    o.0.push(16);
    o.i(7);
    o.i(layers.len() as i32);
    (0..layers.len()).for_each(|i| o.put(&Ref(at(i, 0))));
    for (i, l) in layers.iter().enumerate() {
        let props = [("properties", Ref(at(i, 1))), ("surface", Ref(at(i, 2))), ("Layer+isDisposed", Bool(false)), ("Layer+width", Int(w)), ("Layer+height", Int(h)), ("Layer+properties", Ref(at(i, 3)))];
        o.class(at(i, 0), DATA, "PaintDotNet.BitmapLayer", &props);
        o.class(at(i, 1), DATA, "PaintDotNet.BitmapLayer+BitmapLayerProperties", &[("blendOp", Ref(at(i, 4)))]);
        o.class(at(i, 2), CORE, "PaintDotNet.Surface", &[("scan0", Ref(at(i, 5))), ("width", Int(w)), ("height", Int(h)), ("stride", Int(w * 4))]);
        let look = [("name", Text(at(i, 6), l.name.clone())), ("userMetadataItems", Ref(6)), ("visible", Bool(l.visible)), ("isBackground", Bool(i == 0)), ("opacity", Byte((l.opacity * l.fill * 255.0).round() as u8))];
        o.class(at(i, 3), DATA, "PaintDotNet.Layer+LayerProperties", &look);
        let op = ["Normal", "Multiply", "Additive", "ColorBurn", "ColorDodge", "Overlay", "Difference", "Lighten", "Darken", "Screen"].into_iter().find(|n| blend(&format!("{n}BlendOp"), 0).0 == l.blend);
        if op.is_none() && !notes.contains(&Note::BlendChanged) {
            notes.push(Note::BlendChanged);
        }
        o.class(at(i, 4), CORE, &format!("PaintDotNet.UserBlendOps+{}BlendOp", op.unwrap_or("Normal")), &[]);
        o.class(at(i, 5), CORE, "PaintDotNet.MemoryBlock", &[("length64", Long(w as i64 * h as i64 * 4)), ("bitmapWidth", Int(0)), ("bitmapHeight", Int(0)), ("hasParent", Bool(false)), ("deferred", Bool(true))]);
    }
    o.0.push(11);

    let small = super::flat::encode(&super::plain::thumb(&whole, 256), &d.color, &super::flat::ExportOptions { srgb: true, embed: false, ..Default::default() })?;
    let xml = format!("<pdnImage width=\"{w}\" height=\"{h}\" layers=\"{}\" savedWithVersion=\"3.511.4977.23448\"><custom><thumb png=\"{}\" /></custom></pdnImage>", layers.len(), base64::engine::general_purpose::STANDARD.encode(small));
    let mut f = MAGIC.to_vec();
    f.extend(&(xml.len() as u32).to_le_bytes()[..3]);
    f.extend(xml.as_bytes());
    f.extend([0, 1]);
    f.extend(o.0);
    // Die Pixel jeder Ebene, Blau zuerst, in einzeln gepackten Stücken.
    const PIECE: usize = 131_072;
    for l in &layers {
        let r = d.rect().translate(-l.x, -l.y);
        let mut p = l.pixels.crop(r);
        p.set_depth(8);
        p.data.par_chunks_exact_mut(4).for_each(|c| c.swap(0, 2));
        let parts: Vec<Vec<u8>> = p
            .data
            .par_chunks(PIECE)
            .map(|c| {
                use std::io::Write;
                let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
                e.write_all(c).and_then(|_| e.finish())
            })
            .collect::<std::io::Result<_>>()?;
        f.push(0);
        f.extend((PIECE as u32).to_be_bytes());
        for (i, c) in parts.iter().enumerate() {
            f.extend((i as u32).to_be_bytes());
            f.extend((c.len() as u32).to_be_bytes());
            f.extend(c);
        }
    }
    Ok((f, notes))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn written_files_read_back() {
        let big = PixelBuf::filled(300, 200, [10, 90, 200, 255]);
        let mut a = Layer::raster("Oben ä", PixelBuf::filled(20, 10, [200, 30, 40, 128]), 5, 7);
        (a.opacity, a.blend, a.visible) = (0.5, BlendMode::Multiply, false);
        let mut g = Layer::group("Gruppe", vec![Layer::raster("Innen", PixelBuf::filled(4, 4, [1, 2, 3, 255]), 290, 190)]);
        g.opacity = 0.4;
        let d = Document::from_layers(300, 200, 96.0, vec![Layer::raster("Grund", big, 0, 0), a, g]);
        let (f, notes) = encode(&d).unwrap();
        assert_eq!(notes, [Note::Merged]);
        let o = decode(&f).unwrap().doc;
        assert_eq!((o.width, o.height, o.layers.len()), (300, 200, 3));
        let l = &o.layers[1];
        assert_eq!((l.name.as_str(), l.visible, l.blend, l.pixels.get(5, 7), l.pixels.get(4, 7)[3]), ("Oben ä", false, BlendMode::Multiply, [200, 30, 40, 128], 0));
        assert_eq!((o.layers[2].pixels.get(299, 199), (o.layers[2].opacity * 10.0).round()), ([0; 4], 4.0));
        assert_eq!(o.layers[2].pixels.get(291, 191), [1, 2, 3, 255]);
        assert!((0..f.len()).step_by(7).all(|n| decode(&f[..n]).is_err()));
    }
}
