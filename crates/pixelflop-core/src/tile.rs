//! Kleine Graubilder für Pinselspitzen und Strukturen sowie kachelbare Muster.

use crate::buffer::{Mask, PixelBuf, lumaf};
use crate::filters::rnd;
use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::io::{Read, Write};
use std::sync::{Arc, LazyLock};

const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn to_base64(d: &[u8]) -> String {
    let mut o = String::with_capacity(d.len() * 4 / 3 + 4);
    for c in d.chunks(3) {
        let n = u32::from_be_bytes([0, c[0], *c.get(1).unwrap_or(&0), *c.get(2).unwrap_or(&0)]);
        for i in 0..4 {
            o.push(if i <= c.len() { ABC[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    o
}
pub fn from_base64(s: &str) -> Option<Vec<u8>> {
    let mut o = Vec::with_capacity(s.len() * 3 / 4);
    let (mut n, mut bits) = (0u32, 0);
    for c in s.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=') {
        n = n << 6 | ABC.iter().position(|a| *a == c)? as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            o.push((n >> bits) as u8);
            n &= (1 << bits) - 1;
        }
    }
    Some(o)
}

/// Graubild mit Namen. 255 heißt volle Wirkung.
#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    pub name: String,
    pub map: Arc<Mask>,
}
/// Größte Kantenlänge einer Pinselspitze.
pub const MAX_TIP: u32 = 1024;

#[derive(Serialize, Deserialize)]
struct Plain {
    name: String,
    w: u32,
    h: u32,
    data: String,
}
impl Serialize for Tile {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut e = ZlibEncoder::new(Vec::new(), Compression::default());
        let z = e.write_all(&self.map.data).and_then(|()| e.finish()).map_err(serde::ser::Error::custom)?;
        Plain { name: self.name.clone(), w: self.map.w, h: self.map.h, data: to_base64(&z) }.serialize(s)
    }
}
impl<'de> Deserialize<'de> for Tile {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let bad = || serde::de::Error::custom("tile");
        let p = Plain::deserialize(d)?;
        if p.w == 0 || p.h == 0 || p.w > MAX_TIP || p.h > MAX_TIP {
            return Err(bad());
        }
        let n = p.w as usize * p.h as usize;
        let mut data = Vec::with_capacity(n);
        ZlibDecoder::new(&*from_base64(&p.data).ok_or_else(bad)?).take(n as u64 + 1).read_to_end(&mut data).map_err(|_| bad())?;
        if data.len() != n {
            return Err(bad());
        }
        Ok(Tile { name: p.name, map: Arc::new(Mask { w: p.w, h: p.h, data }) })
    }
}

impl Tile {
    /// Pinselspitze aus einem Bildausschnitt: Dunkles malt, Helles und Durchsichtiges nicht. Leere Ränder fallen weg.
    pub fn tip(name: &str, img: &PixelBuf, sel: Option<&Mask>) -> Option<Tile> {
        let mut m = Mask::new(img.w, img.h, 0);
        for y in 0..img.h as i32 {
            for x in 0..img.w as i32 {
                let p = img.px(x, y);
                let s = sel.map_or(1.0, |s| s.get(x, y) as f32 / 255.0);
                m.set(x, y, ((255.0 - lumaf(p)).clamp(0.0, 255.0) * p[3] / 255.0 * s + 0.5) as u8);
            }
        }
        let b = m.bounds();
        if b.is_empty() {
            return None;
        }
        let mut m = m.crop(b, 0);
        while m.w > MAX_TIP || m.h > MAX_TIP {
            m = halve(&m);
        }
        Some(Tile { name: name.into(), map: Arc::new(m) })
    }
    /// Verkleinerungen auf je die halbe Größe, die größte zuerst.
    pub fn levels(&self) -> Vec<Arc<Mask>> {
        let mut v = vec![self.map.clone()];
        while let Some(l) = v.last().filter(|l| l.w.max(l.h) > 2) {
            let h = Arc::new(halve(l));
            v.push(h);
        }
        v
    }
}
fn halve(m: &Mask) -> Mask {
    let (w, h) = (m.w.div_ceil(2), m.h.div_ceil(2));
    let mut o = Mask::new(w, h, 0);
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let s = [(0, 0), (1, 0), (0, 1), (1, 1)].iter().map(|(a, b)| m.get(x * 2 + a, y * 2 + b) as u32).sum::<u32>();
            o.set(x, y, (s / 4) as u8);
        }
    }
    o
}
/// Wert zwischen den Pixeln, außerhalb 0. Ergebnis 0 bis 1.
#[inline]
pub fn sample(m: &Mask, x: f32, y: f32) -> f32 {
    let (x, y) = (x - 0.5, y - 0.5);
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let g = |a: i32, b: i32| {
        let (x, y) = (x0 as i32 + a, y0 as i32 + b);
        if x < 0 || y < 0 || x >= m.w as i32 || y >= m.h as i32 { 0.0 } else { m.data[(y * m.w as i32 + x) as usize] as f32 }
    };
    ((g(0, 0) * (1.0 - fx) + g(1, 0) * fx) * (1.0 - fy) + (g(0, 1) * (1.0 - fx) + g(1, 1) * fx) * fy) / 255.0
}

/// Nahtlos kachelbares Rauschen: Zufallswerte auf einem Gitter der Weite `cell`, weich verbunden.
fn noise(x: f32, y: f32, side: i32, cell: i32, seed: u32) -> f32 {
    let n = side / cell;
    let (u, v) = (x / cell as f32, y / cell as f32);
    let (i, j) = (u.floor() as i32, v.floor() as i32);
    let s = |t: f32| t * t * (3.0 - 2.0 * t);
    let (fu, fv) = (s(u - i as f32), s(v - j as f32));
    let g = |a: i32, b: i32| rnd((i + a).rem_euclid(n), (j + b).rem_euclid(n), seed);
    (g(0, 0) * (1.0 - fu) + g(1, 0) * fu) * (1.0 - fv) + (g(0, 1) * (1.0 - fu) + g(1, 1) * fu) * fv
}

/// Mitgelieferte Muster, alle nahtlos: Name deutsch, englisch, Bild.
pub fn patterns() -> &'static [(&'static str, &'static str, Arc<PixelBuf>)] {
    static ALL: LazyLock<Vec<(&'static str, &'static str, Arc<PixelBuf>)>> = LazyLock::new(draw_patterns);
    &ALL
}
fn draw_patterns() -> Vec<(&'static str, &'static str, Arc<PixelBuf>)> {
    const N: i32 = 128;
    let make = |f: &dyn Fn(f32, f32) -> [f32; 3]| {
        let mut b = PixelBuf::new(N as u32, N as u32);
        for y in 0..N {
            for x in 0..N {
                let c = f(x as f32 + 0.5, y as f32 + 0.5).map(|v| v.clamp(0.0, 1.0) * 255.0);
                b.put(x, y, [c[0], c[1], c[2], 255.0]);
            }
        }
        Arc::new(b)
    };
    let grey = |v: f32| [v; 3];
    let mix = |a: [f32; 3], b: [f32; 3], t: f32| [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t.clamp(0.0, 1.0));
    let layers = |x: f32, y: f32, seed: u32| noise(x, y, N, 32, seed) * 0.4 + noise(x, y, N, 16, seed + 1) * 0.25 + noise(x, y, N, 8, seed + 2) * 0.2 + noise(x, y, N, 4, seed + 3) * 0.15;
    vec![
        ("Papier", "Paper", make(&|x, y| grey(0.45 + 0.55 * (noise(x, y, N, 4, 10) * 0.5 + noise(x, y, N, 2, 11) * 0.3 + noise(x, y, N, 16, 12) * 0.2)))),
        ("Leinwand", "Canvas", make(&|x, y| {
            let (i, j) = ((x / 4.0) as i32, (y / 4.0) as i32);
            let (u, v) = (x / 4.0 - i as f32 - 0.5, y / 4.0 - j as f32 - 0.5);
            let d = if (i + j) % 2 == 0 { v } else { u };
            grey(1.0 - 2.4 * d * d - 0.25 * noise(x, y, N, 2, 20))
        })),
        ("Aquarellpapier", "Watercolor Paper", make(&|x, y| grey((noise(x, y, N, 8, 30) * 0.6 + noise(x, y, N, 4, 31) * 0.4 - 0.5) * 1.8 + 0.6))),
        ("Beton", "Concrete", make(&|x, y| grey(0.25 + 0.75 * layers(x, y, 40) + if rnd(x as i32, y as i32, 44) > 0.985 { -0.4 } else { 0.0 }))),
        ("Marmor", "Marble", make(&|x, y| {
            let t = ((x + y) / N as f32 * std::f32::consts::TAU * 2.0 + layers(x, y, 50) * 9.0).sin().abs().powf(0.35);
            mix([0.45, 0.47, 0.52], [0.96, 0.95, 0.93], t)
        })),
        ("Holz", "Wood", make(&|x, y| {
            let t = (x / 16.0 * std::f32::consts::TAU / 2.0 + noise(x, y, N, 64, 60) * 6.0 + noise(x, y, N, 32, 61) * 2.0).sin() * 0.5 + 0.5;
            mix([0.48, 0.29, 0.15], [0.74, 0.52, 0.31], t * 0.8 + 0.2 * noise(x * 4.0 % 128.0, y, N, 4, 62))
        })),
        ("Ziegel", "Bricks", make(&|x, y| {
            let row = (y / 16.0) as i32;
            let u = (x + if row % 2 == 0 { 0.0 } else { 16.0 }).rem_euclid(32.0);
            if u < 2.0 || y.rem_euclid(16.0) < 2.0 {
                return mix([0.72, 0.7, 0.66], [0.8, 0.78, 0.74], noise(x, y, N, 2, 70));
            }
            let id = ((x + if row % 2 == 0 { 0.0 } else { 16.0 }) / 32.0) as i32 % 4;
            mix([0.55, 0.22, 0.16], [0.75, 0.36, 0.25], rnd(id, row, 71) * 0.6 + noise(x, y, N, 4, 72) * 0.4)
        })),
        ("Gras", "Grass", make(&|x, y| mix([0.12, 0.3, 0.08], [0.48, 0.68, 0.25], noise(x, y, N, 2, 80) * 0.6 + layers(x, y, 81) * 0.5))),
        ("Punkte", "Dots", make(&|x, y| {
            let d = (x.rem_euclid(16.0) - 8.0).hypot(y.rem_euclid(16.0) - 8.0);
            mix([0.2, 0.42, 0.9], [1.0; 3], d - 4.0)
        })),
        ("Karo", "Checks", make(&|x, y| {
            let s = |v: f32| if v.rem_euclid(32.0) < 16.0 { 0.5 } else { 0.0 };
            mix([1.0; 3], [0.85, 0.2, 0.25], s(x) + s(y))
        })),
        ("Wellen", "Waves", make(&|x, y| {
            let t = (y / 16.0 * std::f32::consts::TAU + (x / 32.0 * std::f32::consts::TAU).sin() * 2.0).sin();
            mix([0.09, 0.45, 0.6], [0.75, 0.92, 0.95], t * 3.0 + 0.5)
        })),
        ("Rauten", "Diamonds", make(&|x, y| {
            let d = (x.rem_euclid(32.0) - 16.0).abs() + (y.rem_euclid(32.0) - 16.0).abs();
            mix([0.95, 0.75, 0.3], [0.35, 0.25, 0.5], d - 12.0)
        })),
    ]
}
/// Strukturen für Pinsel: die ersten vier Muster als Graubild.
pub fn grains(de: bool) -> Vec<Tile> {
    static ALL: LazyLock<Vec<Arc<Mask>>> = LazyLock::new(|| patterns().iter().take(4).map(|p| Arc::new(Mask::from_luma(&p.2))).collect());
    patterns().iter().zip(ALL.iter()).map(|(p, m)| Tile { name: (if de { p.0 } else { p.1 }).into(), map: m.clone() }).collect()
}
