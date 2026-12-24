//! XCF, das Format von GIMP, nach der öffentlichen Beschreibung auf developer.gimp.org.

use super::plain::{Can, plain};
use super::{Error, Note, Opened, Result};
use crate::blend::BlendMode;
use crate::buffer::{Mask, PixelBuf};
use crate::color::{self, Mode, Profile};
use crate::document::{Channel, Document, Layer, LayerKind, LayerMask, size_ok};
use flate2::read::ZlibDecoder;
use rayon::prelude::*;
use std::io::Read;
use std::sync::Arc;

pub const MAGIC: &[u8] = b"gimp xcf ";
const TILE: usize = 64;

const MODES: [(BlendMode, u32); 28] = [
    (BlendMode::Normal, 28),
    (BlendMode::Dissolve, 1),
    (BlendMode::Darken, 35),
    (BlendMode::Multiply, 30),
    (BlendMode::ColorBurn, 43),
    (BlendMode::LinearBurn, 53),
    (BlendMode::DarkerColor, 54),
    (BlendMode::Lighten, 36),
    (BlendMode::Screen, 31),
    (BlendMode::ColorDodge, 42),
    (BlendMode::LinearDodge, 33),
    (BlendMode::LighterColor, 55),
    (BlendMode::Overlay, 23),
    (BlendMode::SoftLight, 45),
    (BlendMode::HardLight, 44),
    (BlendMode::VividLight, 48),
    (BlendMode::LinearLight, 50),
    (BlendMode::PinLight, 49),
    (BlendMode::HardMix, 51),
    (BlendMode::Difference, 32),
    (BlendMode::Exclusion, 52),
    (BlendMode::Subtract, 34),
    (BlendMode::Divide, 41),
    (BlendMode::Hue, 24),
    (BlendMode::Saturation, 25),
    (BlendMode::Color, 26),
    (BlendMode::Luminosity, 27),
    (BlendMode::PassThrough, 61),
];
fn blend_from(id: u32) -> BlendMode {
    use BlendMode::*;
    match id {
        3 => Multiply,
        4 => Screen,
        5 => Overlay,
        6 => Difference,
        7 => LinearDodge,
        8 => Subtract,
        9 => Darken,
        10 => Lighten,
        11 | 37 => Hue,
        12 | 38 => Saturation,
        13 | 39 => Color,
        14 | 40 | 56 => Luminosity,
        15 => Divide,
        16 => ColorDodge,
        17 => ColorBurn,
        18 => HardLight,
        19 => SoftLight,
        _ => MODES.iter().find(|m| m.1 == id).map(|m| m.0).unwrap_or_default(),
    }
}

// ---- Schreiben ----

struct Out {
    v: Vec<u8>,
    /// Zeiger sind ab Version 11 acht Byte lang.
    wide: bool,
    bytes: usize,
}
impl Out {
    fn u32(&mut self, v: u32) {
        self.v.extend(v.to_be_bytes());
    }
    fn ptr(&mut self, v: usize) -> Result<()> {
        if self.wide {
            self.v.extend((v as u64).to_be_bytes());
        } else {
            self.v.extend(u32::try_from(v).map_err(|_| Error::TooLarge)?.to_be_bytes());
        }
        Ok(())
    }
    fn text(&mut self, s: &str) {
        self.u32(s.len() as u32 + 1);
        self.v.extend(s.as_bytes());
        self.v.push(0);
    }
    fn prop(&mut self, id: u32, d: &[u32]) {
        self.u32(id);
        self.u32(d.len() as u32 * 4);
        d.iter().for_each(|v| self.u32(*v));
    }
    /// Platz für Zeiger, die erst später feststehen.
    fn hole(&mut self, n: usize) -> usize {
        let at = self.v.len();
        self.v.resize(at + n * if self.wide { 8 } else { 4 }, 0);
        at
    }
    fn fill(&mut self, at: usize, i: usize, v: usize) -> Result<()> {
        let keep = std::mem::take(&mut self.v);
        self.ptr(v)?;
        let p = std::mem::replace(&mut self.v, keep);
        self.v[at + i * p.len()..at + (i + 1) * p.len()].copy_from_slice(&p);
        Ok(())
    }
    /// Bilddaten: `value(x, y, Kanal)` liefert 0 bis 255.
    fn pixels(&mut self, w: usize, h: usize, count: usize, value: &(dyn Fn(usize, usize, usize) -> f32 + Sync)) -> Result<usize> {
        let at = self.v.len();
        let bytes = self.bytes;
        self.u32(w as u32);
        self.u32(h as u32);
        self.u32((count * bytes) as u32);
        let here = self.v.len();
        let next = here + 2 * if self.wide { 8 } else { 4 };
        self.ptr(next)?;
        self.ptr(0)?;
        self.u32(w as u32);
        self.u32(h as u32);
        let list: Vec<(usize, usize)> = (0..h.div_ceil(TILE)).flat_map(|y| (0..w.div_ceil(TILE)).map(move |x| (x * TILE, y * TILE))).collect();
        let hole = self.hole(list.len() + 1);
        let tiles: Vec<Vec<u8>> = list
            .par_iter()
            .map(|(x0, y0)| {
                let mut planes = vec![Vec::with_capacity(TILE * TILE); count * bytes];
                for y in *y0..(y0 + TILE).min(h) {
                    for x in *x0..(x0 + TILE).min(w) {
                        for c in 0..count {
                            let v = value(x, y, c);
                            match bytes {
                                1 => planes[c].push((v + 0.5) as u8),
                                2 => ((v * 257.0).round() as u16).to_be_bytes().iter().enumerate().for_each(|(i, b)| planes[c * 2 + i].push(*b)),
                                _ => (v / 255.0).to_be_bytes().iter().enumerate().for_each(|(i, b)| planes[c * 4 + i].push(*b)),
                            }
                        }
                    }
                }
                let mut o = vec![];
                planes.iter().for_each(|p| pack(p, &mut o));
                o
            })
            .collect();
        for (i, t) in tiles.into_iter().enumerate() {
            let at = self.v.len();
            self.fill(hole, i, at)?;
            self.v.extend(t);
        }
        Ok(at)
    }
}

/// Lauflängen, wie sie die Beschreibung empfiehlt.
fn pack(d: &[u8], o: &mut Vec<u8>) {
    let run = |i: usize| d[i..].iter().take_while(|b| **b == d[i]).count();
    let mut i = 0;
    while i < d.len() {
        let n = run(i);
        if n > 2 {
            if n > 127 {
                o.push(127);
                o.extend((n as u16).to_be_bytes());
            } else {
                o.push(n as u8 - 1);
            }
            o.push(d[i]);
            i += n;
            continue;
        }
        let from = i;
        while i < d.len() && run(i) < 3 {
            i += 1;
        }
        let n = i - from;
        if n > 127 {
            o.push(128);
            o.extend((n as u16).to_be_bytes());
        } else {
            o.push((256 - n) as u8);
        }
        o.extend(&d[from..i]);
    }
}
fn unpack(d: &[u8], want: usize, planes: usize) -> Option<Vec<u8>> {
    let mut o = Vec::with_capacity(want * planes);
    let mut i = 0;
    for p in 1..=planes {
        while o.len() < want * p {
            let n = *d.get(i)? as usize;
            i += 1;
            let mut long = || -> Option<usize> {
                let v = (*d.get(i)? as usize) << 8 | *d.get(i + 1)? as usize;
                i += 2;
                Some(v)
            };
            if n < 128 {
                let n = if n == 127 { long()? } else { n + 1 };
                if o.len() + n > want * p {
                    return None;
                }
                o.resize(o.len() + n, *d.get(i)?);
                i += 1;
            } else {
                let n = if n == 128 { long()? } else { 256 - n };
                o.extend(d.get(i..i + n)?);
                i += n;
            }
        }
        if o.len() != want * p {
            return None;
        }
    }
    Some(o)
}

pub fn encode(doc: &Document) -> Result<(Vec<u8>, Vec<Note>)> {
    let (d, _, notes) = plain(doc, &Can { cmyk: false, masks: true, group_masks: false })?;
    // Bei mehr als 8 Bit legt erst Version 12 die Reihenfolge der Bytes fest.
    let wide = d.depth > 8 || doc.width as u64 * doc.height as u64 * d.all_layers().len() as u64 > 500_000_000;
    let mut o = Out { v: MAGIC.to_vec(), wide, bytes: d.depth as usize / 8 };
    o.v.extend(if wide { b"v012\0" } else { b"v010\0" });
    o.u32(d.width);
    o.u32(d.height);
    o.u32(0);
    o.u32(match d.depth {
        8 => 150,
        16 => 250,
        _ => 650,
    });
    o.u32(17);
    o.u32(1);
    o.v.push(1);
    o.prop(19, &[d.dpi.to_bits(); 2]);
    let guides: Vec<(i32, u8)> = d.guides_h.iter().map(|g| (*g as i32, 1)).chain(d.guides_v.iter().map(|g| (*g as i32, 2))).collect();
    if !guides.is_empty() {
        o.u32(18);
        o.u32(guides.len() as u32 * 5);
        for (c, k) in guides {
            o.u32(c as u32);
            o.v.push(k);
        }
    }
    let icc = d.color.profile();
    if !icc.is_srgb() {
        o.u32(21);
        o.u32(4 + 12 + 8 + icc.icc.len() as u32);
        o.text("icc-profile");
        o.u32(3);
        o.u32(icc.icc.len() as u32);
        o.v.extend(&icc.icc);
    }
    o.prop(0, &[]);
    // Oberste Ebene zuerst, Gruppen vor ihrem Inhalt.
    let mut list: Vec<(&Layer, Vec<u32>)> = vec![];
    fn walk<'a>(ls: &'a [Layer], path: &[u32], out: &mut Vec<(&'a Layer, Vec<u32>)>) {
        for (i, l) in ls.iter().rev().enumerate() {
            let p: Vec<u32> = path.iter().copied().chain([i as u32]).collect();
            out.push((l, p.clone()));
            if let LayerKind::Group { children, .. } = &l.kind {
                walk(children, &p, out);
            }
        }
    }
    walk(&d.layers, &[], &mut list);
    let hole = o.hole(list.len() + 1);
    o.hole(if wide { 2 } else { 1 });
    for (i, (l, path)) in list.iter().enumerate() {
        let at = o.v.len();
        o.fill(hole, i, at)?;
        let empty = l.is_group() || l.pixels.w == 0;
        let (w, h) = if empty { (1, 1) } else { (l.pixels.w as usize, l.pixels.h as usize) };
        o.u32(w as u32);
        o.u32(h as u32);
        o.u32(1);
        o.text(&l.name);
        if i == 0 {
            o.prop(2, &[]);
        }
        o.prop(6, &[(l.opacity * 255.0).round() as u32]);
        o.prop(33, &[l.opacity.to_bits()]);
        o.prop(8, &[l.visible as u32]);
        o.prop(10, &[l.lock_alpha as u32]);
        o.prop(28, &[l.lock_pixels as u32]);
        o.prop(15, &[l.x as u32, l.y as u32]);
        o.prop(7, &[MODES.iter().find(|m| m.0 == l.blend).map_or(28, |m| m.1)]);
        // Mischen und Überlagern wie hier: vereinigend, in den Farbwerten des Profils.
        o.prop(35, &[1]);
        o.prop(36, &[2]);
        o.prop(37, &[2]);
        if let LayerKind::Group { open, .. } = &l.kind {
            o.prop(29, &[]);
            o.prop(31, &[*open as u32]);
        }
        if path.len() > 1 {
            o.prop(30, path);
        }
        if l.mask.is_some() {
            o.prop(11, &[l.mask.as_ref().is_some_and(|m| m.enabled) as u32]);
        }
        o.prop(0, &[]);
        let hole = o.hole(2);
        let p = &*l.pixels;
        let at = o.pixels(w, h, 4, &|x, y, c| if empty { 0.0 } else { p.px(x as i32, y as i32)[c] })?;
        o.fill(hole, 0, at)?;
        if let Some(m) = &l.mask {
            let at = o.v.len();
            o.fill(hole, 1, at)?;
            o.u32(w as u32);
            o.u32(h as u32);
            o.text("Maske");
            o.prop(6, &[255]);
            o.prop(8, &[1]);
            o.prop(0, &[]);
            let hole = o.hole(1);
            let at = o.pixels(w, h, 1, &|x, y, _| m.at(x as i32 + l.x, y as i32 + l.y) as f32)?;
            o.fill(hole, 0, at)?;
        }
    }
    Ok((o.v, notes))
}

// ---- Lesen ----

struct In<'a> {
    d: &'a [u8],
    at: usize,
    version: u32,
    bytes: usize,
    float: bool,
    linear: bool,
    pack: u8,
    map: Vec<[u8; 3]>,
}
impl In<'_> {
    fn u32(&mut self) -> Option<u32> {
        let v = u32::from_be_bytes(self.d.get(self.at..self.at + 4)?.try_into().ok()?);
        self.at += 4;
        Some(v)
    }
    fn ptr(&mut self) -> Option<usize> {
        let hi = if self.version >= 11 { self.u32()? as u64 } else { 0 };
        usize::try_from(hi << 32 | self.u32()? as u64).ok()
    }
    fn text(&mut self) -> Option<String> {
        let n = self.u32()? as usize;
        let s = self.d.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(String::from_utf8_lossy(s.strip_suffix(b"\0").unwrap_or(s)).into_owned())
    }
    /// Nächste Eigenschaft und ihr Inhalt; `None` am Ende der Liste.
    fn prop(&mut self) -> Option<Option<(u32, &[u8])>> {
        let (id, n) = (self.u32()?, self.u32()? as usize);
        let from = self.at;
        self.at = from.checked_add(n)?;
        let d = self.d.get(from..self.at)?;
        Some((id != 0).then_some((id, d)))
    }
    fn value(&self, d: &[u8]) -> f32 {
        let big = self.version >= 12;
        let v = |n: usize| (0..n).fold(0u64, |v, i| v << 8 | d[if big { i } else { n - 1 - i }] as u64);
        match (self.bytes, self.float) {
            (1, _) => d[0] as f32 / 255.0,
            (2, false) => v(2) as f32 / 65535.0,
            (4, false) => (v(4) as f64 / u32::MAX as f64) as f32,
            (2, true) => super::kra::half(v(2) as u16),
            (4, true) => f32::from_bits(v(4) as u32),
            _ => f64::from_bits(v(8)) as f32,
        }
    }
    /// Bilddaten als Werte von 0 bis 1, `count` je Pixel.
    fn pixels(&mut self, at: usize, w: usize, h: usize, count: usize) -> Option<Vec<f32>> {
        self.at = at;
        let size = count * self.bytes;
        if (self.u32()? as usize, self.u32()? as usize, self.u32()? as usize) != (w, h, size) {
            return None;
        }
        self.at = self.ptr()?;
        if (self.u32()? as usize, self.u32()? as usize) != (w, h) {
            return None;
        }
        let list: Vec<(usize, usize)> = (0..h.div_ceil(TILE)).flat_map(|y| (0..w.div_ceil(TILE)).map(move |x| (x * TILE, y * TILE))).collect();
        let starts: Vec<usize> = list.iter().map(|_| self.ptr()).collect::<Option<_>>()?;
        let me = &*self;
        let tiles: Vec<Vec<f32>> = list
            .par_iter()
            .zip(&starts)
            .map(|((x, y), at)| {
                let n = TILE.min(w - x) * TILE.min(h - y);
                if *at == 0 {
                    return Some(vec![0.0; n * count]);
                }
                let d = me.d.get(*at..)?;
                let raw = match me.pack {
                    1 => {
                        let v = unpack(d, n, size)?;
                        (0..n * size).map(|i| v[(i % size) * n + i / size]).collect()
                    }
                    2 => {
                        let mut v = vec![0; n * size];
                        ZlibDecoder::new(d).read_exact(&mut v).ok()?;
                        v
                    }
                    _ => d.get(..n * size)?.to_vec(),
                };
                Some(raw.chunks_exact(me.bytes).map(|c| me.value(c)).collect())
            })
            .collect::<Option<_>>()?;
        let mut out = vec![0.0; w * h * count];
        for ((x, y), t) in list.iter().zip(tiles) {
            let n = TILE.min(w - x) * count;
            for (j, row) in t.chunks_exact(n).enumerate() {
                let to = ((y + j) * w + x) * count;
                out[to..to + n].copy_from_slice(row);
            }
        }
        Some(out)
    }
    fn mask(&mut self, at: usize) -> Option<(Mask, String, bool)> {
        self.at = at;
        let (w, h, name) = (self.u32()?, self.u32()?, self.text()?);
        if !size_ok(w, h) {
            return None;
        }
        let mut selection = false;
        while let Some((id, _)) = self.prop()? {
            selection |= id == 4;
        }
        let at = self.ptr()?;
        let v = self.pixels(at, w as usize, h as usize, 1)?;
        Some((Mask { w, h, data: v.iter().map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8).collect() }, name, selection))
    }
}

pub fn decode(data: &[u8], name: &str) -> Result<Opened> {
    read(data, name).unwrap_or(Err(Error::Damaged("XCF")))
}
fn read(data: &[u8], title: &str) -> Option<Result<Opened>> {
    let tag = data.get(9..13)?;
    let version = if tag == b"file" { 0 } else { std::str::from_utf8(tag.get(1..)?).ok()?.parse().ok()? };
    let mut r = In { d: data, at: 14, version, bytes: 1, float: false, linear: false, pack: 0, map: vec![] };
    let (w, h, base) = (r.u32()?, r.u32()?, r.u32()?);
    if !size_ok(w, h) {
        return Some(Err(Error::TooLarge));
    }
    if version >= 4 {
        let p = r.u32()?;
        // Die Versionen 4 bis 6 gab es nur während der Entwicklung.
        (r.bytes, r.float, r.linear) = match (version, p) {
            (4, 0) => (1, false, false),
            (4, 1) => (2, false, false),
            (4, _) => return Some(Err(Error::Unsupported("XCF 4".into()))),
            (5 | 6, 400..) => (if p < 500 { 2 } else { 4 }, true, p % 100 == 0),
            (_, 100 | 150) => (1, false, p == 100),
            (_, 200 | 250) => (2, false, p == 200),
            (_, 300 | 350) => (4, false, p == 300),
            (_, 500 | 550) => (2, true, p == 500),
            (_, 600 | 650) => (4, true, p == 600),
            (_, 700 | 750) => (8, true, p == 700),
            _ => return None,
        };
    }
    let (mut dpi, mut gh, mut gv, mut icc) = (72.0, vec![], vec![], None);
    let mut map = vec![];
    let mut method = 0;
    while let Some((id, d)) = r.prop()? {
        let word = |i: usize| Some(u32::from_be_bytes(d.get(i..i + 4)?.try_into().ok()?));
        match id {
            1 => map = d.get(4..)?.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect(),
            17 => method = *d.first()?,
            18 => {
                for g in d.chunks_exact(5) {
                    let v = i32::from_be_bytes(g[..4].try_into().ok()?) as f32;
                    if g[4] == 1 { gh.push(v) } else { gv.push(v) }
                }
            }
            19 => dpi = f32::from_bits(word(0)?),
            21 => icc = parasite(d, b"icc-profile"),
            _ => {}
        }
    }
    (r.pack, r.map) = (method, map);
    let list = |r: &mut In| -> Option<Vec<usize>> {
        let mut v = vec![];
        loop {
            match r.ptr()? {
                0 => return Some(v),
                p if v.len() < 10_000 => v.push(p),
                _ => return None,
            }
        }
    };
    let (layers, channels) = (list(&mut r)?, list(&mut r)?);
    let (mut root, mut notes) = (vec![], vec![]);
    let depth = if r.float || r.bytes > 2 { 32 } else if r.linear { 16 } else { r.bytes as u8 * 8 };
    for at in layers {
        r.at = at;
        let (lw, lh, kind, name) = (r.u32()?, r.u32()?, r.u32()?, r.text()?);
        if !size_ok(lw, lh) {
            return None;
        }
        let mut l = Layer::raster(name, PixelBuf::default(), 0, 0);
        let (mut group, mut path, mut on, mut text) = (None, vec![], true, false);
        while let Some((id, d)) = r.prop()? {
            let word = |i: usize| d.get(i * 4..i * 4 + 4).and_then(|v| Some(u32::from_be_bytes(v.try_into().ok()?))).unwrap_or(0);
            match id {
                6 => l.opacity = word(0).min(255) as f32 / 255.0,
                33 => l.opacity = f32::from_bits(word(0)).clamp(0.0, 1.0),
                7 => l.blend = blend_from(word(0)),
                8 => l.visible = word(0) != 0,
                10 => l.lock_alpha = word(0) != 0,
                28 => l.lock_pixels = word(0) != 0,
                32 => l.lock_position = word(0) != 0,
                11 => on = word(0) != 0,
                15 => (l.x, l.y) = (word(0) as i32, word(1) as i32),
                21 => text |= parasite(d, b"gimp-text-layer").is_some(),
                29 => group = Some(group.unwrap_or(true)),
                31 => group = Some(word(0) & 1 != 0),
                30 => path = d.chunks_exact(4).map(|c| u32::from_be_bytes([c[0], c[1], c[2], c[3]]) as usize).collect(),
                _ => {}
            }
        }
        if text && !notes.contains(&Note::TextAsPixels) {
            notes.push(Note::TextAsPixels);
        }
        let (pixels, mask) = (r.ptr()?, r.ptr()?);
        if let Some(open) = group {
            l.kind = LayerKind::Group { open, children: vec![] };
            (l.x, l.y) = (0, 0);
        } else {
            let count = [3, 4, 1, 2, 1, 2][(kind as usize).min(5)];
            let v = r.pixels(pixels, lw as usize, lh as usize, count)?;
            l.pixels = Arc::new(build(&r, &v, lw, lh, count, base, depth));
        }
        if mask > 0 {
            let (off, m) = ((l.x, l.y), r.mask(mask)?.0);
            let mut m = LayerMask { enabled: on, ..LayerMask::new(m) };
            (m.x, m.y) = off;
            l.mask = Some(m);
        }
        // Der Pfad zählt von oben; Eltern stehen immer vor ihren Kindern.
        let mut to = &mut root;
        for i in path.iter().take(path.len().saturating_sub(1)) {
            to = to.get_mut(*i).and_then(|l: &mut Layer| l.children_mut())?;
        }
        to.push(l);
    }
    fn turn(v: &mut [Layer]) {
        v.reverse();
        v.iter_mut().filter_map(Layer::children_mut).for_each(|c| turn(c));
    }
    turn(&mut root);
    if root.is_empty() {
        root.push(Layer::raster(title, PixelBuf::new(w, h), 0, 0));
    }
    let mut doc = Document::from_layers(w, h, if dpi.is_finite() && dpi > 1.0 { dpi } else { 72.0 }, root);
    for at in channels {
        let (m, name, selection) = r.mask(at)?;
        if (m.w, m.h) == (w, h) && !selection {
            doc.channels.push(Channel { name, data: Arc::new(m), spot: None });
        }
    }
    (doc.guides_h, doc.guides_v, doc.depth) = (gh, gv, depth);
    doc.color.mode = if base == 1 { Mode::Gray } else { Mode::Rgb };
    if base != 1 && !r.linear && depth < 32 {
        doc.color.profile = icc.and_then(|i| Profile::parse(&i)).filter(|p| p.mode == Mode::Rgb);
    }
    doc.settle();
    Some(Ok(Opened { doc, notes }))
}

fn build(r: &In, v: &[f32], w: u32, h: u32, count: usize, base: u32, depth: u8) -> PixelBuf {
    let mut p = PixelBuf::new(w, h);
    p.set_depth(depth);
    let c = |v: f32| if r.linear { color::encode_srgb(v) } else { v } * 255.0;
    p.rows(|y, row| {
        for x in 0..row.len() {
            let s = &v[(y * w as usize + x) * count..][..count];
            let a = if count.is_multiple_of(2) { s[count - 1].clamp(0.0, 1.0) * 255.0 } else { 255.0 };
            row.put(x, match (base, count) {
                (2, _) => {
                    let m = r.map.get((s[0] * 255.0 + 0.5) as usize).copied().unwrap_or_default();
                    [m[0] as f32, m[1] as f32, m[2] as f32, a]
                }
                (_, 1 | 2) => [c(s[0]), c(s[0]), c(s[0]), a],
                _ => [c(s[0]), c(s[1]), c(s[2]), a],
            });
        }
    });
    p
}

fn parasite(d: &[u8], want: &[u8]) -> Option<Vec<u8>> {
    let mut at = 0;
    let word = |at: usize| Some(u32::from_be_bytes(d.get(at..at + 4)?.try_into().ok()?) as usize);
    while at < d.len() {
        let n = word(at)?;
        let name = d.get(at + 4..at + 4 + n)?;
        let len = word(at + 8 + n)?;
        let body = d.get(at + 12 + n..(at + 12 + n).checked_add(len)?)?;
        if name.strip_suffix(b"\0").unwrap_or(name) == want {
            return Some(body.to_vec());
        }
        at += 12 + n + len;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_survive_packing() {
        let mut d = vec![1, 2, 3, 3, 3, 3, 4, 5, 5];
        d.extend(vec![9; 500]);
        d.extend((0..300).map(|i| (i % 251) as u8));
        let mut o = vec![];
        pack(&d, &mut o);
        assert_eq!(unpack(&o, d.len(), 1).unwrap(), d);
        assert!(unpack(&o[..o.len() - 1], d.len(), 1).is_none());
    }
}
