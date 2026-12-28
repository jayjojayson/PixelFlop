//! Kulissen zum Rendern: Untergrund und Ferne, vor denen ein Modell steht. Alles wird gerechnet, es liegen keine Bilder bei.
//!
//! Maße in natürlichen Millimetern; `Set` rechnet auf den Maßstab der Szene um. Farben sind linear.

use crate::math::Bounds;
use crate::trace::{F3, Raw, d3, k3, u3};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    Meadow,
    Concrete,
    /// Bretter mit Fugen.
    Planks,
    /// Tischplatte in einem Wohnraum.
    Table,
    Marble,
}
impl Place {
    pub const ALL: [Place; 5] = [Place::Meadow, Place::Concrete, Place::Planks, Place::Table, Place::Marble];
    pub fn name(self, de: bool) -> &'static str {
        let (d, e) = match self {
            Place::Meadow => ("Wiese", "Meadow"),
            Place::Concrete => ("Betonboden", "Concrete floor"),
            Place::Planks => ("Holzbretter", "Wooden planks"),
            Place::Table => ("Tisch im Raum", "Table in a room"),
            Place::Marble => ("Marmorplatte", "Marble slab"),
        };
        if de { d } else { e }
    }
}
/// Was hinter und unter dem Modell zu sehen ist, wenn es nicht Farbe oder Umgebung ist.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Scene {
    pub place: Option<Place>,
    /// Maßstab der Kulisse, 1 passt von selbst zum Modell.
    pub scale: f32,
    /// Drehung in Grad.
    pub turn: f32,
    /// Unschärfe der Ferne, 0 bis 1.
    pub haze: f32,
    /// Eigenes Foto, das hinter dem Modell steht; gelesen liegt es in `image`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub photo: Option<PathBuf>,
    #[serde(skip)]
    pub image: Option<Arc<Photo>>,
}
impl Default for Scene {
    fn default() -> Self {
        Scene { place: None, scale: 1.0, turn: 0.0, haze: 0.4, photo: None, image: None }
    }
}
impl Scene {
    pub fn on(&self) -> bool {
        self.place.is_some() || self.image.is_some()
    }
}
/// Foto in linearen Farben.
#[derive(Debug)]
pub struct Photo {
    pub w: usize,
    pub h: usize,
    pub px: Vec<F3>,
}
impl PartialEq for Photo {
    fn eq(&self, o: &Photo) -> bool {
        std::ptr::eq(self, o)
    }
}
impl Photo {
    /// Farbe an einer Stelle eines Bildes der Größe `w` mal `h`, das vom Foto ganz bedeckt wird.
    pub fn at(&self, x: f64, y: f64, w: f64, h: f64) -> F3 {
        let k = (self.w as f64 / w).min(self.h as f64 / h);
        let (x, y) = ((self.w as f64 - w * k) / 2.0 + x * k - 0.5, (self.h as f64 - h * k) / 2.0 + y * k - 0.5);
        let (fx, fy) = (x.floor(), y.floor());
        let get = |i: f64, j: f64| self.px[j.clamp(0.0, self.h as f64 - 1.0) as usize * self.w + i.clamp(0.0, self.w as f64 - 1.0) as usize];
        let (u, v) = ((x - fx) as f32, (y - fy) as f32);
        let (a, b, c, d) = (get(fx, fy), get(fx + 1.0, fy), get(fx, fy + 1.0), get(fx + 1.0, fy + 1.0));
        std::array::from_fn(|k| (a[k] * (1.0 - u) + b[k] * u) * (1.0 - v) + (c[k] * (1.0 - u) + d[k] * u) * v)
    }
}

// ---- Rauschen ----

fn hash(i: i32, j: i32, seed: u32) -> u32 {
    let mut h = (i as u32).wrapping_mul(374_761_393).wrapping_add((j as u32).wrapping_mul(668_265_263)).wrapping_add(seed.wrapping_mul(2_246_822_519));
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h = (h ^ (h >> 15)).wrapping_mul(2_654_435_761);
    h ^ (h >> 16)
}
fn rnd(i: i32, j: i32, seed: u32) -> f32 {
    (hash(i, j, seed) >> 8) as f32 / 16_777_216.0
}
fn noise(x: f32, y: f32, seed: u32) -> f32 {
    let (fx, fy) = (x.floor(), y.floor());
    let s = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let (u, v, i, j) = (s(x - fx), s(y - fy), fx as i32, fy as i32);
    let (a, b) = (rnd(i, j, seed), rnd(i, j + 1, seed));
    let (a, b) = (a + (rnd(i + 1, j, seed) - a) * u, b + (rnd(i + 1, j + 1, seed) - b) * u);
    a + (b - a) * v
}
/// Mehrere Lagen Rauschen, im Mittel 0, etwa von -1 bis 1.
fn fbm(x: f32, y: f32, n: u32, seed: u32) -> f32 {
    let (mut s, mut k, mut a, mut all) = (0.0, 1.0, 1.0, 0.0);
    for o in 0..n {
        // Jede Lage etwas verdreht, sonst zeigt sich das Raster.
        let (c, d) = (0.8 * k, 0.6 * k);
        s += (noise(x * c - y * d + o as f32 * 17.3, x * d + y * c - o as f32 * 9.1, seed + o) * 2.0 - 1.0) * a;
        all += a;
        k *= 2.03;
        a *= 0.5;
    }
    s / all * 1.4
}
fn step(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
fn mix(a: F3, b: F3, k: f32) -> F3 {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * k)
}

// ---- Untergrund ----

/// Oberfläche an einer Stelle.
#[derive(Clone, Copy, Debug)]
pub struct Ground {
    pub color: F3,
    pub n: F3,
    pub gloss: f32,
}
/// Holz mit Fasern entlang x: Farbe und Höhe.
fn wood(x: f32, y: f32, wide: f32, seed: u32) -> (F3, f32) {
    let r = |k: u32| rnd(seed as i32, k as i32, 77);
    let x = x + r(1) * 9000.0;
    // Schnitt durch einen Stamm: Jahresringe um eine Achse, die sich der Oberfläche nähert und wieder entfernt.
    let heart = (r(2) - 0.5) * wide * 1.6;
    let deep = 16.0 + 46.0 * noise(x / 900.0, 3.0, seed) + 14.0 * fbm(x / 260.0, y / 90.0, 2, seed + 5);
    let v = y - heart + 7.0 * fbm(x / 420.0, y / 70.0, 2, seed + 9);
    let mut ring = (v * v + deep * deep).sqrt();
    // Äste drücken die Ringe zur Seite.
    let (mut knot, cell) = (0.0f32, (x / 700.0).floor());
    if rnd(cell as i32, seed as i32, 31) < 0.28 {
        let (cx, cy) = ((cell + 0.2 + 0.6 * rnd(cell as i32, seed as i32, 32)) * 700.0, (rnd(cell as i32, seed as i32, 33) - 0.5) * wide * 0.7);
        let size = 5.0 + 6.0 * rnd(cell as i32, seed as i32, 34);
        let (dx, dy) = ((x - cx) / 1.5, y - cy + 1.5 * fbm(x / 9.0, y / 9.0, 2, seed + 3));
        let q = (dx * dx + dy * dy).sqrt();
        ring += 30.0 * (-q / (size * 1.7)).exp();
        knot = 1.0 - step(size * 0.75, size * 1.05, q);
        ring += knot * q * 2.2;
    }
    let gap = 3.4 + 2.6 * r(4);
    let q = ring / gap + 0.35 * fbm(ring / 23.0, 1.0, 2, seed + 11);
    let f = q.rem_euclid(1.0);
    // Frühholz wird langsam dunkler, das Spätholz hört scharf auf.
    let late = f.powf(2.6) * (1.0 - step(0.93, 1.0, f)) * (0.55 + 0.45 * rnd(q.floor() as i32, seed as i32, 41));
    let fiber = fbm(x / 95.0, y / 0.9, 3, seed + 13);
    let pore = step(0.62, 0.8, noise(x / 11.0, y / 0.42, seed + 17)) * (0.35 + 0.65 * (1.0 - f));
    let cloud = fbm(x / 340.0, y / 55.0, 3, seed + 19);
    let k = (0.62 * late + 0.10 * fiber + 0.09 * cloud + 0.10).clamp(0.0, 1.0);
    let c = mix([0.30, 0.165, 0.072], [0.125, 0.056, 0.021], k);
    let c = mix(c, [0.045, 0.019, 0.009], (knot * 0.75).min(1.0));
    let tone = 0.84 + 0.3 * r(6);
    let warm = 0.95 + 0.1 * r(7);
    let shade = tone * (1.0 - 0.34 * pore);
    ([c[0] * shade * warm, c[1] * shade, c[2] * shade / warm], 0.05 * fiber - 0.12 * pore - 0.06 * late)
}
impl Place {
    /// Farbe, Höhe und Glanz an einer Stelle.
    fn look(self, x: f32, y: f32) -> (F3, f32, f32) {
        match self {
            Place::Meadow => {
                let k = 0.8 + 0.3 * fbm(x / 60.0, y / 60.0, 3, 1);
                (k3([0.035, 0.032, 0.014], k), 0.0, 0.05)
            }
            Place::Concrete => {
                let (big, mid) = (fbm(x / 1100.0, y / 1100.0, 4, 1), fbm(x / 150.0, y / 150.0, 4, 11));
                let (fine, sand) = (fbm(x / 9.0, y / 9.0, 3, 21), noise(x / 0.9, y / 0.9, 31) - 0.5);
                let mut t = 0.205 + 0.05 * big + 0.03 * mid + 0.018 * fine + 0.032 * sand;
                let mut h = 0.12 * fine + 0.10 * sand;
                // Luftporen in verschiedenen Größen.
                for (cell, most, odds, seed) in [(26.0f32, 1.7f32, 0.5f32, 41), (9.0, 0.6, 0.55, 51)] {
                    let (i, j) = ((x / cell).floor(), (y / cell).floor());
                    let r = |k: u32| rnd(i as i32, j as i32, seed + k);
                    if r(0) < odds {
                        let (cx, cy) = ((i + 0.2 + 0.6 * r(1)) * cell, (j + 0.2 + 0.6 * r(2)) * cell);
                        let (size, q) = (most * (0.3 + 0.7 * r(3) * r(3)), ((x - cx).powi(2) + (y - cy).powi(2)).sqrt());
                        let k = 1.0 - step(size * 0.6, size, q + 0.15 * size * fine);
                        t *= 1.0 - 0.6 * k;
                        h -= 0.5 * size * k;
                    }
                }
                // Haarrisse, nur hier und da.
                let line = (fbm(x / 800.0, y / 800.0, 5, 61)).abs();
                let crack = (1.0 - step(0.0008, 0.0024, line)) * step(0.05, 0.35, fbm(x / 1500.0, y / 1500.0, 2, 71));
                t *= 1.0 - 0.6 * crack;
                // Geschnittene Fugen im großen Raster.
                let edge = |v: f32| { let q = (v / 2400.0 + 0.37).rem_euclid(1.0) * 2400.0; q.min(2400.0 - q) };
                let slot = 1.0 - step(1.6, 2.6, edge(x).min(edge(y)));
                t *= 1.0 - 0.8 * slot;
                h -= slot * 3.0 + crack * 0.4;
                (k3([1.0, 0.975, 0.93], t.max(0.02)), h, 0.42 + 0.12 * big)
            }
            Place::Planks => {
                const W: f32 = 145.0;
                let i = (y / W).floor();
                let v = y - (i + 0.5) * W;
                let long = 1900.0;
                let x0 = x + rnd(i as i32, 5, 91) * long;
                let j = (x0 / long).floor();
                let u = x0 - (j + 0.5) * long;
                let (c, h) = wood(x0, v, W, hash(i as i32, j as i32, 92) & 0xffff);
                // Gefaste Kanten und dunkle Fugen.
                let e = (W / 2.0 - v.abs()).min(long / 2.0 - u.abs());
                let slot = 1.0 - step(0.9, 1.7, e);
                let bevel = -1.3 * (1.0 - (e / 3.6).min(1.0));
                let dust = 1.0 - 0.25 * (1.0 - step(1.0, 9.0, e));
                (k3(c, (1.0 - 0.9 * slot) * dust), h + bevel - slot * 3.0, 0.42)
            }
            Place::Table => {
                const W: f32 = 82.0;
                let i = (y / W).floor();
                let v = y - (i + 0.5) * W;
                let (c, h) = wood(x, v, W, hash(i as i32, 0, 93) & 0xffff);
                // Verleimte Lamellen: Die Fuge ist nur eine feine Linie.
                let e = W / 2.0 - v.abs();
                (k3(c, 1.1 * (1.0 - 0.35 * (1.0 - step(0.15, 0.45, e)))), h * 0.6, 0.56)
            }
            Place::Marble => {
                let warp = [fbm(x / 420.0, y / 420.0, 4, 1), fbm(x / 420.0, y / 420.0, 4, 7)];
                // Adern laufen schräg durch den Stein; das Rauschen verbiegt sie und lässt sie an- und abschwellen.
                let vein = |s: f32, a: f32, bend: f32, seed: u32| {
                    let q = (x * a.cos() + y * a.sin()) / s + bend * fbm(x / (s * 1.3) + warp[0] * 0.3, y / (s * 1.3) + warp[1] * 0.3, 5, seed);
                    ((q.rem_euclid(1.0) - 0.5).abs() * 2.0, step(-0.45, 0.6, fbm(x / (s * 1.1), y / (s * 1.1), 3, seed + 9)))
                };
                let line = |(q, much): (f32, f32), w: f32| much * (1.0 - step(0.0, w * (0.35 + much), q));
                let (a, b, c) = (vein(330.0, 0.95, 0.75, 21), vein(150.0, 0.6, 0.9, 31), vein(210.0, 2.1, 0.8, 37));
                let k = 0.62 * line(a, 0.05) + 0.34 * line(a, 0.4) + 0.30 * line(b, 0.05) + 0.12 * line(b, 0.3) + 0.22 * line(c, 0.035);
                let cloud = 0.045 * fbm(x / 190.0, y / 190.0, 4, 41) + 0.012 * fbm(x / 3.0, y / 3.0, 2, 51);
                let c = mix([0.50, 0.49, 0.47], [0.115, 0.12, 0.13], k.min(0.9));
                (c.map(|v| (v + cloud).clamp(0.05, 0.9)), 0.0, 0.93)
            }
        }
    }
    fn ground(self, x: f32, y: f32) -> Ground {
        let (color, h, gloss) = self.look(x, y);
        let n = if self == Place::Marble || self == Place::Meadow {
            [0.0, 0.0, 1.0]
        } else {
            const E: f32 = 0.35;
            u3([(h - self.look(x + E, y).1) / E, (h - self.look(x, y + E).1) / E, 1.0])
        };
        Ground { color: color.map(|c| c.clamp(0.004, 0.92)), n, gloss: gloss.clamp(0.0, 1.0) }
    }
    /// Platte statt endlosem Boden: halbe Länge, halbe Breite, Dicke.
    fn slab(self) -> Option<F3> {
        match self {
            Place::Table => Some([850.0, 450.0, 32.0]),
            Place::Marble => Some([700.0, 420.0, 30.0]),
            _ => None,
        }
    }
}

// ---- Gras ----

/// Kachel aus echten Halmen; sie wiederholt sich gedreht und gespiegelt.
const TILE: f32 = 170.0;
const TALL: f32 = 46.0;
struct Lawn {
    tree: Raw,
    /// Farbe am Fuß und an der Spitze je Halm.
    color: Vec<F3>,
}
const BITS: usize = 5;
fn lawn() -> &'static Lawn {
    static KEPT: OnceLock<Lawn> = OnceLock::new();
    KEPT.get_or_init(|| {
        let n = 2600;
        let (mut tris, mut color) = (vec![], vec![]);
        for i in 0..n {
            let r = |k: u32| rnd(i, k as i32, 5);
            let (x, y) = (r(0) * TILE, r(1) * TILE);
            let clump = noise(x / 45.0, y / 45.0, 3);
            let high = TALL * (0.38 + 0.62 * r(2)) * (0.72 + 0.28 * clump);
            let wide = 1.3 + 1.3 * r(3);
            let a = r(4) * std::f32::consts::TAU;
            let (c, s) = (a.cos(), a.sin());
            // Halme neigen sich, je länger, desto mehr, und biegen sich zur Spitze hin.
            let lean = high * (0.12 + 0.75 * r(5) * r(5));
            let twist = (r(6) - 0.5) * 1.2;
            let at = |t: f32| -> (F3, F3) {
                let out = lean * t * t;
                let up = high * (t - 0.18 * t * t * (lean / high));
                let w = wide * 0.5 * (1.0 - t).powf(0.6) * (0.75 + 0.5 * t);
                let q = a + std::f32::consts::FRAC_PI_2 + twist * t;
                ([x + c * out, y + s * out, up], [q.cos() * w, q.sin() * w, 0.0])
            };
            let edge = |t: f32| { let (p, w) = at(t); ([p[0] - w[0], p[1] - w[1], p[2]], [p[0] + w[0], p[1] + w[1], p[2]]) };
            let (mut l, mut rr) = edge(0.0);
            for t in [0.4, 0.75] {
                let (a, b) = edge(t);
                tris.push([l, rr, b]);
                tris.push([l, b, a]);
                (l, rr) = (a, b);
            }
            tris.push([l, rr, at(1.0).0]);
            // Sattes Grün, einzelne Halme gelblich oder trocken.
            let g = mix([0.085, 0.19, 0.028], [0.19, 0.32, 0.055], r(7));
            let g = if r(8) < 0.07 { [0.40, 0.33, 0.14] } else { mix(g, [0.27, 0.33, 0.06], 0.5 * r(9) * r(9)) };
            color.push(g);
        }
        Lawn { tree: Raw::new(tris), color }
    })
}

// ---- Ferne ----

const FAR: [usize; 2] = [1536, 768];
type Far = Arc<Vec<F3>>;
/// Rundumblick zur Kulisse, je nach Unschärfe weichgezeichnet. Die letzten bleiben gemerkt.
fn far(place: Place, haze: f32) -> Far {
    static KEPT: Mutex<Vec<((Place, u32), Far)>> = Mutex::new(vec![]);
    let key = (place, (haze.clamp(0.0, 1.0) * 100.0) as u32);
    if let Some(f) = KEPT.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|f| f.0 == key) {
        return f.1.clone();
    }
    let [w, h] = FAR;
    let px: Vec<F3> = (0..w * h)
        .into_par_iter()
        .map(|i| {
            let (a, e) = (((i % w) as f32 + 0.5) / w as f32 * 360.0, 90.0 - ((i / w) as f32 + 0.5) / h as f32 * 180.0);
            match place {
                Place::Meadow => country(a, e),
                Place::Concrete => hall(a, e),
                // So gedreht, dass Pflanze und Fenster hinter der üblichen Ansicht liegen.
                _ => room((a + 48.0) % 360.0, e),
            }
        })
        .collect();
    // Zweimal: der kleine Durchgang nimmt das Korn des großen.
    let r = haze.clamp(0.0, 1.0).powf(1.3) * 7.0;
    let soft = Arc::new(blur(blur(px, w, h, r), w, h, r * 0.22));
    let mut k = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if k.len() > 7 {
        k.remove(0);
    }
    k.push((key, soft.clone()));
    soft
}
/// Weichzeichner mit kreisrunder Blende, `r` in Grad. Zum Pol hin wird waagrecht breiter gemischt.
fn blur(px: Vec<F3>, w: usize, h: usize, r: f32) -> Vec<F3> {
    let r = r / 180.0 * h as f32;
    if r < 0.6 {
        return px;
    }
    const N: usize = 150;
    (0..w * h)
        .into_par_iter()
        .map(|i| {
            let (x, y) = ((i % w) as f32, (i / w) as f32);
            let mut s = [0.0; 3];
            // Je Bildpunkt anders gedreht, damit keine Ringe entstehen.
            let off = rnd((i % w) as i32, (i / w) as i32, 1) * std::f32::consts::TAU;
            for k in 0..N {
                let (q, a) = (r * ((k as f32 + 0.5) / N as f32).sqrt(), k as f32 * 2.399_963 + off);
                let v = (y + q * a.sin()).clamp(0.0, h as f32 - 1.0);
                let wide = ((v + 0.5) / h as f32 * std::f32::consts::PI).sin().max(0.06);
                let u = (x + q * a.cos() / wide).rem_euclid(w as f32);
                let p = px[v as usize * w + (u as usize).min(w - 1)];
                (0..3).for_each(|c| s[c] += p[c]);
            }
            s.map(|v| v / N as f32)
        })
        .collect::<Vec<F3>>()
}
/// Himmel mit Wolken über Hügeln und Bäumen. Winkel in Grad: ringsum und über dem Horizont.
fn country(a: f32, e: f32) -> F3 {
    // Ringsum ohne Naht: Rauschen auf einem Kreis abtasten.
    let (s, c) = a.to_radians().sin_cos();
    let ring = |k: f32, n: u32, seed: u32| fbm(c * k + 50.0, s * k + 50.0, n, seed);
    let hill = 1.6 + 1.5 * ring(1.4, 3, 1);
    let wood = 2.2 + 1.8 * ring(2.2, 2, 3) + 1.1 * ring(16.0, 4, 5) + 0.5 * ring(70.0, 3, 7);
    if e < wood.max(hill) {
        if e < 0.0 {
            return k3([0.10, 0.17, 0.035], 0.9 + 0.3 * ring(60.0, 3, 9));
        }
        if e < wood {
            // Laub: oben im Licht, unten im Schatten.
            let leaf = fbm(c * 120.0 + e * 7.0, s * 120.0 + e * 9.0, 4, 11);
            let lit = (e / wood.max(0.3)).clamp(0.0, 1.0);
            return k3(mix([0.022, 0.045, 0.016], [0.10, 0.16, 0.045], lit), (1.0 + 0.8 * leaf).max(0.2));
        }
        return mix([0.16, 0.24, 0.12], [0.34, 0.44, 0.46], 0.55);
    }
    let up = (e / 90.0).clamp(0.0, 1.0);
    let sky = mix([0.72, 0.84, 0.98], [0.16, 0.34, 0.75], up.powf(0.55));
    // Wolken liegen auf einer flachen Decke, zum Horizont hin rücken sie zusammen.
    let d = 1.0 / (e.to_radians().sin() + 0.12);
    let (x, y) = (c * e.to_radians().cos() * d, s * e.to_radians().cos() * d);
    let q = fbm(x * 0.9 + 7.0, y * 0.9 + 3.0, 6, 13);
    let k = step(0.02, 0.5, q) * step(2.0, 14.0, e);
    let edge = step(0.0, 0.5, fbm(x * 0.9 + 7.15, y * 0.9 + 3.1, 6, 13));
    mix(sky, mix([1.12, 1.1, 1.08], [0.66, 0.70, 0.78], edge * 0.6), k * 0.92)
}
/// Nähert sich ein Winkel einem anderen? Abstand in Grad, mit Vorzeichen.
fn near(a: f32, b: f32) -> f32 {
    (a - b + 540.0).rem_euclid(360.0) - 180.0
}
/// Lichtdurchflutete Halle mit Betonwänden, Stützen und hohen Fenstern.
fn hall(a: f32, e: f32) -> F3 {
    let wall = [0.40, 0.395, 0.385];
    if e < -9.0 {
        return k3([0.30, 0.295, 0.285], 1.0 + 0.1 * fbm(a / 9.0, e / 5.0, 2, 1));
    }
    let bay = a.rem_euclid(30.0);
    let lum = 0.85 + 0.12 * fbm(a / 14.0, e / 14.0, 3, 5) + 0.0045 * e;
    if e > 34.0 {
        // Decke mit Trägern.
        let beam = (a.rem_euclid(15.0) - 7.5).abs() < 1.2;
        return if beam { [0.16, 0.16, 0.165] } else { [0.42, 0.42, 0.42] };
    }
    if bay < 5.0 {
        return k3(wall, lum * (0.55 + 0.09 * bay));
    }
    let glass = (8.0..27.0).contains(&bay) && (3.0..27.0).contains(&e);
    if glass {
        let bar = ((bay - 8.0).rem_euclid(4.75) < 0.4) || ((e - 3.0).rem_euclid(6.0) < 0.4);
        return if bar { [0.10, 0.10, 0.105] } else { k3([1.75, 1.9, 2.05], 0.85 + 0.25 * noise(a / 11.0, e / 8.0, 9)) };
    }
    k3(wall, lum)
}
/// Wohnraum mit Fenster, Vorhang, Regal, Pflanze, Bild, Sofa und Lampe.
fn room(a: f32, e: f32) -> F3 {
    if e < -14.0 {
        // Dielenboden mit Teppich.
        let rug = near(a, 200.0).abs() < 60.0 && e > -48.0;
        let board = 0.85 + 0.25 * rnd((a / 6.0).floor() as i32, 0, 3);
        return if rug { k3([0.42, 0.38, 0.33], 1.0 + 0.1 * fbm(a / 2.0, e / 2.0, 2, 1)) } else { k3([0.27, 0.155, 0.08], board) };
    }
    if e > 52.0 {
        return [0.78, 0.765, 0.74];
    }
    let wall = k3([0.64, 0.60, 0.545], 0.92 + 0.05 * fbm(a / 25.0, e / 25.0, 2, 5) + 0.002 * e);
    let hit = |c: f32, w: f32, lo: f32, hi: f32| near(a, c).abs() < w && (lo..hi).contains(&e);
    // Lampe mit Schein.
    for c in [18.0, 246.0] {
        let (x, y) = (near(a, c), e - 21.0);
        if y.abs() < 5.0 && x.abs() < 5.5 - 0.35 * y {
            return [1.9, 1.45, 0.92];
        }
        if x.abs() < 0.35 && (-14.0..16.0).contains(&e) {
            return [0.05, 0.045, 0.04];
        }
    }
    // Fenster auf zwei Seiten, davor Vorhänge.
    for c in [300.0, 118.0] {
        let x = near(a, c);
        if (18.0..26.0).contains(&x.abs()) && (-12.0..40.0).contains(&e) {
            return k3([0.80, 0.77, 0.72], 0.88 + 0.22 * (x * 4.2).sin());
        }
        if x.abs() < 18.0 && (-4.0..37.0).contains(&e) {
            if x.abs() < 0.6 || (x.abs() - 17.6).abs() < 0.6 || (e - 24.0).abs() < 0.5 || !(-3.0..36.0).contains(&e) {
                return [0.72, 0.71, 0.69];
            }
            // Draußen ist es viel heller, die Farben verblassen im Licht.
            return k3(mix(country(a * 2.0, (e + 3.5) * 0.5), [0.78, 0.82, 0.84], 0.38), 1.75);
        }
    }
    // Pflanze: viele Blätter um einen Topf.
    for c in [84.0, 268.0] {
        let x = near(a, c);
        if x.abs() < 3.6 && (-14.0..-5.0).contains(&e) {
            return [0.62, 0.58, 0.54];
        }
        let q = (x / 10.0).powi(2) + ((e - 7.0) / 13.0).powi(2);
        if q < 1.0 && fbm(x / 2.6, e / 2.6, 3, 21) > q * 1.1 - 0.62 {
            return k3([0.055, 0.12, 0.035], 1.0 + 0.9 * fbm(x / 1.4, e / 1.4, 2, 23));
        }
    }
    // Regal mit Büchern.
    if hit(52.0, 17.0, -14.0, 34.0) {
        let (x, y) = (near(a, 52.0) + 17.0, e + 14.0);
        let (row, up) = ((y / 9.6).floor(), y.rem_euclid(9.6));
        if up < 0.8 || !(0.7..33.3).contains(&x) {
            return [0.33, 0.205, 0.11];
        }
        let i = (x / 1.15).floor() as i32;
        let r = |k: u32| rnd(i, row as i32, 30 + k);
        if up < 5.2 + 2.4 * r(0) && r(1) > 0.16 {
            let list: [F3; 7] = [[0.35, 0.07, 0.05], [0.06, 0.13, 0.25], [0.62, 0.57, 0.48], [0.08, 0.2, 0.15], [0.55, 0.34, 0.09], [0.12, 0.11, 0.11], [0.42, 0.43, 0.44]];
            return k3(list[(r(2) * 7.0) as usize % 7], 0.75 + 0.4 * r(3));
        }
        return [0.13, 0.085, 0.05];
    }
    // Sofa mit Kissen und ein Bild darüber.
    if hit(196.0, 34.0, -14.0, 4.0) {
        let x = near(a, 196.0);
        for (c, col) in [(-20.0, [0.62, 0.30, 0.10]), (17.0, [0.60, 0.56, 0.48])] {
            if (x - c as f32).abs() < 5.5 && (-6.5..3.0).contains(&e) {
                return col;
            }
        }
        return k3([0.17, 0.20, 0.23], if e < -6.0 { 0.75 } else { 1.0 + 0.06 * (x * 0.3).sin() });
    }
    if hit(196.0, 15.0, 13.0, 33.0) {
        if !hit(196.0, 14.2, 13.8, 32.2) {
            return [0.06, 0.055, 0.05];
        }
        let q = fbm(near(a, 196.0) / 9.0, e / 7.0, 3, 41);
        return mix([0.68, 0.60, 0.48], [0.12, 0.25, 0.32], step(-0.2, 0.4, q));
    }
    // Kommode gegenüber.
    if hit(338.0, 13.0, -14.0, 1.0) {
        return k3([0.38, 0.235, 0.125], if (near(a, 338.0).rem_euclid(8.7) < 0.4) || (e + 6.5).abs() < 0.3 { 0.4 } else { 1.0 });
    }
    wall
}

// ---- Aufgebaut ----

/// Eine Kulisse, wie sie zum Modell steht. Punkte zählen von der Mitte des Modells aus.
pub struct Set {
    place: Place,
    /// Szene je natürlichem Millimeter.
    k: f32,
    turn: [f32; 2],
    /// Höhe des Bodens und Mitte des Modells darauf.
    z: f32,
    mid: [f32; 2],
    far: Far,
    /// Unschärfe des Horizonts als Sinus.
    soft: f32,
    /// Unterseite des Modells als Höhenkarte, damit keine Halme hindurch wachsen.
    lid: Vec<f32>,
    box_: [f32; 4],
}
pub struct Seen {
    pub t: f32,
    pub n: F3,
    pub flat: F3,
    pub color: F3,
    pub gloss: f32,
}
const LID: usize = 160;
impl Set {
    /// `b` sind die Maße des Modells, `tris` seine Dreiecke, beides von `mid` aus gezählt.
    pub fn new(s: &Scene, b: &Bounds, tris: &[[F3; 3]]) -> Option<Set> {
        let place = s.place?;
        let size = b.size().map(|v| v as f32);
        let long = size[0].hypot(size[1]).max(size[2]).max(1e-3);
        // Kleine Teile stehen vor einer kleineren Kulisse, sonst wäre nur ein Astloch zu sehen.
        let mut k = (long / 160.0).clamp(0.12, 1.0);
        if let Some(t) = place.slab() {
            k = k.max(long / (t[1] * 1.5));
        }
        let k = k * s.scale.clamp(0.1, 10.0);
        let low = b.min[2] as f32;
        let mut set = Set { place, k, turn: { let (a, c) = s.turn.to_radians().sin_cos(); [a, c] }, z: low, mid: [((b.min[0] + b.max[0]) / 2.0) as f32, ((b.min[1] + b.max[1]) / 2.0) as f32], far: far(place, s.haze), soft: s.haze.clamp(0.0, 1.0).powf(1.3) * 0.05, lid: vec![], box_: [0.0; 4] };
        if place == Place::Meadow {
            // Das Modell liegt auf den Halmen und drückt sie ein Stück nieder.
            set.z = low - TALL * 0.42 * k;
            let (x, y) = (b.min[0] as f32, b.min[1] as f32);
            set.box_ = [x, y, (size[0] / LID as f32).max(1e-6), (size[1] / LID as f32).max(1e-6)];
            set.lid = vec![f32::INFINITY; LID * LID];
            for t in tris {
                set.cover(t);
            }
        }
        Some(set)
    }
    fn cover(&mut self, t: &[F3; 3]) {
        let [x0, y0, w, h] = self.box_;
        let q = t.map(|p| [(p[0] - x0) / w, (p[1] - y0) / h, p[2]]);
        let span = |k: usize| { let v = q.map(|p| p[k]); let a = v.iter().copied().fold(f32::INFINITY, f32::min); let b = v.iter().copied().fold(f32::NEG_INFINITY, f32::max); (a.floor().max(0.0) as usize, (b.ceil().max(0.0) as usize).min(LID)) };
        let ((a, b), (c, d)) = (span(0), span(1));
        let area = (q[1][0] - q[0][0]) * (q[2][1] - q[0][1]) - (q[2][0] - q[0][0]) * (q[1][1] - q[0][1]);
        if area.abs() < 1e-6 {
            return;
        }
        for j in c..d {
            for i in a..b {
                let p = [i as f32 + 0.5, j as f32 + 0.5];
                let e = |m: usize, n: usize| ((q[n][0] - q[m][0]) * (p[1] - q[m][1]) - (q[n][1] - q[m][1]) * (p[0] - q[m][0])) / area;
                let (u, v, s) = (e(1, 2), e(2, 0), e(0, 1));
                // Etwas über den Rand hinaus, damit schmale Flächen keine Lücken lassen.
                if u > -0.05 && v > -0.05 && s > -0.05 {
                    let z = u * q[0][2] + v * q[1][2] + s * q[2][2];
                    let l = &mut self.lid[j * LID + i];
                    *l = l.min(z);
                }
            }
        }
    }
    /// Steckt ein Punkt im Modell oder darüber?
    fn covered(&self, p: F3) -> bool {
        let [x, y, w, h] = self.box_;
        let (i, j) = ((p[0] - x) / w, (p[1] - y) / h);
        i >= 0.0 && j >= 0.0 && i < LID as f32 && j < LID as f32 && p[2] > self.lid[j as usize * LID + i as usize]
    }
    /// In die Lage der Kulisse und zurück.
    fn spun(&self, d: F3, back: f32) -> F3 {
        let [s, c] = [self.turn[0] * back, self.turn[1]];
        [d[0] * c + d[1] * s, d[1] * c - d[0] * s, d[2]]
    }
    /// Farbe der Ferne.
    pub fn far(&self, d: F3) -> F3 {
        let d = self.spun(d, 1.0);
        let [w, h] = FAR;
        let x = (d[1].atan2(d[0]) / std::f32::consts::TAU).rem_euclid(1.0) * w as f32 - 0.5;
        let y = (0.5 - d[2].clamp(-1.0, 1.0).asin() / std::f32::consts::PI) * h as f32 - 0.5;
        let (fx, fy) = (x.floor(), y.floor());
        let get = |i: f32, j: f32| self.far[(j.max(0.0) as usize).min(h - 1) * w + (i as i32).rem_euclid(w as i32) as usize];
        let (u, v) = (x - fx, y - fy);
        mix(mix(get(fx, fy), get(fx + 1.0, fy), u), mix(get(fx, fy + 1.0), get(fx + 1.0, fy + 1.0), u), v)
    }
    /// Erster Treffer auf Boden, Platte oder Gras bis zur Strecke `most`. Für gestreutes Licht genügt es grob, ohne einzelne Halme.
    pub fn hit(&self, o: F3, d: F3, most: f32, fine: bool) -> Option<Seen> {
        // Alles Weitere in natürlichen Millimetern um die Mitte des Modells.
        let k = 1.0 / self.k;
        let (p, d) = (self.spun([(o[0] - self.mid[0]) * k, (o[1] - self.mid[1]) * k, (o[2] - self.z) * k], 1.0), self.spun(d, 1.0));
        let most = most * k;
        let give = |t: f32, g: Ground, flat: F3| Some(Seen { t: t * self.k, n: self.spun(g.n, -1.0), flat: self.spun(flat, -1.0), color: g.color, gloss: g.gloss });
        const UP: F3 = [0.0, 0.0, 1.0];
        // Der Horizont ist so unscharf wie die Ferne: Jeder Strahl sieht ihn ein wenig anders.
        let edge = || { let b = d.map(f32::to_bits); self.soft * rnd((b[0] ^ b[2].rotate_left(9)) as i32, b[1] as i32, 3) };
        if let Some([a, b, h]) = self.place.slab() {
            return self.board(p, d, most, [a, b, h]).and_then(|(t, n)| {
                let q = [p[0] + d[0] * t, p[1] + d[1] * t, p[2] + d[2] * t];
                if n[2] > 0.5 {
                    return give(t, self.place.ground(q[0], q[1]), UP);
                }
                // Seiten: dasselbe Material, nach unten weitergeführt.
                let g = if n[0].abs() > 0.5 { self.place.ground(q[0] + q[2] * 0.4, q[1]) } else { self.place.ground(q[0], q[1] + q[2]) };
                give(t, Ground { n, ..g }, n)
            });
        }
        if d[2] <= 0.0 && fine && -d[2] < edge() {
            return None;
        }
        if self.place == Place::Meadow {
            return self.grass(o, p, d, most, fine).and_then(|(t, g, flat)| give(t, g, flat));
        }
        if d[2] > -1e-6 {
            return None;
        }
        let t = -p[2] / d[2];
        // Weit draußen geht der Boden in der Ferne auf.
        (t > 1e-3 && t < most && t < 60_000.0).then(|| give(t, self.place.ground(p[0] + d[0] * t, p[1] + d[1] * t), UP)).flatten()
    }
    /// Steht die Kulisse einem Schattenstrahl im Weg?
    pub fn blocks(&self, o: F3, d: F3, most: f32, fine: bool) -> bool {
        match (self.place, self.place.slab()) {
            (Place::Meadow, _) => self.hit(o, d, most, fine).is_some(),
            (_, None) => d[2] < -1e-6 && o[2] > self.z && (self.z - o[2]) / d[2] < most,
            (_, Some(s)) => {
                let k = 1.0 / self.k;
                let p = self.spun([(o[0] - self.mid[0]) * k, (o[1] - self.mid[1]) * k, (o[2] - self.z) * k], 1.0);
                self.board(p, self.spun(d, 1.0), most * k, s).is_some()
            }
        }
    }
    fn board(&self, p: F3, d: F3, most: f32, s: F3) -> Option<(f32, F3)> {
        let (lo, hi) = ([-s[0], -s[1], -s[2]], [s[0], s[1], 0.0]);
        let (mut near, mut out, mut n) = (f32::NEG_INFINITY, f32::INFINITY, [0.0; 3]);
        for i in 0..3 {
            let v = if d[i].abs() < 1e-9 { 1e-9 } else { d[i] };
            let (a, b) = ((lo[i] - p[i]) / v, (hi[i] - p[i]) / v);
            if a.min(b) > near {
                near = a.min(b);
                n = std::array::from_fn(|j| if i == j { -v.signum() } else { 0.0 });
            }
            out = out.min(a.max(b));
        }
        (near < out && near > 1e-3 && near < most).then_some((near, n))
    }
    fn grass(&self, o: F3, p: F3, d: F3, most: f32, fine: bool) -> Option<(f32, Ground, F3)> {
        const REACH: f32 = 7000.0;
        // Strecke in der Schicht der Halme.
        let cut = |z: f32| if d[2].abs() < 1e-7 { if p[2] > z { f32::INFINITY } else { 0.0 } } else { (z - p[2]) / d[2] };
        let (a, b) = (cut(TALL), cut(0.0));
        let (from, to) = if d[2] < 0.0 { (a.max(0.0), b) } else { (0.0, if p[2] > TALL { -1.0 } else { a }) };
        if to < from || from > most {
            return None;
        }
        if from > REACH || !fine {
            let t = cut(if p[2] > TALL * 0.75 { TALL * 0.75 } else { 0.0 });
            if d[2] >= 0.0 || t < 1e-3 || t > most || t > 90_000.0 {
                return None;
            }
            // In der Ferne genügt die mittlere Farbe der Halme.
            let (x, y) = (p[0] + d[0] * t, p[1] + d[1] * t);
            let c = k3([0.105, 0.185, 0.032], 1.0 + 0.35 * fbm(x / 900.0, y / 900.0, 4, 61) + 0.25 * fbm(x / 70.0, y / 70.0, 2, 63));
            // Flach gesehen zeigen sich die Halme von der Seite, darum neigt sich die Fläche zum Betrachter.
            return Some((t, Ground { color: c, n: u3([-d[0], -d[1], 0.9]), gloss: 0.1 }, [0.0, 0.0, 1.0]));
        }
        let l = lawn();
        let end = to.min(most).min(from + 60.0 * TILE);
        let (mut i, mut j) = (((p[0] + d[0] * from) / TILE).floor(), ((p[1] + d[1] * from) / TILE).floor());
        let mut t0 = from;
        for _ in 0..90 {
            let side = |c: f32, v: f32, q: f32| if v > 1e-9 { ((c + 1.0) * TILE - q) / v } else if v < -1e-9 { (c * TILE - q) / v } else { f32::INFINITY };
            let (tx, ty) = (side(i, d[0], p[0]), side(j, d[1], p[1]));
            let t1 = tx.min(ty).min(end);
            // Jede Kachel anders gedreht, damit sich nichts sichtbar wiederholt.
            let r = hash(i as i32, j as i32, 71);
            let turn = |v: [f32; 2]| { let v = if r & 4 > 0 { [-v[0], v[1]] } else { v }; match r & 3 { 0 => v, 1 => [-v[1], v[0]], 2 => [-v[0], -v[1]], _ => [v[1], -v[0]] } };
            let back = |v: [f32; 2]| { let v = match r & 3 { 0 => v, 1 => [v[1], -v[0]], 2 => [-v[0], -v[1]], _ => [-v[1], v[0]] }; if r & 4 > 0 { [-v[0], v[1]] } else { v } };
            let c = turn([p[0] - (i + 0.5) * TILE, p[1] - (j + 0.5) * TILE]);
            let v = turn([d[0], d[1]]);
            let (q, v) = ([c[0] + TILE / 2.0, c[1] + TILE / 2.0, p[2]], [v[0], v[1], d[2]]);
            let mut s = t0;
            for _ in 0..6 {
                let at: F3 = std::array::from_fn(|k| q[k] + v[k] * s);
                let Some((t, id, n)) = l.tree.hit(at, v, t1 - s) else { break };
                let t = s + t;
                let u = self.spun(d, -1.0);
                if self.covered(std::array::from_fn(|k| o[k] + u[k] * t * self.k)) {
                    s = t + 0.05;
                    continue;
                }
                let n2 = back([n[0], n[1]]);
                let n = [n2[0], n2[1], n[2]];
                let n = if d3(n, d) > 0.0 { k3(n, -1.0) } else { n };
                let high = ((p[2] + d[2] * t) / TALL).clamp(0.0, 1.0);
                // Halme lassen Licht durch: Die Normale neigt sich zum Himmel, unten wird es dunkler.
                let soft = u3([n[0] * 0.6, n[1] * 0.6, n[2].abs() * 0.6 + 0.55]);
                let soft = if d3(soft, d) < -0.02 { soft } else { n };
                let patch = 1.0 + 0.28 * fbm((p[0] + d[0] * t) / 600.0, (p[1] + d[1] * t) / 600.0, 3, 73);
                let color = k3(l.color[id as usize / BITS], (0.3 + 1.0 * high) * patch);
                return Some((t, Ground { color, n: soft, gloss: 0.35 }, n));
            }
            if t1 >= end {
                break;
            }
            if tx < ty { i += d[0].signum() } else { j += d[1].signum() }
            t0 = t1;
        }
        (d[2] < 0.0 && b < most).then(|| (b, self.place.ground(p[0] + d[0] * b, p[1] + d[1] * b), [0.0, 0.0, 1.0]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::make::{Prim, primitive};
    use crate::math::Frame;
    use crate::skin::Finish;
    use crate::trace::{Part, Shot, render};
    use crate::view::{Camera, Item};

    fn part(prim: Prim, size: [f64; 3], color: [f32; 3], finish: Finish) -> Part {
        let s = primitive(prim, size, &Frame::XY, 1).unwrap();
        Part { item: Item::new(Arc::new(s), color), finish }
    }
    #[test]
    fn every_place_carries_the_model_and_its_shadow() {
        let show = std::env::var_os("PIXELFLOP_SHOTS");
        let (w, h, rays) = if show.is_some() { (960, 640, 48) } else { (72, 48, 12) };
        let parts = [part(Prim::Box, [60.0, 40.0, 30.0], [0.85, 0.3, 0.08], Finish { gloss: 0.6, metal: false, clear: 0.0 })];
        let mut cam = Camera::default();
        cam.fit(&parts[0].item.solid.bounds(), 1.5);
        cam.span *= 2.2;
        let mut seen: Vec<Vec<u8>> = vec![];
        for (place, pitch) in Place::ALL.into_iter().flat_map(|p| [(p, 0.32), (p, 0.1)]) {
            cam.pitch = pitch;
            let shot = Shot { w, h, rays, scene: Scene { place: Some(place), ..Default::default() }, env: if place == Place::Meadow { crate::trace::Env::Sky } else { Default::default() }, ..Default::default() };
            let start = std::time::Instant::now();
            let px = render(&parts, &cam, &shot, &|_| true).unwrap();
            if let Some(d) = &show {
                eprintln!("{place:?} {:?}", start.elapsed());
                let rgb: Vec<u8> = px.chunks_exact(4).flat_map(|c| [c[0], c[1], c[2]]).collect();
                std::fs::write(std::path::Path::new(d).join(format!("kulisse-{place:?}-{}.ppm", (pitch * 100.0) as i32)), [format!("P6 {w} {h} 255\n").into_bytes(), rgb].concat()).unwrap();
            }
            assert!(px.chunks_exact(4).all(|c| c[3] == 255), "{place:?} deckt alles");
            assert!(!seen.contains(&px));
            seen.push(px);
        }
    }
}
