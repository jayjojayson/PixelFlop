//! Aufnahmen aneinander ausrichten, nahtlos überblenden und Belichtungsreihen zusammenrechnen.

use crate::buffer::{IRect, Mask, PixelBuf, lumaf};
use crate::color::{decode_srgb, encode_srgb};
use crate::document::size_ok;
use crate::filters::{box_blur_planes, rnd};
use crate::selection::distance_to;
use crate::transform::{Homography, Resample, bounds_of, invert, map, mul, rect_quad, resample, warp_quad};
use rayon::prelude::*;

type Pt = [f32; 2];
const ONE: Homography = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];

// ---------------------------------------------------------------- Merkmale

struct Spot {
    at: Pt,
    code: [u64; 4],
}
/// Kantenlänge, bei der gesucht wird.
const SIDE: f32 = 1100.0;

fn gray(p: &PixelBuf, w: u32, h: u32) -> Vec<f32> {
    let mut s = resample(p, w, h, Resample::Bilinear);
    s.set_depth(8);
    (0..(w * h) as usize).map(|i| lumaf(s.at(i * 4)) * s.data[i * 4 + 3] as f32 / 255.0).collect()
}
/// Auffällige Ecken in drei Größen, beschrieben durch Helligkeitsvergleiche.
fn spots(p: &PixelBuf) -> Vec<Spot> {
    let k0 = (SIDE / p.w.max(p.h) as f32).min(1.0);
    let mut out = vec![];
    for level in 0..3 {
        let k = k0 * 0.7f32.powi(level);
        let (w, h) = ((p.w as f32 * k) as usize, (p.h as f32 * k) as usize);
        if w < 60 || h < 60 {
            break;
        }
        let g = gray(p, w as u32, h as u32);
        let mut m = vec![[0f32; 3]; w * h];
        for y in 1..h - 1 {
            for x in 1..w - 1 {
                let i = y * w + x;
                let (dx, dy) = (g[i + 1] - g[i - 1], g[i + w] - g[i - w]);
                m[i] = [dx * dx, dy * dy, dx * dy];
            }
        }
        let mut m: Vec<f32> = m.into_iter().flatten().collect();
        box_blur_planes(&mut m, w, h, 3, 1.5);
        let score: Vec<f32> = m.chunks_exact(3).map(|m| (m[0] * m[1] - m[2] * m[2]) / (m[0] + m[1] + 1.0)).collect();
        let mut soft = g;
        box_blur_planes(&mut soft, w, h, 1, 2.0);
        // Je Feld nur die besten Ecken, damit sie sich über das Bild verteilen.
        const R: usize = 20;
        let cell = (w.max(h) / 26).max(12);
        let mut cells: std::collections::BTreeMap<(usize, usize), Vec<(f32, usize, usize)>> = Default::default();
        for y in R..h - R {
            for x in R..w - R {
                let s = score[y * w + x];
                if s > 6.0 && (y - 2..=y + 2).all(|v| (x - 2..=x + 2).all(|u| score[v * w + u] <= s)) {
                    cells.entry((y / cell, x / cell)).or_default().push((s, x, y));
                }
            }
        }
        for v in cells.values_mut() {
            v.sort_by(|a, b| b.0.total_cmp(&a.0));
            for (_, x, y) in v.iter().take(4) {
                out.push(Spot { at: [(*x as f32 + 0.5) / k, (*y as f32 + 0.5) / k], code: describe(&soft, w, *x, *y) });
            }
        }
    }
    out
}
fn describe(g: &[f32], w: usize, x: usize, y: usize) -> [u64; 4] {
    // Die Richtung zum Helligkeitsschwerpunkt macht die Beschreibung drehfest.
    let (mut mx, mut my) = (0.0, 0.0);
    for v in -9i32..=9 {
        for u in -9i32..=9 {
            if u * u + v * v <= 81 {
                let c = g[(y as i32 + v) as usize * w + (x as i32 + u) as usize];
                (mx, my) = (mx + u as f32 * c, my + v as f32 * c);
            }
        }
    }
    let (s, c) = my.atan2(mx).sin_cos();
    let mut code = [0u64; 4];
    for i in 0..256i32 {
        let p = |k: u32| {
            let (r, a) = (13.0 * rnd(i, 1, k).sqrt(), rnd(i, 2, k) * std::f32::consts::TAU);
            let (u, v) = (r * a.cos(), r * a.sin());
            let (u, v) = (u * c - v * s, u * s + v * c);
            g[(y as f32 + v).round() as usize * w + (x as f32 + u).round() as usize]
        };
        if p(11) < p(23) {
            code[i as usize / 64] |= 1 << (i % 64);
        }
    }
    code
}
/// Paare, die sich gegenseitig am ähnlichsten sind.
fn pairs(a: &[Spot], b: &[Spot]) -> Vec<(Pt, Pt)> {
    let far = |x: &[u64; 4], y: &[u64; 4]| (0..4).map(|i| (x[i] ^ y[i]).count_ones()).sum::<u32>();
    let best = |s: &Spot, v: &[Spot]| {
        let (mut one, mut two) = ((u32::MAX, 0), u32::MAX);
        for (i, t) in v.iter().enumerate() {
            let d = far(&s.code, &t.code);
            if d < one.0 {
                // Dieselbe Stelle in anderer Größe zählt nicht als Konkurrenz.
                if one.0 < u32::MAX && near(v[one.1].at, t.at) > 12.0 {
                    two = one.0;
                }
                one = (d, i);
            } else if d < two && near(v[one.1].at, t.at) > 12.0 {
                two = d;
            }
        }
        (one.0 < 72 && (one.0 as f32) < two as f32 * 0.85).then_some(one.1)
    };
    let back: Vec<Option<usize>> = b.par_iter().map(|s| best(s, a)).collect();
    a.par_iter().enumerate().filter_map(|(i, s)| best(s, b).filter(|j| back[*j] == Some(i)).map(|j| (s.at, b[j].at))).collect()
}
fn near(a: Pt, b: Pt) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

// ---------------------------------------------------------------- Abbildung schätzen

/// Wie frei eine Aufnahme gegen die andere liegen darf.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Freedom {
    Move,
    /// Verschieben, drehen, vergrößern.
    Similar,
    Perspective,
}
fn solve<const N: usize>(mut a: [[f64; N]; N], mut b: [f64; N]) -> Option<[f64; N]> {
    for i in 0..N {
        let p = (i..N).max_by(|x, y| a[*x][i].abs().total_cmp(&a[*y][i].abs()))?;
        if a[p][i].abs() < 1e-10 {
            return None;
        }
        a.swap(i, p);
        b.swap(i, p);
        for r in 0..N {
            if r != i {
                let f = a[r][i] / a[i][i];
                (i..N).for_each(|c| a[r][c] -= f * a[i][c]);
                b[r] -= f * b[i];
            }
        }
    }
    Some(std::array::from_fn(|i| b[i] / a[i][i]))
}
/// Beste Abbildung von `a` nach `b` im Sinne der kleinsten Quadrate.
fn fit(v: &[(Pt, Pt)], how: Freedom) -> Option<Homography> {
    let n = v.len() as f64;
    if v.is_empty() {
        return None;
    }
    let mean = |f: &dyn Fn(&(Pt, Pt)) -> Pt| v.iter().fold([0f64; 2], |m, p| [m[0] + f(p)[0] as f64 / n, m[1] + f(p)[1] as f64 / n]);
    let (ca, cb) = (mean(&|p| p.0), mean(&|p| p.1));
    if how == Freedom::Move {
        return Some([1.0, 0.0, (cb[0] - ca[0]) as f32, 0.0, 1.0, (cb[1] - ca[1]) as f32, 0.0, 0.0, 1.0]);
    }
    let size = v.iter().map(|p| (p.0[0] as f64 - ca[0]).hypot(p.0[1] as f64 - ca[1])).sum::<f64>() / n;
    let s = 1.0 / size.max(1e-6);
    let pts = v.iter().map(|(a, b)| ([(a[0] as f64 - ca[0]) * s, (a[1] as f64 - ca[1]) * s], [(b[0] as f64 - cb[0]) * s, (b[1] as f64 - cb[1]) * s]));
    let h: [f64; 9] = if how == Freedom::Similar {
        let (mut c, mut d, mut q) = (0.0, 0.0, 0.0);
        for (a, b) in pts {
            c += a[0] * b[0] + a[1] * b[1];
            d += a[0] * b[1] - a[1] * b[0];
            q += a[0] * a[0] + a[1] * a[1];
        }
        if q < 1e-9 {
            return None;
        }
        let (c, d) = (c / q, d / q);
        [c, -d, 0.0, d, c, 0.0, 0.0, 0.0, 1.0]
    } else {
        if v.len() < 4 {
            return None;
        }
        let (mut m, mut r) = ([[0f64; 8]; 8], [0f64; 8]);
        for (a, b) in pts {
            for (row, t) in [([a[0], a[1], 1.0, 0.0, 0.0, 0.0, -a[0] * b[0], -a[1] * b[0]], b[0]), ([0.0, 0.0, 0.0, a[0], a[1], 1.0, -a[0] * b[1], -a[1] * b[1]], b[1])] {
                for i in 0..8 {
                    (0..8).for_each(|j| m[i][j] += row[i] * row[j]);
                    r[i] += row[i] * t;
                }
            }
        }
        let x = solve(m, r)?;
        [x[0], x[1], x[2], x[3], x[4], x[5], x[6], x[7], 1.0]
    };
    // Aus den verschobenen und skalierten Punkten zurückrechnen.
    let mm = |a: [f64; 9], b: [f64; 9]| -> [f64; 9] { std::array::from_fn(|i| (0..3).map(|k| a[i / 3 * 3 + k] * b[k * 3 + i % 3]).sum()) };
    let to = [s, 0.0, -ca[0] * s, 0.0, s, -ca[1] * s, 0.0, 0.0, 1.0];
    let back = [1.0 / s, 0.0, cb[0], 0.0, 1.0 / s, cb[1], 0.0, 0.0, 1.0];
    let o = mm(back, mm(h, to));
    (o[8].abs() > 1e-9).then(|| o.map(|v| (v / o[8]) as f32))
}
/// Sucht die Abbildung, der die meisten Paare zustimmen. Gibt auch die Zahl der Zustimmungen zurück.
fn agree(v: &[(Pt, Pt)], how: Freedom, tol: f32) -> Option<(Homography, usize)> {
    let need = match how {
        Freedom::Move => 1,
        Freedom::Similar => 2,
        Freedom::Perspective => 4,
    };
    if v.len() < need.max(4) {
        return None;
    }
    let fits = |h: &Homography| v.iter().filter(|(a, b)| near(map(h, *a), *b) < tol).copied().collect::<Vec<_>>();
    let sane = |h: &Homography| {
        let d = h[0] * h[4] - h[1] * h[3];
        d > 0.05 && d < 20.0
    };
    let best = (0..2500i32)
        .into_par_iter()
        .filter_map(|i| {
            let pick: Vec<_> = (0..need as i32).map(|k| v[((rnd(i, k, 77) * v.len() as f32) as usize).min(v.len() - 1)]).collect();
            let h = fit(&pick, how).filter(|h| sane(h))?;
            Some((v.iter().filter(|(a, b)| near(map(&h, *a), *b) < tol).count(), i, h))
        })
        .max_by_key(|b| (b.0, -b.1))?;
    let mut h = best.2;
    let mut n = best.0;
    for _ in 0..4 {
        let good = fits(&h);
        let Some(f) = fit(&good, how).filter(|h| sane(h)) else { break };
        let m = fits(&f).len();
        if m < n {
            break;
        }
        (h, n) = (f, m);
    }
    // Zufällige Übereinstimmungen reichen nicht.
    (n >= 8 && n as f32 > v.len() as f32 * 0.12 + 3.0).then_some((h, n))
}

/// Findet für jedes Bild die Lage in den Koordinaten eines gemeinsamen Bezugsbilds.
/// Bilder ohne erkennbare Überlappung ergeben `None`. Der zweite Wert nennt das Bezugsbild.
pub fn align(images: &[&PixelBuf], how: Freedom, reference: Option<usize>) -> (Vec<Option<Homography>>, usize) {
    let n = images.len();
    let s: Vec<Vec<Spot>> = images.par_iter().map(|p| spots(p)).collect();
    let mut link: Vec<(usize, usize, Homography, usize)> = vec![];
    for i in 0..n {
        for j in i + 1..n {
            let tol = (images[i].w.max(images[i].h) as f32 / SIDE).max(1.0) * 3.0;
            if let Some((h, c)) = agree(&pairs(&s[i], &s[j]), how, tol) {
                link.push((i, j, h, c));
            }
        }
    }
    let score = |i: usize| link.iter().filter(|l| l.0 == i || l.1 == i).map(|l| l.3).sum::<usize>();
    // Das Bild mit den meisten Verbindungen liegt meist in der Mitte.
    let root = reference.unwrap_or_else(|| (0..n).max_by_key(|i| (score(*i), n - i)).unwrap_or(0));
    let mut at: Vec<Option<Homography>> = vec![None; n];
    if n > 0 {
        at[root] = Some(ONE);
    }
    loop {
        // Immer die sicherste Verbindung zu einem schon liegenden Bild zuerst.
        let next = link.iter().filter(|l| at[l.0].is_some() != at[l.1].is_some()).max_by_key(|l| l.3);
        let Some((i, j, h, _)) = next else { break };
        if let Some(b) = at[*j] {
            at[*i] = Some(mul(&b, h));
        } else if let (Some(a), Some(inv)) = (at[*i], invert(h)) {
            at[*j] = Some(mul(&a, &inv));
        } else {
            break;
        }
    }
    (at.into_iter().map(|h| h.map(|h| h.map(|v| v / h[8]))).collect(), root)
}

// ---------------------------------------------------------------- Überblenden

/// Ein Bild an seinem Platz.
pub struct Placed {
    pub px: PixelBuf,
    pub x: i32,
    pub y: i32,
}
impl Placed {
    pub fn new(p: &PixelBuf, h: &Homography) -> Self {
        let (px, x, y) = warp_quad(p, &rect_quad(p.rect()).map(|q| map(h, q)));
        Self { px, x, y }
    }
    fn rect(&self) -> IRect {
        self.px.rect().translate(self.x, self.y)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prefer {
    /// Nähte in der Mitte der Überlappung.
    Center,
    /// Immer das schärfste Bild, für Reihen mit verschobener Schärfe.
    Sharp,
}

/// Fügt überlappende Bilder ohne sichtbare Naht zusammen. Gibt Bild und linke obere Ecke zurück.
pub fn blend(v: &[Placed], how: Prefer, even: bool) -> Option<(PixelBuf, i32, i32)> {
    let r = v.iter().fold(IRect::EMPTY, |r, p| r.union(&p.rect()));
    if r.is_empty() || !size_ok(r.w() as u32, r.h() as u32) {
        return None;
    }
    let (w, h) = (r.w() as usize, r.h() as usize);
    let gains = if even { gains(v) } else { vec![[1.0; 3]; v.len()] };
    // Wem gehört welches Pixel?
    let mut owner = vec![(0f32, u16::MAX); w * h];
    for (i, p) in v.iter().enumerate() {
        let (pw, ph) = (p.px.w as usize, p.px.h as usize);
        let solid = |k: usize| p.px.data[k * 4 + 3] > 250;
        let mut edge = distance_to(pw, ph, |k| !solid(k));
        edge.par_iter_mut().enumerate().for_each(|(k, d)| {
            let (x, y) = (k % pw, k / pw);
            *d = d.min((x.min(pw - 1 - x)) as f32 + 1.0).min((y.min(ph - 1 - y)) as f32 + 1.0);
            if !solid(k) {
                *d = 0.0;
            }
        });
        if how == Prefer::Sharp {
            let l: Vec<f32> = (0..pw * ph).map(|k| lumaf(p.px.at(k * 4))).collect();
            let mut s = l.clone();
            box_blur_planes(&mut s, pw, ph, 1, 1.2);
            let mut e: Vec<f32> = l.iter().zip(&s).map(|(a, b)| (a - b).abs()).collect();
            box_blur_planes(&mut e, pw, ph, 1, (pw.min(ph) as f32 / 150.0).max(3.0));
            edge.iter_mut().zip(&e).for_each(|(d, e)| if *d > 0.0 { *d = e + 1e-3 });
        }
        let (ox, oy) = ((p.x - r.x0) as usize, (p.y - r.y0) as usize);
        owner.par_chunks_mut(w).skip(oy).zip(edge.par_chunks(pw)).for_each(|(o, e)| {
            for (o, e) in o[ox..].iter_mut().zip(e) {
                if *e > o.0 {
                    *o = (*e, i as u16);
                }
            }
        });
    }
    // Grobe Farben gehen weich ineinander über, feine Einzelheiten kommen nur aus einem Bild.
    let soft = match how {
        Prefer::Center => (w.min(h) as f32 / 24.0).clamp(4.0, 90.0),
        Prefer::Sharp => 6.0,
    };
    let mut acc = vec![[0f32; 4]; w * h];
    let mut low = vec![[0f32; 4]; w * h];
    for (i, p) in v.iter().enumerate() {
        let (pw, ph) = (p.px.w as usize, p.px.h as usize);
        let (ox, oy) = ((p.x - r.x0) as usize, (p.y - r.y0) as usize);
        let mut src = vec![0f32; pw * ph * 4];
        src.par_chunks_mut(4).enumerate().for_each(|(k, o)| {
            let c = p.px.at(k * 4);
            let a = c[3] / 255.0;
            o.copy_from_slice(&[c[0] * gains[i][0] * a, c[1] * gains[i][1] * a, c[2] * gains[i][2] * a, a]);
        });
        let mut base = src.clone();
        box_blur_planes(&mut base, pw, ph, 4, soft);
        let own = |k: usize| owner[(oy + k / pw) * w + ox + k % pw].1 == i as u16;
        let mut fine: Vec<f32> = (0..pw * ph).map(|k| f32::from(u8::from(own(k)))).collect();
        let mut wide = fine.clone();
        box_blur_planes(&mut wide, pw, ph, 1, soft);
        box_blur_planes(&mut fine, pw, ph, 1, 0.8);
        acc.par_chunks_mut(w).zip(low.par_chunks_mut(w)).skip(oy).take(ph).enumerate().for_each(|(y, (acc, low))| {
            for x in 0..pw {
                let k = y * pw + x;
                let (s, b) = (&src[k * 4..k * 4 + 4], &base[k * 4..k * 4 + 4]);
                if s[3] <= 0.0 {
                    continue;
                }
                let (o, l) = (&mut acc[ox + x], &mut low[ox + x]);
                // Außerhalb des Bilds gibt es nichts, was die Unschärfe hätte mitnehmen dürfen.
                let f = fine[k] * s[3];
                (0..3).for_each(|c| o[c] += (s[c] / s[3] - b[c] / b[3].max(1e-4)) * f);
                o[3] += f;
                let f = (wide[k] + 1e-5) * s[3];
                (0..3).for_each(|c| l[c] += b[c] / b[3].max(1e-4) * f);
                l[3] += f;
            }
        });
    }
    let mut out = v[0].px.plane_like(w as u32, h as u32);
    if v.iter().any(|p| p.px.depth() > out.depth()) {
        out.set_depth(v.iter().map(|p| p.px.depth()).max().unwrap_or(8));
    }
    let top = if out.depth() == 32 { f32::MAX } else { 255.0 };
    let alpha = |x: i32, y: i32| v.iter().map(|p| p.px.px(x - p.x, y - p.y)[3]).fold(0.0, f32::max);
    out.rows(|y, row| {
        for x in 0..w {
            let (a, l) = (acc[y * w + x], low[y * w + x]);
            if l[3] > 0.0 {
                let c = [0, 1, 2].map(|c| (l[c] / l[3] + if a[3] > 0.0 { a[c] / a[3] } else { 0.0 }).clamp(0.0, top));
                row.put(x, [c[0], c[1], c[2], alpha(x as i32 + r.x0, y as i32 + r.y0)]);
            }
        }
    });
    Some((out, r.x0, r.y0))
}
/// Helligkeit und Farbe der Bilder angleichen, gemessen an den Überlappungen.
fn gains(v: &[Placed]) -> Vec<[f32; 3]> {
    let n = v.len();
    let mut sum = vec![[0f64; 4]; n * n];
    for i in 0..n {
        for j in i + 1..n {
            let r = v[i].rect().intersect(&v[j].rect());
            let step = ((r.w().max(r.h()) / 200).max(1)) as usize;
            for y in (r.y0..r.y1).step_by(step) {
                for x in (r.x0..r.x1).step_by(step) {
                    let (a, b) = (v[i].px.px(x - v[i].x, y - v[i].y), v[j].px.px(x - v[j].x, y - v[j].y));
                    if a[3] > 250.0 && b[3] > 250.0 && a[..3].iter().chain(&b[..3]).all(|c| *c > 6.0 && *c < 249.0) {
                        for c in 0..3 {
                            sum[i * n + j][c] += a[c] as f64;
                            sum[j * n + i][c] += b[c] as f64;
                        }
                        sum[i * n + j][3] += 1.0;
                        sum[j * n + i][3] += 1.0;
                    }
                }
            }
        }
    }
    let mut g = vec![[1f64; 3]; n];
    for _ in 0..60 {
        for i in 0..n {
            for c in 0..3 {
                // Etwas Zug zur Eins, sonst wandert die Helligkeit über lange Reihen davon.
                let (mut a, mut b) = (0.0, 0.0);
                for j in 0..n {
                    let (s, t) = (sum[i * n + j], sum[j * n + i]);
                    if s[3] > 20.0 {
                        let (m, o) = (s[c] / s[3], t[c] / t[3]);
                        a += m * m;
                        b += m * o * g[j][c];
                        a += m * m * 0.03;
                        b += m * m * 0.03;
                    }
                }
                if a > 0.0 {
                    g[i][c] = (b / a).clamp(0.4, 2.5);
                }
            }
        }
    }
    g.into_iter().map(|g| g.map(|v| v as f32)).collect()
}

/// Größtes Rechteck ohne durchsichtige Stellen.
pub fn full_part(p: &PixelBuf) -> IRect {
    let k = (p.w.max(p.h) as f32 / 700.0).max(1.0);
    let (w, h) = ((p.w as f32 / k) as usize, (p.h as f32 / k) as usize);
    let solid = |x: usize, y: usize| {
        let at = |v: usize, n: u32| (((v as f32 + 0.5) * k) as i32).min(n as i32 - 1);
        p.get(at(x, p.w), at(y, p.h))[3] > 250
    };
    let mut up = vec![0usize; w];
    let mut best = (0, IRect::EMPTY);
    for y in 0..h {
        for (x, u) in up.iter_mut().enumerate() {
            *u = if solid(x, y) { *u + 1 } else { 0 };
        }
        let mut st: Vec<(usize, usize)> = vec![];
        for x in 0..=w {
            let c = up.get(x).copied().unwrap_or(0);
            let mut from = x;
            while let Some((s, t)) = st.last().copied().filter(|l| l.1 > c) {
                st.pop();
                from = s;
                if (x - s) * t > best.0 {
                    let f = |v: usize| (v as f32 * k) as i32;
                    best = ((x - s) * t, IRect::new(f(s) + k as i32, f(y + 1 - t) + k as i32, f(x) - k as i32, f(y + 1) - k as i32));
                }
            }
            st.push((from, c));
        }
    }
    best.1
}

/// Legt ein Bild auf einen Zylinder mit der Brennweite `f` in Pixeln.
fn cylinder(p: &PixelBuf, f: f32) -> PixelBuf {
    let (cx, cy) = (p.w as f32 / 2.0, p.h as f32 / 2.0);
    let w = ((cx / f).atan() * f * 2.0).round().max(1.0) as u32;
    let mut o = p.plane_like(w, p.h);
    o.rows(|y, r| (0..r.len()).for_each(|x| {
        let a = (x as f32 + 0.5 - w as f32 / 2.0) / f;
        r.put(x, p.sample(cx + a.tan() * f, cy + (y as f32 + 0.5 - cy) / a.cos(), false));
    }));
    o
}
/// Schätzt die Brennweite aus der Verzerrung zwischen zwei gedrehten Aufnahmen.
fn focal(h: &Homography, w: f32, hh: f32) -> Option<f32> {
    // Abbildung um die Bildmitte.
    let c = [1.0, 0.0, w / 2.0, 0.0, 1.0, hh / 2.0, 0.0, 0.0, 1.0];
    let i = [1.0, 0.0, -w / 2.0, 0.0, 1.0, -hh / 2.0, 0.0, 0.0, 1.0];
    let m = mul(&i, &mul(h, &c)).map(|v| v as f64);
    let d1 = m[6] * m[7];
    let d2 = (m[7] - m[6]) * (m[7] + m[6]);
    let v1 = -(m[0] * m[1] + m[3] * m[4]) / d1;
    let v2 = (m[0] * m[0] + m[3] * m[3] - m[1] * m[1] - m[4] * m[4]) / d2;
    let v = if d1.abs() > d2.abs() { v1 } else { v2 };
    (v.is_finite() && v > 0.0).then(|| v.sqrt() as f32).filter(|f| *f > w * 0.4 && *f < w * 12.0)
}

/// Setzt ein Panorama zusammen. Der zweite Wert zählt Bilder, die nicht dazupassen.
pub fn panorama(images: &[PixelBuf]) -> Option<(PixelBuf, usize)> {
    let list: Vec<&PixelBuf> = images.iter().collect();
    let (at, _) = align(&list, Freedom::Perspective, None);
    let put = |v: &[&PixelBuf], at: &[Option<Homography>]| -> (IRect, bool) {
        let mut r = IRect::EMPTY;
        let mut ok = true;
        for (p, h) in v.iter().zip(at) {
            let Some(h) = h else { continue };
            let q = rect_quad(p.rect());
            ok &= q.iter().all(|c| h[6] * c[0] + h[7] * c[1] + h[8] > 0.15);
            r = r.union(&bounds_of(&q.map(|c| map(h, c))));
        }
        (r, ok)
    };
    let (r, ok) = put(&list, &at);
    let size = images.iter().map(|p| p.w as f32 * p.h as f32).fold(0.0, f32::max);
    let used = at.iter().flatten().count();
    let wide = !ok || r.w() as f32 * r.h() as f32 > size * (used as f32 * 1.1 + 1.4) || r.w() as f32 > images[0].w as f32 * 3.4;
    if used < 2 {
        return None;
    }
    let (placed, used): (Vec<Placed>, usize) = if wide {
        // Bei großem Bildwinkel würden gerade Projektionen am Rand ins Unendliche laufen.
        let mut f: Vec<f32> = at.iter().zip(&list).filter_map(|(h, p)| focal(h.as_ref()?, p.w as f32, p.h as f32)).collect();
        f.sort_by(f32::total_cmp);
        let k = f.get(f.len() / 2).copied().unwrap_or(images[0].w as f32);
        let round: Vec<PixelBuf> = images.par_iter().map(|p| cylinder(p, k)).collect();
        let list: Vec<&PixelBuf> = round.iter().collect();
        let (at, _) = align(&list, Freedom::Similar, None);
        let v: Vec<Placed> = list.iter().zip(&at).filter_map(|(p, h)| Some(Placed::new(p, h.as_ref()?))).collect();
        let n = v.len();
        (v, n)
    } else {
        (list.iter().zip(&at).filter_map(|(p, h)| Some(Placed::new(p, h.as_ref()?))).collect(), used)
    };
    if used < 2 {
        return None;
    }
    Some((blend(&placed, Prefer::Center, true)?.0, images.len() - used))
}

// ---------------------------------------------------------------- Belichtungsreihen

/// Rechnet gleich große, ausgerichtete Aufnahmen zu einem Bild mit 32 Bit zusammen.
/// `ghosts` lässt Bewegtes nur aus der mittleren Aufnahme kommen.
pub fn hdr(images: &[PixelBuf], ghosts: bool) -> Option<PixelBuf> {
    let (w, h) = (images.first()?.w, images[0].h);
    if images.iter().any(|p| (p.w, p.h) != (w, h)) {
        return None;
    }
    let mean = |p: &PixelBuf| (0..(w * h) as usize).step_by(7).map(|i| lumaf(p.at(i * 4)) as f64).sum::<f64>();
    let mut order: Vec<usize> = (0..images.len()).collect();
    order.sort_by(|a, b| mean(&images[*a]).total_cmp(&mean(&images[*b])));
    let v: Vec<&PixelBuf> = order.iter().map(|i| &images[*i]).collect();
    // Belichtungsunterschied benachbarter Aufnahmen aus gut belichteten Stellen.
    let lin = |c: f32| decode_srgb(c / 255.0);
    let mut stop = vec![0f32; v.len()];
    for i in 1..v.len() {
        let mut d: Vec<f32> = (0..(w * h) as usize)
            .step_by(((w * h) as usize / 60000).max(1))
            .filter_map(|k| {
                let (a, b) = (v[i - 1].at(k * 4), v[i].at(k * 4));
                (a[3] > 250.0 && b[3] > 250.0 && a[1] > 18.0 && a[1] < 235.0 && b[1] > 18.0 && b[1] < 235.0).then(|| (lin(b[1]) / lin(a[1])).log2())
            })
            .collect();
        d.sort_by(f32::total_cmp);
        stop[i] = stop[i - 1] + d.get(d.len() / 2).copied().unwrap_or(1.0).max(0.0);
    }
    let mid = v.len() / 2;
    let zero = stop[mid];
    let mut out = PixelBuf::new(w, h);
    out.set_depth(32);
    out.rows(|y, r| {
        for x in 0..r.len() {
            let c0 = v[mid].px(x as i32, y as i32);
            let sure = c0[..3].iter().all(|c| *c > 25.0 && *c < 235.0);
            let (mut s, mut n) = ([0f32; 3], 0f32);
            let mut alpha = 0f32;
            for (i, p) in v.iter().enumerate() {
                let c = p.px(x as i32, y as i32);
                alpha = alpha.max(c[3]);
                if c[3] < 250.0 && i != mid {
                    continue;
                }
                let (hi, lo) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
                let mut k = ((255.0 - hi) / 60.0).clamp(0.0, 1.0) * ((lo + 2.0) / 30.0).clamp(0.02, 1.0);
                let g = 2f32.powf(zero - stop[i]);
                if ghosts && i != mid && sure {
                    let e = (lin(c[1]) * g / lin(c0[1]).max(1e-4)).log2().abs();
                    k *= (1.5 - e * 2.0).clamp(0.0, 1.0);
                }
                // Lange belichtete Aufnahmen rauschen weniger.
                k *= 1.0 + i as f32 * 0.5;
                (0..3).for_each(|j| s[j] += lin(c[j]) * g * k);
                n += k;
            }
            let c = if n > 1e-4 {
                s.map(|v| v / n)
            } else {
                // Überall ausgefressen oder schwarz: das jeweils beste Ende nehmen.
                let i = if c0[1] > 127.0 { 0 } else { v.len() - 1 };
                let c = v[i].px(x as i32, y as i32);
                [0, 1, 2].map(|j| lin(c[j]) * 2f32.powf(zero - stop[i]))
            };
            r.put(x, [encode_srgb(c[0]) * 255.0, encode_srgb(c[1]) * 255.0, encode_srgb(c[2]) * 255.0, alpha]);
        }
    });
    Some(out)
}

/// Alle Bilder auf das mittlere ausgerichtet und auf dessen Fläche beschnitten.
pub fn onto_middle(images: &[PixelBuf]) -> Vec<PixelBuf> {
    let list: Vec<&PixelBuf> = images.iter().collect();
    let mid = images.len() / 2;
    let (at, _) = align(&list, Freedom::Perspective, Some(mid));
    images
        .iter()
        .zip(at)
        .enumerate()
        .map(|(i, (p, h))| match h {
            Some(h) if i != mid => {
                let q = Placed::new(p, &h);
                q.px.crop(images[mid].rect().translate(-q.x, -q.y))
            }
            _ if p.w == images[mid].w && p.h == images[mid].h => p.clone(),
            _ => resample(p, images[mid].w, images[mid].h, Resample::Bicubic),
        })
        .collect()
}

/// Deckkraft als Maske, für Ebenen, die nach dem Ausrichten Lücken haben.
pub fn coverage(p: &PixelBuf) -> Mask {
    Mask::from_alpha(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Landschaft mit genug Einzelheiten, um Punkte wiederzufinden.
    fn world(w: u32, h: u32) -> PixelBuf {
        let mut b = PixelBuf::new(w, h);
        b.rows(|y, r| (0..r.len()).for_each(|x| {
            let (u, v) = (x as f32, y as f32);
            let n = crate::filters::fbm(u / 40.0, v / 40.0, 3) * 0.6 + crate::filters::fbm(u / 9.0, v / 9.0, 9) * 0.4;
            let block = rnd(x as i32 / 23, y as i32 / 19, 5) * 90.0;
            r.put(x, [n * 150.0 + block, n * 120.0 + block * 0.8 + 20.0, 60.0 + n * 100.0, 255.0]);
        }));
        b
    }
    fn view(b: &PixelBuf, x: f32, y: f32, deg: f32, w: u32, h: u32, light: f32) -> PixelBuf {
        let (s, c) = deg.to_radians().sin_cos();
        let mut o = PixelBuf::new(w, h);
        o.rows(|v, r| (0..r.len()).for_each(|u| {
            let (p, q) = (u as f32 + 0.5 - w as f32 / 2.0, v as f32 + 0.5 - h as f32 / 2.0);
            let e = b.sample(x + p * c - q * s, y + p * s + q * c, true);
            r.put(u, [(e[0] * light).min(255.0), (e[1] * light).min(255.0), (e[2] * light).min(255.0), 255.0]);
        }));
        o
    }

    #[test]
    fn turned_views_find_each_other() {
        let b = world(900, 500);
        let (p, q) = (view(&b, 300.0, 250.0, 0.0, 400, 300, 1.0), view(&b, 480.0, 270.0, 9.0, 400, 300, 0.8));
        let (at, _) = align(&[&p, &q], Freedom::Perspective, Some(0));
        let h = at[1].expect("nicht gefunden");
        // Die Mitte des zweiten Bilds liegt im ersten bei 380, 170.
        let m = map(&h, [200.0, 150.0]);
        assert!((m[0] - 380.0).abs() < 1.0 && (m[1] - 170.0).abs() < 1.0, "{m:?}");
        // Fremde Bilder werden nicht passend gemacht.
        let other = view(&world(1400, 1200), 1100.0, 1000.0, 0.0, 400, 300, 1.0);
        assert!(align(&[&p, &other], Freedom::Perspective, Some(0)).0[1].is_none());
    }
    #[test]
    fn a_panorama_has_no_visible_seams() {
        let b = world(1100, 420);
        let v = [(230.0, 1.0), (500.0, 0.75), (780.0, 1.1)].map(|(x, l)| view(&b, x, 210.0, 0.0, 420, 340, l));
        let (o, lost) = panorama(&v).unwrap();
        assert_eq!(lost, 0);
        assert!(o.w.abs_diff(970) < 6 && o.h.abs_diff(340) < 6, "{} {}", o.w, o.h);
        // Bis auf eine gemeinsame Helligkeit muss die Vorlage wieder herauskommen.
        let mut e = vec![];
        for x in (30..940).step_by(11) {
            for y in (30..310).step_by(13) {
                e.push(lumaf(o.px(x, y)) / lumaf(b.px(x + 20, y + 40)).max(1.0));
            }
        }
        let m = e.iter().sum::<f32>() / e.len() as f32;
        let bad = e.iter().filter(|v| (**v / m - 1.0).abs() > 0.16).count();
        assert!(bad * 12 < e.len(), "{bad} von {} bei {m}", e.len());
        let r = full_part(&o);
        assert!(r.w() > 940 && r.h() > 320, "{r:?}");
    }
    #[test]
    fn exposures_merge_beyond_white() {
        // Ein Verlauf über acht Blenden, dreimal unterschiedlich belichtet.
        let shot = |ev: f32| {
            let mut b = PixelBuf::new(256, 32);
            b.rows(|_, r| (0..r.len()).for_each(|x| {
                let l = 0.02 * 2f32.powf(x as f32 / 32.0 + ev);
                let c = (encode_srgb(l) * 255.0).min(255.0);
                r.put(x, [c, c, c, 255.0]);
            }));
            b
        };
        let o = hdr(&[shot(0.0), shot(-3.0), shot(2.0)], true).unwrap();
        for x in [20, 100, 180, 240] {
            let (want, got) = (0.02 * 2f32.powf(x as f32 / 32.0), decode_srgb(o.px(x, 5)[0] / 255.0));
            assert!((got / want - 1.0).abs() < 0.12, "{x}: {got} statt {want}");
        }
    }
    #[test]
    fn the_sharpest_part_wins() {
        let b = world(300, 200);
        let soft = crate::filters::gaussian(&b, 4.0);
        let half = |a: &PixelBuf, c: &PixelBuf| {
            let mut o = a.clone();
            o.blit(&c.crop(IRect::new(150, 0, 300, 200)), 150, 0);
            o
        };
        let v = [half(&b, &soft), half(&soft, &b)].map(|px| Placed { px, x: 0, y: 0 });
        let o = blend(&v, Prefer::Sharp, false).unwrap().0;
        let off = |x: i32| (20..180).map(|y| (lumaf(o.px(x, y)) - lumaf(b.px(x, y))).abs()).sum::<f32>() / 160.0;
        assert!(off(60) < 3.0 && off(240) < 3.0, "{} {}", off(60), off(240));
    }
}
