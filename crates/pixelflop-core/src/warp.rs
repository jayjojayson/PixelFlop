//! Verkrümmen: ein Netz aus 4×4 Punkten biegt ein Bild, dazwischen verläuft es als glatte Fläche.

use crate::buffer::{IRect, PixelBuf};
use crate::document::size_ok;
use crate::transform::{Homography, map};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

/// Punkte zeilenweise, in Anteilen der Bildbreite und -höhe.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Warp {
    pub pts: [[f32; 2]; 16],
}
impl Default for Warp {
    fn default() -> Self {
        Self { pts: std::array::from_fn(|i| [(i % 4) as f32 / 3.0, (i / 4) as f32 / 3.0]) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bend {
    Arc,
    Arch,
    Bulge,
    Flag,
    Wave,
    Fish,
    Rise,
    Inflate,
    Squeeze,
    Twist,
}
impl Bend {
    pub const ALL: [Bend; 10] = [Bend::Arc, Bend::Arch, Bend::Bulge, Bend::Flag, Bend::Wave, Bend::Fish, Bend::Rise, Bend::Inflate, Bend::Squeeze, Bend::Twist];
    pub fn name(self, de: bool) -> &'static str {
        let (d, e) = match self {
            Bend::Arc => ("Bogen", "Arc"),
            Bend::Arch => ("Torbogen", "Arch"),
            Bend::Bulge => ("Wölbung", "Bulge"),
            Bend::Flag => ("Flagge", "Flag"),
            Bend::Wave => ("Welle", "Wave"),
            Bend::Fish => ("Fisch", "Fish"),
            Bend::Rise => ("Ansteigend", "Rise"),
            Bend::Inflate => ("Aufblasen", "Inflate"),
            Bend::Squeeze => ("Stauchen", "Squeeze"),
            Bend::Twist => ("Drehen", "Twist"),
        };
        if de { d } else { e }
    }
}

fn weights(t: f32) -> [f32; 4] {
    let u = 1.0 - t;
    [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t]
}

impl Warp {
    pub fn is_flat(&self) -> bool {
        self.pts.iter().zip(Warp::default().pts).all(|(a, b)| (a[0] - b[0]).abs() < 1e-5 && (a[1] - b[1]).abs() < 1e-5)
    }
    /// Stelle der Fläche für `u`,`v` von 0 bis 1.
    pub fn at(&self, u: f32, v: f32) -> [f32; 2] {
        let (a, b) = (weights(u), weights(v));
        let mut o = [0.0; 2];
        for (j, b) in b.iter().enumerate() {
            for (i, a) in a.iter().enumerate() {
                let p = self.pts[j * 4 + i];
                o[0] += p[0] * a * b;
                o[1] += p[1] * a * b;
            }
        }
        o
    }
    /// Fertige Verkrümmung mit Stärke `k` von -1 bis 1. `aspect` ist Breite durch Höhe.
    pub fn bend(b: Bend, k: f32, aspect: f32) -> Self {
        let mut w = Self::default();
        for p in &mut w.pts {
            let (u, v) = (p[0] * 2.0 - 1.0, p[1] * 2.0 - 1.0);
            let (s, hill) = ((u * std::f32::consts::PI).sin(), 1.0 - u * u);
            match b {
                Bend::Arc => {
                    // Auf einen Kreisbogen legen; oben breiter als unten.
                    let a = u * k * std::f32::consts::FRAC_PI_2;
                    if k.abs() > 1e-3 {
                        let r = aspect / (k * std::f32::consts::PI);
                        let q = r + 0.5 - p[1];
                        *p = [0.5 + a.sin() * q / aspect, 0.5 + r - a.cos() * q];
                    }
                }
                Bend::Arch => p[1] -= hill * k * 0.6,
                Bend::Bulge => p[1] += v * hill * k * 0.6,
                Bend::Flag => p[1] -= s * k * 0.7,
                Bend::Wave => p[1] -= s * k * 0.7 * (1.0 - v * v).max(0.0) * 1.6,
                Bend::Fish => p[1] += v * (if u < 0.33 { hill } else { -u }) * k * 0.45,
                Bend::Rise => p[1] -= (u * 1.5).clamp(-1.0, 1.0) * k * 0.4,
                Bend::Inflate => *p = [p[0] + u * (1.0 - v * v) * k * 0.4, p[1] + v * hill * k * 0.4],
                Bend::Squeeze => *p = [p[0] - u * (1.0 - v * v) * k * 0.4, p[1] + v * hill * k * 0.4],
                Bend::Twist => {
                    let a = k * 1.6 * (1.0 - (u * u + v * v) / 2.0).max(0.0) * 1.6;
                    let (x, y) = (u * aspect, v);
                    *p = [0.5 + (x * a.cos() - y * a.sin()) / aspect / 2.0, 0.5 + (x * a.sin() + y * a.cos()) / 2.0];
                }
            }
        }
        w
    }
    /// Zieht einen Punkt und bei Ecken seine Nachbarn mit.
    pub fn drag(&mut self, i: usize, d: [f32; 2]) {
        let mut go = vec![i];
        let (x, y) = (i % 4, i / 4);
        if (x == 0 || x == 3) && (y == 0 || y == 3) {
            let (nx, ny) = (if x == 0 { 1 } else { 2 }, if y == 0 { 1 } else { 2 });
            go.extend([y * 4 + nx, ny * 4 + x, ny * 4 + nx]);
        }
        for i in go {
            self.pts[i][0] += d[0];
            self.pts[i][1] += d[1];
        }
    }

    /// Zeichnet `src` verkrümmt. `place` bildet Bildkoordinaten von `src` in das Dokument ab.
    pub fn render(&self, src: &PixelBuf, place: &Homography) -> (PixelBuf, i32, i32) {
        const N: usize = 40;
        let (w, h) = (src.w as f32, src.h as f32);
        let empty = (PixelBuf::default(), 0, 0);
        if src.w == 0 || src.h == 0 {
            return empty;
        }
        // Doppelt so fein rechnen und danach halbieren, das glättet die Ränder.
        const F: f32 = 2.0;
        let grid: Vec<[f32; 2]> = (0..=N)
            .flat_map(|j| (0..=N).map(move |i| (i, j)))
            .map(|(i, j)| {
                let q = self.at(i as f32 / N as f32, j as f32 / N as f32);
                map(place, [q[0] * w, q[1] * h])
            })
            .collect();
        if grid.iter().flatten().any(|v| !v.is_finite()) {
            return empty;
        }
        let lo = grid.iter().fold([f32::MAX; 2], |a, p| [a[0].min(p[0]), a[1].min(p[1])]);
        let hi = grid.iter().fold([f32::MIN; 2], |a, p| [a[0].max(p[0]), a[1].max(p[1])]);
        let r = IRect::new(lo[0].floor() as i32 - 1, lo[1].floor() as i32 - 1, hi[0].ceil() as i32 + 1, hi[1].ceil() as i32 + 1);
        let (bw, bh) = (r.w() as usize * F as usize, r.h() as usize * F as usize);
        if r.is_empty() || !size_ok(r.w() as u32, r.h() as u32) || !size_ok(bw as u32, bh as u32) {
            return empty;
        }
        // Zu jedem feinen Punkt die Stelle im Ausgangsbild.
        let local: Vec<[f32; 2]> = grid.iter().map(|p| [(p[0] - r.x0 as f32) * F, (p[1] - r.y0 as f32) * F]).collect();
        let none = [f32::NAN; 2];
        let mut at = vec![none; bw * bh];
        const BAND: usize = 64;
        at.par_chunks_mut(bw * BAND).enumerate().for_each(|(b, rows)| {
            let (y0, y1) = (b * BAND, b * BAND + rows.len() / bw);
            for j in 0..N {
                for i in 0..N {
                    let ids = [j * (N + 1) + i, j * (N + 1) + i + 1, (j + 1) * (N + 1) + i + 1, (j + 1) * (N + 1) + i];
                    let uv = |k: usize| [(k % (N + 1)) as f32 / N as f32 * w, (k / (N + 1)) as f32 / N as f32 * h];
                    for t in [[0, 1, 2], [0, 2, 3]] {
                        let q = t.map(|k| local[ids[k]]);
                        let c = t.map(|k| uv(ids[k]));
                        let area = (q[1][0] - q[0][0]) * (q[2][1] - q[0][1]) - (q[2][0] - q[0][0]) * (q[1][1] - q[0][1]);
                        if area.abs() < 1e-9 {
                            continue;
                        }
                        let min = |i: usize| q.iter().fold(f32::MAX, |a, p| a.min(p[i]));
                        let max = |i: usize| q.iter().fold(f32::MIN, |a, p| a.max(p[i]));
                        let ys = (min(1) - 0.5).floor().max(y0 as f32) as usize..=((max(1) + 0.5) as usize).min(y1 - 1);
                        let xs = (min(0) - 0.5).floor().max(0.0) as usize..=((max(0) + 0.5) as usize).min(bw - 1);
                        for y in ys {
                            for x in xs.clone() {
                                let p = [x as f32 + 0.5, y as f32 + 0.5];
                                let e = |a: [f32; 2], b: [f32; 2]| ((b[0] - a[0]) * (p[1] - a[1]) - (p[0] - a[0]) * (b[1] - a[1])) / area;
                                let k = [e(q[1], q[2]), e(q[2], q[0]), e(q[0], q[1])];
                                if k.iter().all(|v| *v >= -1e-4) {
                                    rows[(y - y0) * bw + x] = [0, 1].map(|i| k[0] * c[0][i] + k[1] * c[1][i] + k[2] * c[2][i]);
                                }
                            }
                        }
                    }
                }
            }
        });
        // Beim starken Verkleinern vorher herunterrechnen, sonst flimmert es.
        let scale = ((r.w() as f32 / w).max(r.h() as f32 / h)).max(0.01);
        let small = (scale < 0.6).then(|| crate::transform::resample(src, ((w * scale).ceil() as u32).max(1), ((h * scale).ceil() as u32).max(1), crate::transform::Resample::Bicubic));
        let src = small.as_ref().unwrap_or(src);
        let (kx, ky) = (src.w as f32 / w, src.h as f32 / h);
        let f = F as usize;
        let out = src.each(&|s| {
            let mut o = s.plane_like(r.w() as u32, r.h() as u32);
            o.rows(|y, row| {
                for x in 0..row.len() {
                    let mut c = [0f32; 4];
                    for (a, b) in (0..f).flat_map(|b| (0..f).map(move |a| (a, b))) {
                        let q = at[(y * f + b) * bw + x * f + a];
                        if !q[0].is_nan() {
                            let p = s.sample(q[0] * kx, q[1] * ky, true);
                            for i in 0..3 {
                                c[i] += p[i] * p[3];
                            }
                            c[3] += p[3];
                        }
                    }
                    if c[3] > 0.0 {
                        row.put(x, [c[0] / c[3], c[1] / c[3], c[2] / c[3], c[3] / (f * f) as f32]);
                    }
                }
            });
            o
        });
        (out, r.x0, r.y0)
    }
}
