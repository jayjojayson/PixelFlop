//! PSD-Dateien nach der öffentlichen Formatbeschreibung.
//!
//! Lesen: PSD und PSB, RGB, Graustufen und CMYK, 8 und 16 Bit, Gruppen, Masken, Mischmodi, Schnittmasken.
//! Schreiben: PSD in RGB und CMYK mit 8 und 16 Bit, Ebenen, Gruppen, Masken, Farbprofil und Gesamtbild.

use super::{Error, Note, Opened, Result};
use crate::blend::BlendMode;
use crate::buffer::{IRect, Mask, PixelBuf};
use crate::color::{Mode, Profile};
use crate::compose::Compositor;
use crate::document::*;
use std::sync::Arc;

struct Rd<'a> {
    d: &'a [u8],
    p: usize,
}
impl<'a> Rd<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let e = self.p.checked_add(n).filter(|e| *e <= self.d.len()).ok_or(Error::Damaged("PSD"))?;
        let s = &self.d[self.p..e];
        self.p = e;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }
    fn i16(&mut self) -> Result<i16> {
        Ok(self.u16()? as i16)
    }
    fn u32(&mut self) -> Result<u32> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn i32(&mut self) -> Result<i32> {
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
    fn sub(&mut self, n: usize) -> Result<Rd<'a>> {
        Ok(Rd { d: self.take(n)?, p: 0 })
    }
    fn left(&self) -> usize {
        self.d.len() - self.p
    }
}

fn unpack(src: &[u8], out: &mut Vec<u8>, want: usize) {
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

/// Liest die Werte eines Kanals als 16 Bit.
fn plane(r: &mut Rd, w: usize, h: usize, depth: u16, big: bool) -> Result<Vec<u16>> {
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
                    if bpp == 1 {
                        for i in 1..w {
                            l[i] = l[i].wrapping_add(l[i - 1]);
                        }
                    } else {
                        for i in 1..w {
                            let v = u16::from_be_bytes([l[i * 2], l[i * 2 + 1]]).wrapping_add(u16::from_be_bytes([l[i * 2 - 2], l[i * 2 - 1]]));
                            l[i * 2..i * 2 + 2].copy_from_slice(&v.to_be_bytes());
                        }
                    }
                }
            }
            o
        }
        _ => return Err(Error::Unsupported("PSD-Kompression".into())),
    };
    Ok(wide(&raw, depth))
}
fn wide(v: &[u8], depth: u16) -> Vec<u16> {
    if depth == 16 { v.chunks_exact(2).map(|b| u16::from_be_bytes([b[0], b[1]])).collect() } else { v.iter().map(|v| *v as u16 * 257).collect() }
}

type Plane = Arc<Vec<u16>>;

/// Setzt die Kanäle zusammen. CMYK liegt in der Datei wie bei uns umgekehrt vor: Der Höchstwert bedeutet keine Farbe.
fn to_pixels(mode: u16, depth: u16, w: usize, h: usize, get: &dyn Fn(i16) -> Option<Plane>) -> PixelBuf {
    let n = w * h;
    let (a, c) = (get(-1), [get(0), get(1), get(2), get(3)]);
    let v = |c: &Option<Plane>, i: usize, d: u16| c.as_ref().map_or(d, |c| c[i]);
    let none = if mode == 4 { 65535 } else { 0 };
    let build = |f: &dyn Fn(usize) -> [u16; 3]| {
        let d: Vec<u16> = (0..n)
            .flat_map(|i| {
                let q = f(i);
                [q[0], q[1], q[2], v(&a, i, 65535)]
            })
            .collect();
        let mut p = PixelBuf::from_u16(w as u32, h as u32, &d).unwrap_or_else(|| PixelBuf::new(w as u32, h as u32));
        p.set_deep(depth == 16);
        p
    };
    let mut o = build(&|i| if matches!(mode, 1 | 8) { [v(&c[0], i, 0); 3] } else { [0, 1, 2].map(|k| v(&c[k], i, none)) });
    if mode == 4 {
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
}

const LONG_KEYS: &[&[u8; 4]] = &[b"LMsk", b"Lr16", b"Lr32", b"Layr", b"Mt16", b"Mt32", b"Mtrn", b"Alph", b"FMsk", b"lnk2", b"FEid", b"FXid", b"PxSD"];
const ADJ_KEYS: &[&[u8; 4]] = &[
    b"levl", b"curv", b"expA", b"vibA", b"hue ", b"hue2", b"blnc", b"blwh", b"phfl", b"mixr", b"clrL", b"nvrt", b"post", b"thrs", b"grdm", b"selc", b"brit",
];

pub fn decode(data: &[u8], name: &str) -> Result<Opened> {
    let mut r = Rd { d: data, p: 0 };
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
    if !matches!(depth, 8 | 16) {
        return Err(Error::Unsupported(format!("PSD mit {depth} Bit")));
    }
    if !matches!(mode, 1 | 3 | 4 | 8) {
        return Err(Error::Unsupported("PSD-Farbmodus (nur RGB, Graustufen, CMYK)".into()));
    }
    let mut notes = vec![];
    let note = |n: Note, notes: &mut Vec<Note>| {
        if !notes.contains(&n) {
            notes.push(n);
        }
    };
    let n = r.u32()? as usize;
    r.take(n)?;
    let n = r.u32()? as usize;
    let (dpi, icc) = resources(r.sub(n)?);
    let n = r.len(big)?;
    let mut lm = r.sub(n)?;
    let mut layers = vec![];
    if lm.left() > 8 {
        let n = lm.len(big)?;
        let mut info = lm.sub(n.min(lm.left()))?;
        if info.left() >= 2 {
            layers = layer_info(&mut info, mode, depth, big, &mut |n| note(n, &mut notes))?;
        }
        // 16-Bit-Dateien legen die Ebenen in einem Zusatzblock ab.
        if layers.is_empty() && lm.left() > 4 {
            let n = lm.u32()? as usize;
            let _ = lm.take(n.min(lm.left()));
            while lm.left() >= 12 {
                let sig = lm.take(4)?;
                if sig != b"8BIM" && sig != b"8B64" {
                    break;
                }
                let key: [u8; 4] = lm.take(4)?.try_into().unwrap_or_default();
                let n = lm.len(big && LONG_KEYS.contains(&&key))?;
                let mut b = lm.sub(n.min(lm.left()))?;
                let _ = lm.take(((4 - n % 4) % 4).min(lm.left()));
                if &key == b"Lr16" && b.left() > 2 {
                    layers = layer_info(&mut b, mode, depth, big, &mut |n| note(n, &mut notes))?;
                }
            }
        }
    }
    if layers.is_empty() {
        let p = merged(&mut r, w as usize, h as usize, channels, mode, depth, big)?;
        layers.push(Layer::raster(name, p, 0, 0));
    }
    let mut doc = Document::from_layers(w, h, dpi.unwrap_or(72.0), layers);
    doc.depth = depth as u8;
    doc.color.mode = if mode == 4 { Mode::Cmyk } else { Mode::Rgb };
    doc.color.profile = icc.and_then(Profile::parse).filter(|p| p.mode == doc.color.mode);
    Ok(Opened { doc, notes })
}

/// Auflösung und Farbprofil aus den Bildressourcen.
fn resources<'a>(mut r: Rd<'a>) -> (Option<f32>, Option<&'a [u8]>) {
    let (mut dpi, mut icc) = (None, None);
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
            0x03ED => dpi = Some(b.u32()? as f32 / 65536.0).filter(|v| (1.0..=9600.0).contains(v)),
            0x040F => icc = Some(b.d),
            _ => {}
        }
        Ok(true)
    };
    while next().unwrap_or(false) {}
    (dpi, icc)
}

fn merged(r: &mut Rd, w: usize, h: usize, channels: u16, mode: u16, depth: u16, big: bool) -> Result<PixelBuf> {
    let comp = r.u16()?;
    let need = match mode {
        1 | 8 => 1,
        4 => 4,
        _ => 3,
    };
    let row = w * depth as usize / 8;
    let mut planes = vec![];
    let count = channels as usize;
    let conv = |v: Vec<u8>| Arc::new(wide(&v, depth));
    match comp {
        0 => {
            for _ in 0..count.min(need) {
                planes.push(conv(r.take(row * h)?.to_vec()));
            }
        }
        1 => {
            let lens: Vec<usize> =
                (0..h * count).map(|_| if big { r.u32().map(|v| v as usize) } else { r.u16().map(|v| v as usize) }).collect::<Result<_>>()?;
            for c in lens.chunks(h).take(need) {
                let mut o = Vec::with_capacity(row * h);
                for l in c {
                    unpack(r.take(*l)?, &mut o, row);
                }
                planes.push(conv(o));
            }
        }
        _ => return Err(Error::Unsupported("PSD-Kompression".into())),
    }
    Ok(to_pixels(mode, depth, w, h, &|i| usize::try_from(i).ok().and_then(|i| planes.get(i).cloned())))
}

fn layer_info(r: &mut Rd, mode: u16, depth: u16, big: bool, note: &mut dyn FnMut(Note)) -> Result<Vec<Layer>> {
    let count = r.i16()?.unsigned_abs() as usize;
    let mut recs = Vec::new();
    for _ in 0..count {
        recs.push(record(r, big, note)?);
    }
    let mut stack: Vec<Vec<Layer>> = vec![vec![]];
    for rec in recs {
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
                            data: Arc::new(Mask { w: mr.w() as u32, h: mr.h() as u32, data: d.iter().map(|v| (v >> 8) as u8).collect() }),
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
        let finish = |l: &mut Layer| {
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
                if rec.adjustment {
                    note(Note::AdjustmentsSkipped);
                    continue;
                }
                let p = to_pixels(mode, depth, w, h, &|i| planes.iter().find(|p| p.0 == i).map(|p| p.1.clone()));
                let mut l = Layer::raster(rec.name.clone(), p, rec.r.x0, rec.r.y0);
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

fn record(r: &mut Rd, big: bool, note: &mut dyn FnMut(Note)) -> Result<Rec> {
    let rc = rect(r)?;
    let n = r.u16()?;
    let mut ch = vec![];
    for _ in 0..n {
        ch.push((r.i16()?, r.len(big)?));
    }
    if r.take(4)? != b"8BIM" {
        return Err(Error::Damaged("PSD"));
    }
    let blend = BlendMode::from_psd(r.take(4)?);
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
    while x.left() >= 12 {
        let sig = x.take(4)?;
        if sig != b"8BIM" && sig != b"8B64" {
            break;
        }
        let key: [u8; 4] = x.take(4)?.try_into().unwrap_or_default();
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
                    group_blend = Some(BlendMode::from_psd(b.take(4)?));
                }
            }
            b"iOpa" if b.left() >= 1 => fill = b.u8()?,
            b"lfx2" | b"lrFX" => note(Note::EffectsSkipped),
            b"TySh" | b"tySh" | b"vmsk" | b"vsms" | b"SoLd" | b"SoLE" | b"PlLd" => note(Note::TextAsPixels),
            k if ADJ_KEYS.contains(&k) => adjustment = true,
            _ => {}
        }
    }
    Ok(Rec {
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

/// Schreibt eine PSD; die Hinweise nennen Inhalte, die nur im Gesamtbild stecken.
pub fn encode(doc: &Document, c: &Compositor) -> Result<(Vec<u8>, Vec<Note>)> {
    let mut notes = vec![];
    let mut list = vec![];
    fn collect<'a>(doc: &Document, ls: &'a [Layer], out: &mut Vec<Out<'a>>, notes: &mut Vec<Note>) {
        for l in ls {
            if l.style.as_ref().is_some_and(|s| s.visible && s.any()) && !notes.contains(&Note::StylesNotSaved) {
                notes.push(Note::StylesNotSaved);
            }
            match &l.kind {
                LayerKind::Group { children, open } => {
                    out.push(Out { l, pixels: None, r: IRect::EMPTY, section: 3 });
                    collect(doc, children, out, notes);
                    out.push(Out { l, pixels: None, r: IRect::EMPTY, section: if *open { 1 } else { 2 } });
                }
                LayerKind::Adjustment(_) => {
                    if !notes.contains(&Note::AdjustmentsNotSaved) {
                        notes.push(Note::AdjustmentsNotSaved);
                    }
                }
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
    collect(doc, &doc.layers, &mut list, &mut notes);
    let (deep, inks) = (doc.deep(), if doc.color.is_cmyk() { 4 } else { 3 });

    let mut info = Vec::new();
    // Negativ: Der erste Zusatzkanal des Gesamtbilds ist seine Transparenz.
    info.extend((-(list.len() as i16)).to_be_bytes());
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
                (-2, Some(m), _) => channel(&mut chan, m.data.w as usize, m.data.h as usize, deep, &|i| m.data.data[i] as u16 * 257),
                (_, _, Some(p)) if w > 0 => {
                    channel(&mut chan, w, h, deep, &|i| value(p, id, i));
                }
                _ => chan.extend([0, 0]),
            }
            info.extend(id.to_be_bytes());
            info.extend(((chan.len() - start) as u32).to_be_bytes());
        }
        info.extend(b"8BIM");
        let bm = if o.section == 3 { BlendMode::Normal } else { o.l.blend };
        info.extend(if o.section > 0 && bm == BlendMode::PassThrough { b"pass" } else { bm.psd_key() });
        let u = |v: f32| (v * 255.0 + 0.5) as u8;
        info.push(if o.section == 3 { 255 } else { u(o.l.opacity) });
        info.push(u8::from(o.l.clip && o.section != 3));
        info.push(u8::from(o.l.lock_alpha) | if o.l.visible || o.section == 3 { 0 } else { 2 } | if o.section > 0 { 24 } else { 8 });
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
        info.extend((x.len() as u32).to_be_bytes());
        info.extend(x);
    }
    info.extend(chan);
    if info.len() % 2 == 1 {
        info.push(0);
    }

    let mut out = Vec::new();
    out.extend(b"8BPS");
    out.extend(1u16.to_be_bytes());
    out.extend([0; 6]);
    out.extend((inks as u16 + 1).to_be_bytes());
    out.extend(doc.height.to_be_bytes());
    out.extend(doc.width.to_be_bytes());
    out.extend((doc.depth as u16).to_be_bytes());
    out.extend(inks.to_be_bytes());
    out.extend(0u32.to_be_bytes());
    let mut res = b"8BIM\x03\xED\0\0".to_vec();
    res.extend(16u32.to_be_bytes());
    let d = ((doc.dpi * 65536.0) as u32).to_be_bytes();
    for _ in 0..2 {
        res.extend(d);
        res.extend([0, 1, 0, 1]);
    }
    let icc = &doc.color.profile().icc;
    res.extend(b"8BIM\x04\x0F\0\0");
    res.extend((icc.len() as u32).to_be_bytes());
    res.extend(icc);
    if icc.len() % 2 == 1 {
        res.push(0);
    }
    out.extend((res.len() as u32).to_be_bytes());
    out.extend(res);
    if deep {
        // Bei 16 Bit bleibt der übliche Platz leer, die Ebenen stehen in einem Zusatzblock.
        info.resize(info.len().next_multiple_of(4), 0);
        out.extend((info.len() as u32 + 20).to_be_bytes());
        out.extend([0; 8]);
        out.extend(b"8BIMLr16");
        out.extend((info.len() as u32).to_be_bytes());
        out.extend(info);
    } else {
        out.extend((info.len() as u32 + 8).to_be_bytes());
        out.extend((info.len() as u32).to_be_bytes());
        out.extend(info);
        out.extend(0u32.to_be_bytes());
    }
    // Gesamtbild: Zeilenlängen aller Kanäle zuerst, danach die Daten.
    let p = c.flatten(doc);
    let (w, h) = (p.w as usize, p.h as usize);
    let order: Vec<i16> = (0..inks).chain([-1]).collect();
    if deep {
        out.extend(0u16.to_be_bytes());
        for id in order {
            (0..w * h).for_each(|i| out.extend(value(&p, id, i).to_be_bytes()));
        }
        return Ok((out, notes));
    }
    let (mut lens, mut body) = (Vec::new(), Vec::new());
    for id in order {
        for y in 0..h {
            let row: Vec<u8> = (0..w).map(|x| (value(&p, id, y * w + x) >> 8) as u8).collect();
            let s = body.len();
            pack(&row, &mut body);
            lens.extend(((body.len() - s) as u16).to_be_bytes());
        }
    }
    out.extend(1u16.to_be_bytes());
    out.extend(lens);
    out.extend(body);
    Ok((out, notes))
}

/// Wert eines Kanals als 16 Bit: -1 ist die Deckkraft, 3 Schwarz.
fn value(p: &PixelBuf, id: i16, i: usize) -> u16 {
    let at = |p: &PixelBuf, k: usize| {
        let hi = p.data[i * 4 + k];
        p.lo.as_ref().map_or(hi as u16 * 257, |l| u16::from_be_bytes([hi, l[i * 4 + k]]))
    };
    match id {
        -1 => at(p, 3),
        3 => p.k.as_ref().map_or(65535, |k| at(k, 0)),
        _ => at(p, id as usize),
    }
}

fn channel(out: &mut Vec<u8>, w: usize, h: usize, deep: bool, get: &dyn Fn(usize) -> u16) {
    if deep {
        // Üblich: Unterschiede zum linken Nachbarn, danach ZIP.
        use std::io::Write;
        out.extend(3u16.to_be_bytes());
        let mut raw = Vec::with_capacity(w * h * 2);
        for y in 0..h {
            let mut last = 0u16;
            for x in 0..w {
                let v = get(y * w + x);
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
        let row: Vec<u8> = (0..w).map(|x| (get(y * w + x) >> 8) as u8).collect();
        let s = body.len();
        pack(&row, &mut body);
        out.extend(((body.len() - s) as u16).to_be_bytes());
    }
    out.extend(body);
}
