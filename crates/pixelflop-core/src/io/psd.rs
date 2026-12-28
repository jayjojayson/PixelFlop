//! PSD-Dateien nach der öffentlichen Formatbeschreibung.
//!
//! Lesen und Schreiben: PSD und PSB in RGB, Graustufen, Duplex, CMYK, Lab und Mehrkanal mit 8 und 16 Bit,
//! RGB und Graustufen auch mit 32 Bit; dazu Gruppen, Masken, Mischmodi, Schnittmasken, Alphakanäle, Volltonfarben
//! und Farbprofil, Einstellungs- und Füllebenen und Ebenenstile (`fx`). Nur gelesen werden Bitmap und indizierte Farben.

use super::fx::{self, Patterns, Tiles};
use super::{Error, Note, Opened, Result};
use crate::adjust::Adjustment;
use crate::blend::BlendMode;
use crate::buffer::{IRect, Mask, PixelBuf};
use crate::color::{self, Mode, Profile};
use crate::compose::Compositor;
use crate::document::*;
use std::sync::Arc;

pub(super) struct Rd<'a> {
    pub(super) d: &'a [u8],
    pub(super) p: usize,
    /// In TIFF-Dateien kann derselbe Aufbau in umgekehrter Bytefolge vorliegen, samt Kennungen.
    pub(super) le: bool,
}
impl<'a> Rd<'a> {
    pub(super) fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let e = self.p.checked_add(n).filter(|e| *e <= self.d.len()).ok_or(Error::Damaged("PSD"))?;
        let s = &self.d[self.p..e];
        self.p = e;
        Ok(s)
    }
    pub(super) fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    pub(super) fn u16(&mut self) -> Result<u16> {
        let b = self.take(2)?;
        let b = [b[0], b[1]];
        Ok(if self.le { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) })
    }
    pub(super) fn i16(&mut self) -> Result<i16> {
        Ok(self.u16()? as i16)
    }
    pub(super) fn u32(&mut self) -> Result<u32> {
        let b = self.take(4)?;
        let b = [b[0], b[1], b[2], b[3]];
        Ok(if self.le { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) })
    }
    /// Kennung aus vier Zeichen.
    pub(super) fn key(&mut self) -> Result<[u8; 4]> {
        Ok(self.u32()?.to_be_bytes())
    }
    pub(super) fn i32(&mut self) -> Result<i32> {
        Ok(self.u32()? as i32)
    }
    /// Längenfeld: 4 Byte in PSD, 8 Byte in PSB.
    fn len(&mut self, big: bool) -> Result<usize> {
        if big {
            let hi = self.u32()? as u64;
            Ok(((hi << 32) | self.u32()? as u64) as usize)
        } else {
            Ok(self.u32()? as usize)
        }
    }
    pub(super) fn sub(&mut self, n: usize) -> Result<Rd<'a>> {
        Ok(Rd { d: self.take(n)?, p: 0, le: self.le })
    }
    pub(super) fn left(&self) -> usize {
        self.d.len() - self.p
    }
}

pub(super) fn unpack(src: &[u8], out: &mut Vec<u8>, want: usize) {
    let end = out.len() + want;
    let mut i = 0;
    while i < src.len() && out.len() < end {
        let n = src[i] as i8;
        i += 1;
        if n >= 0 {
            let k = (n as usize + 1).min(src.len() - i).min(end - out.len());
            out.extend_from_slice(&src[i..i + k]);
            i += n as usize + 1;
        } else if n != -128 {
            if let Some(v) = src.get(i) {
                let k = ((1 - n as i32) as usize).min(end - out.len());
                out.resize(out.len() + k, *v);
            }
            i += 1;
        }
    }
    out.resize(end, 0);
}
fn pack(row: &[u8], out: &mut Vec<u8>) {
    let mut i = 0;
    while i < row.len() {
        let mut n = 1;
        while i + n < row.len() && n < 128 && row[i + n] == row[i] {
            n += 1;
        }
        if n >= 3 {
            out.push((1 - n as i32) as i8 as u8);
            out.push(row[i]);
            i += n;
        } else {
            let s = i;
            while i < row.len() && i - s < 128 && !(i + 2 < row.len() && row[i] == row[i + 1] && row[i] == row[i + 2]) {
                i += 1;
            }
            out.push((i - s - 1) as u8);
            out.extend_from_slice(&row[s..i]);
        }
    }
}

/// Liest die Werte eines Kanals als 0 bis 255, bei 32 Bit linear und auch darüber.
fn plane(r: &mut Rd, w: usize, h: usize, depth: u16, big: bool) -> Result<Vec<f32>> {
    let bpp = depth as usize / 8;
    let row = w * bpp;
    let comp = r.u16()?;
    let raw = match comp {
        0 => r.take(row * h)?.to_vec(),
        1 => {
            let lens: Vec<usize> = (0..h).map(|_| if big { r.u32().map(|v| v as usize) } else { r.u16().map(|v| v as usize) }).collect::<Result<_>>()?;
            let mut o = Vec::with_capacity(row * h);
            for l in lens {
                unpack(r.take(l)?, &mut o, row);
            }
            o
        }
        2 | 3 => {
            use std::io::Read;
            let mut o = Vec::new();
            let src = r.take(r.left())?;
            flate2::read::ZlibDecoder::new(src).take((row * h) as u64).read_to_end(&mut o).map_err(|_| Error::Damaged("ZIP"))?;
            o.resize(row * h, 0);
            if comp == 3 && row > 0 {
                for l in o.chunks_exact_mut(row) {
                    if bpp == 2 {
                        let get = |b: &[u8]| if r.le { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) };
                        for i in 1..w {
                            let v = get(&l[i * 2..]).wrapping_add(get(&l[i * 2 - 2..]));
                            l[i * 2..i * 2 + 2].copy_from_slice(&if r.le { v.to_le_bytes() } else { v.to_be_bytes() });
                        }
                    } else {
                        for i in 1..row {
                            l[i] = l[i].wrapping_add(l[i - 1]);
                        }
                        if bpp == 4 {
                            // Bei Gleitkommazahlen stehen erst alle höchsten Bytes der Zeile, dann die nächsten.
                            let q = l.to_vec();
                            for i in 0..w {
                                (0..4).for_each(|k| l[i * 4 + if r.le { 3 - k } else { k }] = q[k * w + i]);
                            }
                        }
                    }
                }
            }
            o
        }
        _ => return Err(Error::Unsupported("PSD-Kompression".into())),
    };
    Ok(wide(&raw, depth, r.le))
}
fn wide(v: &[u8], depth: u16, le: bool) -> Vec<f32> {
    match depth {
        16 => v.chunks_exact(2).map(|b| if le { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) } as f32 / 257.0).collect(),
        32 => v.chunks_exact(4).map(|b| if le { f32::from_le_bytes([b[0], b[1], b[2], b[3]]) } else { f32::from_be_bytes([b[0], b[1], b[2], b[3]]) } * 255.0).collect(),
        _ => v.iter().map(|v| *v as f32).collect(),
    }
}

type Plane = Arc<Vec<f32>>;

/// Farbmodi der Datei.
const BITMAP: u16 = 0;
const GRAY: u16 = 1;
const INDEXED: u16 = 2;
const CMYK: u16 = 4;
const MULTI: u16 = 7;
const DUOTONE: u16 = 8;
const LAB: u16 = 9;

/// Setzt die Kanäle zusammen. CMYK liegt in der Datei wie bei uns umgekehrt vor: Der Höchstwert bedeutet keine Farbe.
fn to_pixels(mode: u16, depth: u16, w: usize, h: usize, get: &dyn Fn(i16) -> Option<Plane>) -> PixelBuf {
    let (a, c) = (get(-1), [get(0), get(1), get(2), get(3)]);
    let v = |c: &Option<Plane>, i: usize, d: f32| c.as_ref().map_or(d, |c| c[i]);
    let none = if mode == CMYK { 255.0 } else { 0.0 };
    let tone = |v: f32| if depth == 32 { color::encode_srgb(v.max(0.0) / 255.0) * 255.0 } else { v };
    let build = |f: &(dyn Fn(usize) -> [f32; 3] + Sync)| {
        let mut p = PixelBuf::new(w as u32, h as u32);
        p.set_depth(depth.min(32) as u8);
        p.rows(|y, r| {
            for x in 0..r.len() {
                let q = f(y * w + x).map(tone);
                r.put(x, [q[0], q[1], q[2], v(&a, y * w + x, 255.0)]);
            }
        });
        p
    };
    let grey = matches!(mode, BITMAP | GRAY | DUOTONE | MULTI);
    // In 16 Bit liegt der Nullpunkt von a und b bei 32768, bei uns bei 128·257.
    let ab = |v: f32| if depth == 16 { v * 257.0 / 256.0 } else { v };
    let mut o = build(&|i| {
        if grey {
            [v(&c[0], i, 0.0); 3]
        } else if mode == LAB {
            [v(&c[0], i, 0.0), ab(v(&c[1], i, 127.5)), ab(v(&c[2], i, 127.5))]
        } else {
            [0, 1, 2].map(|k| v(&c[k], i, none))
        }
    });
    o.lab = mode == LAB;
    if mode == CMYK {
        o.k = Some(Box::new(build(&|i| [v(&c[3], i, none); 3])));
    }
    o
}

struct Rec {
    r: IRect,
    ch: Vec<(i16, usize)>,
    blend: BlendMode,
    opacity: u8,
    fill: u8,
    clip: bool,
    visible: bool,
    lock_alpha: bool,
    name: String,
    mask: Option<(IRect, u8, bool)>,
    /// 1 und 2 öffnen eine Gruppe, 3 schließt sie.
    section: u32,
    group_blend: Option<BlendMode>,
    adjustment: bool,
    /// Nachgebaute Korrektur; fehlt sie bei `adjustment`, ist die Art unbekannt.
    adj: Option<Adjustment>,
    fill_spec: Option<FillSpec>,
    style: Option<LayerStyle>,
}

const LONG_KEYS: &[&[u8; 4]] = &[b"LMsk", b"Lr16", b"Lr32", b"Layr", b"Mt16", b"Mt32", b"Mtrn", b"Alph", b"FMsk", b"lnk2", b"FEid", b"FXid", b"PxSD"];
const FILL_KEYS: &[&[u8; 4]] = &[b"SoCo", b"GdFl", b"PtFl"];
const ADJ_KEYS: &[&[u8; 4]] = &[
    b"levl", b"curv", b"expA", b"vibA", b"hue ", b"hue2", b"blnc", b"blwh", b"phfl", b"mixr", b"clrL", b"nvrt", b"post", b"thrs", b"grdm", b"selc", b"brit", b"pfAj",
];

pub fn decode(data: &[u8], name: &str) -> Result<Opened> {
    let mut r = Rd { d: data, p: 0, le: false };
    if r.take(4)? != b"8BPS" {
        return Err(Error::Damaged("PSD"));
    }
    let big = match r.u16()? {
        1 => false,
        2 => true,
        _ => return Err(Error::Damaged("PSD")),
    };
    r.take(6)?;
    let channels = r.u16()?;
    let (h, w) = (r.u32()?, r.u32()?);
    let (depth, mode) = (r.u16()?, r.u16()?);
    if !size_ok(w, h) {
        return Err(Error::TooLarge);
    }
    if !matches!(depth, 8 | 16 | 32) && !(depth == 1 && mode == BITMAP) {
        return Err(Error::Unsupported(format!("PSD mit {depth} Bit")));
    }
    if !matches!(mode, BITMAP | GRAY | INDEXED | 3 | CMYK | MULTI | DUOTONE | LAB) {
        return Err(Error::Unsupported(format!("PSD-Farbmodus {mode}")));
    }
    let mut notes = vec![];
    let mut note = |n: Note| {
        if !notes.contains(&n) {
            notes.push(n);
        }
    };
    let n = r.u32()? as usize;
    let table = r.take(n)?;
    if mode == DUOTONE {
        note(Note::DuotoneAsGray);
    }
    let n = r.u32()? as usize;
    let raw = r.sub(n)?;
    let info = crate::meta::from_resources(raw.d);
    let res = resources(raw);
    let n = r.len(big)?;
    let mut lm = r.sub(n)?;
    let (mut layers, mut clear) = (vec![], false);
    if lm.left() > 8 {
        let n = lm.len(big)?;
        let mut info = lm.sub(n.min(lm.left()))?;
        if info.left() >= 2 {
            clear = info.d[0] & 0x80 != 0;
            let mut rest = Rd { d: lm.d, p: lm.p, le: false };
            let n = rest.u32().unwrap_or(0) as usize;
            let _ = rest.take(n.min(rest.left()));
            layers = layer_info(&mut info, mode, depth, big, &patterns(rest, big), &mut note)?;
        }
        // Dateien mit mehr als 8 Bit legen die Ebenen in einem Zusatzblock ab.
        if layers.is_empty() && lm.left() > 4 {
            let n = lm.u32()? as usize;
            let _ = lm.take(n.min(lm.left()));
            let (l, c) = blocks(&mut lm, mode, depth, big, &mut note)?;
            (layers, clear) = (l, clear || c);
        }
    }
    let grey = matches!(mode, BITMAP | GRAY | DUOTONE | MULTI);
    let own = match mode {
        _ if mode == MULTI => 0,
        _ if grey || mode == INDEXED => 1,
        CMYK => 4,
        _ => 3,
    };
    // Mit Ebenen darf das Gesamtbild fehlen oder unlesbar sein, es ist dann nur eine Vorschau.
    let mut planes = match merged(&mut r, w as usize, h as usize, channels as usize, depth, big) {
        Ok(p) => p,
        Err(_) if !layers.is_empty() => vec![],
        Err(e) => return Err(e),
    };
    let mut extra = planes.split_off(own.min(planes.len()));
    if clear && !extra.is_empty() {
        let a = extra.remove(0);
        if layers.is_empty() {
            planes.push(a);
        }
    }
    if layers.is_empty() {
        let alpha = (planes.len() > own).then(|| planes[own].clone());
        let p = if mode == MULTI {
            PixelBuf::filled(w, h, [255; 4])
        } else if mode == INDEXED {
            let t = |i: usize, c: usize| table.get(c * 256 + i).copied().unwrap_or(0);
            let idx = planes.first().cloned().unwrap_or_default();
            PixelBuf::of(w, h, idx.iter().flat_map(|v| [0, 1, 2, 3].map(|c| if c == 3 { 255 } else { t(*v as usize, c) })).collect())
        } else {
            to_pixels(mode, depth, w as usize, h as usize, &|i| if i == -1 { alpha.clone() } else { planes.get(i as usize).filter(|_| (i as usize) < own).cloned() })
        };
        layers.push(Layer::raster(name, p, 0, 0));
    }
    let mut doc = Document::from_layers(w, h, res.dpi.unwrap_or(72.0), layers);
    doc.info = info;
    doc.depth = clean_depth(depth as u8);
    doc.color.mode = match mode {
        CMYK => Mode::Cmyk,
        LAB => Mode::Lab,
        MULTI => Mode::Multichannel,
        _ if grey => Mode::Gray,
        _ => Mode::Rgb,
    };
    if matches!(doc.color.mode, Mode::Rgb | Mode::Cmyk) {
        // Dateien mit 32 Bit sind immer linear, gleich welche Kurve ihr Profil nennt.
        let parse = if depth == 32 { crate::color::from_linear } else { Profile::parse };
        doc.color.profile = res.icc.and_then(parse).filter(|p| p.mode == doc.color.mode);
    }
    let skip = |n: usize| n.saturating_sub(extra.len());
    let (ns, ks) = (skip(res.names.len()), skip(res.kinds.len()));
    for (i, p) in extra.iter().enumerate() {
        let spot = res.kinds.get(ks + i).copied().flatten().or_else(|| {
            const INK: [[u8; 3]; 4] = [[0, 159, 227], [230, 0, 126], [255, 237, 0], [0, 0, 0]];
            (mode == MULTI).then(|| Spot { color: INK[i % 4], solidity: 0.0 })
        });
        let name = res.names.get(ns + i).cloned().unwrap_or_else(|| format!("Alpha {}", i + 1));
        let v = |v: &f32| (if spot.is_some() { 255.0 - *v } else { *v }).round().clamp(0.0, 255.0) as u8;
        doc.channels.push(Channel { name, spot, data: Arc::new(Mask { w, h, data: p.iter().map(v).collect() }) });
    }
    Ok(Opened { doc, notes })
}

/// Zusatzblöcke nach den Ebenen; bei mehr als 8 Bit stecken dort die Ebenen selbst.
fn blocks(lm: &mut Rd, mode: u16, depth: u16, big: bool, note: &mut dyn FnMut(Note)) -> Result<(Vec<Layer>, bool)> {
    let pats = patterns(Rd { d: lm.d, p: lm.p, le: lm.le }, big);
    while lm.left() >= 12 {
        let sig = lm.key()?;
        if &sig != b"8BIM" && &sig != b"8B64" {
            break;
        }
        let key = lm.key()?;
        let n = lm.len(big && LONG_KEYS.contains(&&key))?;
        let mut b = lm.sub(n.min(lm.left()))?;
        let _ = lm.take(((4 - n % 4) % 4).min(lm.left()));
        if matches!(&key, b"Lr16" | b"Lr32" | b"Layr") && b.left() > 2 {
            let clear = b.d[usize::from(b.le)] & 0x80 != 0;
            return Ok((layer_info(&mut b, mode, depth, big, &pats, note)?, clear));
        }
    }
    Ok((vec![], false))
}

/// Muster für Stile und Füllebenen aus den Zusatzblöcken.
fn patterns(mut r: Rd, big: bool) -> Patterns {
    let mut o = Patterns::new();
    let mut next = || -> Result<bool> {
        if r.left() < 12 || !matches!(&r.key()?, b"8BIM" | b"8B64") {
            return Ok(false);
        }
        let key = r.key()?;
        let n = r.len(big && LONG_KEYS.contains(&&key))?;
        let b = r.sub(n.min(r.left()))?;
        let _ = r.take(((4 - n % 4) % 4).min(r.left()));
        if matches!(&key, b"Patt" | b"Pat2" | b"Pat3") {
            o.extend(fx::read_patterns(b));
        }
        Ok(true)
    };
    while next().unwrap_or(false) {}
    o
}
/// Zusatzblock hinter den Ebenen, auf vier Byte aufgefüllt.
fn pattern_block(t: &Tiles) -> Result<Vec<u8>> {
    let d = t.bytes();
    if d.is_empty() {
        return Ok(d);
    }
    Ok([b"8BIMPatt", &size32(d.len())?[..], &d].concat())
}

/// Ebenen, die eine TIFF-Datei in ihrem privaten Feld mitführt.
pub(super) fn from_tiff(data: &[u8], le: bool, mode: Mode, depth: u8, note: &mut dyn FnMut(Note)) -> Result<Vec<Layer>> {
    let at = data.iter().take(64).position(|b| *b == 0).ok_or(Error::Damaged("TIFF"))? + 1;
    let mode = match mode {
        Mode::Cmyk => CMYK,
        Mode::Lab => LAB,
        Mode::Rgb => 3,
        _ => GRAY,
    };
    Ok(blocks(&mut Rd { d: data, p: at, le }, mode, depth as u16, false, note)?.0)
}
/// Gegenstück zu `from_tiff`. Die Kennung am Anfang gibt die Formatbeschreibung vor.
pub(super) fn to_tiff(doc: &Document) -> Result<(Vec<u8>, Vec<Note>)> {
    const HEAD: [u8; 36] = [
        65, 100, 111, 98, 101, 32, 80, 104, 111, 116, 111, 115, 104, 111, 112, 32, 68, 111, 99, 117, 109, 101, 110, 116, 32, 68, 97, 116, 97, 32, 66, 108, 111, 99, 107, 0,
    ];
    let mut notes = vec![];
    let mut tiles = Tiles::default();
    let info = layer_bytes(doc, false, true, &mut tiles, &mut notes)?;
    let mut out = HEAD.to_vec();
    out.extend(b"8BIM");
    out.extend(match doc.depth {
        16 => b"Lr16",
        32 => b"Lr32",
        _ => b"Layr",
    });
    out.extend(size32(info.len())?);
    out.extend(info);
    out.extend(pattern_block(&tiles)?);
    Ok((out, notes))
}
fn size32(n: usize) -> Result<[u8; 4]> {
    // Mehr passt nicht in das Längenfeld; dafür gibt es PSB.
    u32::try_from(n).ok().filter(|n| *n < 1 << 31).map(u32::to_be_bytes).ok_or(Error::TooLarge)
}

#[derive(Default)]
struct Res<'a> {
    dpi: Option<f32>,
    icc: Option<&'a [u8]>,
    /// Namen der Alphakanäle und ihre Volltonfarben.
    names: Vec<String>,
    kinds: Vec<Option<Spot>>,
}

/// Auflösung, Farbprofil und Angaben zu Kanälen aus den Bildressourcen.
fn resources<'a>(mut r: Rd<'a>) -> Res<'a> {
    let mut o = Res::default();
    let mut next = || -> Result<bool> {
        if r.left() <= 12 || r.take(4)? != b"8BIM" {
            return Ok(false);
        }
        let id = r.u16()?;
        let n = r.u8()? as usize;
        r.take(n + usize::from(n.is_multiple_of(2)))?;
        let n = r.u32()? as usize;
        let mut b = r.sub(n)?;
        if n % 2 == 1 {
            let _ = r.take(1);
        }
        match id {
            0x03ED => o.dpi = Some(b.u32()? as f32 / 65536.0).filter(|v| (1.0..=9600.0).contains(v)),
            0x040F => o.icc = Some(b.d),
            0x03EE if o.names.is_empty() => {
                while b.left() > 0 {
                    let n = b.u8()? as usize;
                    o.names.push(b.take(n)?.iter().map(|c| *c as char).collect());
                }
            }
            0x0415 => {
                o.names.clear();
                while b.left() >= 4 {
                    let n = b.u32()? as usize;
                    let u: Vec<u16> = (0..n.min(b.left() / 2)).map(|_| b.u16()).collect::<Result<_>>()?;
                    o.names.push(String::from_utf16_lossy(&u).trim_end_matches('\0').to_string());
                }
            }
            0x03EF | 0x0435 => {
                let new = id == 0x0435;
                if new {
                    b.u32()?;
                }
                o.kinds.clear();
                while b.left() >= 13 {
                    let space = b.u16()?;
                    let c = [b.u16()?, b.u16()?, b.u16()?, b.u16()?];
                    let (solid, kind) = (b.u16()?, b.u8()?);
                    if !new {
                        b.u8()?;
                    }
                    let f = |v: u16| v as f32 / 65535.0;
                    let rgb = match space {
                        0 => [c[0], c[1], c[2]].map(|v| (v / 257) as u8),
                        1 => crate::adjust::hsv_to_rgb([f(c[0]) * 360.0, f(c[1]), f(c[2])]).map(|v| (v * 255.0 + 0.5) as u8),
                        2 => color::ColorSetup { mode: Mode::Cmyk, ..Default::default() }.rgb_of(c.map(|v| 100.0 - f(v) * 100.0)),
                        7 => {
                            let lab = [c[0] as f32 / 10000.0, (c[1] as i16 as f32 / 100.0 + 128.0) / 255.0, (c[2] as i16 as f32 / 100.0 + 128.0) / 255.0];
                            let t = color::convert(&color::default_for(Mode::Lab), &color::srgb(), color::Intent::Relative).one(crate::buffer::Tint { px: [lab[0] * 255.0, lab[1] * 255.0, lab[2] * 255.0, 255.0], k: 255.0 });
                            [t.px[0], t.px[1], t.px[2]].map(|v| (v + 0.5).clamp(0.0, 255.0) as u8)
                        }
                        _ => [((10000 - c[0].min(10000)) as f32 / 10000.0 * 255.0) as u8; 3],
                    };
                    o.kinds.push((kind == 2).then_some(Spot { color: rgb, solidity: solid.min(100) as f32 / 100.0 }));
                }
            }
            _ => {}
        }
        Ok(true)
    };
    while next().unwrap_or(false) {}
    o
}

/// Alle Kanäle des Gesamtbilds.
fn merged(r: &mut Rd, w: usize, h: usize, count: usize, depth: u16, big: bool) -> Result<Vec<Plane>> {
    let comp = r.u16()?;
    let row = (w * depth as usize).div_ceil(8);
    let conv = |v: Vec<u8>| {
        Arc::new(if depth == 1 {
            v.chunks_exact(row.max(1)).flat_map(|l| (0..w).map(|x| if l[x / 8] >> (7 - x % 8) & 1 == 1 { 0.0 } else { 255.0 })).collect()
        } else {
            wide(&v, depth, false)
        })
    };
    let mut planes = vec![];
    match comp {
        0 => {
            for _ in 0..count {
                planes.push(conv(r.take(row * h)?.to_vec()));
            }
        }
        1 => {
            let lens: Vec<usize> =
                (0..h * count).map(|_| if big { r.u32().map(|v| v as usize) } else { r.u16().map(|v| v as usize) }).collect::<Result<_>>()?;
            for c in lens.chunks(h) {
                let mut o = Vec::with_capacity(row * h);
                for l in c {
                    unpack(r.take(*l)?, &mut o, row);
                }
                planes.push(conv(o));
            }
        }
        _ => return Err(Error::Unsupported("PSD-Kompression".into())),
    }
    Ok(planes)
}

fn layer_info(r: &mut Rd, mode: u16, depth: u16, big: bool, pats: &Patterns, note: &mut dyn FnMut(Note)) -> Result<Vec<Layer>> {
    let count = r.i16()?.unsigned_abs() as usize;
    let mut recs = Vec::new();
    for _ in 0..count {
        recs.push(record(r, big, pats, note)?);
    }
    let mut stack: Vec<Vec<Layer>> = vec![vec![]];
    for mut rec in recs {
        let (w, h) = (rec.r.w() as usize, rec.r.h() as usize);
        let mut planes: Vec<(i16, Plane)> = vec![];
        let mut mask = None;
        for (id, len) in &rec.ch {
            let mut c = r.sub(*len)?;
            if *len < 2 {
                continue;
            }
            if *id == -2 {
                if let Some((mr, outside, off)) = rec.mask {
                    if !mr.is_empty() && size_ok(mr.w() as u32, mr.h() as u32) {
                        let d = plane(&mut c, mr.w() as usize, mr.h() as usize, depth, big)?;
                        mask = Some(LayerMask {
                            x: mr.x0,
                            y: mr.y0,
                            outside,
                            enabled: !off,
                            linked: true,
                            data: Arc::new(Mask { w: mr.w() as u32, h: mr.h() as u32, data: d.iter().map(|v| v.round().clamp(0.0, 255.0) as u8).collect() }),
                        });
                    }
                }
            } else if *id >= -1 && w > 0 && h > 0 {
                if !size_ok(w as u32, h as u32) {
                    return Err(Error::TooLarge);
                }
                planes.push((*id, Arc::new(plane(&mut c, w, h, depth, big)?)));
            }
        }
        let style = rec.style.take().filter(|s| s.any()).map(Box::new);
        let finish = |l: &mut Layer| {
            l.style = style;
            l.visible = rec.visible;
            l.opacity = rec.opacity as f32 / 255.0;
            l.fill = rec.fill as f32 / 255.0;
            l.clip = rec.clip;
            l.lock_alpha = rec.lock_alpha;
            l.blend = rec.blend;
        };
        match rec.section {
            3 => stack.push(vec![]),
            1 | 2 => {
                let kids = if stack.len() > 1 { stack.pop().unwrap_or_default() } else { vec![] };
                let mut g = Layer::group(rec.name.clone(), kids);
                finish(&mut g);
                g.blend = rec.group_blend.unwrap_or(rec.blend);
                g.mask = mask;
                if let LayerKind::Group { open, .. } = &mut g.kind {
                    *open = rec.section == 1;
                }
                if let Some(s) = stack.last_mut() {
                    s.push(g);
                }
            }
            _ => {
                let mut l = if let Some(a) = rec.adj.take() {
                    Layer::new(rec.name.clone(), LayerKind::Adjustment(a))
                } else if rec.adjustment {
                    note(Note::AdjustmentsSkipped);
                    continue;
                } else if let Some(f) = rec.fill_spec.take() {
                    Layer::new(rec.name.clone(), LayerKind::Fill(f))
                } else {
                    let p = to_pixels(mode, depth, w, h, &|i| planes.iter().find(|p| p.0 == i).map(|p| p.1.clone()));
                    Layer::raster(rec.name.clone(), p, rec.r.x0, rec.r.y0)
                };
                finish(&mut l);
                l.mask = mask;
                if let Some(s) = stack.last_mut() {
                    s.push(l);
                }
            }
        }
    }
    while stack.len() > 1 {
        let k = stack.pop().unwrap_or_default();
        if let Some(s) = stack.last_mut() {
            s.extend(k);
        }
    }
    Ok(stack.pop().unwrap_or_default())
}

fn rect(r: &mut Rd) -> Result<IRect> {
    let (t, l, b, rr) = (r.i32()?, r.i32()?, r.i32()?, r.i32()?);
    if [t, l, b, rr].iter().any(|v| v.unsigned_abs() > 300_000) {
        return Err(Error::Damaged("PSD"));
    }
    Ok(IRect::new(l, t, rr, b))
}

fn record(r: &mut Rd, big: bool, pats: &Patterns, note: &mut dyn FnMut(Note)) -> Result<Rec> {
    let rc = rect(r)?;
    let n = r.u16()?;
    let mut ch = vec![];
    for _ in 0..n {
        ch.push((r.i16()?, r.len(big)?));
    }
    if &r.key()? != b"8BIM" {
        return Err(Error::Damaged("PSD"));
    }
    let blend = BlendMode::from_psd(&r.key()?);
    let (opacity, clip, flags) = (r.u8()?, r.u8()?, r.u8()?);
    r.u8()?;
    let n = r.u32()? as usize;
    let mut x = r.sub(n)?;
    let mut mask = None;
    let n = x.u32()? as usize;
    let mut m = x.sub(n)?;
    if n >= 18 {
        let mr = rect(&mut m)?;
        let (d, f) = (m.u8()?, m.u8()?);
        mask = Some((mr, d, f & 2 != 0));
    }
    let n = x.u32()? as usize;
    x.take(n)?;
    let n = x.u8()? as usize;
    let mut name: String = x.take(n)?.iter().map(|b| if b.is_ascii() { *b as char } else { '?' }).collect();
    x.take(((4 - (n + 1) % 4) % 4).min(x.left()))?;
    let (mut section, mut group_blend, mut fill, mut adjustment) = (0, None, 255, false);
    let (mut adj, mut exact, mut fill_spec, mut style, mut old_style, mut vector) = (None, false, None, None, false, false);
    while x.left() >= 12 {
        let sig = x.key()?;
        if &sig != b"8BIM" && &sig != b"8B64" {
            break;
        }
        let key = x.key()?;
        let n = x.len(big && LONG_KEYS.contains(&&key))?;
        let mut b = x.sub(n.min(x.left()))?;
        if n % 2 == 1 {
            let _ = x.take(1);
        }
        match &key {
            b"luni" if b.left() >= 4 => {
                let c = b.u32()? as usize;
                let u: Vec<u16> = (0..c.min(b.left() / 2)).map(|_| b.u16()).collect::<Result<_>>()?;
                name = String::from_utf16_lossy(&u).trim_end_matches('\0').to_string();
            }
            b"lsct" | b"lsdk" if b.left() >= 4 => {
                section = b.u32()?;
                if b.left() >= 8 {
                    b.take(4)?;
                    group_blend = Some(BlendMode::from_psd(&b.key()?));
                }
            }
            b"iOpa" if b.left() >= 1 => fill = b.u8()?,
            b"lfx2" | b"lmfx" | b"lfxs" => match fx::read_style(&mut b, pats) {
                Ok(s) => style = Some(s),
                Err(_) => note(Note::EffectsSkipped),
            },
            b"lrFX" => old_style = true,
            b"vmsk" | b"vsms" => {
                vector = true;
                note(Note::TextAsPixels);
            }
            k if FILL_KEYS.contains(&k) => fill_spec = fx::read_fill(k, &mut b, pats).unwrap_or(None),
            // Neuere Angaben zu Helligkeit und Kontrast gehen den alten vor.
            b"CgEd" => {
                if let Ok(Some(a)) = fx::read_adjustment(b"CgEd", &mut b) {
                    (adj, exact) = (Some(a), true);
                }
            }
            b"TySh" | b"tySh" | b"SoLd" | b"SoLE" | b"PlLd" => note(Note::TextAsPixels),
            k if ADJ_KEYS.contains(&k) => {
                adjustment = true;
                if !exact {
                    adj = fx::read_adjustment(k, &mut b).unwrap_or(None);
                }
            }
            _ => {}
        }
    }
    if old_style && style.is_none() {
        note(Note::EffectsSkipped);
    }
    // Eine Füllung mit Vektormaske ist eine Form und kommt als Pixel.
    let fill_spec = fill_spec.filter(|_| !vector);
    Ok(Rec {
        adj: adj.filter(|_| adjustment),
        fill_spec,
        style,
        r: rc,
        ch,
        blend,
        opacity,
        fill,
        clip: clip != 0,
        visible: flags & 2 == 0,
        lock_alpha: flags & 1 != 0,
        name,
        mask,
        section,
        group_blend,
        adjustment,
    })
}

// ---------------------------------------------------------------- Schreiben

struct Out<'a> {
    l: &'a Layer,
    pixels: Option<PixelBuf>,
    r: IRect,
    section: u32,
}

/// Schreibt die Ebenen im Aufbau der Formatbeschreibung.
fn layer_bytes(doc: &Document, big: bool, clear: bool, tiles: &mut Tiles, notes: &mut Vec<Note>) -> Result<Vec<u8>> {
    let mut list = vec![];
    fn collect<'a>(doc: &Document, ls: &'a [Layer], out: &mut Vec<Out<'a>>) {
        for l in ls {
            match &l.kind {
                LayerKind::Group { children, open } => {
                    out.push(Out { l, pixels: None, r: IRect::EMPTY, section: 3 });
                    collect(doc, children, out);
                    out.push(Out { l, pixels: None, r: IRect::EMPTY, section: if *open { 1 } else { 2 } });
                }
                LayerKind::Adjustment(_) => out.push(Out { l, pixels: None, r: IRect::EMPTY, section: 0 }),
                LayerKind::Fill(f) => {
                    let mut p = doc.blank(doc.width, doc.height);
                    let (main, black) = doc.color.split_fill(f);
                    let at = |f: &FillSpec, x: usize, y: usize| crate::compose::fill_color(f, x as i32, y as i32, doc.rect()).map(|v| v * 255.0);
                    for (y, (row, k)) in p.planes().iter_mut().enumerate() {
                        for x in 0..row.len() {
                            row.put(x, at(&main, x, y));
                            if let (Some(k), Some(f)) = (k.as_mut(), &black) {
                                k.put(x, at(f, x, y));
                            }
                        }
                    }
                    out.push(Out { l, pixels: Some(p), r: doc.rect(), section: 0 });
                }
                _ => {
                    let b = l.pixels.content_bounds();
                    let mut p = Arc::new(l.pixels.crop(b));
                    doc.adopt(&mut p);
                    out.push(Out { l, pixels: Some(Arc::unwrap_or_clone(p)), r: if b.is_empty() { b } else { b.translate(l.x, l.y) }, section: 0 });
                }
            }
        }
    }
    collect(doc, &doc.layers, &mut list);
    if list.iter().any(|o| matches!(o.l.kind, LayerKind::Text(_) | LayerKind::Shape(_) | LayerKind::Smart(_))) {
        notes.push(Note::ShapesAsPixels);
    }
    let (depth, inks) = (doc.depth, inks_of(doc));

    let mut info = Vec::new();
    // Negativ: Der erste Zusatzkanal des Gesamtbilds ist seine Transparenz.
    let n = i16::try_from(list.len()).map_err(|_| Error::TooLarge)?;
    info.extend((if clear { -n } else { n }).to_be_bytes());
    let mut chan = Vec::new();
    for o in &list {
        let (w, h) = (o.r.w() as usize, o.r.h() as usize);
        for v in [o.r.y0, o.r.x0, o.r.y1, o.r.x1] {
            info.extend(v.to_be_bytes());
        }
        let mask = o.l.mask.as_ref().filter(|m| o.section != 3 && m.data.w > 0);
        let mut ids: Vec<i16> = (-1..inks).collect();
        if mask.is_some() {
            ids.push(-2);
        }
        info.extend((ids.len() as u16).to_be_bytes());
        for id in ids {
            let start = chan.len();
            match (id, mask, &o.pixels) {
                (-2, Some(m), _) => channel(&mut chan, m.data.w as usize, m.data.h as usize, depth, big, &|i| m.data.data[i] as f32),
                (_, _, Some(p)) if w > 0 => {
                    channel(&mut chan, w, h, depth, big, &|i| value(p, id, i));
                }
                _ => chan.extend([0, 0]),
            }
            info.extend(id.to_be_bytes());
            let n = chan.len() - start;
            if big { info.extend((n as u64).to_be_bytes()) } else { info.extend(size32(n)?) }
        }
        info.extend(b"8BIM");
        let bm = if o.section == 3 { BlendMode::Normal } else { o.l.blend };
        info.extend(if o.section > 0 && bm == BlendMode::PassThrough { b"pass" } else { bm.psd_key() });
        let u = |v: f32| (v * 255.0 + 0.5) as u8;
        info.push(if o.section == 3 { 255 } else { u(o.l.opacity) });
        info.push(u8::from(o.l.clip && o.section != 3));
        info.push(u8::from(o.l.lock_alpha) | if o.l.visible || o.section == 3 { 0 } else { 2 } | if o.section > 0 || matches!(o.l.kind, LayerKind::Adjustment(_)) { 24 } else { 8 });
        info.push(0);
        let mut x = Vec::new();
        match mask {
            Some(m) => {
                x.extend(20u32.to_be_bytes());
                for v in [m.y, m.x, m.y + m.data.h as i32, m.x + m.data.w as i32] {
                    x.extend(v.to_be_bytes());
                }
                x.extend([m.outside, if m.enabled { 0 } else { 2 }, 0, 0]);
            }
            None => x.extend(0u32.to_be_bytes()),
        }
        x.extend(0u32.to_be_bytes());
        let name = if o.section == 3 { "</Layer group>" } else { &o.l.name };
        let short: Vec<u8> = name.chars().map(|c| if c.is_ascii() { c as u8 } else { b'_' }).take(63).collect();
        x.push(short.len() as u8);
        x.extend(&short);
        let pad = (4 - (short.len() + 1) % 4) % 4;
        x.resize(x.len() + pad, 0);
        let mut block = |key: &[u8; 4], d: &[u8]| {
            x.extend(b"8BIM");
            x.extend(key);
            x.extend((d.len().next_multiple_of(4) as u32).to_be_bytes());
            x.extend(d);
            x.resize(x.len() + d.len().next_multiple_of(4) - d.len(), 0);
        };
        let u16s: Vec<u16> = name.encode_utf16().collect();
        let mut d = (u16s.len() as u32).to_be_bytes().to_vec();
        u16s.iter().for_each(|c| d.extend(c.to_be_bytes()));
        block(b"luni", &d);
        if o.section > 0 {
            let mut d = o.section.to_be_bytes().to_vec();
            if o.section != 3 {
                d.extend(b"8BIM");
                d.extend(o.l.blend.psd_key());
            }
            block(b"lsct", &d);
        } else if o.l.fill < 1.0 {
            block(b"iOpa", &[u(o.l.fill), 0, 0, 0]);
        }
        if o.section != 3 {
            match &o.l.kind {
                LayerKind::Adjustment(a) => fx::write_adjustment(a).iter().for_each(|(k, d)| block(k, d)),
                LayerKind::Fill(f) => {
                    let (k, d) = fx::write_fill(f, tiles);
                    block(k, &d);
                }
                _ => {}
            }
            if let Some(s) = o.l.style.as_ref().filter(|s| s.any()) {
                block(if o.section > 0 { b"lfxs" } else { b"lfx2" }, &fx::write_style(s, tiles));
            }
        }
        info.extend((x.len() as u32).to_be_bytes());
        info.extend(x);
    }
    info.extend(chan);
    info.resize(info.len().next_multiple_of(4), 0);
    Ok(info)
}

fn inks_of(doc: &Document) -> i16 {
    match doc.color.mode {
        Mode::Cmyk => 4,
        m if m.is_gray() => 1,
        _ => 3,
    }
}

/// Schreibt eine PSD oder, mit `big`, eine PSB. Die Hinweise nennen Inhalte, die nur im Gesamtbild stecken.
pub fn encode(doc: &Document, c: &Compositor, big: bool) -> Result<(Vec<u8>, Vec<Note>)> {
    let mut notes = vec![];
    let mut own;
    let mut doc = doc;
    if doc.depth == 32 && !doc.color.is_gray() && !doc.color.profile().is_srgb() {
        // 32 Bit wird linear gespeichert, dafür dient sRGB als Bezug.
        own = doc.clone();
        own.convert_profile(color::srgb(), color::Intent::Relative);
        own.settle();
        doc = &own;
    }
    if doc.color.mode == Mode::Duotone {
        notes.push(Note::DuotoneAsGray);
    }
    let multi = doc.color.mode == Mode::Multichannel;
    let (depth, inks) = (doc.depth, if multi { 0 } else { inks_of(doc) });
    // Mit Alphakanälen entfällt die Transparenz des Gesamtbilds, damit die Kanäle eindeutig bleiben.
    let clear = doc.channels.is_empty();
    let count = inks as usize + usize::from(clear) + doc.channels.len();
    if count > 56 {
        return Err(Error::Unsupported("PSD mit mehr als 56 Kanälen".into()));
    }

    if !big && doc.width.max(doc.height) > 30_000 {
        return Err(Error::Unsupported("PSD über 30.000 Pixel Kantenlänge, größere Bilder gehen als PSB".into()));
    }

    let mut out = Vec::new();
    out.extend(b"8BPS");
    out.extend(if big { 2u16 } else { 1 }.to_be_bytes());
    out.extend([0; 6]);
    out.extend((count as u16).to_be_bytes());
    out.extend(doc.height.to_be_bytes());
    out.extend(doc.width.to_be_bytes());
    out.extend((depth as u16).to_be_bytes());
    out.extend(match doc.color.mode {
        Mode::Rgb => 3,
        Mode::Cmyk => CMYK,
        Mode::Lab => LAB,
        Mode::Multichannel => MULTI,
        Mode::Gray | Mode::Duotone => GRAY,
    }
    .to_be_bytes());
    out.extend(0u32.to_be_bytes());
    let mut res = Vec::new();
    let mut put = |id: u16, d: &[u8]| {
        res.extend(b"8BIM");
        res.extend(id.to_be_bytes());
        res.extend([0, 0]);
        res.extend((d.len() as u32).to_be_bytes());
        res.extend(d);
        res.resize(res.len().next_multiple_of(2), 0);
    };
    let one = [&((doc.dpi * 65536.0) as u32).to_be_bytes()[..], &[0, 1, 0, 1]].concat();
    put(0x03ED, &[&one[..], &one[..]].concat());
    for (id, b) in crate::meta::to_resources(&doc.info) {
        put(id, &b);
    }
    if matches!(doc.color.mode, Mode::Rgb | Mode::Cmyk) {
        put(0x040F, &if depth == 32 { color::linear_srgb() } else { doc.color.profile() }.icc);
    }
    if depth == 32 && inks == 1 {
        put(0x040F, color::linear_gray_icc());
    }
    if !doc.channels.is_empty() {
        let (mut short, mut long, mut kinds) = (vec![], vec![], vec![]);
        for c in &doc.channels {
            let s: Vec<u8> = c.name.chars().map(|c| if c.is_ascii() { c as u8 } else { b'_' }).take(255).collect();
            short.push(s.len() as u8);
            short.extend(s);
            let u: Vec<u16> = c.name.encode_utf16().chain([0]).collect();
            long.extend((u.len() as u32).to_be_bytes());
            u.iter().for_each(|v| long.extend(v.to_be_bytes()));
            let s = c.spot.unwrap_or(Spot { color: [255, 0, 0], solidity: 0.5 });
            kinds.extend([0, 0]);
            s.color.iter().for_each(|v| kinds.extend([*v, *v]));
            kinds.extend([0, 0]);
            kinds.extend(((s.solidity * 100.0).round() as u16).to_be_bytes());
            kinds.extend([if c.spot.is_some() { 2 } else { 0 }, 0]);
        }
        put(0x03EE, &short);
        put(0x0415, &long);
        put(0x03EF, &kinds);
    }
    out.extend((res.len() as u32).to_be_bytes());
    out.extend(res);

    let len = |out: &mut Vec<u8>, n: usize| -> Result<()> {
        if big { out.extend((n as u64).to_be_bytes()) } else { out.extend(size32(n)?) }
        Ok(())
    };
    let mut tiles = Tiles::default();
    let (word, info) = (if big { 8 } else { 4 }, if multi { vec![] } else { layer_bytes(doc, big, clear, &mut tiles, &mut notes)? });
    let pats = pattern_block(&tiles)?;
    if info.is_empty() {
        len(&mut out, 0)?;
    } else if depth > 8 {
        // Über 8 Bit bleibt der übliche Platz leer, die Ebenen stehen in einem Zusatzblock.
        len(&mut out, info.len() + 2 * word + 12 + pats.len())?;
        len(&mut out, 0)?;
        out.extend([0; 4]);
        out.extend(if depth == 16 { b"8BIMLr16" } else { b"8BIMLr32" });
        len(&mut out, info.len())?;
        out.extend(info);
        out.extend(pats);
    } else {
        len(&mut out, info.len() + word + 4 + pats.len())?;
        len(&mut out, info.len())?;
        out.extend(info);
        out.extend(0u32.to_be_bytes());
        out.extend(pats);
    }
    // Gesamtbild: Zeilenlängen aller Kanäle zuerst, danach die Daten.
    let mut p = c.flatten(doc);
    if !clear {
        crate::ops::on_matte(&mut p, doc.color.tint([255; 4]));
    }
    let (w, h) = (p.w as usize, p.h as usize);
    let get = |ch: usize, i: usize| {
        if ch < inks as usize {
            value(&p, ch as i16, i)
        } else if clear {
            value(&p, -1, i)
        } else {
            let c = &doc.channels[ch - inks as usize];
            let v = c.data.data[i] as f32;
            if c.spot.is_some() { 255.0 - v } else { v }
        }
    };
    if depth > 8 {
        out.extend(0u16.to_be_bytes());
        for ch in 0..count {
            (0..w * h).for_each(|i| bytes(&mut out, get(ch, i), depth));
        }
        return Ok((out, notes));
    }
    let (mut lens, mut body) = (Vec::new(), Vec::new());
    for ch in 0..count {
        for y in 0..h {
            let row: Vec<u8> = (0..w).map(|x| get(ch, y * w + x) as u8).collect();
            let s = body.len();
            pack(&row, &mut body);
            row_len(&mut lens, body.len() - s, big);
        }
    }
    out.extend(1u16.to_be_bytes());
    out.extend(lens);
    out.extend(body);
    Ok((out, notes))
}

/// Wert eines Kanals, so wie er in der Datei steht (0 bis 255): -1 ist die Deckkraft, 3 Schwarz.
fn value(p: &PixelBuf, id: i16, i: usize) -> f32 {
    match id {
        -1 => p.at(i * 4)[3],
        3 => p.k.as_ref().map_or(255.0, |k| k.at(i * 4)[0]),
        _ => {
            let v = p.at(i * 4)[id as usize];
            if p.fl.is_some() {
                color::decode_srgb(v / 255.0) * 255.0
            } else if p.lab && p.deep() && id > 0 {
                v * 256.0 / 257.0
            } else {
                v
            }
        }
    }
}
fn bytes(out: &mut Vec<u8>, v: f32, depth: u8) {
    match depth {
        16 => out.extend(((v * 257.0).round() as u16).to_be_bytes()),
        32 => out.extend((v / 255.0).to_be_bytes()),
        _ => out.push(v as u8),
    }
}
fn row_len(out: &mut Vec<u8>, n: usize, big: bool) {
    if big { out.extend((n as u32).to_be_bytes()) } else { out.extend((n as u16).to_be_bytes()) }
}

fn channel(out: &mut Vec<u8>, w: usize, h: usize, depth: u8, big: bool, get: &dyn Fn(usize) -> f32) {
    if depth > 8 {
        // Üblich: Unterschiede zum linken Nachbarn, danach ZIP. Gleitkommazahlen kommen ohne Unterschiede aus.
        use std::io::Write;
        out.extend(if depth == 16 { 3u16 } else { 2 }.to_be_bytes());
        let mut raw = Vec::with_capacity(w * h * depth as usize / 8);
        for y in 0..h {
            let mut last = 0u16;
            for x in 0..w {
                let v = get(y * w + x);
                if depth == 32 {
                    bytes(&mut raw, v, depth);
                    continue;
                }
                let v = (v * 257.0).round() as u16;
                raw.extend(v.wrapping_sub(last).to_be_bytes());
                last = v;
            }
        }
        let mut z = flate2::write::ZlibEncoder::new(out, flate2::Compression::default());
        // In einen Vec zu schreiben schlägt nicht fehl.
        let _ = z.write_all(&raw);
        let _ = z.finish();
        return;
    }
    out.extend(1u16.to_be_bytes());
    let mut body = Vec::new();
    for y in 0..h {
        let row: Vec<u8> = (0..w).map(|x| get(y * w + x) as u8).collect();
        let s = body.len();
        pack(&row, &mut body);
        row_len(out, body.len() - s, big);
    }
    out.extend(body);
}
