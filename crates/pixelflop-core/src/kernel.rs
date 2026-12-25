//! Rechenkerne, die viele Bildpunkte je Pixel lesen. Sie laufen auf der Grafikkarte, wenn das Programm eine
//! anmeldet und sie dafür taugt, sonst auf dem Prozessor. Beide Wege rechnen dieselbe Formel.

use crate::buffer::{IRect, PixelBuf, lumaf};
use crate::filters::{per_px, q};
use std::sync::{Arc, RwLock};

/// Linie, entlang der gemittelt wird; `t` läuft von -0,5 bis 0,5.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Path {
    Line { d: [f32; 2] },
    Spin { c: [f32; 2], a: f32 },
    Zoom { c: [f32; 2], a: f32 },
    /// Gekrümmte Linie: Länge, Krümmung, Winkel.
    Bend { len: f32, bend: f32, a: f32 },
}
impl Path {
    #[inline]
    pub fn at(&self, x: f32, y: f32, t: f32) -> (f32, f32) {
        match *self {
            Path::Line { d } => (x + d[0] * t, y + d[1] * t),
            Path::Spin { c, a } => {
                let (s, k) = (a * t).sin_cos();
                let (u, v) = (x - c[0], y - c[1]);
                (c[0] + u * k - v * s, c[1] + u * s + v * k)
            }
            Path::Zoom { c, a } => {
                let k = 1.0 + a * t;
                (c[0] + (x - c[0]) * k, c[1] + (y - c[1]) * k)
            }
            Path::Bend { len, bend, a } => {
                let (s, c) = (a + bend * t * 3.0).sin_cos();
                (x + c * len * t, y - s * len * t)
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Kernel<'a> {
    /// Mittel aus `n` Proben entlang eines Pfads.
    Streak { n: usize, path: Path },
    /// Mittel über feste Nachbarn. `boost` lässt helle Stellen stärker zählen.
    Points { pts: &'a [[i32; 2]], boost: f32 },
    /// Glättet Flächen und lässt Kanten stehen.
    Bilateral { r: i32, th: f32 },
    /// Mittel des ruhigsten von vier Vierteln ringsum: malerisch.
    Quadrants { r: i32 },
}
impl Kernel<'_> {
    /// Gelesene Punkte je Pixel.
    pub fn cost(&self) -> u64 {
        match self {
            Kernel::Streak { n, .. } => *n as u64 * 4,
            Kernel::Points { pts, .. } => pts.len() as u64,
            Kernel::Bilateral { r, .. } => (2 * (*r / (*r / 7).max(1)) as u64 + 1).pow(2),
            Kernel::Quadrants { r } => 4 * (*r as u64 + 1).pow(2),
        }
    }
    /// So viele Zeilen darüber und darunter werden gebraucht, `None` heißt das ganze Bild.
    pub fn reach(&self) -> Option<i32> {
        Some(match self {
            Kernel::Streak { path: Path::Line { d }, .. } => (d[1].abs() / 2.0).ceil() as i32 + 2,
            Kernel::Streak { path: Path::Bend { len, .. }, .. } => (len.abs() / 2.0).ceil() as i32 + 2,
            Kernel::Streak { .. } => return None,
            Kernel::Points { pts, .. } => pts.iter().map(|p| p[1].abs()).max().unwrap_or(0),
            Kernel::Bilateral { r, .. } | Kernel::Quadrants { r } => *r,
        })
    }
}

/// Runder Pinselabdruck für die Grafikkarte.
#[derive(Clone, Copy, Debug)]
pub struct Dab {
    pub c: [f32; 2],
    pub r: f32,
    /// Sinus und Kosinus der Drehung
    pub turn: [f32; 2],
    pub round: f32,
    pub hard: f32,
    pub flow: f32,
}

/// Etwas, das Rechenkerne schneller ausführt. `None` heißt: Es geht hier nicht oder lohnt sich nicht.
pub trait Engine: Send + Sync {
    fn filter(&self, b: &PixelBuf, k: &Kernel) -> Option<PixelBuf>;
    /// Trägt Abdrücke der Reihe nach in die Deckung eines Bereichs ein (Zeilen hintereinander).
    fn dabs(&self, cover: &mut [f32], area: IRect, dabs: &[Dab]) -> Option<()>;
}
static ENGINE: RwLock<Option<Arc<dyn Engine>>> = RwLock::new(None);
/// Meldet eine Grafikkarte an oder wieder ab.
pub fn use_engine(e: Option<Arc<dyn Engine>>) {
    if let Ok(mut g) = ENGINE.write() {
        *g = e;
    }
}
pub(crate) fn engine() -> Option<Arc<dyn Engine>> {
    ENGINE.read().ok()?.clone()
}

pub(crate) fn run(b: &PixelBuf, k: &Kernel) -> PixelBuf {
    if let Some(o) = engine().and_then(|e| e.filter(b, k)) {
        return o;
    }
    on_cpu(b, k)
}

/// Der Weg über den Prozessor.
pub fn on_cpu(b: &PixelBuf, k: &Kernel) -> PixelBuf {
    match *k {
        Kernel::Streak { n, path } => per_px(b, |x, y| {
            let mut s = [0f32; 4];
            for i in 0..n {
                let t = if n == 1 { 0.0 } else { i as f32 / (n - 1) as f32 - 0.5 };
                let (sx, sy) = path.at(x as f32 + 0.5, y as f32 + 0.5, t);
                let c = b.sample(sx, sy, true);
                for k in 0..3 {
                    s[k] += c[k] * c[3];
                }
                s[3] += c[3];
            }
            if s[3] <= 0.0 {
                return [0.0; 4];
            }
            [q(s[0] / s[3]), q(s[1] / s[3]), q(s[2] / s[3]), q(s[3] / n as f32)]
        }),
        Kernel::Points { pts, boost } => per_px(b, |x, y| {
            let (mut s, mut k, mut al) = ([0f32; 3], 0f32, 0f32);
            for [dx, dy] in pts {
                let p = b.px_clamped(x + dx, y + dy);
                let wt = if boost > 0.0 { (1.0 + boost * (lumaf(p) / 255.0).powi(6)) * p[3] } else { p[3] };
                for i in 0..3 {
                    s[i] += p[i] * wt;
                }
                k += wt;
                al += p[3];
            }
            if k <= 0.0 { [0.0; 4] } else { [q(s[0] / k), q(s[1] / k), q(s[2] / k), q(al / pts.len() as f32)] }
        }),
        Kernel::Bilateral { r, th } => {
            let step = (r / 7).max(1);
            let [s2, t2] = widths(r, th);
            per_px(b, |x, y| {
                let c = b.px(x, y);
                if c[3] == 0.0 {
                    return c;
                }
                let (mut s, mut n) = ([0f32; 3], 0f32);
                let mut dy = -r;
                while dy <= r {
                    let mut dx = -r;
                    while dx <= r {
                        let p = b.px_clamped(x + dx, y + dy);
                        let d = (0..3).map(|i| (p[i] - c[i]).powi(2)).sum::<f32>() / 3.0;
                        let w = (-((dx * dx + dy * dy) as f32) / s2 - d / t2).exp() * p[3];
                        for i in 0..3 {
                            s[i] += p[i] * w;
                        }
                        n += w;
                        dx += step;
                    }
                    dy += step;
                }
                if n <= 0.0 { c } else { [q(s[0] / n), q(s[1] / n), q(s[2] / n), c[3]] }
            })
        }
        Kernel::Quadrants { r } => per_px(b, |x, y| {
            // Um die Mitte gerechnet bleibt die Streuung genau. Fast gleiche Viertel entscheidet die Reihenfolge, nicht der Rundungsfehler.
            let mid = lumaf(b.px_clamped(x, y));
            let mut best = (f32::MAX, [0f32; 3]);
            for (sx, sy) in [(-1, -1), (1, -1), (-1, 1), (1, 1)] {
                let (mut s, mut s2, mut n) = ([0f32; 3], 0f32, 0f32);
                let mut m = 0f32;
                for j in 0..=r {
                    for i in 0..=r {
                        let p = b.px_clamped(x + i * sx, y + j * sy);
                        let l = lumaf(p) - mid;
                        (0..3).for_each(|k| s[k] += p[k]);
                        m += l;
                        s2 += l * l;
                        n += 1.0;
                    }
                }
                let var = s2 / n - (m / n).powi(2);
                if var < best.0 * 0.9999 - 0.002 {
                    best = (var, s.map(|v| v / n));
                }
            }
            [q(best.1[0]), q(best.1[1]), q(best.1[2]), b.px(x, y)[3]]
        }),
    }
}
/// Breiten der beiden Glocken im bilateralen Filter: Abstand und Farbunterschied.
pub fn widths(r: i32, th: f32) -> [f32; 2] {
    [2.0 * (r as f32 / 2.0).powi(2).max(0.5), 2.0 * (th / 2.0).powi(2).max(1.0)]
}
