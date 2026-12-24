//! TIFF lesen und schreiben, auch mit Ebenen, CMYK, Lab, Graustufen, 16 und 32 Bit.
//!
//! Ebenen stehen in dem privaten Feld, das sich dafür eingebürgert hat. Programme, die es nicht kennen,
//! zeigen einfach das Gesamtbild. Gibt es das Feld nicht, werden mehrere Seiten als Ebenen gelesen.

use super::{Error, Note, Result, psd};
use crate::buffer::PixelBuf;
use crate::color::{self, Mode};
use crate::document::{Layer, size_ok};
use rayon::prelude::*;
use std::io::Cursor;
use std::io::Write;
use tiff::decoder::{Decoder, DecodingResult, Limits, ifd::Value};
use tiff::tags::{ByteOrder, Tag};
use tiff::ColorType;

const LAYERS: u16 = 37724;

struct Entry {
    tag: u16,
    kind: u16,
    count: u32,
    data: Vec<u8>,
}
fn shorts(tag: u16, v: &[u16]) -> Entry {
    Entry { tag, kind: 3, count: v.len() as u32, data: v.iter().flat_map(|v| v.to_be_bytes()).collect() }
}
fn longs(tag: u16, v: &[u32]) -> Entry {
    Entry { tag, kind: 4, count: v.len() as u32, data: v.iter().flat_map(|v| v.to_be_bytes()).collect() }
}

/// Schreibt ein Bild. `gray` nimmt nur den ersten Farbkanal, `layers` sind fertige Ebenendaten aus `psd::to_tiff`.
pub fn encode(p: &PixelBuf, gray: bool, dpi: f32, icc: Option<&[u8]>, layers: Option<&[u8]>) -> Result<Vec<u8>> {
    let opaque = p.data.par_chunks(4096).all(|c| c.chunks_exact(4).all(|c| c[3] == 255));
    let depth = p.depth();
    let inks = if p.k.is_some() { 4 } else if gray { 1 } else { 3 };
    let n = inks + usize::from(!opaque && inks != 4);
    let (w, h) = (p.w as usize, p.h as usize);
    let rows = ((1 << 18) / (w * n).max(1)).clamp(1, h.max(1));
    let strips: Vec<Vec<u8>> = (0..h.div_ceil(rows))
        .into_par_iter()
        .map(|s| {
            let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
            let mut line = vec![];
            for y in s * rows..((s + 1) * rows).min(h) {
                line.clear();
                let mut last = [0u16; 5];
                for x in 0..w {
                    let i = (y * w + x) * 4;
                    let c = p.at(i);
                    let mut v = [c[0], c[1], c[2], c[3], 0.0];
                    if let Some(k) = &p.k {
                        v = [255.0 - c[0], 255.0 - c[1], 255.0 - c[2], 255.0 - k.at(i)[0], 0.0];
                    } else if gray {
                        v[1] = c[3];
                    } else if p.lab {
                        // a und b mit Vorzeichen: Diese Schreibweise verstehen mehr Programme als die von ICC.
                        let s = |v: f32| if v >= 128.0 { v - 128.0 } else { v + 128.0 };
                        (v[1], v[2]) = (s(c[1]), s(c[2]));
                    }
                    for (j, last) in last.iter_mut().enumerate().take(n) {
                        match depth {
                            32 => {
                                let alpha = j == inks;
                                let f = if alpha { v[j] / 255.0 } else { color::decode_srgb(v[j] / 255.0) };
                                line.extend(f.to_be_bytes());
                            }
                            16 => {
                                let k = if p.lab && (1..3).contains(&j) { 256.0 } else { 257.0 };
                                let q = (v[j] * k).round() as u16;
                                line.extend(q.wrapping_sub(*last).to_be_bytes());
                                *last = q;
                            }
                            _ => {
                                let q = v[j] as u8;
                                line.push(q.wrapping_sub(*last as u8));
                                *last = q as u16;
                            }
                        }
                    }
                }
                z.write_all(&line)?;
            }
            z.finish()
        })
        .collect::<std::io::Result<_>>()?;

    let mut out = b"MM\0\x2a\0\0\0\0".to_vec();
    let (mut at, mut len) = (vec![], vec![]);
    let place = |out: &Vec<u8>| u32::try_from(out.len()).map_err(|_| Error::TooLarge);
    for s in &strips {
        at.push(place(&out)?);
        len.push(s.len() as u32);
        out.extend(s);
    }
    let res = [((dpi * 100.0).round().max(100.0) as u32).to_be_bytes(), 100u32.to_be_bytes()].concat();
    let mut e = vec![
        longs(254, &[0]),
        longs(256, &[p.w]),
        longs(257, &[p.h]),
        shorts(258, &vec![depth as u16; n]),
        shorts(259, &[8]),
        shorts(262, &[if p.k.is_some() { 5 } else if p.lab { 8 } else if gray { 1 } else { 2 }]),
        longs(273, &at),
        shorts(277, &[n as u16]),
        longs(278, &[rows as u32]),
        longs(279, &len),
        Entry { tag: 282, kind: 5, count: 1, data: res.clone() },
        Entry { tag: 283, kind: 5, count: 1, data: res },
        shorts(284, &[1]),
        shorts(296, &[2]),
        shorts(317, &[if depth == 32 { 1 } else { 2 }]),
    ];
    if n > inks {
        // Deckkraft, nicht vormultipliziert.
        e.push(shorts(338, &[2]));
    }
    e.push(shorts(339, &vec![if depth == 32 { 3 } else { 1 }; n]));
    if let Some(i) = icc.filter(|i| !i.is_empty()) {
        e.push(Entry { tag: 34675, kind: 7, count: i.len() as u32, data: i.to_vec() });
    }
    if let Some(l) = layers {
        e.push(Entry { tag: LAYERS, kind: 7, count: l.len() as u32, data: l.to_vec() });
    }
    if gray && depth == 32 && icc.is_none() {
        let i = color::linear_gray_icc();
        e.push(Entry { tag: 34675, kind: 7, count: i.len() as u32, data: i.to_vec() });
        e.sort_by_key(|e| e.tag);
    }
    let mut dir = (e.len() as u16).to_be_bytes().to_vec();
    for i in e {
        dir.extend(i.tag.to_be_bytes());
        dir.extend(i.kind.to_be_bytes());
        dir.extend(i.count.to_be_bytes());
        if i.data.len() <= 4 {
            let mut d = i.data;
            d.resize(4, 0);
            dir.extend(d);
        } else {
            out.resize(out.len().next_multiple_of(2), 0);
            dir.extend(place(&out)?.to_be_bytes());
            out.extend(i.data);
        }
    }
    dir.extend([0; 4]);
    out.resize(out.len().next_multiple_of(2), 0);
    let at = place(&out)?;
    out[4..8].copy_from_slice(&at.to_be_bytes());
    out.extend(dir);
    Ok(out)
}

fn reader(data: &[u8]) -> Option<Decoder<Cursor<&[u8]>>> {
    let mut lim = Limits::default();
    lim.decoding_buffer_size = 4 << 30;
    lim.ifd_value_size = 2 << 30;
    Some(Decoder::new(Cursor::new(data)).ok()?.with_limits(lim))
}

/// Lab-Bilder kennt der Leser nicht. Er bekommt sie als RGB, die Werte deuten wir selbst.
/// Liefert die Art: 8 mit Vorzeichen bei a und b, 9 ohne.
fn relabel(data: &[u8]) -> Option<(Vec<u8>, u16)> {
    let le = data.starts_with(b"II");
    let u16_at = |i: usize| data.get(i..i + 2).map(|b| if le { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) });
    let u32_at = |i: usize| data.get(i..i + 4).map(|b| if le { u32::from_le_bytes([b[0], b[1], b[2], b[3]]) } else { u32::from_be_bytes([b[0], b[1], b[2], b[3]]) });
    if u16_at(2)? != 42 {
        return None;
    }
    let dir = u32_at(4)? as usize;
    let at = (0..u16_at(dir)? as usize).map(|i| dir + 2 + i * 12).find(|i| u16_at(*i) == Some(262))?;
    let kind = u16_at(at + 8).filter(|v| matches!(v, 8 | 9))?;
    let mut out = data.to_vec();
    let put = |out: &mut Vec<u8>, i: usize, v: u16| {
        if let Some(b) = out.get_mut(i..i + 2) {
            b.copy_from_slice(&if le { v.to_le_bytes() } else { v.to_be_bytes() });
        }
    };
    put(&mut out, at + 8, 2);
    // Auch die Kennzeichnung mit Vorzeichen muss weg.
    if let Some(e) = (0..u16_at(dir)? as usize).map(|i| dir + 2 + i * 12).find(|i| u16_at(*i) == Some(339)) {
        let n = u32_at(e + 4)? as usize;
        let from = if n * 2 <= 4 { e + 8 } else { u32_at(e + 8)? as usize };
        (0..n.min(16)).for_each(|i| put(&mut out, from + i * 2, 1));
    }
    Some((out, kind))
}

/// Liest die aktuelle Seite. `None` bei Sonderformen, die anderswo behandelt werden.
fn page(d: &mut Decoder<Cursor<&[u8]>>, lab: Option<u16>) -> Option<(PixelBuf, Mode)> {
    let (w, h) = d.dimensions().ok()?;
    if !size_ok(w, h) {
        return None;
    }
    let spp = d.get_tag_unsigned::<u16>(Tag::SamplesPerPixel).unwrap_or(1) as usize;
    let (mode, inks) = match d.colortype().ok()? {
        ColorType::Gray(8..) => (Mode::Gray, 1),
        ColorType::Multiband { bit_depth: 8.., .. } if d.get_tag_unsigned::<u16>(Tag::PhotometricInterpretation).ok()? <= 1 => (Mode::Gray, 1),
        ColorType::RGB(8 | 16) | ColorType::RGBA(8 | 16) if lab.is_some() => (Mode::Lab, 3),
        ColorType::RGB(8..) | ColorType::RGBA(8..) => (Mode::Rgb, 3),
        ColorType::CMYK(8 | 16) | ColorType::CMYKA(8 | 16) => (Mode::Cmyk, 4),
        _ => return None,
    };
    let extra = d.get_tag_u16_vec(Tag::ExtraSamples).unwrap_or_default();
    let alpha = (spp > inks).then(|| extra.first().copied().unwrap_or(if mode == Mode::Rgb { 2 } else { 0 })).filter(|v| *v > 0);
    let (v, depth): (Vec<f32>, u8) = match d.read_image().ok()? {
        DecodingResult::U8(v) => (v.into_iter().map(f32::from).collect(), 8),
        DecodingResult::U16(v) => (v.into_iter().map(|v| v as f32 / 257.0).collect(), 16),
        DecodingResult::U32(v) => (v.into_iter().map(|v| (v as f64 / 16_843_009.0) as f32).collect(), 16),
        DecodingResult::F32(v) => (v.into_iter().map(|v| v * 255.0).collect(), 32),
        DecodingResult::F16(v) => (v.into_iter().map(|v| v.to_f32() * 255.0).collect(), 32),
        DecodingResult::F64(v) => (v.into_iter().map(|v| v as f32 * 255.0).collect(), 32),
        _ => return None,
    };
    let n = w as usize;
    // Getrennt abgelegte Kanäle liefert der Leser nicht zusammenhängend.
    let whole = v.len() == n * h as usize * spp;
    if !whole {
        return None;
    }
    let mut p = PixelBuf::new(w, h);
    p.set_depth(depth);
    p.lab = mode == Mode::Lab;
    if mode == Mode::Cmyk {
        p.k = Some(Box::new(p.clone()));
    }
    p.planes().par_iter_mut().enumerate().for_each(|(y, (row, black))| {
        for x in 0..n {
            let q = &v[(y * n + x) * spp..][..spp];
            let a = alpha.map_or(255.0, |_| q[inks]);
            let mut c = if inks == 1 { [q[0]; 3] } else { [q[0], q[1], q[2]] };
            if alpha == Some(1) && a > 0.0 && mode != Mode::Cmyk {
                c = c.map(|v| v * 255.0 / a);
            }
            match mode {
                Mode::Cmyk => {
                    if let Some(b) = black {
                        b.put(x, [255.0 - q[3], 255.0 - q[3], 255.0 - q[3], a]);
                    }
                    c = c.map(|v| 255.0 - v);
                }
                Mode::Lab => {
                    let deep = depth == 16;
                    let f = |v: f32| {
                        let v = if deep { v * 257.0 / 256.0 } else { v };
                        if lab == Some(8) { if v >= 128.0 { v - 128.0 } else { v + 128.0 } } else { v }
                    };
                    c = [c[0], f(c[1]), f(c[2])];
                }
                // Gleitkommabilder sind linear.
                _ if depth == 32 => c = c.map(|v| color::encode_srgb(v.max(0.0) / 255.0) * 255.0),
                _ => {}
            }
            row.put(x, [c[0], c[1], c[2], a]);
        }
    });
    Some((p, mode))
}

pub struct Read {
    pub pixels: PixelBuf,
    pub mode: Mode,
    pub dpi: Option<f32>,
    pub icc: Option<Vec<u8>>,
    /// Lage nach EXIF, 1 heißt aufrecht.
    pub turn: u8,
    /// Leer, wenn die Datei nur aus einem Bild besteht.
    pub layers: Vec<Layer>,
    pub notes: Vec<Note>,
}

pub fn read(data: &[u8]) -> Option<Read> {
    let lab = relabel(data);
    let kind = lab.as_ref().map(|l| l.1);
    let mut d = reader(lab.as_ref().map_or(data, |l| &l.0))?;
    let unit = d.get_tag_unsigned::<u16>(Tag::ResolutionUnit).unwrap_or(2);
    let ratio = |d: &mut Decoder<_>, t: Tag| match d.get_tag(t) {
        Ok(Value::Rational(a, b)) if b > 0 => Some(a as f32 / b as f32),
        _ => None,
    };
    let dpi = ratio(&mut d, Tag::XResolution).map(|v| if unit == 3 { v * 2.54 } else { v }).filter(|v| unit != 1 && (1.0..=9600.0).contains(v));
    let icc = d.get_tag_u8_vec(Tag::IccProfile).ok();
    let turn = d.get_tag_unsigned::<u8>(Tag::Orientation).unwrap_or(1);
    let own = d.get_tag_u8_vec(Tag::Unknown(LAYERS)).ok();
    let le = d.byte_order() == ByteOrder::LittleEndian;
    let (pixels, mode) = page(&mut d, kind)?;
    let (mut layers, mut notes) = (vec![], vec![]);
    if let Some(b) = own {
        let mut note = |n: Note| if !notes.contains(&n) { notes.push(n) };
        layers = psd::from_tiff(&b, le, mode, pixels.depth(), &mut note).unwrap_or_default();
    } else {
        while kind.is_none() && d.more_images() && layers.len() < 1000 && d.next_image().is_ok() {
            // Verkleinerte Vorschaubilder sind keine eigenen Seiten.
            if d.get_tag_unsigned::<u32>(Tag::NewSubfileType).is_ok_and(|v| v & 1 == 1) {
                continue;
            }
            let name = d.get_tag_ascii_string(Tag::Unknown(285)).ok().filter(|s| !s.is_empty());
            let res = ratio(&mut d, Tag::XResolution).unwrap_or(1.0);
            let pos = [286, 287].map(|t| (ratio(&mut d, Tag::Unknown(t)).unwrap_or(0.0) * res).round() as i32);
            if let Some((p, _)) = page(&mut d, None) {
                let n = layers.len() + 2;
                layers.push(Layer::raster(name.unwrap_or_else(|| format!("Seite {n}")), p, pos[0], pos[1]));
            }
        }
        if !layers.is_empty() {
            layers.insert(0, Layer::raster("Seite 1", pixels.clone(), 0, 0));
        }
    }
    Some(Read { pixels, mode, dpi, icc, turn, layers, notes })
}
