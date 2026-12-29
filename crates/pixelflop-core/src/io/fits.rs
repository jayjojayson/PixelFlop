//! FITS, das Bildformat der Astronomie: ganze und gebrochene Zahlen, Graustufen oder drei Farbebenen.
//!
//! Solche Bilder bestehen fast nur aus dunklem Himmel. Beim Öffnen werden sie deshalb gestreckt, bis schwache Nebel zu sehen
//! sind. Nichts wird abgeschnitten: Das Dokument hat 32 Bit, auch hellste Sterne behalten ihre Unterschiede.

use super::{Error, Note, Opened, Result};
use crate::buffer::PixelBuf;
use crate::document::{Document, Layer, size_ok};
use rayon::prelude::*;
use std::collections::HashMap;

pub const MAGIC: &[u8] = b"SIMPLE  =";
const BLOCK: usize = 2880;
const BAD: Error = Error::Damaged("FITS");

/// Kopf eines Teils und Beginn seiner Daten.
fn head(data: &[u8], mut at: usize) -> Result<(HashMap<String, String>, usize)> {
    let mut m = HashMap::new();
    loop {
        let b = data.get(at..at + BLOCK).ok_or(BAD)?;
        at += BLOCK;
        for c in b.chunks_exact(80) {
            let key = String::from_utf8_lossy(&c[..8]).trim().to_string();
            if key == "END" {
                return Ok((m, at));
            }
            if &c[8..10] == b"= " {
                let v = String::from_utf8_lossy(&c[10..]).trim().to_string();
                // Texte stehen in Hochkommas, hinter dem Schrägstrich folgt nur eine Bemerkung.
                let v = match v.strip_prefix('\'') {
                    Some(t) => t.split('\'').next().unwrap_or("").trim().to_string(),
                    None => v.split('/').next().unwrap_or("").trim().to_string(),
                };
                m.entry(key).or_insert(v);
            }
        }
    }
}
/// Median von höchstens 200 000 gleichmäßig verteilten Werten.
fn median(v: &mut [f32]) -> f32 {
    let i = v.len() / 2;
    if v.is_empty() { 0.0 } else { *v.select_nth_unstable_by(i, f32::total_cmp).1 }
}

pub fn decode(data: &[u8], name: &str) -> Result<Opened> {
    let mut at = 0;
    // Das erste Bild kann auch in einer Erweiterung liegen.
    while at < data.len() {
        let (m, start) = head(data, at)?;
        let num = |k: &str, or: f64| m.get(k).map_or(Some(or), |v| v.replace(['D', 'd'], "E").parse::<f64>().ok().filter(|v| v.is_finite()));
        let int = |k: &str, or: i64| num(k, or as f64).map(|v| v as i64);
        let bits = int("BITPIX", 0).filter(|b| matches!(b, 8 | 16 | 32 | 64 | -32 | -64)).ok_or(BAD)?;
        let step = bits.unsigned_abs() as usize / 8;
        let n = int("NAXIS", 0).filter(|n| (0..=99).contains(n)).ok_or(BAD)?;
        let axes: Vec<usize> = (1..=n).map(|i| int(&format!("NAXIS{i}"), -1).and_then(|v| usize::try_from(v).ok())).collect::<Option<_>>().ok_or(BAD)?;
        let count = if axes.is_empty() { 0 } else { axes.iter().try_fold(1usize, |a, b| a.checked_mul(*b)).ok_or(BAD)? };
        let more = |k: &str, or| int(k, or).and_then(|v| usize::try_from(v).ok()).ok_or(BAD);
        let kind = m.get("XTENSION").map_or("IMAGE", String::as_str);
        if m.contains_key("ZIMAGE") {
            return Err(Error::Unsupported("FITS (tile compression)".into()));
        }
        if kind != "IMAGE" || axes.len() < 2 || count == 0 {
            let size = count.checked_add(more("PCOUNT", 0)?).and_then(|c| c.checked_mul(more("GCOUNT", 1).ok()?)).and_then(|c| c.checked_mul(step)).ok_or(BAD)?;
            at = size.div_ceil(BLOCK).checked_mul(BLOCK).and_then(|s| start.checked_add(s)).ok_or(BAD)?;
            continue;
        }
        let (w, h) = (axes[0], axes[1]);
        if !u32::try_from(w).and_then(|w| u32::try_from(h).map(|h| size_ok(w, h))).unwrap_or(false) {
            return Err(Error::TooLarge);
        }
        let planes = axes.get(2).copied().unwrap_or(1);
        let rgb = planes == 3;
        let px = data.get(start..).and_then(|d| d.get(..w * h * step * if rgb { 3 } else { 1 })).ok_or(BAD)?;
        let (scale, zero) = (num("BSCALE", 1.0).ok_or(BAD)?, num("BZERO", 0.0).ok_or(BAD)?);
        let blank = m.get("BLANK").and_then(|v| v.parse::<i64>().ok()).filter(|_| bits > 0);
        let read = |i: usize| -> f32 {
            let b = &px[i * step..(i + 1) * step];
            let whole = |v: i64| if Some(v) == blank { f64::NAN } else { v as f64 };
            let v = match bits {
                8 => whole(b[0] as i64),
                16 => whole(i16::from_be_bytes([b[0], b[1]]) as i64),
                32 => whole(i32::from_be_bytes([b[0], b[1], b[2], b[3]]) as i64),
                64 => whole(i64::from_be_bytes(std::array::from_fn(|k| b[k]))),
                -32 => f32::from_be_bytes([b[0], b[1], b[2], b[3]]) as f64,
                _ => f64::from_be_bytes(std::array::from_fn(|k| b[k])),
            };
            (v * scale + zero) as f32
        };
        let bands: Vec<Curve> = (0..if rgb { 3 } else { 1 }).map(|c| Curve::of(w * h, |i| read(c * w * h + i))).collect();
        let mut v = vec![0f32; w * h * 4];
        v.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
            for (x, o) in row.chunks_exact_mut(4).enumerate() {
                // Die erste Zeile der Datei ist die unterste des Bildes.
                let i = (h - 1 - y) * w + x;
                for c in 0..3 {
                    let b = if rgb { c } else { 0 };
                    o[c] = bands[b].at(read(b * w * h + i));
                }
                o[3] = 255.0;
            }
        });
        let p = PixelBuf::from_f32(w as u32, h as u32, &v).ok_or(BAD)?;
        let title = m.get("OBJECT").filter(|o| !o.is_empty()).map_or(name, String::as_str);
        let mut doc = Document::from_layers(w as u32, h as u32, 72.0, vec![Layer::raster(title, p, 0, 0)]);
        doc.depth = 32;
        doc.settle();
        return Ok(Opened { doc, notes: if planes > 1 && !rgb { vec![Note::LayersSkipped] } else { vec![] } });
    }
    Err(Error::Unsupported("FITS".into()))
}

/// Streckt die Werte eines Farbkanals: Himmel dunkelgrau, Schwaches deutlich, Helles gestaucht.
struct Curve {
    black: f32,
    soft: f32,
    gain: f32,
}
impl Curve {
    fn of(n: usize, read: impl Fn(usize) -> f32) -> Curve {
        let jump = (n / 200_000).max(1);
        let mut v: Vec<f32> = (0..n).step_by(jump).map(read).filter(|v| v.is_finite()).collect();
        if v.is_empty() {
            return Curve { black: 0.0, soft: 1.0, gain: 1.0 };
        }
        let mid = median(&mut v);
        let top = *v.iter().max_by(|a, b| a.total_cmp(b)).unwrap_or(&mid);
        let low = *v.iter().min_by(|a, b| a.total_cmp(b)).unwrap_or(&mid);
        // Streuung des Himmels, unabhängig von den Sternen.
        let spread = 1.4826 * median(&mut v.iter().map(|x| (x - mid).abs()).collect::<Vec<_>>());
        let range = (top - low).max(f32::MIN_POSITIVE);
        let black = if spread > 0.0 { (mid - 2.8 * spread).max(low) } else { low };
        // Ohne Rauschen, etwa bei gezeichneten Bildern, bleibt die Kurve fast gerade.
        let soft = if spread > 0.0 { (6.0 * spread).min(range) } else { range };
        Curve { black, soft, gain: 1.0 / ((top - black) / soft).asinh().max(1e-6) }
    }
    fn at(&self, v: f32) -> f32 {
        if v.is_finite() { (((v - self.black) / self.soft).asinh() * self.gain).max(0.0) * 255.0 } else { 0.0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(cards: &[(&str, String)], data: &[u8]) -> Vec<u8> {
        let mut o = vec![];
        for (k, v) in cards {
            o.extend(format!("{:<80}", format!("{k:<8}= {v:>20} / Bemerkung")).bytes());
        }
        o.extend(format!("{:<80}", "END").bytes());
        o.resize(o.len().next_multiple_of(BLOCK), b' ');
        o.extend(data);
        o.resize(o.len().next_multiple_of(BLOCK), 0);
        o
    }
    fn cards(bits: i32, axes: &[usize]) -> Vec<(&'static str, String)> {
        let mut v = vec![("SIMPLE", "T".to_string()), ("BITPIX", bits.to_string()), ("NAXIS", axes.len().to_string())];
        v.extend(["NAXIS1", "NAXIS2", "NAXIS3"].into_iter().zip(axes).map(|(k, n)| (k, n.to_string())));
        v
    }
    fn open(d: &[u8]) -> Document {
        crate::io::open_bytes(d, "fits", "x").unwrap().doc
    }

    #[test]
    fn faint_things_show_and_the_first_row_is_at_the_bottom() {
        // Himmel um 1000 mit Rauschen, ein schwacher Fleck unten links und ein sehr heller Stern oben rechts.
        let (w, h) = (64usize, 48usize);
        let sky = |i: usize| 1000 + (i * 7919 % 41) as i32 - 20;
        let val = |i: usize| match (i % w, i / w) { (4..=9, 4..=9) => 1100, (60, 45) => 60000, _ => sky(i) };
        let px: Vec<u8> = (0..w * h).flat_map(|i| ((val(i) - 32768) as i16).to_be_bytes()).collect();
        let mut c = cards(16, &[w, h]);
        c.extend([("BZERO", "32768".to_string()), ("BSCALE", "1.0".into()), ("OBJECT", "'M 42    '".into())]);
        let d = open(&file(&c, &px));
        assert!(d.depth == 32 && (d.width, d.height) == (64, 48) && d.layers[0].name == "M 42");
        let p = &d.layers[0].pixels;
        let at = |x: i32, y: i32| p.get(x, y)[0] as i32;
        assert!(at(6, 41) > at(30, 20) + 25, "{} {}", at(6, 41), at(30, 20));
        assert!(at(60, 2) > 250 && at(30, 20) < 110);
    }
    #[test]
    fn numbers_colors_and_extensions() {
        let (w, h) = (20usize, 10usize);
        let ramp = |i: usize| (i % w) as f64 / 19.0;
        let f32s: Vec<u8> = (0..w * h).flat_map(|i| if i == 0 { f32::NAN } else { ramp(i) as f32 }.to_be_bytes()).collect();
        let f64s: Vec<u8> = (0..w * h).flat_map(|i| ramp(i).to_be_bytes()).collect();
        let i32s: Vec<u8> = (0..w * h).flat_map(|i| ((ramp(i) * 1e6) as i32).to_be_bytes()).collect();
        for (bits, px) in [(-32, &f32s), (-64, &f64s), (32, &i32s)] {
            let p = open(&file(&cards(bits, &[w, h]), px)).layers.remove(0).pixels;
            assert!((1..19).all(|x| p.get(x + 1, 0)[1] >= p.get(x, 0)[1]) && p.get(19, 0)[1] > 250, "{bits}");
        }
        // Drei Ebenen sind Rot, Grün und Blau.
        let px: Vec<u8> = (0..3 * w * h).map(|i| if i / (w * h) == i % 3 { 250 } else { 5 }).collect();
        let p = open(&file(&cards(8, &[w, h, 3]), &px)).layers.remove(0).pixels;
        let c = p.get(0, 9);
        assert!(c[0] > 200 && c[1] < 60 && c[2] < 60, "{c:?}");
        // Leerer Hauptteil, das Bild folgt als Erweiterung.
        let mut two = file(&cards(8, &[]), &[]);
        let mut c = cards(-32, &[w, h]);
        c[0] = ("XTENSION", "'IMAGE   '".into());
        two.extend(file(&c, &f32s));
        assert_eq!(open(&two).width, 20);
        // Beschädigtes endet mit einer Meldung.
        for cut in [10, 100, 2880, 3000] {
            assert!(crate::io::open_bytes(&two[..cut], "fits", "x").is_err());
        }
        for i in (0..two.len()).step_by(7) {
            let mut g = two.clone();
            g[i] ^= 0x15;
            let _ = decode(&g, "x");
        }
        assert!(crate::io::open_bytes(&file(&cards(16, &[90_000, 90_000]), &[0; 64]), "fits", "x").is_err());
    }
}
