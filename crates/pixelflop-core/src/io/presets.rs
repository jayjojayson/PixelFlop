//! Vorgaben aus fremden Programmen: Pinsel, Verläufe, Muster, Stile, Formen und Farbfelder.
//!
//! Alles nach öffentlichen Formatbeschreibungen: ABR, GRD, PAT, ASL, CSH, ACO, ASE und ACT, dazu GBR, GIH, VBR, PAT, GGR
//! und GPL freier Programme. Namen haben die Form „Gruppe/Name“, wenn die Datei Gruppen kennt.

use super::psd::{Rd, unpack};
use super::{Error, Result};
use crate::adjust::GradientStop;
use crate::blend::BlendMode;
use crate::buffer::Mask;
use crate::color::ColorSetup;
use crate::document::*;
use crate::paint::{Brush, Dual};
use crate::shape::{Anchor, BoolOp, SubPath, map_subs};
use crate::tile::{MAX_TEXTURE, Texture, Tile};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;

/// Endungen aller lesbaren Vorgabedateien.
pub const EXT: &[&str] = &["pfset", "abr", "grd", "pat", "asl", "csh", "aco", "ase", "act", "gpl", "gbr", "gih", "vbr", "ggr"];
const BAD: Error = Error::Damaged("Vorgaben");

/// Eine Sammlung von Vorgaben, auch als eigene Datei `.pfset`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Presets {
    pub brushes: Vec<(String, Brush)>,
    pub gradients: Vec<(String, Vec<GradientStop>)>,
    pub patterns: Vec<Arc<Texture>>,
    pub styles: Vec<(String, LayerStyle)>,
    pub shapes: Vec<(String, Vec<SubPath>)>,
    pub swatches: Vec<(String, [u8; 3])>,
    /// Eingestellte Werkzeuge; der Kern reicht sie nur durch.
    pub tools: Vec<(String, serde_json::Value)>,
}
impl Presets {
    pub fn count(&self) -> usize {
        self.brushes.len() + self.gradients.len() + self.patterns.len() + self.styles.len() + self.shapes.len() + self.swatches.len() + self.tools.len()
    }
}

pub fn read(data: &[u8], ext: &str) -> Result<Presets> {
    let mut o = Presets::default();
    match ext {
        "pfset" => o = serde_json::from_slice(data).map_err(|_| BAD)?,
        "abr" => abr(data, &mut o)?,
        "grd" => grd(data, &mut o)?,
        "asl" => asl(data, &mut o)?,
        "csh" => csh(data, &mut o)?,
        "aco" => aco(data, &mut o)?,
        "ase" => ase(data, &mut o)?,
        "act" => act(data, &mut o)?,
        "gpl" => gpl(data, &mut o)?,
        "gbr" => o.brushes.push(gbr(&mut rd(data))?),
        "gih" => gih(data, &mut o)?,
        "vbr" => vbr(data, &mut o)?,
        "ggr" => ggr(data, &mut o)?,
        "pat" if data.get(20..24) == Some(b"GPAT") => o.patterns.push(gpat(data)?),
        "pat" => pat(data, &mut o)?,
        _ => return Err(Error::Unsupported(format!(".{ext}"))),
    }
    if o.count() == 0 { Err(BAD) } else { Ok(o) }
}

fn rd(d: &[u8]) -> Rd<'_> {
    Rd { d, p: 0, le: false }
}
fn skip(r: &mut Rd, n: usize) -> Result<()> {
    r.take(n.min(r.left())).map(|_| ())
}
/// Text in UTF-16 mit vorangestellter Zeichenzahl.
fn wide(r: &mut Rd) -> Result<String> {
    let n = r.u32()? as usize;
    wide_of(r, n)
}
fn wide_of(r: &mut Rd, n: usize) -> Result<String> {
    if n > r.left() / 2 {
        return Err(BAD);
    }
    let u: Vec<u16> = (0..n).map(|_| r.u16()).collect::<Result<_>>()?;
    Ok(String::from_utf16_lossy(&u).trim_end_matches('\0').to_string())
}
fn short(r: &mut Rd) -> Result<String> {
    let n = r.u8()? as usize;
    Ok(String::from_utf8_lossy(r.take(n)?).trim_end_matches('\0').to_string())
}
fn float(r: &mut Rd) -> Result<f64> {
    let b = r.take(8)?;
    Ok(f64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))
}
/// Schrägstriche trennen Gruppen und stehen deshalb nicht in Namen.
fn plain(s: &str) -> String {
    // Mitgelieferte Namen tragen manchmal einen Übersetzungsschlüssel: „$$$/Pfad=Name“.
    let s = if s.starts_with("$$$") { s.rsplit('=').next().unwrap_or(s) } else { s };
    s.replace('/', "∕").trim().to_string()
}
fn byte(v: f64) -> u8 {
    v.round().clamp(0.0, 255.0) as u8
}

// ---------------------------------------------------------------- Farben

fn cmyk(c: f64, m: f64, y: f64, k: f64) -> [u8; 3] {
    ColorSetup::default().rgb_of([c, m, y, k].map(|v| v as f32))
}
fn hsb(h: f64, s: f64, b: f64) -> [u8; 3] {
    let f = |n: f64| {
        let k = (n + h / 60.0).rem_euclid(6.0);
        byte(255.0 * (b - b * s * k.min(4.0 - k).clamp(0.0, 1.0)))
    };
    [f(5.0), f(3.0), f(1.0)]
}
/// Lab bei D50 nach sRGB.
fn lab(l: f64, a: f64, b: f64) -> [u8; 3] {
    let y = (l + 16.0) / 116.0;
    let f = |t: f64| if t > 6.0 / 29.0 { t * t * t } else { (t - 4.0 / 29.0) * 108.0 / 841.0 };
    let (x, y, z) = (f(y + a / 500.0) * 0.96422, f(y), f(y - b / 200.0) * 0.82521);
    let g = |v: f64| byte(255.0 * if v <= 0.003_130_8 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 });
    [
        g(3.133_856 * x - 1.616_867 * y - 0.490_615 * z),
        g(-0.978_768 * x + 1.916_141 * y + 0.033_454 * z),
        g(0.071_945 * x - 0.228_991 * y + 1.405_243 * z),
    ]
}
/// Farbe aus Farbraum und vier Zahlen, wie sie Farbtafeln benutzen.
fn quad(space: u16, v: [u16; 4]) -> Option<[u8; 3]> {
    let f = v.map(|v| v as f64 / 65535.0);
    let s = |v: u16| v as i16 as f64 / 100.0;
    Some(match space {
        0 => [byte(f[0] * 255.0), byte(f[1] * 255.0), byte(f[2] * 255.0)],
        1 => hsb(f[0] * 360.0, f[1], f[2]),
        2 => cmyk(100.0 - f[0] * 100.0, 100.0 - f[1] * 100.0, 100.0 - f[2] * 100.0, 100.0 - f[3] * 100.0),
        7 => lab(v[0] as f64 / 100.0, s(v[1]), s(v[2])),
        8 => [byte(255.0 - v[0] as f64 / 10000.0 * 255.0); 3],
        _ => return None,
    })
}
fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}
fn aco(d: &[u8], o: &mut Presets) -> Result<()> {
    let mut r = rd(d);
    while r.left() >= 4 {
        let (ver, n) = (r.u16()?, r.u16()?);
        if !(1..=2).contains(&ver) {
            break;
        }
        let mut v = vec![];
        for _ in 0..n {
            let c = quad(r.u16()?, [r.u16()?, r.u16()?, r.u16()?, r.u16()?]);
            let name = if ver == 2 { plain(&wide(&mut r)?) } else { String::new() };
            v.extend(c.map(|c| (if name.is_empty() { hex(c) } else { name }, c)));
        }
        // Der zweite Teil wiederholt alles, dann mit Namen.
        o.swatches = v;
    }
    Ok(())
}
fn ase(d: &[u8], o: &mut Presets) -> Result<()> {
    let mut r = rd(d);
    if &r.key()? != b"ASEF" {
        return Err(BAD);
    }
    r.u32()?;
    let n = r.u32()?;
    let mut group = String::new();
    for _ in 0..n {
        if r.left() < 6 {
            break;
        }
        let kind = r.u16()?;
        let len = r.u32()? as usize;
        let mut b = r.sub(len)?;
        match kind {
            0xc001 => {
                let n = b.u16()? as usize;
                group = plain(&wide_of(&mut b, n)?);
            }
            0xc002 => group.clear(),
            1 => {
                let n = b.u16()? as usize;
                let name = plain(&wide_of(&mut b, n)?);
                let model = b.key()?;
                let mut f = || Ok::<f64, Error>(f32::from_bits(b.u32()?) as f64);
                let c = match &model {
                    b"RGB " => [byte(f()? * 255.0), byte(f()? * 255.0), byte(f()? * 255.0)],
                    b"CMYK" => cmyk(f()? * 100.0, f()? * 100.0, f()? * 100.0, f()? * 100.0),
                    b"LAB " => lab(f()? * 100.0, f()?, f()?),
                    b"Gray" => [byte(f()? * 255.0); 3],
                    _ => continue,
                };
                let name = if name.is_empty() { hex(c) } else { name };
                o.swatches.push((if group.is_empty() { name } else { format!("{group}/{name}") }, c));
            }
            _ => {}
        }
    }
    Ok(())
}
fn act(d: &[u8], o: &mut Presets) -> Result<()> {
    if d.len() < 768 {
        return Err(BAD);
    }
    let n = d.get(768..770).map_or(256, |b| (b[0] as usize) << 8 | b[1] as usize);
    let n = if n == 0 || n > 256 { 256 } else { n };
    o.swatches.extend(d.chunks_exact(3).take(n).map(|c| (hex([c[0], c[1], c[2]]), [c[0], c[1], c[2]])));
    Ok(())
}
fn gpl(d: &[u8], o: &mut Presets) -> Result<()> {
    let s = String::from_utf8_lossy(d);
    let mut l = s.trim_start_matches('\u{feff}').lines();
    if !l.next().is_some_and(|l| l.starts_with("GIMP Palette")) {
        return Err(BAD);
    }
    for l in l.map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let mut w = l.split_whitespace();
        let mut n = || w.next().and_then(|v| v.parse::<u8>().ok());
        let (Some(a), Some(b), Some(c)) = (n(), n(), n()) else { continue };
        let name = plain(&w.collect::<Vec<_>>().join(" "));
        o.swatches.push((if name.is_empty() || name == "Untitled" { hex([a, b, c]) } else { name }, [a, b, c]));
    }
    Ok(())
}
/// Name ohne Gruppe.
pub fn split(name: &str) -> (&str, &str) {
    name.rsplit_once('/').unwrap_or(("", name))
}
/// Schreibt Farbfelder als ASE, ACO oder GPL.
pub fn write_swatches(v: &[(String, [u8; 3])], ext: &str) -> Vec<u8> {
    let mut o = vec![];
    let utf = |s: &str| s.encode_utf16().chain([0]).flat_map(u16::to_be_bytes).collect::<Vec<u8>>();
    match ext {
        "gpl" => {
            o.extend(b"GIMP Palette\nName: PixelFlop\n#\n");
            for (n, c) in v {
                o.extend(format!("{:3} {:3} {:3}\t{}\n", c[0], c[1], c[2], split(n).1).bytes());
            }
        }
        "aco" => {
            for ver in 1..=2u16 {
                o.extend(ver.to_be_bytes());
                o.extend((v.len().min(0xffff) as u16).to_be_bytes());
                for (n, c) in v.iter().take(0xffff) {
                    [0, c[0] as u16 * 257, c[1] as u16 * 257, c[2] as u16 * 257, 0].iter().for_each(|w| o.extend(w.to_be_bytes()));
                    if ver == 2 {
                        let u = utf(split(n).1);
                        o.extend((u.len() as u32 / 2).to_be_bytes());
                        o.extend(u);
                    }
                }
            }
        }
        _ => {
            let mut b: Vec<(u16, Vec<u8>)> = vec![];
            let name = |n: &str| {
                let u = utf(n);
                [(u.len() as u16 / 2).to_be_bytes().to_vec(), u].concat()
            };
            let mut open = "";
            for (n, c) in v {
                let (g, n) = split(n);
                if g != open {
                    if !open.is_empty() {
                        b.push((0xc002, vec![]));
                    }
                    if !g.is_empty() {
                        b.push((0xc001, name(g)));
                    }
                    open = g;
                }
                let mut d = name(n);
                d.extend(b"RGB ");
                c.iter().for_each(|c| d.extend((*c as f32 / 255.0).to_be_bytes()));
                d.extend(2u16.to_be_bytes());
                b.push((1, d));
            }
            if !open.is_empty() {
                b.push((0xc002, vec![]));
            }
            o.extend(b"ASEF\0\x01\0\0");
            o.extend((b.len() as u32).to_be_bytes());
            for (k, d) in b {
                o.extend(k.to_be_bytes());
                o.extend((d.len() as u32).to_be_bytes());
                o.extend(d);
            }
        }
    }
    o
}

// ---------------------------------------------------------------- Beschreibungsbäume

/// Wert in einer Beschreibung aus Schlüsseln und Werten.
#[derive(Clone, Debug)]
enum Val {
    Obj(Desc),
    List(Vec<Val>),
    Num(f64),
    Text(String),
    /// Aufzählungswert.
    Pick(String),
    Bool(bool),
    Other,
}
#[derive(Clone, Debug, Default)]
struct Desc {
    class: String,
    v: HashMap<String, Val>,
}
impl Desc {
    fn obj(&self, k: &str) -> Option<&Desc> {
        if let Some(Val::Obj(d)) = self.v.get(k) { Some(d) } else { None }
    }
    fn list(&self, k: &str) -> &[Val] {
        if let Some(Val::List(d)) = self.v.get(k) { d } else { &[] }
    }
    fn num(&self, k: &str) -> Option<f64> {
        if let Some(Val::Num(d)) = self.v.get(k) { Some(*d).filter(|v| v.is_finite()) } else { None }
    }
    fn text(&self, k: &str) -> Option<&str> {
        if let Some(Val::Text(d)) = self.v.get(k) { Some(d) } else { None }
    }
    fn pick(&self, k: &str) -> &str {
        if let Some(Val::Pick(d)) = self.v.get(k) { d } else { "" }
    }
    fn on(&self, k: &str) -> bool {
        matches!(self.v.get(k), Some(Val::Bool(true)))
    }
    fn pct(&self, k: &str, or: f32) -> f32 {
        self.num(k).map_or(or, |v| (v / 100.0) as f32)
    }
}
fn id(r: &mut Rd) -> Result<String> {
    let n = r.u32()? as usize;
    Ok(String::from_utf8_lossy(r.take(if n == 0 { 4 } else { n })?).trim_end().to_string())
}
fn desc(r: &mut Rd, deep: usize) -> Result<Desc> {
    if deep > 32 {
        return Err(BAD);
    }
    wide(r)?;
    let mut d = Desc { class: id(r)?, v: HashMap::new() };
    for _ in 0..r.u32()? {
        let k = id(r)?;
        let v = value(r, deep)?;
        d.v.insert(k, v);
    }
    Ok(d)
}
fn value(r: &mut Rd, deep: usize) -> Result<Val> {
    let kind = r.key()?;
    Ok(match &kind {
        b"Objc" | b"GlbO" => Val::Obj(desc(r, deep + 1)?),
        b"VlLs" => {
            if deep > 32 {
                return Err(BAD);
            }
            let n = r.u32()?;
            let mut v = vec![];
            for _ in 0..n {
                v.push(value(r, deep + 1)?);
            }
            Val::List(v)
        }
        b"doub" => Val::Num(float(r)?),
        b"UntF" => {
            r.key()?;
            Val::Num(float(r)?)
        }
        b"UnFl" => {
            r.key()?;
            let n = r.u32()? as usize;
            r.take(n.checked_mul(8).ok_or(BAD)?)?;
            Val::Other
        }
        b"TEXT" => Val::Text(wide(r)?),
        b"enum" => {
            id(r)?;
            Val::Pick(id(r)?)
        }
        b"long" => Val::Num(r.i32()? as f64),
        b"comp" => {
            r.take(8)?;
            Val::Other
        }
        b"bool" => Val::Bool(r.u8()? != 0),
        b"type" | b"GlbC" => {
            wide(r)?;
            id(r)?;
            Val::Other
        }
        b"alis" | b"tdta" | b"Pth " => {
            let n = r.u32()? as usize;
            r.take(n)?;
            Val::Other
        }
        b"obj " => {
            for _ in 0..r.u32()? {
                let k = r.key()?;
                wide(r)?;
                id(r)?;
                match &k {
                    b"prop" => _ = id(r)?,
                    b"Enmr" => {
                        id(r)?;
                        id(r)?;
                    }
                    b"name" => _ = wide(r)?,
                    b"rele" | b"Idnt" | b"indx" => _ = r.u32()?,
                    b"Clss" => {}
                    _ => return Err(BAD),
                }
            }
            Val::Other
        }
        _ => return Err(BAD),
    })
}

fn color_of(d: &Desc) -> Option<[u8; 3]> {
    let n = |k: &str| d.num(k);
    Some(match d.class.as_str() {
        "RGBC" => [byte(n("Rd")?), byte(n("Grn")?), byte(n("Bl")?)],
        "Grsc" => [byte(255.0 - n("Gry")? * 2.55); 3],
        "CMYC" => cmyk(n("Cyn")?, n("Mgnt")?, n("Ylw")?, n("Blck")?),
        "HSBC" => hsb(n("H")?, n("Strt")? / 100.0, n("Brgh")? / 100.0),
        "LbCl" => lab(n("Lmnc")?, n("A")?, n("B")?),
        _ => return None,
    })
}
fn blend_of(s: &str) -> BlendMode {
    const MAP: &[(&str, &[u8; 4])] = &[
        ("Dslv", b"diss"), ("Drkn", b"dark"), ("Mltp", b"mul "), ("CBrn", b"idiv"), ("linearBurn", b"lbrn"), ("darkerColor", b"dkCl"), ("Lghn", b"lite"), ("Scrn", b"scrn"), ("CDdg", b"div "),
        ("linearDodge", b"lddg"), ("lighterColor", b"lgCl"), ("Ovrl", b"over"), ("SftL", b"sLit"), ("HrdL", b"hLit"), ("vividLight", b"vLit"), ("linearLight", b"lLit"), ("pinLight", b"pLit"),
        ("hardMix", b"hMix"), ("Dfrn", b"diff"), ("Xclu", b"smud"), ("blendSubtraction", b"fsub"), ("blendDivide", b"fdiv"), ("H", b"hue "), ("Strt", b"sat "), ("Clr", b"colr"), ("Lmns", b"lum "),
    ];
    MAP.iter().find(|m| m.0 == s).map_or(BlendMode::Normal, |m| BlendMode::from_psd(m.1))
}

// ---------------------------------------------------------------- Verläufe

/// Farb- und Deckungsstufen zusammen: Ort 0 bis 1, Wert, Mitte zum nächsten Punkt.
fn stops(col: &mut [(f32, [f32; 3], f32)], op: &mut [(f32, f32, f32)]) -> Vec<GradientStop> {
    col.sort_by(|a, b| a.0.total_cmp(&b.0));
    op.sort_by(|a, b| a.0.total_cmp(&b.0));
    // Zwischen zwei Punkten verschiebt die Mitte den Ort des halben Übergangs.
    fn at<const N: usize>(v: &[(f32, [f32; N], f32)], x: f32) -> [f32; N] {
        let Some(i) = v.iter().rposition(|s| s.0 <= x) else { return v[0].1 };
        let Some(b) = v.get(i + 1) else { return v[i].1 };
        let a = &v[i];
        let t = (x - a.0) / (b.0 - a.0).max(1e-6);
        let m = a.2.clamp(0.05, 0.95);
        let t = if t < m { t / m / 2.0 } else { 0.5 + (t - m) / (1.0 - m) / 2.0 };
        std::array::from_fn(|c| a.1[c] + (b.1[c] - a.1[c]) * t)
    }
    let op: Vec<(f32, [f32; 1], f32)> = if op.is_empty() { vec![(0.0, [1.0], 0.5)] } else { op.iter().map(|o| (o.0, [o.1], o.2)).collect() };
    let mids = |v: &mut dyn Iterator<Item = (f32, f32)>| {
        let v: Vec<_> = v.collect();
        let m: Vec<f32> = v.windows(2).filter(|w| (w[0].1 - 0.5).abs() > 0.01).map(|w| w[0].0 + (w[1].0 - w[0].0) * w[0].1).collect();
        v.into_iter().map(|p| p.0).chain(m).collect::<Vec<f32>>()
    };
    let mut x = mids(&mut col.iter().map(|c| (c.0, c.2)));
    x.extend(mids(&mut op.iter().map(|c| (c.0, c.2))));
    x.sort_by(f32::total_cmp);
    x.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
    x.into_iter()
        .map(|p| {
            let (c, a) = (at(col, p), at(&op, p));
            GradientStop { pos: p, color: [c[0], c[1], c[2], a[0] * 255.0].map(|v| byte(v as f64)) }
        })
        .collect()
}
fn gradient_of(d: &Desc) -> Option<Vec<GradientStop>> {
    // Orte reichen von 0 bis 4096. Rauschverläufe haben keine Stufen und fallen weg.
    let place = |s: &Desc| (s.num("Lctn").unwrap_or(0.0) / 4096.0).clamp(0.0, 1.0) as f32;
    let mid = |s: &Desc| s.pct("Mdpn", 0.5);
    let mut col: Vec<(f32, [f32; 3], f32)> = d
        .list("Clrs")
        .iter()
        .filter_map(|v| if let Val::Obj(s) = v { Some(s) } else { None })
        .map(|s| {
            let c = match s.pick("Type") {
                "FrgC" => [0; 3],
                "BckC" => [255; 3],
                _ => s.obj("Clr").and_then(color_of).unwrap_or([128; 3]),
            };
            (place(s), c.map(f32::from), mid(s))
        })
        .collect();
    let mut op: Vec<(f32, f32, f32)> = d.list("Trns").iter().filter_map(|v| if let Val::Obj(s) = v { Some((place(s), s.pct("Opct", 1.0).clamp(0.0, 1.0), mid(s))) } else { None }).collect();
    (!col.is_empty()).then(|| stops(&mut col, &mut op))
}
fn grd(d: &[u8], o: &mut Presets) -> Result<()> {
    let mut r = rd(d);
    if &r.key()? != b"8BGR" {
        return Err(BAD);
    }
    if r.u16()? != 5 {
        return Err(Error::Unsupported("GRD 3".into()));
    }
    r.u32()?;
    let top = desc(&mut r, 0)?;
    for v in top.list("GrdL") {
        let Val::Obj(g) = v else { continue };
        let g = g.obj("Grad").unwrap_or(g);
        if let Some(s) = gradient_of(g) {
            o.gradients.push((plain(g.text("Nm").unwrap_or("")), s));
        }
    }
    Ok(())
}
fn ggr(d: &[u8], o: &mut Presets) -> Result<()> {
    let s = String::from_utf8_lossy(d);
    let mut l = s.trim_start_matches('\u{feff}').lines().map(str::trim);
    if l.next() != Some("GIMP Gradient") {
        return Err(BAD);
    }
    let (mut name, mut v) = (String::new(), Vec::<GradientStop>::new());
    for l in l {
        if let Some(n) = l.strip_prefix("Name:") {
            name = plain(n);
            continue;
        }
        let n: Vec<f32> = l.split_whitespace().map_while(|v| v.parse().ok()).collect();
        if n.len() < 11 {
            continue;
        }
        let c = |i: usize| [n[i], n[i + 1], n[i + 2], n[i + 3]].map(|v| byte(v as f64 * 255.0));
        let (a, b) = (c(3), c(7));
        let mut put = |pos: f32, color: [u8; 4]| {
            let pos = pos.clamp(0.0, 1.0);
            if v.last() != Some(&GradientStop { pos, color }) {
                v.push(GradientStop { pos, color });
            }
        };
        put(n[0], a);
        if ((n[1] - n[0]) / (n[2] - n[0]).max(1e-6) - 0.5).abs() > 0.01 {
            put(n[1], std::array::from_fn(|i| ((a[i] as u16 + b[i] as u16) / 2) as u8));
        }
        put(n[2], b);
    }
    if v.len() > 1 {
        o.gradients.push((name, v));
    }
    Ok(())
}

// ---------------------------------------------------------------- Muster

struct Grid {
    w: usize,
    h: usize,
    v: Vec<u8>,
}
/// Bildebene mit 8 oder 16 Bit, roh oder zeilenweise gepackt.
fn grid(r: &mut Rd, w: usize, h: usize, depth: u16) -> Result<Grid> {
    if w == 0 || h == 0 || w > 16384 || h > 16384 || !matches!(depth, 8 | 16) {
        return Err(BAD);
    }
    let row = w * depth as usize / 8;
    let v = if r.u8()? == 0 {
        r.take(row * h)?.to_vec()
    } else {
        let n: Vec<usize> = (0..h).map(|_| r.u16().map(usize::from)).collect::<Result<_>>()?;
        let mut o = Vec::new();
        for n in n {
            unpack(r.take(n)?, &mut o, row);
        }
        o
    };
    Ok(Grid { w, h, v: if depth == 16 { v.chunks_exact(2).map(|c| c[0]).collect() } else { v } })
}
fn bounds(r: &mut Rd) -> Result<(usize, usize)> {
    let (t, l, b, e) = (r.i32()?, r.i32()?, r.i32()?, r.i32()?);
    let n = |a: i32, b: i32| usize::try_from(b as i64 - a as i64).map_err(|_| BAD);
    Ok((n(l, e)?, n(t, b)?))
}
/// Ein Muster mit Kennung, wie es in Muster-, Stil- und Pinseldateien steht.
fn pattern(r: &mut Rd) -> Result<(String, Option<Arc<Texture>>)> {
    if r.u32()? != 1 {
        return Err(BAD);
    }
    let mode = r.u32()?;
    let (h, w) = (r.u16()? as usize, r.u16()? as usize);
    let name = plain(&wide(r)?);
    let key = short(r)?;
    let table = if mode == 2 { Some(r.take(772)?) } else { None };
    r.u32()?;
    let n = r.u32()? as usize;
    let mut a = r.sub(n)?;
    a.take(16)?;
    let count = a.u32()?;
    let mut ch: Vec<Option<Grid>> = vec![];
    for _ in 0..(count + 2).min(60) {
        if a.left() < 4 {
            break;
        }
        if a.u32()? == 0 {
            ch.push(None);
            continue;
        }
        let n = a.u32()? as usize;
        if n == 0 {
            ch.push(None);
            continue;
        }
        let mut c = a.sub(n)?;
        c.u32()?;
        let (cw, chh) = bounds(&mut c)?;
        let depth = c.u16()?;
        ch.push(grid(&mut c, cw, chh, depth).ok());
    }
    if w == 0 || h == 0 || w > MAX_TEXTURE as usize || h > MAX_TEXTURE as usize {
        return Ok((key, None));
    }
    let need = match mode {
        3 | 9 => 3,
        4 => 4,
        _ => 1,
    };
    if ch.len() < need || ch[..need].iter().any(|c| c.as_ref().is_none_or(|c| c.w < w || c.h < h)) {
        return Ok((key, None));
    }
    let at = |c: usize, x: usize, y: usize| ch[c].as_ref().map_or(0, |g| g.v[y * g.w + x]);
    // Die Deckung steht im letzten der beiden Zusatzkanäle.
    let alpha = ch.iter().skip(need).flatten().find(|g| g.w >= w && g.h >= h);
    let setup = ColorSetup::default();
    let mut last = ([0u8; 4], setup.rgb_of([100.0; 4]));
    let mut data = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let c = match mode {
                3 => [at(0, x, y), at(1, x, y), at(2, x, y)],
                4 => {
                    let v = [at(0, x, y), at(1, x, y), at(2, x, y), at(3, x, y)];
                    if v != last.0 {
                        last = (v, setup.rgb_of(v.map(|v| 100.0 - v as f32 / 2.55)));
                    }
                    last.1
                }
                9 => lab(at(0, x, y) as f64 / 2.55, at(1, x, y) as f64 - 128.0, at(2, x, y) as f64 - 128.0),
                2 => {
                    let i = at(0, x, y) as usize * 3;
                    table.map_or([0; 3], |t| [t[i], t[i + 1], t[i + 2]])
                }
                _ => [at(0, x, y); 3],
            };
            data.extend([c[0], c[1], c[2], alpha.map_or(255, |g| g.v[y * g.w + x])]);
        }
    }
    Ok((key, Some(Arc::new(Texture { name, w: w as u32, h: h as u32, data }))))
}
fn pat(d: &[u8], o: &mut Presets) -> Result<()> {
    let mut r = rd(d);
    if &r.key()? != b"8BPT" {
        return Err(BAD);
    }
    r.u16()?;
    for _ in 0..r.u32()? {
        if r.left() < 20 {
            break;
        }
        o.patterns.extend(pattern(&mut r)?.1);
    }
    Ok(())
}
/// Muster hintereinander, mit oder ohne vorangestellte Länge.
fn pattern_block(mut r: Rd) -> HashMap<String, Arc<Texture>> {
    let mut m = HashMap::new();
    while r.left() > 24 {
        let peek = &r.d[r.p..r.p + 8];
        let bare = peek[..4] == [0, 0, 0, 1] && peek[4..7] == [0, 0, 0];
        let got = if bare {
            pattern(&mut r)
        } else {
            let Ok(n) = r.u32() else { break };
            let Ok(mut b) = r.sub(n as usize) else { break };
            let _ = skip(&mut r, (4 - n as usize % 4) % 4);
            pattern(&mut b)
        };
        match got {
            Ok((k, Some(t))) => _ = m.insert(k, t),
            Ok(_) => {}
            Err(_) if bare => break,
            Err(_) => {}
        }
    }
    m
}
fn gpat(d: &[u8]) -> Result<Arc<Texture>> {
    let mut r = rd(d);
    let head = r.u32()? as usize;
    r.u32()?;
    let (w, h, n) = (r.u32()?, r.u32()?, r.u32()? as usize);
    r.key()?;
    if w == 0 || h == 0 || w > MAX_TEXTURE || h > MAX_TEXTURE || !(1..=4).contains(&n) || head < 24 {
        return Err(BAD);
    }
    let name = plain(String::from_utf8_lossy(r.take(head - 24)?).trim_end_matches('\0'));
    let px = r.take(w as usize * h as usize * n)?;
    let data = px
        .chunks_exact(n)
        .flat_map(|p| match n {
            1 => [p[0], p[0], p[0], 255],
            2 => [p[0], p[0], p[0], p[1]],
            3 => [p[0], p[1], p[2], 255],
            _ => [p[0], p[1], p[2], p[3]],
        })
        .collect();
    Ok(Arc::new(Texture { name, w, h, data }))
}

// ---------------------------------------------------------------- Pinsel

fn tip(name: &str, g: Grid) -> Option<Tile> {
    Tile::from_mask(name, Mask { w: g.w as u32, h: g.h as u32, data: g.v })
}
fn sampled(tip: Tile, name: &str) -> (String, Brush) {
    let b = Brush { size: tip.map.w.max(tip.map.h) as f32, spacing: 0.25, hardness: 1.0, tip: Some(tip), ..Default::default() };
    (name.into(), b)
}
fn abr(d: &[u8], o: &mut Presets) -> Result<()> {
    let mut r = rd(d);
    let ver = r.u16()?;
    let sub = r.u16()?;
    match ver {
        1 | 2 => {
            for i in 0..sub {
                let kind = r.u16()?;
                let n = r.u32()? as usize;
                let mut b = r.sub(n)?;
                if let Ok(Some(x)) = old_brush(&mut b, kind, ver, i as usize + 1) {
                    o.brushes.push(x);
                }
            }
            return Ok(());
        }
        6..=10 => {}
        _ => return Err(Error::Unsupported(format!("ABR {ver}"))),
    }
    let (mut tips, mut pats, mut top) = (vec![], HashMap::new(), None);
    while r.left() >= 12 {
        if &r.key()? != b"8BIM" {
            break;
        }
        let key = r.key()?;
        let n = r.u32()? as usize;
        let mut b = r.sub(n)?;
        match &key {
            b"samp" => {
                while b.left() > 4 {
                    let n = b.u32()? as usize;
                    let mut s = b.sub(n)?;
                    let _ = skip(&mut b, (4 - n % 4) % 4);
                    if let Ok((k, g)) = sample(&mut s, sub) {
                        tips.push((k, g));
                    }
                }
            }
            b"patt" => pats = pattern_block(b),
            b"desc" => {
                b.u32()?;
                top = desc(&mut b, 0).ok();
            }
            _ => {}
        }
    }
    let list = top.as_ref().map_or(&[][..], |t| t.list("Brsh"));
    for v in list {
        let Val::Obj(p) = v else { continue };
        if let Some(b) = brush_of(p, &tips, &pats) {
            o.brushes.push((plain(p.text("Nm").unwrap_or("")), b));
        }
    }
    // Ohne Beschreibung bleiben wenigstens die Spitzen.
    if o.brushes.is_empty() {
        for (i, (_, m)) in tips.iter().enumerate() {
            let n = format!("{} {}", m.w, i + 1);
            o.brushes.extend(Tile::from_mask(&n, m.clone()).map(|t| sampled(t, &n)));
        }
    }
    Ok(())
}
/// Aufgenommene Spitze der neueren Fassungen: Kennung und Graubild.
fn sample(r: &mut Rd, sub: u16) -> Result<(String, Mask)> {
    let start = r.p;
    let key = short(r)?;
    r.p = start;
    r.take(if sub == 1 { 47 } else { 301 })?;
    let (w, h) = bounds(r)?;
    let depth = r.u16()?;
    let g = grid(r, w, h, depth)?;
    Ok((key, Mask { w: w as u32, h: h as u32, data: g.v }))
}
fn old_brush(b: &mut Rd, kind: u16, ver: u16, i: usize) -> Result<Option<(String, Brush)>> {
    b.u32()?;
    let spacing = (b.u16()? as f32 / 100.0).clamp(0.01, 2.0);
    if kind == 1 {
        let (d, r, a, h) = (b.u16()?, b.u16()?, b.i16()?, b.u16()?);
        let x = Brush { size: (d as f32).max(1.0), roundness: (r as f32 / 100.0).clamp(0.05, 1.0), angle: a as f32, hardness: (h as f32 / 100.0).clamp(0.0, 1.0), spacing, ..Default::default() };
        return Ok(Some((format!("{d} px"), x)));
    }
    if kind != 2 {
        return Ok(None);
    }
    let name = if ver == 2 { plain(&wide(b)?) } else { String::new() };
    b.u8()?;
    b.take(8)?;
    let (w, h) = bounds(b)?;
    let depth = b.u16()?;
    let name = if name.is_empty() { format!("{w} × {h} ({i})") } else { name };
    // Sehr große Spitzen sind in Streifen zerlegt und werden ausgelassen.
    Ok(tip(&name, grid(b, w, h, depth)?).map(|t| {
        let mut x = sampled(t, &name);
        x.1.spacing = spacing;
        x
    }))
}
fn tip_of(d: &Desc, tips: &[(String, Mask)]) -> Option<Option<Tile>> {
    let Some(k) = d.text("sampledData") else { return Some(None) };
    let m = &tips.iter().find(|t| t.0 == k)?.1;
    Tile::from_mask(&plain(d.text("Nm").unwrap_or("")), m.clone()).map(Some)
}
fn brush_of(p: &Desc, tips: &[(String, Mask)], pats: &HashMap<String, Arc<Texture>>) -> Option<Brush> {
    let s = p.obj("Brsh")?;
    let jitter = |d: &Desc, k: &str| d.obj(k).map_or(0.0, |v| v.pct("jitter", 0.0).max(0.0));
    let wheel = |d: &Desc, k: &str| d.obj(k).and_then(|v| v.num("bVTy")).unwrap_or(0.0) as i32;
    let mut b = Brush {
        size: s.num("Dmtr")?.clamp(1.0, 5000.0) as f32,
        hardness: s.pct("Hrdn", 1.0).clamp(0.0, 1.0),
        angle: s.num("Angl").unwrap_or(0.0) as f32,
        roundness: s.pct("Rndn", 1.0).clamp(0.05, 1.0),
        spacing: s.pct("Spcn", 0.25).clamp(0.01, 2.0),
        pressure_size: false,
        tip: tip_of(s, tips)?,
        ..Default::default()
    };
    if p.on("useTipDynamics") {
        b.size_jitter = jitter(p, "szVr").min(1.0);
        b.angle_jitter = jitter(p, "angleDynamics").min(1.0);
        b.pressure_size = wheel(p, "szVr") == 2;
        b.follow = matches!(wheel(p, "angleDynamics"), 6 | 7);
    }
    if p.on("useScatter") {
        b.scatter = (jitter(p, "scatterDynamics") * 2.0).min(10.0);
    }
    if p.on("usePaintDynamics") {
        b.pressure_opacity = wheel(p, "opVr") == 2 || wheel(p, "prVr") == 2;
    }
    if p.on("useColorDynamics") {
        b.back_jitter = jitter(p, "clVr").min(1.0);
        b.color_jitter = p.pct("H", 0.0).clamp(0.0, 1.0);
        b.sat_jitter = p.pct("Strt", 0.0).clamp(0.0, 1.0);
        b.val_jitter = p.pct("Brgh", 0.0).clamp(0.0, 1.0);
        b.purity = p.pct("purity", 0.0).clamp(-1.0, 1.0);
    }
    if p.on("useTexture") {
        if let Some(x) = p.obj("Txtr").and_then(|t| pats.get(t.text("Idnt")?)) {
            let mut m = Mask::from_luma(&x.to_pixels());
            if p.on("InvT") {
                m.data.iter_mut().for_each(|v| *v = 255 - *v);
            }
            b.grain = Tile::from_grey(&x.name, m);
            b.grain_scale = p.pct("textureScale", 1.0).clamp(0.05, 4.0);
            b.grain_depth = p.pct("textureDepth", 0.7).clamp(0.0, 1.0);
        }
    }
    if let Some(u) = p.obj("dualBrush").filter(|u| u.on("useDualBrush")) {
        if let Some(s) = u.obj("Brsh") {
            b.dual = tip_of(s, tips).map(|tip| Dual {
                size: s.num("Dmtr").unwrap_or(20.0).clamp(1.0, 5000.0) as f32,
                hardness: s.pct("Hrdn", 1.0).clamp(0.0, 1.0),
                spacing: s.pct("Spcn", 0.25).clamp(0.02, 2.0),
                scatter: if u.on("useScatter") { (jitter(u, "scatterDynamics") * 2.0).min(10.0) } else { 0.0 },
                tip,
            });
        }
    }
    b.wet = p.on("Wtdg");
    Some(b)
}
fn gbr(r: &mut Rd) -> Result<(String, Brush)> {
    let head = r.u32()? as usize;
    let ver = r.u32()?;
    let (w, h, n) = (r.u32()? as usize, r.u32()? as usize, r.u32()? as usize);
    let (used, spacing) = if ver == 1 { (20, 25) } else { (28, if &r.key()? == b"GIMP" { r.u32()? } else { return Err(BAD) }) };
    if w == 0 || h == 0 || w > 16384 || h > 16384 || !matches!(n, 1 | 4) || head < used {
        return Err(BAD);
    }
    let name = plain(String::from_utf8_lossy(r.take(head - used)?).trim_end_matches('\0'));
    let px = r.take(w * h * n)?;
    let v = if n == 1 { px.to_vec() } else { px.chunks_exact(4).map(|p| ((255 - crate::buffer::luma(p[0], p[1], p[2]) as u32) * p[3] as u32 / 255) as u8).collect() };
    let t = tip(&name, Grid { w, h, v }).ok_or(BAD)?;
    let mut b = sampled(t, &name);
    b.1.spacing = (spacing as f32 / 100.0).clamp(0.01, 2.0);
    Ok(b)
}
fn gih(d: &[u8], o: &mut Presets) -> Result<()> {
    let mut at = 0;
    let mut line = || {
        let n = d[at..].iter().position(|b| *b == b'\n')?;
        let s = String::from_utf8_lossy(&d[at..at + n]).trim().to_string();
        at += n + 1;
        Some(s)
    };
    let name = plain(&line().ok_or(BAD)?);
    let n: usize = line().and_then(|l| l.split_whitespace().next()?.parse().ok()).ok_or(BAD)?;
    let mut r = rd(&d[at..]);
    for i in 0..n.min(1000) {
        let Ok((_, b)) = gbr(&mut r) else { break };
        o.brushes.push((format!("{name} {}", i + 1), b));
    }
    Ok(())
}
fn vbr(d: &[u8], o: &mut Presets) -> Result<()> {
    let s = String::from_utf8_lossy(d);
    let l: Vec<&str> = s.lines().map(str::trim).collect();
    if l.first() != Some(&"GIMP-VBR") || l.len() < 8 {
        return Err(BAD);
    }
    let round = l[1] == "1.0";
    let name = plain(l[2]);
    let n: Vec<f32> = l[if round { 3 } else { 4 }..].iter().map_while(|v| v.parse().ok()).collect();
    // Fassung 1.5 nennt zusätzlich die Zahl der Zacken.
    let (spacing, radius, hard, ratio, angle) = match (&n[..], round) {
        ([a, b, c, d, e, ..], true) => (*a, *b, *c, *d, *e),
        ([a, b, _, c, d, e, ..], false) => (*a, *b, *c, *d, *e),
        _ => return Err(BAD),
    };
    let b = Brush {
        size: (radius * 2.0).clamp(1.0, 5000.0),
        hardness: hard.clamp(0.0, 1.0),
        spacing: (spacing / 100.0).clamp(0.01, 2.0),
        roundness: (1.0 / ratio.max(1.0)).clamp(0.05, 1.0),
        angle,
        ..Default::default()
    };
    o.brushes.push((name, b));
    Ok(())
}

// ---------------------------------------------------------------- Stile

/// Effekt einer Ebene; mehrere gleiche stehen in einer Liste, dann zählt der erste eingeschaltete.
fn effect<'a>(d: &'a Desc, k: &str, many: &str) -> Option<&'a Desc> {
    let v = d.list(many).iter().filter_map(|v| if let Val::Obj(d) = v { Some(d) } else { None });
    v.clone().find(|d| d.on("enab")).or_else(|| d.obj(k)).or_else(|| v.clone().next())
}
fn style_of(d: &Desc, pats: &HashMap<String, Arc<Texture>>) -> LayerStyle {
    let mut s = LayerStyle::default();
    let col = |d: &Desc, k: &str, or: [u8; 3]| d.obj(k).and_then(color_of).unwrap_or(or);
    let len = |d: &Desc, k: &str, or: f32| d.num(k).map_or(or, |v| v.clamp(0.0, 5000.0) as f32);
    let deg = |d: &Desc, k: &str, or: f32| d.num(k).map_or(or, |v| v as f32);
    s.visible = !matches!(d.v.get("masterFXSwitch"), Some(Val::Bool(false)));
    for (x, k, many) in [(&mut s.drop_shadow, "DrSh", "dropShadowMulti"), (&mut s.inner_shadow, "IrSh", "innerShadowMulti")] {
        if let Some(e) = effect(d, k, many) {
            *x = Shadow {
                on: e.on("enab"),
                color: col(e, "Clr", x.color),
                opacity: e.pct("Opct", x.opacity).clamp(0.0, 1.0),
                angle: deg(e, "lagl", x.angle),
                distance: len(e, "Dstn", x.distance),
                spread: e.pct("Ckmt", 0.0).clamp(0.0, 1.0),
                size: len(e, "blur", x.size),
                blend: blend_of(e.pick("Md")),
            };
        }
    }
    for (x, k) in [(&mut s.outer_glow, "OrGl"), (&mut s.inner_glow, "IrGl")] {
        if let Some(e) = d.obj(k) {
            let first = e.obj("Grad").and_then(gradient_of).and_then(|g| g.first().map(|s| [s.color[0], s.color[1], s.color[2]]));
            *x = Glow {
                on: e.on("enab"),
                color: e.obj("Clr").and_then(color_of).or(first).unwrap_or(x.color),
                opacity: e.pct("Opct", x.opacity).clamp(0.0, 1.0),
                spread: e.pct("Ckmt", 0.0).clamp(0.0, 1.0),
                size: len(e, "blur", x.size),
                blend: blend_of(e.pick("Md")),
            };
        }
    }
    if let Some(e) = d.obj("ebbl") {
        let b = &mut s.bevel;
        *b = Bevel {
            on: e.on("enab"),
            size: len(e, "blur", b.size),
            depth: len(e, "srgR", b.depth),
            angle: deg(e, "lagl", b.angle),
            altitude: deg(e, "Lald", b.altitude),
            soften: len(e, "Sftn", 0.0),
            down: e.pick("bvlD") == "Out",
            highlight: col(e, "hglC", b.highlight),
            highlight_opacity: e.pct("hglO", b.highlight_opacity).clamp(0.0, 1.0),
            shadow: col(e, "sdwC", b.shadow),
            shadow_opacity: e.pct("sdwO", b.shadow_opacity).clamp(0.0, 1.0),
        };
    }
    if let Some(e) = d.obj("ChFX") {
        let b = &mut s.satin;
        *b = Satin {
            on: e.on("enab"),
            color: col(e, "Clr", b.color),
            opacity: e.pct("Opct", b.opacity).clamp(0.0, 1.0),
            angle: deg(e, "lagl", b.angle),
            distance: len(e, "Dstn", b.distance),
            size: len(e, "blur", b.size),
            invert: e.on("Invr"),
            blend: blend_of(e.pick("Md")),
        };
    }
    let over = |x: &mut Overlay, e: &Desc, fill: Option<FillSpec>| {
        *x = Overlay { on: e.on("enab") && fill.is_some(), opacity: e.pct("Opct", 1.0).clamp(0.0, 1.0), blend: blend_of(e.pick("Md")), fill: fill.unwrap_or_else(|| x.fill.clone()) };
    };
    if let Some(e) = effect(d, "SoFi", "solidFillMulti") {
        let c = col(e, "Clr", [128; 3]);
        over(&mut s.color, e, Some(FillSpec::Solid([c[0], c[1], c[2], 255])));
    }
    if let Some(e) = effect(d, "GrFl", "gradientFillMulti") {
        let kind = match e.pick("Type") {
            "Rdl" => GradientKind::Radial,
            "Angl" => GradientKind::Angle,
            "Rflc" => GradientKind::Reflected,
            "Dmnd" => GradientKind::Diamond,
            _ => GradientKind::Linear,
        };
        let f = e.obj("Grad").and_then(gradient_of).map(|stops| FillSpec::Gradient { gradient: GradientSpec { kind, stops, reverse: e.on("Rvrs"), dither: e.on("Dthr") }, angle: deg(e, "Angl", 90.0), scale: (e.pct("Scl", 1.0) * 100.0).clamp(10.0, 300.0) });
        over(&mut s.gradient, e, f);
    }
    if let Some(e) = d.obj("patternFill") {
        let f = e.obj("Ptrn").and_then(|p| pats.get(p.text("Idnt")?)).map(|t| FillSpec::Tile { image: t.clone(), scale: (e.pct("Scl", 1.0) * 100.0).clamp(1.0, 1000.0) });
        over(&mut s.pattern, e, f);
    }
    if let Some(e) = effect(d, "FrFX", "frameFXMulti") {
        let b = &mut s.stroke;
        let first = e.obj("Grad").and_then(gradient_of).and_then(|g| g.first().map(|s| [s.color[0], s.color[1], s.color[2]]));
        *b = StrokeFx {
            on: e.on("enab"),
            color: e.obj("Clr").and_then(color_of).or(first).unwrap_or(b.color),
            opacity: e.pct("Opct", 1.0).clamp(0.0, 1.0),
            size: len(e, "Sz", b.size),
            pos: match e.pick("Styl") {
                "InsF" => StrokePos::Inside,
                "CtrF" => StrokePos::Center,
                _ => StrokePos::Outside,
            },
            blend: blend_of(e.pick("Md")),
        };
    }
    s
}
fn asl(d: &[u8], o: &mut Presets) -> Result<()> {
    let mut r = rd(d);
    r.u16()?;
    if &r.key()? != b"8BSL" {
        return Err(BAD);
    }
    r.u16()?;
    let n = r.u32()? as usize;
    let pats = pattern_block(r.sub(n)?);
    for _ in 0..r.u32()? {
        if r.left() < 8 {
            break;
        }
        let n = r.u32()? as usize;
        let mut b = r.sub(n)?;
        let _ = skip(&mut r, (4 - n % 4) % 4);
        b.u32()?;
        let head = desc(&mut b, 0)?;
        b.u32()?;
        let body = desc(&mut b, 0)?;
        if let Some(fx) = body.obj("Lefx") {
            let s = style_of(fx, &pats);
            if s.any() {
                o.styles.push((plain(head.text("Nm").unwrap_or("")), s));
            }
        }
    }
    let mut used: Vec<Arc<Texture>> = pats.into_values().collect();
    used.sort_by(|a, b| a.name.cmp(&b.name));
    o.patterns.extend(used);
    Ok(())
}

// ---------------------------------------------------------------- Formen

/// Pfad aus Einträgen zu je 26 Byte; die Punkte sind Bruchteile der Fläche.
fn path(r: &mut Rd) -> Result<Vec<SubPath>> {
    let mut v: Vec<SubPath> = vec![];
    while r.left() >= 26 {
        let mut b = r.sub(26)?;
        match b.u16()? {
            k @ (0 | 3) => {
                b.u16()?;
                let op = match b.i16()? {
                    0 => Some(BoolOp::Exclude),
                    1 => Some(BoolOp::Add),
                    2 => Some(BoolOp::Subtract),
                    3 => Some(BoolOp::Intersect),
                    _ => None,
                };
                v.push(SubPath { anchors: vec![], closed: k == 0, op: op.filter(|_| !v.is_empty()) });
            }
            1 | 2 | 4 | 5 => {
                let mut p = || {
                    let (y, x) = (b.i32()?, b.i32()?);
                    Ok::<_, Error>([x, y].map(|v| v as f32 / 16_777_216.0))
                };
                let (hin, p, hout) = (p()?, p()?, p()?);
                if let Some(s) = v.last_mut() {
                    s.anchors.push(Anchor { p, hin, hout });
                }
            }
            _ => {}
        }
    }
    v.retain(|s| s.anchors.len() > 1);
    Ok(v)
}
fn csh(d: &[u8], o: &mut Presets) -> Result<()> {
    let mut r = rd(d);
    if &r.key()? != b"cush" {
        return Err(BAD);
    }
    r.u32()?;
    for _ in 0..r.u32()? {
        if r.left() < 16 {
            break;
        }
        let name = plain(&wide(&mut r)?);
        let at = r.p;
        let _ = skip(&mut r, (4 - at % 4) % 4);
        r.u32()?;
        let n = r.u32()? as usize;
        let mut b = r.sub(n)?;
        let at = r.p;
        let _ = skip(&mut r, (4 - at % 4) % 4);
        short(&mut b)?;
        let (w, h) = bounds(&mut b)?;
        let mut p = path(&mut b)?;
        let k = 100.0 / w.max(h).max(1) as f32;
        map_subs(&mut p, &|q| [q[0] * w as f32 * k, q[1] * h as f32 * k]);
        if !p.is_empty() {
            o.shapes.push((name, p));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Baut Testdateien nach der Formatbeschreibung.
    #[derive(Default)]
    struct W(Vec<u8>);
    impl W {
        fn raw(mut self, b: &[u8]) -> W {
            self.0.extend(b);
            self
        }
        fn n2(self, v: u16) -> W {
            self.raw(&v.to_be_bytes())
        }
        fn n4(self, v: u32) -> W {
            self.raw(&v.to_be_bytes())
        }
        fn wide(self, s: &str) -> W {
            let u: Vec<u16> = s.encode_utf16().chain([0]).collect();
            let w = self.n4(u.len() as u32);
            u.iter().fold(w, |w, c| w.n2(*c))
        }
        fn block(self, b: &[u8]) -> W {
            self.n4(b.len() as u32).raw(b)
        }
        fn obj(self, class: &str, items: &[(&str, W)]) -> W {
            let w = self.wide("").key(class).n4(items.len() as u32);
            items.iter().fold(w, |w, (k, v)| w.key(k).raw(&v.0))
        }
        fn key(self, k: &str) -> W {
            if k.len() == 4 { self.n4(0) } else { self.n4(k.len() as u32) }.raw(k.as_bytes())
        }
    }
    fn w() -> W {
        W::default()
    }
    fn num(v: f64) -> W {
        w().raw(b"UntF#Prc").raw(&v.to_be_bytes())
    }
    fn long(v: i32) -> W {
        w().raw(b"long").raw(&v.to_be_bytes())
    }
    fn text(s: &str) -> W {
        w().raw(b"TEXT").wide(s)
    }
    fn yes() -> W {
        w().raw(b"bool\x01")
    }
    fn pick(k: &str) -> W {
        w().raw(b"enum").key("Type").key(k)
    }
    fn obj(class: &str, items: &[(&str, W)]) -> W {
        w().raw(b"Objc").obj(class, items)
    }
    fn list(v: Vec<W>) -> W {
        let l = w().raw(b"VlLs").n4(v.len() as u32);
        v.iter().fold(l, |l, x| l.raw(&x.0))
    }
    fn rgb(r: f64, g: f64, b: f64) -> W {
        obj("RGBC", &[("Rd  ", num(r)), ("Grn ", num(g)), ("Bl  ", num(b))])
    }
    fn ramp() -> W {
        let c = |x: i32, c: W| obj("Clrt", &[("Clr ", c), ("Type", pick("UsrS")), ("Lctn", long(x)), ("Mdpn", long(50))]);
        let a = |x: i32, o: f64| obj("TrnS", &[("Opct", num(o)), ("Lctn", long(x)), ("Mdpn", long(50))]);
        obj("Grdn", &[("Nm  ", text("$$$/x/y=Glut")), ("Clrs", list(vec![c(0, rgb(255.0, 0.0, 0.0)), c(4096, rgb(0.0, 0.0, 255.0))])), ("Trns", list(vec![a(0, 100.0), a(2048, 0.0), a(4096, 100.0)]))])
    }
    fn texture(name: &str, id: &str) -> W {
        let ch = |v: [u8; 4]| w().n4(8).n4(0).n4(0).n4(2).n4(2).n2(8).raw(&[0]).raw(&v);
        // Die zweite Ebene ist gepackt.
        let zip = w().n4(8).n4(0).n4(0).n4(2).n4(2).n2(8).raw(&[1]).n2(2).n2(3).raw(&[255, 7]).raw(&[1, 8, 9]);
        let body = w().n4(0).n4(0).n4(2).n4(2).n4(3).n4(1).block(&ch([1, 2, 3, 4]).0).n4(1).block(&zip.0).n4(1).block(&ch([5; 4]).0).n4(0).n4(0);
        w().n4(1).n4(3).n2(2).n2(2).wide(name).raw(&[id.len() as u8]).raw(id.as_bytes()).n4(3).block(&body.0)
    }

    #[test]
    fn swatches_survive_every_format() {
        let v = vec![("Wärme/Rot".to_string(), [255, 0, 10]), ("Wärme/Ocker".into(), [200, 150, 40]), ("Blau".into(), [0, 20, 255])];
        for e in ["ase", "aco", "gpl"] {
            let p = read(&write_swatches(&v, e), e).unwrap().swatches;
            assert_eq!(p.iter().map(|s| s.1).collect::<Vec<_>>(), v.iter().map(|s| s.1).collect::<Vec<_>>(), "{e}");
            assert_eq!(p[0].0, if e == "ase" { "Wärme/Rot" } else { "Rot" });
        }
        let c = |s, v| quad(s, v).unwrap();
        assert_eq!(c(1, [21845, 65535, 65535, 0]), [0, 255, 0]);
        assert_eq!(c(8, [0; 4]), [255; 3]);
        assert!(c(2, [65535; 4]).iter().all(|v| *v > 245), "kein Farbauftrag ist Papier");
        let g = c(7, [5000, 0, 0, 0]);
        assert!(g.iter().all(|v| v.abs_diff(119) < 3), "Lab 50 ist Mittelgrau: {g:?}");
    }

    #[test]
    fn gradients_keep_colors_and_transparency() {
        let f = w().raw(b"8BGR").n2(5).n4(16).obj("null", &[("GrdL", list(vec![obj("Grdn", &[("Grad", ramp())])]))]);
        let p = read(&f.0, "grd").unwrap();
        let (n, s) = &p.gradients[0];
        assert_eq!(n, "Glut");
        assert_eq!(s.iter().map(|s| (s.pos, s.color)).collect::<Vec<_>>(), [(0.0, [255, 0, 0, 255]), (0.5, [128, 0, 128, 0]), (1.0, [0, 0, 255, 255])]);
        let g = "GIMP Gradient\nName: Test\n2\n0 0.25 0.5 1 0 0 1 0 1 0 1 0 0\n0.5 0.6 1 0 1 0 1 0 0 1 1 0 0\n";
        let s = &read(g.as_bytes(), "ggr").unwrap().gradients[0].1;
        assert_eq!(s.iter().map(|s| s.pos).collect::<Vec<_>>(), [0.0, 0.5, 0.6, 1.0]);
    }

    #[test]
    fn patterns_and_styles_are_read() {
        let t = texture("Webstoff", "id-1");
        let p = read(&w().raw(b"8BPT").n2(1).n4(1).raw(&t.0).0, "pat").unwrap();
        let x = &p.patterns[0];
        assert_eq!((x.name.as_str(), x.w, x.h), ("Webstoff", 2, 2));
        assert_eq!(x.data, [1, 7, 5, 255, 2, 7, 5, 255, 3, 8, 5, 255, 4, 9, 5, 255]);

        let shadow = obj("DrSh", &[("enab", yes()), ("Md  ", pick("Mltp")), ("Clr ", rgb(10.0, 20.0, 30.0)), ("Opct", num(40.0)), ("lagl", num(90.0)), ("Dstn", num(6.0)), ("Ckmt", num(25.0)), ("blur", num(9.0))]);
        let fill = obj("patternFill", &[("enab", yes()), ("Opct", num(100.0)), ("Ptrn", obj("Ptrn", &[("Nm  ", text("Webstoff")), ("Idnt", text("id-1"))])), ("Scl ", num(50.0))]);
        let fx = obj("Lefx", &[("masterFXSwitch", yes()), ("DrSh", shadow), ("patternFill", fill)]);
        let one = w().n4(16).obj("null", &[("Nm  ", text("Karte")), ("Idnt", text("s"))]).n4(16).obj("Styl", &[("Lefx", fx)]);
        for prefix in [false, true] {
            let pats = if prefix { w().block(&t.0) } else { w().raw(&t.0) };
            let p = read(&w().n2(2).raw(b"8BSL").n2(3).block(&pats.0).n4(1).block(&one.0).0, "asl").unwrap();
            let (n, s) = &p.styles[0];
            assert_eq!(n, "Karte");
            let d = &s.drop_shadow;
            assert!(d.on && d.color == [10, 20, 30] && d.distance == 6.0 && d.size == 9.0 && d.spread == 0.25 && d.blend == BlendMode::Multiply);
            assert!(matches!(&s.pattern.fill, FillSpec::Tile { image, scale } if image.name == "Webstoff" && *scale == 50.0), "{prefix}");
            assert_eq!(p.patterns.len(), 1);
        }
    }

    #[test]
    fn brushes_come_with_tips_and_settings() {
        let id = "a".repeat(36);
        let s = w().raw(&[36]).raw(id.as_bytes()).raw(&[0; 10]).n4(0).n4(0).n4(2).n4(3).n2(8).raw(&[0]).raw(&[0, 200, 0, 255, 255, 255]);
        let pad = vec![0; (4 - s.0.len() % 4) % 4];
        let samp = w().block(&s.0).raw(&pad);
        let round = obj("computedBrush", &[("Dmtr", num(30.0)), ("Hrdn", num(50.0)), ("Angl", num(45.0)), ("Rndn", num(20.0)), ("Spcn", num(10.0))]);
        let own = obj("sampledBrush", &[("Dmtr", num(80.0)), ("Nm  ", text("Blatt")), ("Spcn", num(60.0)), ("sampledData", text(&id))]);
        let var = obj("brVr", &[("bVTy", long(2)), ("jitter", num(35.0))]);
        let b = |n: &str, t: W, x: Vec<(&str, W)>| obj("brushPreset", &[vec![("Nm  ", text(n)), ("Brsh", t)], x].concat_());
        let list = list(vec![b("Feder", round, vec![]), b("Laub", own, vec![("useTipDynamics", yes()), ("szVr", var), ("Wtdg", yes())])]);
        let desc = w().n4(16).obj("null", &[("Brsh", list)]);
        let f = w().n2(6).n2(1).raw(b"8BIMsamp").block(&samp.0).raw(b"8BIMdesc").block(&desc.0);
        let p = read(&f.0, "abr").unwrap();
        let (a, b) = (&p.brushes[0], &p.brushes[1]);
        assert!(a.0 == "Feder" && a.1.size == 30.0 && a.1.hardness == 0.5 && a.1.roundness == 0.2 && a.1.angle == 45.0 && a.1.tip.is_none());
        let t = b.1.tip.as_ref().unwrap();
        assert!(b.0 == "Laub" && b.1.spacing == 0.6 && b.1.size_jitter == 0.35 && b.1.pressure_size && b.1.wet);
        assert_eq!((t.name.as_str(), t.map.w, t.map.h, t.map.data[1]), ("Blatt", 3, 2, 200));

        let s = w().n4(0).n2(25).wide("Alt").raw(&[1]).raw(&[0; 8]).n4(0).n4(0).n4(1).n4(2).n2(8).raw(&[0, 9, 8]);
        let c = w().n4(0).n2(30).n2(12).n2(100).n2(0).n2(80);
        let f = w().n2(2).n2(2).n2(2).block(&s.0).n2(1).block(&c.0);
        let p = read(&f.0, "abr").unwrap();
        assert_eq!(p.brushes.iter().map(|b| (b.0.as_str(), b.1.size)).collect::<Vec<_>>(), [("Alt", 2.0), ("12 px", 12.0)]);

        let g = |n: &str| w().n4(28 + n.len() as u32).n4(2).n4(2).n4(1).n4(1).raw(b"GIMP").n4(40).raw(n.as_bytes()).raw(&[255, 3]);
        assert_eq!(read(&g("Punkt").0, "gbr").unwrap().brushes[0].1.spacing, 0.4);
        assert_eq!(read(&w().raw(b"Satz\n2 ncells:2\n").raw(&g("a").0).raw(&g("b").0).0, "gih").unwrap().brushes.len(), 2);
        let v = &read(b"GIMP-VBR\n1.5\nOval\ncircle\n10\n20\n2\n0.5\n4\n30\n", "vbr").unwrap().brushes[0].1;
        assert_eq!((v.size, v.hardness, v.roundness, v.angle), (40.0, 0.5, 0.25, 30.0));
    }
    trait Concat<T> {
        fn concat_(self) -> Vec<T>;
    }
    impl<T, const N: usize> Concat<T> for [Vec<T>; N] {
        fn concat_(self) -> Vec<T> {
            self.into_iter().flatten().collect()
        }
    }

    #[test]
    fn shapes_have_their_proportions() {
        let k = |x: f32, y: f32| {
            let f = |v: f32| ((v * 16_777_216.0) as i32).to_be_bytes();
            let p = [f(y), f(x)].concat();
            w().n2(2).raw(&p).raw(&p).raw(&p)
        };
        let body = w().raw(&[1, b'x']).n4(0).n4(0).n4(50).n4(200).n2(0).n2(4).n2(1).raw(&[0; 20]).raw(&k(0.0, 0.0).0).raw(&k(1.0, 0.0).0).raw(&k(1.0, 1.0).0).raw(&k(0.0, 1.0).0);
        let f = w().raw(b"cush").n4(2).n4(1).wide("Balken");
        let pad = vec![0; (4 - f.0.len() % 4) % 4];
        let p = read(&f.raw(&pad).n4(1).block(&body.0).0, "csh").unwrap();
        let (n, s) = &p.shapes[0];
        assert_eq!((n.as_str(), s.len(), s[0].anchors.len(), s[0].closed), ("Balken", 1, 4, true));
        assert_eq!(s[0].anchors[2].p, [100.0, 25.0]);
    }

    #[test]
    fn broken_files_are_refused() {
        for e in EXT {
            for d in [&b""[..], b"8BGR", b"8BPT\0\x01\xff\xff\xff\xff", b"\0\x06\0\x018BIMsamp\xff\xff\xff\xff", b"cush\0\0\0\x02\0\0\0\x01\xff\xff\xff\xff", b"GIMP Palette\n"] {
                assert!(read(d, e).is_err(), "{e}");
            }
        }
        // Jede Kürzung einer guten Datei endet ohne Absturz.
        let f = w().raw(b"8BGR").n2(5).n4(16).obj("null", &[("GrdL", list(vec![obj("Grdn", &[("Grad", ramp())])]))]).0;
        (0..f.len()).for_each(|n| assert!(read(&f[..n], "grd").is_err()));
        let t = w().raw(b"8BPT").n2(1).n4(1).raw(&texture("a", "b").0).0;
        (0..t.len()).for_each(|n| _ = read(&t[..n], "pat"));
    }
}
