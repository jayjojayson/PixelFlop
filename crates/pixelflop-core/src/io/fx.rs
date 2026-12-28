//! Einstellungsebenen, Füllebenen, Ebenenstile und Muster in PSD-Dateien, nach der öffentlichen Formatbeschreibung.

use super::presets::{self, Desc, Val, color_of, gradient_fill, quad, style_of};
use super::psd::Rd;
use super::{Error, Result};
use crate::adjust::{Adjustment, CurvePoints, GradientStop, LevelsChannel, Lut3D, identity_curve};
use crate::blend::BlendMode;
use crate::buffer::IRect;
use crate::document::*;
use crate::tile::{MAX_TEXTURE, Texture};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

pub(super) type Patterns = HashMap<String, Arc<Texture>>;
const BAD: Error = Error::Damaged("PSD");

/// Baut Beschreibungsbäume und feste Datensätze, alles mit dem höchsten Byte zuerst.
#[derive(Default)]
pub(super) struct W(pub Vec<u8>);
impl W {
    pub fn raw(mut self, b: &[u8]) -> W {
        self.0.extend(b);
        self
    }
    pub fn n1(self, v: u8) -> W {
        self.raw(&[v])
    }
    pub fn n2(self, v: u16) -> W {
        self.raw(&v.to_be_bytes())
    }
    pub fn i2(self, v: f32) -> W {
        self.raw(&(v.round() as i16).to_be_bytes())
    }
    pub fn n4(self, v: u32) -> W {
        self.raw(&v.to_be_bytes())
    }
    pub fn wide(self, s: &str) -> W {
        let u: Vec<u16> = s.encode_utf16().chain([0]).collect();
        let w = self.n4(u.len() as u32);
        u.iter().fold(w, |w, c| w.n2(*c))
    }
    pub fn block(self, b: &[u8]) -> W {
        self.n4(b.len() as u32).raw(b)
    }
    pub fn key(self, k: &str) -> W {
        if k.len() == 4 { self.n4(0) } else { self.n4(k.len() as u32) }.raw(k.as_bytes())
    }
    pub fn obj(self, class: &str, items: &[(&str, W)]) -> W {
        let w = self.wide("").key(class).n4(items.len() as u32);
        items.iter().fold(w, |w, (k, v)| w.key(k).raw(&v.0))
    }
    fn rgb(self, c: [u8; 3]) -> W {
        c.iter().fold(self.n2(0), |w, v| w.n2(*v as u16 * 257)).n2(0)
    }
}
fn w() -> W {
    W::default()
}
fn unit(u: &[u8; 4], v: f32) -> W {
    w().raw(b"UntF").raw(u).raw(&(v as f64).to_be_bytes())
}
fn pct(v: f32) -> W {
    unit(b"#Prc", v * 100.0)
}
fn px(v: f32) -> W {
    unit(b"#Pxl", v)
}
fn deg(v: f32) -> W {
    unit(b"#Ang", v)
}
fn num(v: f64) -> W {
    w().raw(b"doub").raw(&v.to_be_bytes())
}
fn long(v: f32) -> W {
    w().raw(b"long").raw(&(v.round() as i32).to_be_bytes())
}
fn text(s: &str) -> W {
    w().raw(b"TEXT").wide(s)
}
fn yes(v: bool) -> W {
    w().raw(b"bool").n1(u8::from(v))
}
fn pick(kind: &str, v: &str) -> W {
    w().raw(b"enum").key(kind).key(v)
}
fn obj(class: &str, items: &[(&str, W)]) -> W {
    w().raw(b"Objc").obj(class, items)
}
fn list(v: &[W]) -> W {
    v.iter().fold(w().raw(b"VlLs").n4(v.len() as u32), |l, x| l.raw(&x.0))
}
fn rgb(c: [u8; 3]) -> W {
    let n = |i: usize| num(c[i] as f64);
    obj("RGBC", &[("Rd  ", n(0)), ("Grn ", n(1)), ("Bl  ", n(2))])
}
/// Beschreibung mit ihrer Versionsnummer.
fn tree(items: &[(&str, W)]) -> Vec<u8> {
    w().n4(16).obj("null", items).0
}
fn read_tree(b: &mut Rd) -> Result<Desc> {
    b.u32()?;
    presets::desc(b, 0)
}

// ---------------------------------------------------------------- Einstellungsebenen

/// Schlüssel und Inhalt der Blöcke, die eine Einstellungsebene ausmachen.
pub(super) fn write_adjustment(a: &Adjustment) -> Vec<(&'static [u8; 4], Vec<u8>)> {
    use Adjustment::*;
    let one = |k, d: W| vec![(k, d.0)];
    match a {
        BrightnessContrast { brightness, contrast } => {
            // Unter −50 gilt der Kontrast nur in der älteren Rechenart.
            let old = *contrast < -50.0;
            let extra = tree(&[("Vrsn", long(1.0)), ("Brgh", long(*brightness)), ("Cntr", long(*contrast)), ("means", long(127.0)), ("Lab ", yes(false)), ("useLegacy", yes(old)), ("Auto", yes(false))]);
            vec![(b"CgEd", extra), (b"brit", w().i2(*brightness).i2(*contrast).n2(127).n2(0).0)]
        }
        Levels(ch) => {
            let rec = |o: W, c: &LevelsChannel| o.i2(c.in_black).i2(c.in_white).i2(c.out_black).i2(c.out_white).i2(c.gamma * 100.0);
            let flat = LevelsChannel::default();
            let o = (0..29).fold(w().n2(2), |o, i| rec(o, ch.get(i).unwrap_or(&flat)));
            let o = o.raw(b"Lvls").n2(3).n2(62);
            one(b"levl", (29..62).fold(o, |o, _| rec(o, &flat)))
        }
        Curves(ch) => {
            let used: Vec<usize> = (0..4).filter(|i| *i == 0 || ch[*i] != identity_curve()).collect();
            let rec = |o: W, c: &CurvePoints| {
                // Mehr als 19 Punkte sieht das Format nicht vor.
                let step = c.len().div_ceil(18).max(1);
                let p: Vec<_> = c.iter().enumerate().filter(|(i, _)| i % step == 0 || i + 1 == c.len()).map(|p| p.1).collect();
                p.iter().fold(o.n2(p.len() as u16), |o, p| o.i2(p[1]).i2(p[0]))
            };
            let o = w().n1(0).n2(1).n4(used.iter().fold(0, |m, i| m | 1 << i));
            let o = used.iter().fold(o, |o, i| rec(o, &ch[*i])).raw(b"Crv ").n2(4).n4(used.len() as u32);
            one(b"curv", used.iter().fold(o, |o, i| rec(o.n2(*i as u16), &ch[*i])))
        }
        Exposure { exposure, offset, gamma } => one(b"expA", [exposure, offset, gamma].iter().fold(w().n2(1), |o, v| o.raw(&v.to_be_bytes())).n2(0)),
        Vibrance { vibrance, saturation } => vec![(b"vibA", tree(&[("vibrance", long(*vibrance)), ("Strt", long(*saturation))]))],
        HueSaturation { ranges, colorize } => {
            let three = |o: W, v: [f32; 3]| o.i2(v[0]).i2(v[1]).i2(v[2]);
            let r = ranges[0];
            let turn = |h: f32| (h + 180.0).rem_euclid(360.0) - 180.0;
            let (tint, main) = if *colorize { ([turn(r[0]), (r[1] + 100.0) / 2.0, r[2]], [0.0; 3]) } else { ([0.0, 25.0, 0.0], r) };
            let o = three(three(w().n2(2).n1(u8::from(*colorize)).n1(0), tint), main);
            one(b"hue2", (0..6).fold(o, |o, i| {
                let mid = i as f32 * 60.0;
                let o = [-45.0, -15.0, 15.0, 45.0].iter().fold(o, |o, d| o.i2((mid + d).rem_euclid(360.0)));
                three(o, if *colorize { [0.0; 3] } else { ranges[i + 1] })
            }))
        }
        ColorBalance { tones, preserve_luminosity } => one(b"blnc", tones.iter().flatten().fold(w(), |o, v| o.i2(*v)).n1(u8::from(*preserve_luminosity)).n1(0)),
        BlackWhite { weights, tint } => {
            let mut v: Vec<(&str, W)> = ["Rd  ", "Yllw", "Grn ", "Cyn ", "Bl  ", "Mgnt"].into_iter().zip(weights.iter().map(|v| long(*v))).collect();
            v.extend([("useTint", yes(tint.is_some())), ("tintColor", rgb(tint.unwrap_or([225, 211, 179]))), ("bwPresetKind", long(1.0)), ("blackAndWhitePresetFileName", text(""))]);
            vec![(b"blwh", tree(&v))]
        }
        PhotoFilter { color, density, preserve_luminosity } => one(b"phfl", w().n2(2).rgb(*color).n4((density.max(0.0) * 100.0).round() as u32).n1(u8::from(*preserve_luminosity)).raw(&[0; 3])),
        ChannelMixer { rows, monochrome } => {
            let rec = |o: W, r: &[f32; 4]| o.i2(r[0]).i2(r[1]).i2(r[2]).n2(0).i2(r[3]);
            let o = w().n2(1).n2(u16::from(*monochrome));
            one(b"mixr", if *monochrome { rec(o, &rows[0]).raw(&[0; 30]) } else { rec(rows.iter().fold(o, rec), &[40.0, 40.0, 20.0, 0.0]) })
        }
        SelectiveColor { ranges, absolute } => one(b"selc", ranges.iter().flatten().fold(w().n2(1).n2(u16::from(*absolute)).raw(&[0; 8]), |o, v| o.i2(*v))),
        GradientMap { stops, reverse } => {
            let at = |s: &GradientStop| (s.pos.clamp(0.0, 1.0) * 4096.0).round() as u32;
            let o = w().n2(1).n1(u8::from(*reverse)).n1(1).wide("").n2(stops.len() as u16);
            let o = stops.iter().fold(o, |o, s| o.n4(at(s)).n4(50).rgb([s.color[0], s.color[1], s.color[2]]).n2(0)).n2(stops.len() as u16);
            let o = stops.iter().fold(o, |o, s| o.n4(at(s)).n4(50).n2(s.color[3] as u16));
            one(b"grdm", o.n2(2).n2(4096).n2(32).n2(0).n4(0).n2(0).n2(0).n4(2048).n2(3).raw(&[0; 8]).n2(0x8000).n2(0x8000).n2(0x8000).n2(0).n4(0))
        }
        ColorLookup(l) => {
            let kind = ("lookupType", pick("colorLookupType", "3DLUT"));
            let Some(l) = l else { return vec![(b"clrL", w().n2(1).raw(&tree(&[kind])).0)] };
            let cube = l.data.iter().fold(format!("LUT_3D_SIZE {}\n", l.size), |s, c| s + &format!("{:.6} {:.6} {:.6}\n", c[0], c[1], c[2]));
            let d = tree(&[
                kind,
                ("Nm  ", text(&l.name)),
                ("Dthr", yes(true)),
                ("LUTFormat", pick("LUTFormatType", "LUTFormatCUBE")),
                ("dataOrder", pick("colorLookupOrder", "rgbOrder")),
                ("tableOrder", pick("colorLookupOrder", "bgrOrder")),
                ("LUT3DFileData", w().raw(b"tdta").block(cube.as_bytes())),
                ("LUT3DFileName", text(&format!("{}.cube", l.name))),
            ]);
            vec![(b"clrL", w().n2(1).raw(&d).0)]
        }
        Invert => vec![(b"nvrt", vec![])],
        Posterize { levels } => one(b"post", w().i2(levels.clamp(2.0, 255.0)).n2(0)),
        Threshold { level } => one(b"thrs", w().i2(level.clamp(1.0, 255.0)).n2(0)),
        // Kennt das Format nicht. Ein eigener Block, den andere Programme übergehen.
        Clarity { .. } | Dehaze { .. } | ShadowsHighlights { .. } | Grain { .. } => vec![(b"pfAj", serde_json::to_vec(a).unwrap_or_default())],
    }
}

/// Liest den Block einer Einstellungsebene. `None` heißt: Art unbekannt oder nicht übertragbar.
pub(super) fn read_adjustment(key: &[u8; 4], b: &mut Rd) -> Result<Option<Adjustment>> {
    use Adjustment::*;
    fn i(b: &mut Rd) -> Result<f32> {
        Ok(b.i16()? as f32)
    }
    fn many<const N: usize>(b: &mut Rd) -> Result<[f32; N]> {
        let mut o = [0.0; N];
        for v in &mut o {
            *v = i(b)?;
        }
        Ok(o)
    }
    fn curve(b: &mut Rd, map: bool) -> Result<CurvePoints> {
        if map {
            // Mit dem Stift gezeichnet: eine Tabelle, daraus werden Punkte.
            let t = b.take(256)?;
            return Ok((0..=15).map(|i| [i as f32 * 17.0, t[i * 17] as f32]).collect());
        }
        let n = b.u16()?;
        let mut v = vec![];
        for _ in 0..n {
            let (y, x) = (i(b)?, i(b)?);
            v.push([x.clamp(0.0, 255.0), y.clamp(0.0, 255.0)]);
        }
        v.sort_by(|a, b| a[0].total_cmp(&b[0]));
        Ok(if v.is_empty() { identity_curve() } else { v })
    }
    let f = |b: &mut Rd| b.u32().map(f32::from_bits).map(|v| if v.is_finite() { v } else { 0.0 });
    Ok(Some(match key {
        b"brit" => BrightnessContrast { brightness: i(b)?.clamp(-150.0, 150.0), contrast: i(b)?.clamp(-100.0, 100.0) },
        b"CgEd" => {
            let d = read_tree(b)?;
            let (Some(x), Some(y)) = (d.num("Brgh"), d.num("Cntr")) else { return Ok(None) };
            BrightnessContrast { brightness: x.clamp(-150.0, 150.0) as f32, contrast: y.clamp(-100.0, 100.0) as f32 }
        }
        b"levl" => {
            b.u16()?;
            let mut o = [LevelsChannel::default(); 4];
            for c in &mut o {
                let [in_black, in_white, out_black, out_white, g] = many::<5>(b)?;
                *c = LevelsChannel { in_black, in_white, out_black, out_white, gamma: (g / 100.0).clamp(0.1, 9.99) };
            }
            Levels(o)
        }
        b"curv" => {
            let map = b.u8()? != 0;
            let version = b.u16()?;
            let n = b.u32()?;
            let mut o: [CurvePoints; 4] = std::array::from_fn(|_| identity_curve());
            for k in 0..32 {
                if if version == 1 { n & 1 << k != 0 } else { k < n } {
                    let c = curve(b, map)?;
                    if let Some(o) = o.get_mut(k as usize) {
                        *o = c;
                    }
                }
            }
            Curves(o)
        }
        b"expA" => {
            b.u16()?;
            Exposure { exposure: f(b)?.clamp(-20.0, 20.0), offset: f(b)?.clamp(-0.5, 0.5), gamma: f(b)?.clamp(0.01, 9.99) }
        }
        b"vibA" => {
            let d = read_tree(b)?;
            let n = |k| d.num(k).unwrap_or(0.0).clamp(-100.0, 100.0) as f32;
            Vibrance { vibrance: n("vibrance"), saturation: n("Strt") }
        }
        b"hue2" | b"hue " => {
            b.u16()?;
            let colorize = b.u8()? != 0;
            b.u8()?;
            let tint = many::<3>(b)?;
            let mut ranges = [[0.0; 3]; 7];
            ranges[0] = many(b)?;
            for r in &mut ranges[1..] {
                let v = many::<7>(b)?;
                *r = [v[4], v[5], v[6]];
            }
            if colorize {
                ranges = [[0.0; 3]; 7];
                ranges[0] = [tint[0], tint[1] * 2.0 - 100.0, tint[2]];
            }
            HueSaturation { ranges, colorize }
        }
        b"blnc" => ColorBalance { tones: [many(b)?, many(b)?, many(b)?], preserve_luminosity: b.u8()? != 0 },
        b"blwh" => {
            let d = read_tree(b)?;
            let mut weights = [40.0, 60.0, 40.0, 60.0, 20.0, 80.0];
            for (o, k) in weights.iter_mut().zip(["Rd", "Yllw", "Grn", "Cyn", "Bl", "Mgnt"]) {
                *o = d.num(k).map_or(*o, |v| v.clamp(-200.0, 300.0) as f32);
            }
            BlackWhite { weights, tint: d.on("useTint").then(|| d.obj("tintColor").and_then(color_of)).flatten() }
        }
        b"phfl" => {
            let color = if b.u16()? == 3 {
                let mut v = [0.0; 3];
                for v in &mut v {
                    *v = b.i32()? as f64 / 32768.0;
                }
                presets::xyz(v)
            } else {
                let s = b.u16()?;
                let c = [b.u16()?, b.u16()?, b.u16()?, b.u16()?];
                // Hier steht die Helligkeit von Lab in Hundertsteln.
                quad(s, c).ok_or(BAD)?
            };
            PhotoFilter { color, density: (b.u32()? as f32 / 100.0).clamp(0.0, 100.0), preserve_luminosity: b.u8()? != 0 }
        }
        b"mixr" => {
            b.u16()?;
            let monochrome = b.u16()? != 0;
            let mut row = || many::<5>(b).map(|v| [v[0], v[1], v[2], v[4]]);
            let first = row()?;
            if monochrome { ChannelMixer { rows: [first; 3], monochrome } } else { ChannelMixer { rows: [first, row()?, row()?], monochrome } }
        }
        b"selc" => {
            b.u16()?;
            let absolute = b.u16()? != 0;
            b.take(8)?;
            let mut ranges = [[0.0; 4]; 9];
            for r in &mut ranges {
                *r = many(b)?;
            }
            SelectiveColor { ranges, absolute }
        }
        b"grdm" => {
            let version = b.u16()?;
            let reverse = b.u8()? != 0;
            b.u8()?;
            if version == 3 {
                b.key()?;
            }
            presets::wide(b)?;
            let place = |v: u32| (v as f32 / 4096.0).clamp(0.0, 1.0);
            // Die Mitte steht je nach Programm als Anteil oder als Prozentzahl da.
            let mid = |v: u32| if v > 100 { v as f32 / 10000.0 } else { v as f32 / 100.0 };
            let (mut col, mut op) = (vec![], vec![]);
            for _ in 0..b.u16()? {
                let (at, m, s) = (place(b.u32()?), mid(b.u32()?), b.u16()?);
                let c = [b.u16()?, b.u16()?, b.u16()?, b.u16()?];
                b.u16()?;
                col.push((at, quad(s, c).unwrap_or([128; 3]).map(f32::from), m));
            }
            for _ in 0..b.u16()? {
                op.push((place(b.u32()?), mid(b.u32()?), b.u16()?));
            }
            let mut op: Vec<_> = op.into_iter().map(|(p, m, o)| (p, (o as f32 / 255.0).min(1.0), m)).collect();
            if col.is_empty() {
                return Ok(None);
            }
            GradientMap { stops: presets::stops(&mut col, &mut op), reverse }
        }
        b"clrL" => {
            b.u16()?;
            let d = read_tree(b)?;
            let data = if let Some(Val::Raw(v)) = d.v.get("LUT3DFileData") { v } else { return Ok(None) };
            match Lut3D::parse_cube(d.text("Nm").unwrap_or("LUT"), &String::from_utf8_lossy(data)) {
                Ok(l) => ColorLookup(Some(Arc::new(l))),
                Err(_) => return Ok(None),
            }
        }
        b"nvrt" => Invert,
        b"post" => Posterize { levels: i(b)?.clamp(2.0, 255.0) },
        b"thrs" => Threshold { level: i(b)?.clamp(1.0, 255.0) },
        b"pfAj" => {
            let d = b.take(b.d.len() - b.p)?;
            let end = d.iter().rposition(|c| *c != 0).map_or(0, |i| i + 1);
            return Ok(serde_json::from_slice(&d[..end]).ok());
        }
        _ => return Ok(None),
    }))
}

// ---------------------------------------------------------------- Stile und Füllungen

/// Muster, die Stile und Füllebenen einer Datei brauchen, nach Kennung.
#[derive(Default)]
pub(super) struct Tiles(BTreeMap<String, Arc<Texture>>);
impl Tiles {
    fn add(&mut self, t: Arc<Texture>) -> W {
        // Die Kennung folgt aus dem Inhalt, gleiche Muster stehen nur einmal in der Datei.
        let hash = |seed: u64| t.data.iter().chain(t.name.as_bytes()).chain(&t.w.to_be_bytes()).fold(seed, |h, b| (h ^ *b as u64).wrapping_mul(0x0100_0000_01b3));
        let (a, b) = (hash(0xcbf2_9ce4_8422_2325), hash(0x9e37_79b9_7f4a_7c15));
        let id = format!("{:08x}-{:04x}-{:04x}-{:04x}-{:012x}", a >> 32, a >> 16 & 0xffff, a & 0xffff, b >> 48, b & 0xffff_ffff_ffff);
        let o = obj("Ptrn", &[("Nm  ", text(&t.name)), ("Idnt", text(&id))]);
        self.0.insert(id, t);
        o
    }
    /// Alle Muster als Inhalt eines Blocks, leer ohne Muster.
    pub fn bytes(&self) -> Vec<u8> {
        self.0.iter().flat_map(|(id, t)| {
            let area = |o: W| o.n4(0).n4(0).n4(t.h).n4(t.w);
            let plane = |c: usize| {
                let d: Vec<u8> = t.data.iter().skip(c).step_by(4).copied().collect();
                w().n4(1).block(&area(w().n4(8)).n2(8).n1(0).raw(&d).0)
            };
            let o = (0..3).fold(area(w()).n4(24), |o, c| o.raw(&plane(c).0));
            // 21 leere Kanäle und die leere Maske, danach die Deckung.
            let o = o.raw(&[0; 22 * 4]).raw(&plane(3).0);
            let mut b = w().n4(1).n4(3).n2(t.h as u16).n2(t.w as u16).wide(&t.name).n1(id.len() as u8).raw(id.as_bytes()).n4(3).block(&o.0).0;
            b.resize(b.len().next_multiple_of(4), 0);
            w().block(&b).0
        }).collect()
    }
}
pub(super) fn read_patterns(b: Rd) -> Patterns {
    presets::pattern_block(b)
}

/// Gerechnete Muster gibt es nur hier, die Datei bekommt eine Kachel davon.
fn texture_of(f: &FillSpec) -> Option<(Arc<Texture>, f32)> {
    match f {
        FillSpec::Tile { image, scale } => Some((image.clone(), *scale)),
        FillSpec::Pattern { kind, a, b, size } => {
            let n = size.round().clamp(2.0, MAX_TEXTURE as f32);
            let f = FillSpec::Pattern { kind: *kind, a: *a, b: *b, size: n };
            let n = n as i32;
            let data = (0..n * n).flat_map(|i| crate::compose::fill_color(&f, i % n, i / n, IRect::new(0, 0, n, n)).map(|v| (v * 255.0 + 0.5) as u8)).collect();
            let name = ["Schachbrett", "Linien", "Punkte", "Raster"][(*kind as usize).min(3)];
            Some((Arc::new(Texture { name: name.into(), w: n as u32, h: n as u32, data }), 100.0))
        }
        _ => None,
    }
}
fn blend(b: BlendMode) -> W {
    pick("BlnM", presets::blend_key(b))
}
fn origin(k: &'static str) -> (&'static str, W) {
    (k, obj("Pnt ", &[("Hrzn", unit(b"#Prc", 0.0)), ("Vrtc", unit(b"#Prc", 0.0))]))
}
/// Angaben zu Farbe, Verlauf oder Muster, wie sie Stile und Füllebenen gemeinsam haben.
fn fill_items(f: &FillSpec, tiles: &mut Tiles) -> Vec<(&'static str, W)> {
    match f {
        FillSpec::Solid(c) => vec![("Clr ", rgb([c[0], c[1], c[2]]))],
        FillSpec::Gradient { gradient: g, angle, scale } => {
            let at = |s: &GradientStop| ("Lctn", long(s.pos.clamp(0.0, 1.0) * 4096.0));
            let mid = || ("Mdpn", long(50.0));
            let col: Vec<W> = g.stops.iter().map(|s| obj("Clrt", &[("Clr ", rgb([s.color[0], s.color[1], s.color[2]])), ("Type", pick("Clry", "UsrS")), at(s), mid()])).collect();
            let op: Vec<W> = g.stops.iter().map(|s| obj("TrnS", &[("Opct", pct(s.color[3] as f32 / 255.0)), at(s), mid()])).collect();
            let kind = match g.kind {
                GradientKind::Linear => "Lnr ",
                GradientKind::Radial => "Rdl ",
                GradientKind::Angle => "Angl",
                GradientKind::Reflected => "Rflc",
                GradientKind::Diamond => "Dmnd",
            };
            vec![
                ("Grad", obj("Grdn", &[("Nm  ", text("PixelFlop")), ("GrdF", pick("GrdF", "CstS")), ("Intr", num(4096.0)), ("Clrs", list(&col)), ("Trns", list(&op))])),
                ("Angl", deg(*angle)),
                ("Type", pick("GrdT", kind)),
                ("Rvrs", yes(g.reverse)),
                ("Dthr", yes(g.dither)),
                ("Algn", yes(true)),
                ("Scl ", unit(b"#Prc", *scale)),
                origin("Ofst"),
            ]
        }
        _ => match texture_of(f) {
            Some((t, scale)) => vec![("Ptrn", tiles.add(t)), ("Scl ", unit(b"#Prc", scale)), ("Algn", yes(true)), origin("phase")],
            None => vec![],
        },
    }
}

/// Schlüssel und Inhalt einer Füllebene.
pub(super) fn write_fill(f: &FillSpec, tiles: &mut Tiles) -> (&'static [u8; 4], Vec<u8>) {
    let k = match f {
        FillSpec::Solid(_) => b"SoCo",
        FillSpec::Gradient { .. } => b"GdFl",
        _ => b"PtFl",
    };
    (k, tree(&fill_items(f, tiles)))
}
pub(super) fn read_fill(key: &[u8; 4], b: &mut Rd, pats: &Patterns) -> Result<Option<FillSpec>> {
    let d = read_tree(b)?;
    Ok(match key {
        b"SoCo" => d.obj("Clr").and_then(color_of).map(|c| FillSpec::Solid([c[0], c[1], c[2], 255])),
        b"GdFl" => gradient_fill(&d),
        _ => presets::pattern_fill(&d, pats),
    })
}

pub(super) fn write_style(s: &LayerStyle, tiles: &mut Tiles) -> Vec<u8> {
    let line = || {
        let p = |v: f64| obj("CrPt", &[("Hrzn", num(v)), ("Vrtc", num(v))]);
        obj("ShpC", &[("Nm  ", text("Linear")), ("Crv ", list(&[p(0.0), p(255.0)]))])
    };
    let head = |on: bool, b: BlendMode, o: f32| vec![("enab", yes(on)), ("Md  ", blend(b)), ("Opct", pct(o))];
    let mut v = vec![("Scl ", unit(b"#Prc", 100.0)), ("masterFXSwitch", yes(s.visible))];
    for (k, x, base) in [("DrSh", &s.drop_shadow, true), ("IrSh", &s.inner_shadow, false)] {
        if x.on {
            let mut i = head(true, x.blend, x.opacity);
            i.extend([("Clr ", rgb(x.color)), ("uglg", yes(false)), ("lagl", deg(x.angle)), ("Dstn", px(x.distance)), ("Ckmt", px(x.spread * 100.0)), ("blur", px(x.size)), ("Nose", pct(0.0)), ("AntA", yes(false)), ("TrnS", line())]);
            if base {
                i.push(("layerConceals", yes(true)));
            }
            v.push((k, obj(k, &i)));
        }
    }
    for (k, x) in [("OrGl", &s.outer_glow), ("IrGl", &s.inner_glow)] {
        if x.on {
            let mut i = head(true, x.blend, x.opacity);
            i.extend([("Clr ", rgb(x.color)), ("GlwT", pick("BETE", "SfBL")), ("Ckmt", px(x.spread * 100.0)), ("blur", px(x.size)), ("Nose", pct(0.0)), ("ShdN", pct(0.0)), ("AntA", yes(false)), ("TrnS", line()), ("Inpr", pct(0.5))]);
            if k == "IrGl" {
                i.push(("glwS", pick("IGSr", "SrcE")));
            }
            v.push((k, obj(k, &i)));
        }
    }
    let b = &s.bevel;
    if b.on {
        v.push(("ebbl", obj("ebbl", &[
            ("enab", yes(true)),
            ("hglM", blend(BlendMode::Screen)),
            ("hglC", rgb(b.highlight)),
            ("hglO", pct(b.highlight_opacity)),
            ("sdwM", blend(BlendMode::Multiply)),
            ("sdwC", rgb(b.shadow)),
            ("sdwO", pct(b.shadow_opacity)),
            ("bvlT", pick("bvlT", "SfBL")),
            ("bvlS", pick("BESl", "InrB")),
            ("uglg", yes(false)),
            ("lagl", deg(b.angle)),
            ("Lald", deg(b.altitude)),
            ("srgR", unit(b"#Prc", b.depth)),
            ("blur", px(b.size)),
            ("bvlD", pick("BESs", if b.down { "Out " } else { "In  " })),
            ("TrnS", line()),
            ("antialiasGloss", yes(false)),
            ("Sftn", px(b.soften)),
            ("useShape", yes(false)),
            ("useTexture", yes(false)),
        ])));
    }
    let x = &s.satin;
    if x.on {
        v.push(("ChFX", obj("ChFX", &[("enab", yes(true)), ("Md  ", blend(x.blend)), ("Clr ", rgb(x.color)), ("AntA", yes(false)), ("Invr", yes(x.invert)), ("Opct", pct(x.opacity)), ("lagl", deg(x.angle)), ("Dstn", px(x.distance)), ("blur", px(x.size)), ("MpgS", line())])));
    }
    for (k, x) in [("SoFi", &s.color), ("GrFl", &s.gradient), ("patternFill", &s.pattern)] {
        if x.on {
            let mut i = head(true, x.blend, x.opacity);
            i.extend(fill_items(&x.fill, tiles));
            v.push((k, obj(k, &i)));
        }
    }
    let x = &s.stroke;
    if x.on {
        let pos = match x.pos {
            StrokePos::Outside => "OutF",
            StrokePos::Inside => "InsF",
            StrokePos::Center => "CtrF",
        };
        v.push(("FrFX", obj("FrFX", &[("enab", yes(true)), ("Styl", pick("FStl", pos)), ("PntT", pick("FrFl", "SClr")), ("Md  ", blend(x.blend)), ("Opct", pct(x.opacity)), ("Sz  ", px(x.size)), ("Clr ", rgb(x.color))])));
    }
    w().n4(0).raw(&tree(&v)).0
}
pub(super) fn read_style(b: &mut Rd, pats: &Patterns) -> Result<LayerStyle> {
    b.u32()?;
    Ok(style_of(&read_tree(b)?, pats))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn back(a: &Adjustment) -> Option<Adjustment> {
        write_adjustment(a).iter().find_map(|(k, d)| read_adjustment(k, &mut Rd { d, p: 0, le: false }).unwrap())
    }
    #[test]
    fn every_adjustment_survives() {
        use Adjustment::*;
        let lut = Lut3D { name: "Test".into(), size: 2, data: (0..8).map(|i| [i as f32 / 8.0, 0.25, 1.0]).collect() };
        let mut all = Adjustment::catalog();
        all.extend([
            BrightnessContrast { brightness: -40.0, contrast: 30.0 },
            BrightnessContrast { brightness: 5.0, contrast: -80.0 },
            Levels([LevelsChannel { in_black: 10.0, gamma: 1.5, in_white: 230.0, out_black: 5.0, out_white: 250.0 }, Default::default(), LevelsChannel { gamma: 0.5, ..Default::default() }, Default::default()]),
            Curves([vec![[0.0, 10.0], [100.0, 150.0], [255.0, 240.0]], identity_curve(), identity_curve(), vec![[0.0, 255.0], [255.0, 0.0]]]),
            Exposure { exposure: 1.25, offset: -0.05, gamma: 0.8 },
            Vibrance { vibrance: 40.0, saturation: -20.0 },
            HueSaturation { ranges: [[20.0, -10.0, 5.0], [1.0, 2.0, 3.0], [0.0; 3], [0.0; 3], [-7.0, 0.0, 9.0], [0.0; 3], [4.0; 3]], colorize: false },
            HueSaturation { ranges: [[-150.0, -40.0, 5.0], [0.0; 3], [0.0; 3], [0.0; 3], [0.0; 3], [0.0; 3], [0.0; 3]], colorize: true },
            ColorBalance { tones: [[1.0, -2.0, 3.0], [40.0, 50.0, -60.0], [7.0, 8.0, 9.0]], preserve_luminosity: false },
            BlackWhite { weights: [-10.0, 20.0, 30.0, 140.0, 50.0, 60.0], tint: Some([200, 180, 10]) },
            ChannelMixer { rows: [[50.0, 60.0, -10.0, 4.0]; 3], monochrome: true },
            ChannelMixer { rows: [[50.0, 60.0, -10.0, 4.0], [1.0, 2.0, 3.0, 4.0], [5.0, 6.0, 7.0, -8.0]], monochrome: false },
            ColorLookup(Some(Arc::new(lut))),
            SelectiveColor { ranges: std::array::from_fn(|i| [i as f32, -10.0, 20.0, 30.0]), absolute: true },
        ]);
        for a in &all {
            match (a, back(a)) {
                (ColorLookup(None), None) => {}
                (GradientMap { stops, .. }, Some(GradientMap { stops: b, .. })) => {
                    assert!(stops.len() == b.len() && stops.iter().zip(&b).all(|(a, b)| (a.pos - b.pos).abs() < 0.001 && a.color == b.color), "{b:?}");
                }
                (a, b) => assert_eq!(Some(a), b.as_ref()),
            }
        }
        // Abgeschnittene Blöcke sind ein Fehler, kein Absturz.
        for a in &all {
            for (k, d) in write_adjustment(a) {
                for n in 0..d.len().min(400) {
                    let _ = read_adjustment(k, &mut Rd { d: &d[..n], p: 0, le: false });
                }
            }
        }
    }

    #[test]
    fn every_style_survives() {
        let mut s = LayerStyle::default();
        let g = s.gradient.clone();
        (s.drop_shadow.on, s.inner_shadow.on, s.outer_glow.on, s.inner_glow.on, s.bevel.on, s.satin.on, s.color.on, s.gradient.on, s.pattern.on, s.stroke.on) = (true, true, true, true, true, true, true, true, true, true);
        s.drop_shadow = Shadow { spread: 0.5, color: [1, 2, 3], opacity: 0.25, ..s.drop_shadow };
        s.bevel.down = true;
        s.stroke.pos = StrokePos::Inside;
        s.color.blend = BlendMode::SoftLight;
        let image = Arc::new(Texture { name: "Karo".into(), w: 3, h: 2, data: (0..24).collect() });
        s.pattern.fill = FillSpec::Tile { image: image.clone(), scale: 50.0 };
        let mut t = Tiles::default();
        let d = write_style(&s, &mut t);
        let p = t.bytes();
        let pats = read_patterns(Rd { d: &p, p: 0, le: false });
        let mut o = read_style(&mut Rd { d: &d, p: 0, le: false }, &pats).unwrap();
        let near = |a: f32, b: f32| (a - b).abs() < 0.001;
        let (FillSpec::Gradient { gradient: a, angle, scale }, FillSpec::Gradient { gradient: b, .. }) = (&o.gradient.fill, &g.fill) else { panic!() };
        assert!(a.kind == b.kind && a.stops == b.stops && near(*angle, 90.0) && near(*scale, 100.0));
        o.gradient.fill = s.gradient.fill.clone();
        for (a, b) in [(&mut o.drop_shadow.opacity, s.drop_shadow.opacity), (&mut o.inner_shadow.opacity, s.inner_shadow.opacity), (&mut o.outer_glow.opacity, s.outer_glow.opacity), (&mut o.inner_glow.opacity, s.inner_glow.opacity), (&mut o.bevel.highlight_opacity, s.bevel.highlight_opacity)] {
            assert!(near(*a, b));
            *a = b;
        }
        assert_eq!(o, s);
        // Ein gerechnetes Muster wird zur Kachel mit denselben Farben.
        let f = FillSpec::Pattern { kind: 0, a: [255, 0, 0, 255], b: [0, 0, 255, 128], size: 8.0 };
        let mut t = Tiles::default();
        let (k, d) = write_fill(&f, &mut t);
        let p = t.bytes();
        let Some(FillSpec::Tile { image, .. }) = read_fill(k, &mut Rd { d: &d, p: 0, le: false }, &read_patterns(Rd { d: &p, p: 0, le: false })).unwrap() else { panic!() };
        assert!((image.w, image.h) == (8, 8) && image.data[..4] == [255, 0, 0, 255] && image.data[16..20] == [0, 0, 255, 128]);
    }
}
