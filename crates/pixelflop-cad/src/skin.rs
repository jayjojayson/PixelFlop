//! Aussehen von Körpern: Glanz, Metall, Durchsicht und Texturen, dazu einzeln eingefärbte Flächen.

use crate::math::*;
use crate::model::{Blob, Look, Model};
use crate::refs::FaceRef;
use crate::timber::{Timber, Trace};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Grain {
    #[default]
    Wood,
    Brushed,
    Carbon,
    Fabric,
    Concrete,
    Marble,
    Checker,
    /// Schichten eines gedruckten Teils.
    Layers,
    /// Rillen wie von der Drehbank.
    Turned,
    /// Strahlen von der Mitte nach außen.
    Sunburst,
    /// Überlappende runde Schliffe.
    Pearled,
    Striped,
    Leather,
    Granite,
    Bricks,
    Tiles,
    Planks,
    /// Reihen von Dachziegeln.
    Shingles,
    /// Eigenes Bild des Modells.
    Image(u32),
}
impl Grain {
    pub const ALL: [Grain; 18] = [Grain::Wood, Grain::Brushed, Grain::Turned, Grain::Sunburst, Grain::Pearled, Grain::Striped, Grain::Carbon, Grain::Fabric, Grain::Concrete, Grain::Marble, Grain::Checker, Grain::Layers, Grain::Leather, Grain::Granite, Grain::Bricks, Grain::Tiles, Grain::Planks, Grain::Shingles];
    pub fn name(self, de: bool) -> &'static str {
        let (d, e) = match self {
            Grain::Wood => ("Holz", "Wood"),
            Grain::Brushed => ("Gebürstet", "Brushed"),
            Grain::Turned => ("Gedreht", "Turned"),
            Grain::Sunburst => ("Sonnenschliff", "Sunburst"),
            Grain::Pearled => ("Perlschliff", "Pearled"),
            Grain::Striped => ("Streifenschliff", "Striped"),
            Grain::Carbon => ("Kohlefaser", "Carbon fiber"),
            Grain::Fabric => ("Stoff", "Fabric"),
            Grain::Concrete => ("Beton", "Concrete"),
            Grain::Marble => ("Marmor", "Marble"),
            Grain::Checker => ("Schachbrett", "Checkerboard"),
            Grain::Layers => ("Druckschichten", "Print layers"),
            Grain::Leather => ("Leder", "Leather"),
            Grain::Granite => ("Granit", "Granite"),
            Grain::Bricks => ("Mauerziegel", "Bricks"),
            Grain::Tiles => ("Fliesen", "Tiles"),
            Grain::Planks => ("Dielen", "Floorboards"),
            Grain::Shingles => ("Dachziegel", "Roof tiles"),
            Grain::Image(_) => ("Eigenes Bild", "Custom image"),
        };
        if de { d } else { e }
    }
    /// Richtet sich das Muster nach Mitte und Maßen des Körpers?
    pub fn fitted(self) -> bool {
        matches!(self, Grain::Wood | Grain::Turned | Grain::Sunburst)
    }
    /// Übliche Größe in Millimetern. Holz hat damit Jahresringe in natürlicher Breite.
    pub fn usual(self) -> f64 {
        match self {
            Grain::Wood => REAL,
            Grain::Granite => 60.0,
            Grain::Bricks => 500.0,
            Grain::Tiles => 600.0,
            Grain::Planks | Grain::Shingles => 1200.0,
            _ => 40.0,
        }
    }
    /// Gibt es dieses Muster erst seit Fassung 4 der Modelldatei?
    pub fn late(self) -> bool {
        matches!(self, Grain::Leather | Grain::Granite | Grain::Bricks | Grain::Tiles | Grain::Planks | Grain::Shingles)
    }
}
const REAL: f64 = 60.0;
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Skin {
    pub grain: Grain,
    /// Kantenlänge einer Kachel in Millimetern.
    pub size: f64,
}
/// Einzelne Fläche mit eigener Farbe.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Paint {
    pub face: FaceRef,
    pub color: [u8; 3],
}

/// Wie eine Oberfläche Licht zurückwirft.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Finish {
    /// 0 matt, 1 spiegelnd.
    pub gloss: f32,
    pub metal: bool,
    /// 0 deckend, 1 wie Glas.
    pub clear: f32,
}
impl Default for Finish {
    fn default() -> Self {
        Finish::of(None)
    }
}
impl Finish {
    pub fn of(l: Option<&Look>) -> Finish {
        let m = l.map_or(0, |l| l.material);
        // Glanz und Durchsicht je Werkstoff, in der Reihenfolge der Liste.
        const USUAL: [(f32, f32); 18] = [(0.42, 0.0), (0.72, 0.12), (0.34, 0.0), (0.26, 0.0), (0.16, 0.0), (0.24, 0.0), (0.9, 0.62), (0.88, 0.35), (0.7, 0.0), (0.8, 0.0), (0.84, 0.0), (0.82, 0.0), (0.56, 0.0), (0.2, 0.0), (0.95, 0.72), (0.08, 0.0), (0.12, 0.0), (0.6, 0.0)];
        let (gloss, clear) = USUAL.get(m).copied().unwrap_or(USUAL[0]);
        Finish { gloss: l.and_then(|l| l.gloss).unwrap_or(gloss), metal: l.and_then(|l| l.metal).unwrap_or((8..=12).contains(&m)), clear: l.and_then(|l| l.clear).unwrap_or(clear) }
    }
}

/// Kachelbares Bild, das von allen drei Seiten auf den Körper fällt.
#[derive(Clone, PartialEq, Debug)]
pub struct Tex {
    pub w: usize,
    pub h: usize,
    pub px: Arc<Vec<[u8; 4]>>,
    pub size: f64,
    /// Holz, Drehrillen und Sonnenschliff kommen ohne Bild aus und werden für jeden Punkt gerechnet.
    pub wood: Option<Timber>,
}
/// Gleitendes Rauschen, das sich nach `n` Feldern wiederholt.
fn noise(x: f32, y: f32, nx: i32, ny: i32, seed: u32) -> f32 {
    let (fx, fy) = (x.floor(), y.floor());
    let (u, v) = (x - fx, y - fy);
    let s = |t: f32| t * t * (3.0 - 2.0 * t);
    let at = |i: i32, j: i32| {
        let mut h = (i.rem_euclid(nx) as u32).wrapping_mul(374_761_393).wrapping_add((j.rem_euclid(ny) as u32).wrapping_mul(668_265_263)).wrapping_add(seed.wrapping_mul(2_246_822_519));
        h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
        ((h ^ (h >> 16)) & 0xffff) as f32 / 65535.0
    };
    let (i, j) = (fx as i32, fy as i32);
    let (a, b) = (at(i, j) + (at(i + 1, j) - at(i, j)) * s(u), at(i, j + 1) + (at(i + 1, j + 1) - at(i, j + 1)) * s(u));
    a + (b - a) * s(v)
}
const SIDE: usize = 256;
/// Abstand zum nächsten und zum zweitnächsten von zufällig verstreuten Punkten, dazu eine Zahl, die zum nächsten gehört.
fn cells(x: f32, y: f32, n: i32, seed: u32) -> (f32, f32, f32) {
    let (i, j) = (x.floor() as i32, y.floor() as i32);
    let dice = |i: i32, j: i32, s: u32| noise(i.rem_euclid(n) as f32, j.rem_euclid(n) as f32, n, n, seed + s);
    let mut best = (9.0f32, 9.0f32, 0.0f32);
    for (a, b) in (-1..=1).flat_map(|a| (-1..=1).map(move |b| (i + a, j + b))) {
        let d = (a as f32 + 0.15 + 0.7 * dice(a, b, 0) - x).hypot(b as f32 + 0.15 + 0.7 * dice(a, b, 1) - y);
        if d < best.0 {
            best = (d, best.0, dice(a, b, 2));
        } else if d < best.1 {
            best.1 = d;
        }
    }
    best
}
/// Farbe der Fugen zwischen Ziegeln und Fliesen.
const JOINT: [f32; 3] = [186.0, 182.0, 174.0];
/// Helligkeit und Anteil der Fuge.
fn laid(grain: Grain, x: f32, y: f32) -> (f32, f32) {
    let n = SIDE as f32;
    let dice = |a: i32, b: i32| noise(a as f32, b as f32, 64, 64, 31);
    // Abstand zum Rand eines Feldes in Bildpunkten, weich über einen Punkt
    let gap = |d: f32, w: f32| (1.0 - (d - w)).clamp(0.0, 1.0);
    let side = |u: f32, w: f32| u.min(w - u);
    match grain {
        Grain::Bricks => {
            let (w, h) = (n / 2.0, n / 6.0);
            let r = (y / h).floor();
            let u = x + if r as i32 % 2 == 0 { 0.0 } else { w / 2.0 };
            let c = (u / w).floor() as i32 % 2;
            let d = side(u.rem_euclid(w), w).min(side(y - r * h, h));
            (0.8 + 0.32 * dice(c, r as i32) + 0.16 * (noise(x / 3.0, y / 3.0, 86, 86, 33) - 0.5), gap(d, 2.0))
        }
        Grain::Tiles => {
            let w = n / 2.0;
            let (c, r) = ((x / w).floor(), (y / w).floor());
            let d = side(x - c * w, w).min(side(y - r * w, w));
            (0.96 + 0.06 * dice(c as i32, r as i32), gap(d, 1.0))
        }
        Grain::Planks => {
            let h = n / 8.0;
            let r = (y / h).floor();
            let cut = dice(r as i32, 40) * n;
            let u = (x - cut).rem_euclid(n);
            let c = (u / (n / 2.0)).floor();
            let d = side(y - r * h, h).min(side(u - c * n / 2.0, n / 2.0));
            // Lange, schmale Maserung, in jeder Diele anders.
            let (s, v) = (r as u32 * 7 + c as u32 * 3, y - r * h);
            let vein = noise(u / n * 6.0, v * 0.9, 6, 64, 50 + s) * 0.6 + noise(u / n * 24.0, v * 2.0, 24, 128, 90 + s) * 0.4;
            ((0.78 + 0.26 * dice(c as i32 + 3, r as i32) + 0.24 * (vein - 0.5)) * (1.0 - 0.55 * gap(d, 0.0)), 0.0)
        }
        Grain::Shingles => {
            let (w, h) = (n / 6.0, n / 4.0);
            let r = (y / h).floor();
            let u = x + if r as i32 % 2 == 0 { 0.0 } else { w / 2.0 };
            let c = (u / w).floor() as i32 % 6;
            // Unten (im Bild groß) hell, darunter liegt der Schatten auf der nächsten Reihe.
            let (a, b) = (u.rem_euclid(w), (y - r * h) / h);
            let shade = 0.62 + 0.42 * b.powf(0.6) - 0.5 * (1.0 - b * 7.0).max(0.0);
            (shade * (0.88 + 0.22 * dice(c, r as i32)) * (0.9 + 0.16 * (a / w * std::f32::consts::PI).sin()) * (1.0 - 0.5 * gap(side(a, w), 0.3)), 0.0)
        }
        _ => (1.0, 0.0),
    }
}
impl Tex {
    /// Muster in der Farbe des Körpers oder ein eigenes Bild. Holz richtet sich nach den Maßen des Körpers.
    pub fn new(skin: &Skin, base: [u8; 3], m: &Model, b: &Bounds) -> Option<Tex> {
        let size = skin.size.max(0.1);
        if skin.grain == Grain::Wood {
            return Some(Tex { w: 0, h: 0, px: Arc::default(), size, wood: Some(Timber::new(b, base, size / REAL)) });
        }
        if let Some(trace) = match skin.grain { Grain::Turned => Some(Trace::Turned), Grain::Sunburst => Some(Trace::Sunburst), _ => None } {
            return Some(Tex { w: 0, h: 0, px: Arc::default(), size, wood: Some(Timber::metal(b, base, size / 40.0, trace)) });
        }
        if let Grain::Image(b) = skin.grain {
            let Some(Blob::Image(w, h, px)) = m.blobs.get(&b) else { return None };
            // Durchsichtige Stellen zeigen die Farbe des Körpers.
            let px = px.chunks_exact(4).map(|p| { let a = p[3] as u32; let c: [u8; 3] = std::array::from_fn(|i| ((p[i] as u32 * a + base[i] as u32 * (255 - a)) / 255) as u8); [c[0], c[1], c[2], 255] }).collect();
            return Some(Tex { w: *w, h: *h, px: Arc::new(px), size, wood: None });
        }
        let n = SIDE as f32;
        let layered = |x: f32, y: f32, f: i32, seed: u32| (0..4).map(|o| { let k = f << o; noise(x / n * k as f32, y / n * k as f32, k, k, seed + o as u32) / (1 << o) as f32 }).sum::<f32>() / 1.875;
        let tone = |x: usize, y: usize| -> f32 {
            let (xf, yf) = (x as f32, y as f32);
            match skin.grain {
                Grain::Brushed => 0.86 + 0.2 * (noise(xf / n * 4.0, yf, 4, SIDE as i32, 4) - 0.5) + 0.1 * (noise(xf / n * 16.0, yf, 16, SIDE as i32, 5) - 0.5),
                Grain::Carbon => {
                    // Köper 2/2: Jede Faser läuft über zwei und unter zwei.
                    let (c, r) = (x / 32, y / 32);
                    let over = (c + r) % 4 < 2;
                    let u = if over { yf % 32.0 } else { xf % 32.0 } / 32.0 - 0.5;
                    (0.42 + if over { 0.42 } else { 0.14 }) * (1.0 - 1.6 * u * u)
                }
                Grain::Fabric => {
                    let over = (x / 8 + y / 8).is_multiple_of(2);
                    let u = if over { yf % 8.0 } else { xf % 8.0 } / 8.0 - 0.44;
                    (if over { 0.98 } else { 0.84 }) - 1.1 * u * u + 0.1 * (noise(xf / 4.0, yf / 4.0, 64, 64, 6) - 0.5)
                }
                Grain::Concrete => {
                    let pore = noise(xf / 5.0, yf / 5.0, 51, 51, 9);
                    0.7 + 0.34 * layered(xf, yf, 4, 7) - if pore > 0.86 { 0.3 * (pore - 0.86) / 0.14 } else { 0.0 }
                }
                Grain::Marble => {
                    let v = ((xf / n * 2.0 + yf / n * 2.0 + layered(xf, yf, 4, 11) * 2.4).fract() * 2.0 - 1.0).abs();
                    1.0 - 0.5 * (1.0 - (v * 5.0).min(1.0)).powi(2) - 0.1 * layered(xf, yf, 8, 15)
                }
                Grain::Checker => if (x / 128 + y / 128).is_multiple_of(2) { 1.0 } else { 0.45 },
                Grain::Layers => 0.8 + 0.2 * ((yf / 32.0).fract() * std::f32::consts::PI).sin(),
                Grain::Pearled => {
                    // Vier mal vier Schliffe je Kachel. Der nächste liegt immer auf dem vorigen, deshalb zählt der letzte, der den Punkt bedeckt.
                    const P: f32 = 64.0;
                    let (c, r) = ((xf / P).floor() as i32, (yf / P).floor() as i32);
                    let hit = (-1..=1).rev().flat_map(|j| (-1..=1).rev().map(move |i| (i, j))).find_map(|(i, j)| {
                        let (dx, dy) = (xf - ((c + i) as f32 + 0.5) * P, yf - ((r + j) as f32 + 0.5) * P);
                        let d = (dx * dx + dy * dy).sqrt();
                        (d < 46.0).then_some((dx, dy, d))
                    });
                    let (dx, dy, d) = hit.unwrap_or((0.0, 0.0, 0.0));
                    let beam = if d > 0.0 { (dx * dx - dy * dy) / (d * d) } else { 0.0 } * (d / 12.0).min(1.0);
                    0.82 + 0.13 * beam + 0.05 * (d * 0.9).sin() - 0.2 * ((d - 41.0) / 5.0).max(0.0)
                }
                Grain::Striped => {
                    // Breite Streifen, jeder läuft von dunkel nach hell, darin feine Bögen.
                    let u = (xf % 64.0) / 64.0;
                    let arc = yf + 40.0 * u * (1.0 - u);
                    0.7 + 0.28 * u + 0.12 * (noise(0.5, arc / 2.0, 1, 128, 21) - 0.5)
                }
                Grain::Leather => {
                    // Narben: flache Kissen mit dunklen Rinnen, darüber größere Falten.
                    let (a, b, c) = cells(xf / n * 26.0, yf / n * 26.0, 26, 41);
                    let rim = ((b - a) * 3.4).min(1.0);
                    0.62 + 0.3 * rim.sqrt() + 0.08 * c + 0.14 * (layered(xf, yf, 4, 45) - 0.5)
                }
                Grain::Granite => {
                    let (a, _, c) = cells(xf / n * 44.0, yf / n * 44.0, 44, 51);
                    let (_, _, big) = cells(xf / n * 18.0, yf / n * 18.0, 18, 57);
                    let grain = if c < 0.2 { 0.46 } else if c > 0.8 { 1.14 } else { 0.78 + 0.3 * c };
                    grain * (1.0 - 0.12 * a) * (0.9 + 0.18 * big)
                }
                Grain::Bricks | Grain::Tiles | Grain::Planks | Grain::Shingles => laid(skin.grain, xf, yf).0,
                Grain::Wood | Grain::Turned | Grain::Sunburst | Grain::Image(_) => 1.0,
            }
        };
        let px = (0..SIDE * SIDE).map(|i| { let (x, y) = (i % SIDE, i / SIDE); let k = tone(x, y); let j = laid(skin.grain, x as f32, y as f32).1; let c: [u8; 3] = std::array::from_fn(|i| (base[i] as f32 * k * (1.0 - j) + JOINT[i] * j).clamp(0.0, 255.0) as u8); [c[0], c[1], c[2], 255] }).collect();
        Some(Tex { w: SIDE, h: SIDE, px: Arc::new(px), size, wood: None })
    }
    fn pick(&self, u: f64, v: f64) -> [f32; 3] {
        let (x, y) = ((u.rem_euclid(1.0) * self.w as f64) as f32 - 0.5, ((1.0 - v.rem_euclid(1.0)) * self.h as f64) as f32 - 0.5);
        let (i, j) = (x.floor(), y.floor());
        let (a, b) = (x - i, y - j);
        let at = |i: f32, j: f32| self.px[(j as i64).rem_euclid(self.h as i64) as usize * self.w + (i as i64).rem_euclid(self.w as i64) as usize];
        let (p, q, r, s) = (at(i, j), at(i + 1.0, j), at(i, j + 1.0), at(i + 1.0, j + 1.0));
        std::array::from_fn(|k| ((p[k] as f32 * (1.0 - a) + q[k] as f32 * a) * (1.0 - b) + (r[k] as f32 * (1.0 - a) + s[k] as f32 * a) * b) / 255.0)
    }
    /// Farbe an einem Punkt des Körpers mit seiner Normale, 0 bis 1. `step`: Millimeter bis zum nächsten Bildpunkt.
    pub fn color(&self, p: V3, n: V3, step: f32) -> [f32; 3] {
        if let Some(t) = &self.wood {
            return t.color(p, n, step);
        }
        // Die drei Seiten blenden an Kanten ineinander über.
        let w = n.map(|v| v.abs().powi(6));
        let s = w[0] + w[1] + w[2];
        let q = mul(p, 1.0 / self.size);
        let mut c = [0.0f32; 3];
        for (k, uv) in [[q[1], q[2]], [q[0], q[2]], [q[0], q[1]]].into_iter().enumerate() {
            let g = (w[k] / s.max(1e-12)) as f32;
            if g > 0.004 {
                let t = self.pick(uv[0], uv[1]);
                (0..3).for_each(|i| c[i] += t[i] * g);
            }
        }
        c
    }
}
