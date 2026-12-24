//! Freies Verformen: Formgitter mit Pins und perspektivisches Verkrümmen über Flächen.

use crate::buffer::{IRect, PixelBuf};
use crate::document::size_ok;
use crate::transform::{map, rect_to_quad, invert, mul};
use rayon::prelude::*;

pub type Pt = [f32; 2];

/// Zeichnet `src` über ein Netz aus `nx`×`ny` Feldern; `grid` nennt die Zielpunkte zeilenweise.
pub fn render_grid(src: &PixelBuf, nx: usize, ny: usize, grid: &[Pt]) -> (PixelBuf, i32, i32) {
    let (w, h) = (src.w as f32, src.h as f32);
    let empty = (PixelBuf::default(), 0, 0);
    if src.w == 0 || src.h == 0 || grid.len() != (nx + 1) * (ny + 1) || grid.iter().flatten().any(|v| !v.is_finite()) {
        return empty;
    }
    // Doppelt so fein rechnen und danach halbieren, das glättet die Ränder.
    let lo = grid.iter().fold([f32::MAX; 2], |a, p| [a[0].min(p[0]), a[1].min(p[1])]);
    let hi = grid.iter().fold([f32::MIN; 2], |a, p| [a[0].max(p[0]), a[1].max(p[1])]);
    let r = IRect::new(lo[0].floor() as i32 - 1, lo[1].floor() as i32 - 1, hi[0].ceil() as i32 + 1, hi[1].ceil() as i32 + 1);
    // Bei sehr großen Bildern reicht die einfache Auflösung.
    let f: usize = if r.w() as i64 * r.h() as i64 > 6_000_000 { 1 } else { 2 };
    let fine = f as f32;
    let (bw, bh) = (r.w().max(0) as usize * f, r.h().max(0) as usize * f);
    if r.is_empty() || !size_ok(r.w() as u32, r.h() as u32) || !size_ok(bw as u32, bh as u32) {
        return empty;
    }
    // Zu jedem feinen Punkt die Stelle im Ausgangsbild.
    let local: Vec<Pt> = grid.iter().map(|p| [(p[0] - r.x0 as f32) * fine, (p[1] - r.y0 as f32) * fine]).collect();
    let none = [f32::NAN; 2];
    let mut at = vec![none; bw * bh];
    const BAND: usize = 64;
    let n = nx + 1;
    at.par_chunks_mut(bw * BAND).enumerate().for_each(|(b, rows)| {
        let (y0, y1) = (b * BAND, b * BAND + rows.len() / bw);
        for j in 0..ny {
            for i in 0..nx {
                let ids = [j * n + i, j * n + i + 1, (j + 1) * n + i + 1, (j + 1) * n + i];
                let uv = |k: usize| [(k % n) as f32 / nx as f32 * w, (k / n) as f32 / ny as f32 * h];
                for t in [[0, 1, 2], [0, 2, 3]] {
                    let q = t.map(|k| local[ids[k]]);
                    let c = t.map(|k| uv(ids[k]));
                    let area = (q[1][0] - q[0][0]) * (q[2][1] - q[0][1]) - (q[2][0] - q[0][0]) * (q[1][1] - q[0][1]);
                    if area.abs() < 1e-9 {
                        continue;
                    }
                    let min = |i: usize| q.iter().fold(f32::MAX, |a, p| a.min(p[i]));
                    let max = |i: usize| q.iter().fold(f32::MIN, |a, p| a.max(p[i]));
                    if max(1) < y0 as f32 - 1.0 || min(1) > y1 as f32 + 1.0 {
                        continue;
                    }
                    let ys = (min(1) - 0.5).floor().max(y0 as f32) as usize..=((max(1) + 0.5) as usize).min(y1 - 1);
                    let xs = (min(0) - 0.5).floor().max(0.0) as usize..=((max(0) + 0.5) as usize).min(bw - 1);
                    for y in ys {
                        for x in xs.clone() {
                            let p = [x as f32 + 0.5, y as f32 + 0.5];
                            let e = |a: Pt, b: Pt| ((b[0] - a[0]) * (p[1] - a[1]) - (p[0] - a[0]) * (b[1] - a[1])) / area;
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

/// Eine Stecknadel im Formgitter: wo sie steckt und wohin sie gezogen wurde.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pin {
    pub from: Pt,
    pub to: Pt,
}
/// Bewegt einen Punkt mit den Pins, dabei bleiben Formen in der Nähe möglichst starr.
pub fn puppet(pins: &[Pin], p: Pt) -> Pt {
    match pins {
        [] => return p,
        [a] => return [p[0] + a.to[0] - a.from[0], p[1] + a.to[1] - a.from[1]],
        _ => {}
    }
    let mut w = Vec::with_capacity(pins.len());
    for a in pins {
        let d = (a.from[0] - p[0]).powi(2) + (a.from[1] - p[1]).powi(2);
        if d < 1e-4 {
            return a.to;
        }
        w.push(1.0 / (d * d.sqrt()));
    }
    let s: f32 = w.iter().sum();
    let mean = |f: &dyn Fn(&Pin) -> Pt| pins.iter().zip(&w).fold([0f32; 2], |m, (a, w)| [m[0] + f(a)[0] * w / s, m[1] + f(a)[1] * w / s]);
    let (c, q) = (mean(&|a| a.from), mean(&|a| a.to));
    // Beste Drehung um den gewichteten Schwerpunkt, ohne Größenänderung.
    let (mut a, mut b) = (0f32, 0f32);
    for (i, w) in pins.iter().zip(&w) {
        let (u, v) = ([i.from[0] - c[0], i.from[1] - c[1]], [i.to[0] - q[0], i.to[1] - q[1]]);
        a += w * (u[0] * v[0] + u[1] * v[1]);
        b += w * (u[0] * v[1] - u[1] * v[0]);
    }
    let n = a.hypot(b);
    if n < 1e-12 {
        return [p[0] - c[0] + q[0], p[1] - c[1] + q[1]];
    }
    let (cos, sin) = (a / n, b / n);
    let u = [p[0] - c[0], p[1] - c[1]];
    [q[0] + u[0] * cos - u[1] * sin, q[1] + u[0] * sin + u[1] * cos]
}

/// Zusammenhängende Vierecke auf gemeinsamen Punkten.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Planes {
    pub from: Vec<Pt>,
    pub to: Vec<Pt>,
    /// Ecken im Uhrzeigersinn, beginnend oben links.
    pub quads: Vec<[usize; 4]>,
}
impl Planes {
    pub fn one(q: [Pt; 4]) -> Self {
        Self { from: q.to_vec(), to: q.to_vec(), quads: vec![[0, 1, 2, 3]] }
    }
    /// Baut rechts an die letzte Fläche eine weitere an.
    pub fn add(&mut self) {
        let Some(q) = self.quads.last().copied() else { return };
        for v in [&mut self.from, &mut self.to] {
            let ext = |a: Pt, b: Pt| [b[0] + (b[0] - a[0]) * 0.6, b[1] + (b[1] - a[1]) * 0.6];
            let (a, b) = (ext(v[q[0]], v[q[1]]), ext(v[q[3]], v[q[2]]));
            v.extend([a, b]);
        }
        let n = self.from.len();
        self.quads.push([q[1], n - 2, n - 1, q[2]]);
    }
    /// Richtet annähernd senkrechte oder waagerechte Kanten genau aus.
    pub fn straighten(&mut self, vertical: bool) {
        let i = usize::from(!vertical);
        let mut done: Vec<Vec<usize>> = vec![];
        for q in &self.quads {
            for [a, b] in [[q[0], q[1]], [q[1], q[2]], [q[2], q[3]], [q[3], q[0]]] {
                let d = [(self.to[a][0] - self.to[b][0]).abs(), (self.to[a][1] - self.to[b][1]).abs()];
                if d[i] < d[1 - i] {
                    match done.iter_mut().find(|v| v.contains(&a) || v.contains(&b)) {
                        Some(v) => v.extend([a, b]),
                        None => done.push(vec![a, b]),
                    }
                }
            }
        }
        for mut v in done {
            v.sort_unstable();
            v.dedup();
            let m = v.iter().map(|k| self.to[*k][i]).sum::<f32>() / v.len() as f32;
            v.iter().for_each(|k| self.to[*k][i] = m);
        }
    }
    /// Neue Lage beliebig vieler Punkte. Außerhalb der Flächen wirken die nächsten Flächen gemeinsam.
    pub fn place(&self, pts: &[Pt]) -> Vec<Pt> {
        let list: Vec<_> = self
            .quads
            .iter()
            .filter_map(|q| {
                let (a, b) = (q.map(|i| self.from[i]), q.map(|i| self.to[i]));
                Some((a, mul(&rect_to_quad(1.0, 1.0, &b), &invert(&rect_to_quad(1.0, 1.0, &a))?)))
            })
            .collect();
        pts.par_iter()
            .map(|p| {
                let (mut s, mut o) = (0.0, [0f32; 2]);
                for (q, h) in &list {
                    let d = outside(q, *p);
                    let m = map(h, *p);
                    if d <= 0.0 {
                        return m;
                    }
                    let w = 1.0 / d.powi(2).max(1e-6);
                    (s, o) = (s + w, [o[0] + m[0] * w, o[1] + m[1] * w]);
                }
                if s > 0.0 { [o[0] / s, o[1] / s] } else { *p }
            })
            .collect()
    }
}
/// Abstand eines Punkts von einem Viereck, innen null.
fn outside(q: &[Pt; 4], p: Pt) -> f32 {
    let (mut best, mut pos, mut neg) = (f32::MAX, false, false);
    for i in 0..4 {
        let (a, b) = (q[i], q[(i + 1) % 4]);
        let (d, e) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
        let c = d[0] * e[1] - d[1] * e[0];
        (pos, neg) = (pos | (c > 1e-3), neg | (c < -1e-3));
        let t = ((d[0] * e[0] + d[1] * e[1]) / (d[0] * d[0] + d[1] * d[1]).max(1e-9)).clamp(0.0, 1.0);
        best = best.min((e[0] - d[0] * t).hypot(e[1] - d[1] * t));
    }
    if pos && neg { best } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pins_hold_and_pull() {
        let pins = [Pin { from: [0.0, 0.0], to: [0.0, 0.0] }, Pin { from: [100.0, 0.0], to: [100.0, 50.0] }];
        assert_eq!(puppet(&pins, [0.0, 0.0]), [0.0, 0.0]);
        assert_eq!(puppet(&pins, [100.0, 0.0]), [100.0, 50.0]);
        // Gleiche Bewegung aller Pins verschiebt alles.
        let both = pins.map(|p| Pin { from: p.from, to: [p.from[0] + 7.0, p.from[1] - 3.0] });
        let q = puppet(&both, [40.0, 80.0]);
        assert!((q[0] - 47.0).abs() < 1e-3 && (q[1] - 77.0).abs() < 1e-3);
    }
    #[test]
    fn planes_follow_their_corners() {
        let mut p = Planes::one([[10.0, 10.0], [50.0, 12.0], [48.0, 60.0], [12.0, 58.0]]);
        p.add();
        assert_eq!((p.quads.len(), p.from.len()), (2, 6));
        assert!(p.place(&[[20.0, 20.0], [200.0, 5.0]]).iter().zip([[20.0, 20.0], [200.0, 5.0]]).all(|(a, b)| (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01));
        p.straighten(true);
        assert_eq!(p.to[1][0], p.to[2][0]);
        let q = p.place(&[p.from[1]])[0];
        assert!((q[0] - p.to[1][0]).abs() < 0.01);
    }
    #[test]
    fn a_flat_grid_keeps_the_image() {
        let b = PixelBuf::filled(40, 30, [9, 99, 199, 255]);
        let g: Vec<Pt> = (0..=6).flat_map(|j| (0..=8).map(move |i| [i as f32 * 5.0 + 3.0, j as f32 * 5.0])).collect();
        let (o, x, y) = render_grid(&b, 8, 6, &g);
        assert_eq!((o.get(3 - x + 20, 15 - y), o.get(0, 0)), ([9, 99, 199, 255], [0; 4]));
    }
}
