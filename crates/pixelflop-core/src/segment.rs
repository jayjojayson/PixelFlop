//! Objektauswahl: trennt innerhalb eines groben Rahmens den Gegenstand vom Hintergrund.
//! Farbverteilungen von innen und außen werden abwechselnd geschätzt und mit einem minimalen Schnitt getrennt.

use crate::buffer::{IRect, Mask, PixelBuf};
use crate::filters::box_blur_planes;
use crate::selection::{distance_to, refine_edge};
use rayon::prelude::*;
use std::collections::VecDeque;

/// Kantenlänge, auf die der Ausschnitt zum Rechnen verkleinert wird.
const SIDE: f32 = 190.0;

/// Farbgruppen mit Mittelwert, Streuung je Kanal und Gewicht.
struct Colors(Vec<([f32; 3], [f32; 3], f32)>);
impl Colors {
    fn learn(px: &[[f32; 3]]) -> Self {
        const K: usize = 6;
        if px.is_empty() {
            return Self(vec![([0.5; 3], [0.3; 3], 1.0)]);
        }
        // Startpunkte weit auseinander wählen, danach mitteln.
        let d2 = |a: &[f32; 3], b: &[f32; 3]| (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>();
        let mean = px.iter().fold([0f32; 3], |a, p| [a[0] + p[0], a[1] + p[1], a[2] + p[2]]).map(|v| v / px.len() as f32);
        let mut c = vec![mean];
        while c.len() < K {
            let far = px.iter().step_by((px.len() / 2000).max(1)).max_by(|a, b| {
                let m = |p: &[f32; 3]| c.iter().map(|c| d2(p, c)).fold(f32::MAX, f32::min);
                m(a).total_cmp(&m(b))
            });
            c.push(*far.unwrap_or(&mean));
        }
        let mut out = vec![];
        for round in 0..6 {
            let mut s = vec![([0f64; 3], [0f64; 3], 0f64); K];
            for p in px {
                let k = (0..K).min_by(|a, b| d2(p, &c[*a]).total_cmp(&d2(p, &c[*b]))).unwrap_or(0);
                for i in 0..3 {
                    s[k].0[i] += p[i] as f64;
                    s[k].1[i] += (p[i] * p[i]) as f64;
                }
                s[k].2 += 1.0;
            }
            for (c, s) in c.iter_mut().zip(&s).filter(|(_, s)| s.2 > 0.0) {
                *c = s.0.map(|v| (v / s.2) as f32);
            }
            if round == 5 {
                for s in s.iter().filter(|s| s.2 > 0.0) {
                    let m = s.0.map(|v| (v / s.2) as f32);
                    let v = [0, 1, 2].map(|i| ((s.1[i] / s.2) as f32 - m[i] * m[i]).max(0.0) + 0.0006);
                    out.push((m, v, (s.2 / px.len() as f64) as f32));
                }
            }
        }
        Self(out)
    }
    /// Wie fremd eine Farbe für diese Gruppen ist.
    fn cost(&self, p: &[f32; 3]) -> f32 {
        let l = self
            .0
            .iter()
            .map(|(m, v, w)| {
                let e: f32 = (0..3).map(|i| (p[i] - m[i]).powi(2) / v[i]).sum();
                w * (-0.5 * e).exp() / (v[0] * v[1] * v[2]).sqrt()
            })
            .sum::<f32>();
        -(l + 1e-9).ln()
    }
}

/// Maximaler Fluss auf einem Bildraster mit acht Nachbarn (Dinic).
struct Cut {
    w: usize,
    /// Restkapazität je Knoten zu seinen acht Nachbarn.
    n: Vec<[f32; 8]>,
    /// Restkapazität von der Quelle und zur Senke.
    s: Vec<f32>,
    t: Vec<f32>,
}
const DIR: [(i32, i32); 8] = [(1, 0), (0, 1), (-1, 0), (0, -1), (1, 1), (-1, 1), (-1, -1), (1, -1)];
const BACK: [usize; 8] = [2, 3, 0, 1, 6, 7, 4, 5];
const EPS: f32 = 1e-4;
impl Cut {
    fn next(&self, i: usize, d: usize) -> Option<usize> {
        let (x, y) = ((i % self.w) as i32 + DIR[d].0, (i / self.w) as i32 + DIR[d].1);
        let h = (self.s.len() / self.w) as i32;
        (x >= 0 && y >= 0 && x < self.w as i32 && y < h).then(|| y as usize * self.w + x as usize)
    }
    fn levels(&self) -> (Vec<i32>, bool) {
        let mut l = vec![-1; self.s.len()];
        let mut q: VecDeque<usize> = (0..self.s.len()).filter(|i| self.s[*i] > EPS).collect();
        q.iter().for_each(|i| l[*i] = 0);
        let mut ok = false;
        while let Some(i) = q.pop_front() {
            ok |= self.t[i] > EPS;
            for d in 0..8 {
                if self.n[i][d] > EPS {
                    if let Some(j) = self.next(i, d).filter(|j| l[*j] < 0) {
                        l[j] = l[i] + 1;
                        q.push_back(j);
                    }
                }
            }
        }
        (l, ok)
    }
    /// Rechnet den Fluss und gibt zurück, was auf der Seite der Quelle bleibt.
    fn run(&mut self) -> Vec<bool> {
        for i in 0..self.s.len() {
            let f = self.s[i].min(self.t[i]);
            self.s[i] -= f;
            self.t[i] -= f;
        }
        for _ in 0..400 {
            let (l, ok) = self.levels();
            if !ok {
                break;
            }
            let mut it = vec![0u8; self.s.len()];
            for s in 0..self.s.len() {
                while self.s[s] > EPS && l[s] == 0 {
                    // Weg zur Senke suchen, ohne Rekursion.
                    let mut path: Vec<(usize, usize)> = vec![];
                    let mut i = s;
                    let end = loop {
                        if self.t[i] > EPS {
                            break Some(i);
                        }
                        let mut go = None;
                        while it[i] < 8 {
                            let d = it[i] as usize;
                            if self.n[i][d] > EPS {
                                if let Some(j) = self.next(i, d).filter(|j| l[*j] == l[i] + 1) {
                                    go = Some((d, j));
                                    break;
                                }
                            }
                            it[i] += 1;
                        }
                        match go {
                            Some((d, j)) => {
                                path.push((i, d));
                                i = j;
                            }
                            None => match path.pop() {
                                Some((p, _)) => {
                                    it[p] += 1;
                                    i = p;
                                }
                                None => break None,
                            },
                        }
                    };
                    let Some(e) = end else { break };
                    let f = path.iter().map(|(i, d)| self.n[*i][*d]).fold(self.s[s].min(self.t[e]), f32::min);
                    self.s[s] -= f;
                    self.t[e] -= f;
                    for (i, d) in path {
                        self.n[i][d] -= f;
                        if let Some(j) = self.next(i, d) {
                            self.n[j][BACK[d]] += f;
                        }
                    }
                }
            }
        }
        self.levels().0.iter().map(|l| *l >= 0).collect()
    }
}

/// Trennt das Bild anhand der Startannahme `fg` in zwei Teile. `bias` spricht je Pixel gegen den Vordergrund,
/// `color` gewichtet, wie stark die Farbverteilungen zählen.
fn split(px: &[[f32; 3]], w: usize, h: usize, fg: &mut Vec<bool>, bias: &[f32], color: f32) {
    let dist = |a: &[f32; 3], b: &[f32; 3]| (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>();
    let (mut sum, mut n) = (0.0, 0.0);
    for i in 0..w * h {
        for j in [i + 1, i + w] {
            if j < w * h && (j != i + 1 || j % w != 0) {
                sum += dist(&px[i], &px[j]);
                n += 1.0;
            }
        }
    }
    let beta = 1.0 / (2.0 * sum / f32::max(n, 1.0) + 1e-6);
    for _ in 0..4 {
        let pick = |v: bool| -> Vec<[f32; 3]> { (0..w * h).filter(|i| fg[*i] == v).map(|i| px[i]).collect() };
        let (f, g) = (Colors::learn(&pick(true)), Colors::learn(&pick(false)));
        let mut c = Cut { w, n: vec![[0.0; 8]; w * h], s: vec![0.0; w * h], t: vec![0.0; w * h] };
        for i in 0..w * h {
            if bias[i].is_finite() {
                let (a, b) = (g.cost(&px[i]) * color, f.cost(&px[i]) * color + bias[i]);
                let m = a.min(b);
                (c.s[i], c.t[i]) = (a - m, b - m);
            } else {
                c.t[i] = 1e6;
            }
            for d in 0..8 {
                if let Some(j) = c.next(i, d) {
                    let e = if d >= 4 { std::f32::consts::FRAC_1_SQRT_2 } else { 1.0 };
                    c.n[i][d] = 30.0 * e * (-beta * dist(&px[i], &px[j])).exp() + 0.5;
                }
            }
        }
        let new = c.run();
        if new.iter().all(|v| !v) {
            break;
        }
        let same = new == *fg;
        *fg = new;
        if same {
            break;
        }
    }
}

/// Farbwerte zum Vergleichen. Durchsichtiges zählt als eigene Farbe weit außerhalb.
fn features(small: &PixelBuf) -> Vec<[f32; 3]> {
    small
        .data
        .chunks_exact(4)
        .map(|p| {
            let a = p[3] as f32 / 255.0;
            let v = [p[0], p[1], p[2]].map(|v| (v as f32 / 255.0).powf(0.9));
            let l = v[0] * 0.3 + v[1] * 0.59 + v[2] * 0.11;
            [l * a - (1.0 - a), (v[0] - l) * 1.2 * a, (v[2] - l) * 0.9 * a]
        })
        .collect()
}
/// Ganzes Bild verkleinert, mit dem Maßstab dazu.
fn small(img: &PixelBuf, side: f32) -> (PixelBuf, f32) {
    let k = (side / img.w.max(img.h) as f32).min(1.0);
    let mut s = crate::transform::resample(img, ((img.w as f32 * k).ceil() as u32).max(2), ((img.h as f32 * k).ceil() as u32).max(2), crate::transform::Resample::Bilinear);
    s.set_depth(8);
    (s, k)
}
/// Vergrößert ein grobes Ergebnis und legt die Kante an die Bildfarben an.
fn sharpen_up(on: &[bool], w: usize, img: &PixelBuf, k: f32) -> Mask {
    let m = Mask { w: w as u32, h: (on.len() / w) as u32, data: on.iter().map(|v| if *v { 255 } else { 0 }).collect() };
    let up = crate::transform::resample_mask(&m, img.w, img.h, crate::transform::Resample::Bilinear);
    let mut fine = refine_edge(&up, img, (1.5 / k).clamp(1.5, 40.0));
    fine.data.iter_mut().for_each(|v| *v = ((*v as f32 - 127.5) * 2.6 + 127.5).clamp(0.0, 255.0) as u8);
    fine
}

/// Sucht den Himmel: eine ruhige Fläche, die am oberen Bildrand beginnt.
pub fn sky(img: &PixelBuf) -> Mask {
    let none = Mask::new(img.w, img.h, 0);
    if img.w < 8 || img.h < 8 {
        return none;
    }
    let (s, k) = small(img, 240.0);
    let (w, h) = (s.w as usize, s.h as usize);
    let px = features(&s);
    let d = |a: usize, b: usize| (0..3).map(|i| (px[a][i] - px[b][i]).powi(2)).sum::<f32>().sqrt();
    // Von oben weiterwachsen, solange sich die Farbe nur langsam ändert.
    let mut on = vec![false; w * h];
    let mut todo: Vec<usize> = (0..w).filter(|x| d(*x, x + w) < 0.05).collect();
    todo.iter().for_each(|i| on[*i] = true);
    while let Some(i) = todo.pop() {
        let (x, y) = (i % w, i / w);
        for j in [(x > 0).then(|| i - 1), (x + 1 < w).then(|| i + 1), (y > 0).then(|| i - w), (y + 1 < h).then(|| i + w)].into_iter().flatten() {
            if !on[j] && d(i, j) < 0.028 {
                on[j] = true;
                todo.push(j);
            }
        }
    }
    let n = on.iter().filter(|v| **v).count();
    if n * 60 < w * h {
        return none;
    }
    if n * 100 < w * h * 97 {
        // Weiter unten wird Himmel unwahrscheinlicher, vor allem unterhalb des Gefundenen.
        let mut low: Vec<usize> = (0..w * h).filter(|i| on[*i]).map(|i| i / w).collect();
        low.sort_unstable();
        let line = low[low.len() * 97 / 100] as f32;
        let bias: Vec<f32> = (0..w * h).map(|i| ((i / w) as f32 - line).max(0.0) / h as f32 * 40.0).collect();
        split(&px, w, h, &mut on, &bias, 1.0);
        keep_big(&mut on, w);
        // Nur was oben anstößt oder groß ist, etwa zwischen Ästen.
        let top = (0..w).any(|x| on[x]);
        if !top {
            return none;
        }
    }
    sharpen_up(&on, w, img, k)
}

/// Sucht den scharf abgebildeten Bereich.
pub fn focus(img: &PixelBuf) -> Mask {
    let none = Mask::new(img.w, img.h, 0);
    if img.w < 16 || img.h < 16 {
        return none;
    }
    // Schärfe zeigt sich nur in feinen Einzelheiten, deshalb hier weniger verkleinern.
    let (s, _) = small(img, 960.0);
    let (w, h) = (s.w as usize, s.h as usize);
    let l: Vec<f32> = s.data.chunks_exact(4).map(|p| crate::buffer::luma(p[0], p[1], p[2]) as f32).collect();
    let mut soft = l.clone();
    box_blur_planes(&mut soft, w, h, 1, 1.4);
    let mut e: Vec<f32> = l.iter().zip(&soft).map(|(a, b)| ((a - b).abs() - 0.8).max(0.0)).collect();
    box_blur_planes(&mut e, w, h, 1, w.max(h) as f32 / 70.0);
    let e: Vec<f32> = e.iter().map(|v| (v + 0.15).ln()).collect();
    let (lo, hi) = e.iter().fold((f32::MAX, f32::MIN), |a, v| (a.0.min(*v), a.1.max(*v)));
    if hi - lo < 0.7 {
        return Mask::new(img.w, img.h, if hi > 0.0 { 255 } else { 0 });
    }
    // Schwelle nach Otsu: trennt scharf und unscharf möglichst deutlich.
    let mut bins = [0f32; 64];
    e.iter().for_each(|v| bins[(((v - lo) / (hi - lo)) * 63.0) as usize] += 1.0);
    let (total, all) = (e.len() as f32, bins.iter().enumerate().map(|(i, n)| i as f32 * n).sum::<f32>());
    let (mut n, mut s0, mut best) = (0.0, 0.0, (0.0, 32));
    for (i, b) in bins.iter().enumerate() {
        n += b;
        s0 += i as f32 * b;
        if n > 0.0 && n < total {
            let v = n * (total - n) * (s0 / n - (all - s0) / (total - n)).powi(2);
            if v > best.0 {
                best = (v, i + 1);
            }
        }
    }
    let cut = lo + (hi - lo) * best.1 as f32 / 63.0;
    // Glatte Flächen im scharfen Gegenstand holt der Farbvergleich dazu.
    let (t, k) = small(img, 200.0);
    let (tw, th) = (t.w as usize, t.h as usize);
    let at = |i: usize| e[((i / tw) * h / th).min(h - 1) * w + ((i % tw) * w / tw).min(w - 1)];
    let mut on: Vec<bool> = (0..tw * th).map(|i| at(i) > cut).collect();
    if on.iter().all(|v| !v) {
        return none;
    }
    let bias: Vec<f32> = (0..tw * th).map(|i| ((cut - at(i)) / (hi - lo) * 14.0).clamp(-6.0, 6.0)).collect();
    split(&features(&t), tw, th, &mut on, &bias, 0.35);
    keep_big(&mut on, tw);
    sharpen_up(&on, tw, img, k)
}

/// Holt feine Haare und Fransen an der Auswahlkante heraus. `radius` ist die Breite des unsicheren Streifens.
pub fn matte(m: &Mask, img: &PixelBuf, radius: f32) -> Mask {
    if (m.w, m.h) != (img.w, img.h) || m.bounds().is_empty() {
        return m.clone();
    }
    let (w, h) = (m.w as usize, m.h as usize);
    let r = radius.max(1.0);
    let (to_in, to_out) = (distance_to(w, h, |i| m.data[i] > 127), distance_to(w, h, |i| m.data[i] <= 127));
    // Haare stehen nach außen ab, innen reicht ein schmaler Streifen.
    let sure_in = |i: usize| to_out[i] > r * 0.4;
    let sure_out = |i: usize| to_in[i] > r;
    let near = |f: &(dyn Fn(usize) -> bool + Sync)| {
        let mut v = vec![0f32; w * h * 5];
        v.par_chunks_mut(5).enumerate().for_each(|(i, o)| {
            if f(i) {
                let c = img.at(i * 4);
                let l = (c[0] + c[1] + c[2]) / 3.0;
                o.copy_from_slice(&[c[0], c[1], c[2], l * l, 1.0]);
            }
        });
        // Erst eng, dann weit: So zählt die nächste Umgebung am meisten.
        let mut wide = v.clone();
        box_blur_planes(&mut v, w, h, 5, r * 0.6);
        box_blur_planes(&mut wide, w, h, 5, r * 2.0);
        v.par_iter_mut().zip(&wide).for_each(|(a, b)| *a += b * 0.02 + 1e-9);
        v
    };
    let (f, b) = (near(&sure_in), near(&sure_out));
    let soft = refine_edge(m, img, (r * 0.5).max(1.0));
    let mut a: Vec<f32> = (0..w * h)
        .into_par_iter()
        .map(|i| {
            if sure_in(i) {
                return 1.0;
            }
            if sure_out(i) {
                return 0.0;
            }
            let side = |v: &[f32]| {
                let v = &v[i * 5..i * 5 + 5];
                let c = [v[0] / v[4], v[1] / v[4], v[2] / v[4]];
                let l = (c[0] + c[1] + c[2]) / 3.0;
                (c, (v[3] / v[4] - l * l).max(0.0))
            };
            let ((f, vf), (b, vb)) = (side(&f), side(&b));
            let c = img.at(i * 4);
            let d = [f[0] - b[0], f[1] - b[1], f[2] - b[2]];
            let n = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
            let t = ((c[0] - b[0]) * d[0] + (c[1] - b[1]) * d[1] + (c[2] - b[2]) * d[2]) / n.max(1.0);
            // Bei ähnlichen oder unruhigen Farben ist die geglättete Kante verlässlicher.
            let sure = n / (n + (vf + vb) * 3.0 + 300.0);
            let old = soft.data[i] as f32 / 255.0;
            (old + (t.clamp(0.0, 1.0) - old) * sure).clamp(0.0, 1.0)
        })
        .collect();
    // Weit draußen auslaufen lassen, damit dort kein Rand entsteht.
    a.par_iter_mut().enumerate().for_each(|(i, v)| {
        let far = ((r - to_in[i]) / (r * 0.25)).clamp(0.0, 1.0);
        *v = (((*v - 0.5) * 1.25 + 0.5).clamp(0.0, 1.0)) * far;
    });
    Mask { w: m.w, h: m.h, data: a.iter().map(|v| (v * 255.0 + 0.5) as u8).collect() }
}

/// Sucht den Gegenstand innerhalb von `hint` (Rahmen oder Lasso, so groß wie das Bild).
pub fn object(img: &PixelBuf, hint: &Mask) -> Mask {
    let mut out = Mask::new(img.w, img.h, 0);
    let b = hint.bounds();
    if b.is_empty() || img.w != hint.w || img.h != hint.h {
        return out;
    }
    // Etwas Umgebung zeigt, wie der Hintergrund aussieht.
    let pad = (b.w().max(b.h()) / 6).max(6);
    let r = b.expand(pad).intersect(&img.rect());
    let k = (SIDE / r.w().max(r.h()) as f32).min(1.0);
    let (w, h) = (((r.w() as f32 * k).ceil() as usize).max(2), ((r.h() as f32 * k).ceil() as usize).max(2));
    let mut crop = img.crop(r);
    crop.set_depth(8);
    let small = crate::transform::resample(&crop, w as u32, h as u32, crate::transform::Resample::Bilinear);
    let area = crate::transform::resample_mask(&hint.crop(r, 0), w as u32, h as u32, crate::transform::Resample::Bilinear);
    let px = features(&small);
    let inside: Vec<bool> = area.data.iter().map(|v| *v > 127).collect();
    // Startannahme: Die Mitte des Rahmens gehört eher zum Gegenstand als sein Rand.
    let depth = distance_to(w, h, |i| !inside[i]);
    let deepest = depth.iter().copied().fold(0.0, f32::max).max(1.0);
    let mut fg: Vec<bool> = (0..w * h).map(|i| inside[i] && depth[i] > deepest * 0.12).collect();
    // Nahe am Rand des Rahmens ist Hintergrund wahrscheinlicher.
    let bias: Vec<f32> = (0..w * h).map(|i| if inside[i] { 1.5 * (1.0 - (depth[i] / (deepest * 0.25)).min(1.0)) } else { f32::INFINITY }).collect();
    split(&px, w, h, &mut fg, &bias, 1.0);
    keep_big(&mut fg, w);
    let m = Mask { w: w as u32, h: h as u32, data: fg.iter().map(|v| if *v { 255 } else { 0 }).collect() };
    let up = crate::transform::resample_mask(&m, r.w() as u32, r.h() as u32, crate::transform::Resample::Bilinear);
    let fine = refine_edge(&up, &crop, (1.5 / k).clamp(1.5, 40.0));
    for y in 0..r.h() {
        for x in 0..r.w() {
            // Kante straffen, damit keine Schleier bleiben.
            let v = ((fine.get(x, y) as f32 - 127.5) * 2.6 + 127.5).clamp(0.0, 255.0);
            let v = (v as u32 * hint.get(x + r.x0, y + r.y0) as u32 / 255) as u8;
            out.set(x + r.x0, y + r.y0, v);
        }
    }
    out
}

/// Kleine Inseln und Löcher fallen weg.
fn keep_big(on: &mut [bool], w: usize) {
    let mut id = vec![usize::MAX; on.len()];
    let mut parts: Vec<Vec<usize>> = vec![];
    for i in 0..on.len() {
        if id[i] != usize::MAX {
            continue;
        }
        let (mut todo, mut list) = (vec![i], vec![]);
        id[i] = parts.len();
        while let Some(p) = todo.pop() {
            list.push(p);
            let (x, y) = (p % w, p / w);
            let near = [(x > 0).then(|| p - 1), (x + 1 < w).then(|| p + 1), (y > 0).then(|| p - w), (p + w < on.len()).then(|| p + w)];
            for q in near.into_iter().flatten() {
                if id[q] == usize::MAX && on[q] == on[p] {
                    id[q] = parts.len();
                    todo.push(q);
                }
            }
        }
        parts.push(list);
    }
    let size = |v: bool| parts.iter().filter(|p| on[p[0]] == v).map(Vec::len).max().unwrap_or(0);
    let most = size(true);
    let flip: Vec<usize> = parts.iter().filter(|p| if on[p[0]] { p.len() * 12 < most } else { p.len() * 60 < most }).flatten().copied().collect();
    flip.into_iter().for_each(|i| on[i] = !on[i]);
}

/// Umschließendes Rechteck als Vorgabe für [`object`].
pub fn frame(w: u32, h: u32, r: IRect) -> Mask {
    crate::selection::rect(w, h, r)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filters::{fbm, gaussian, rnd};

    fn paint(w: u32, h: u32, f: impl Fn(f32, f32) -> [f32; 3] + Sync) -> PixelBuf {
        let mut b = PixelBuf::new(w, h);
        b.rows(|y, r| (0..r.len()).for_each(|x| {
            let c = f(x as f32, y as f32);
            r.put(x, [c[0], c[1], c[2], 255.0]);
        }));
        b
    }
    #[test]
    fn sky_ends_at_the_hills() {
        let hill = |x: f32| 180.0 + (x / 60.0).sin() * 30.0;
        let b = paint(480, 360, |x, y| {
            let n = fbm(x / 12.0, y / 12.0, 4) * 90.0;
            if y < hill(x) { [90.0 + y * 0.4, 140.0 + y * 0.3 + n * 0.1, 230.0] } else { [30.0 + n, 60.0 + n, 25.0 + n * 0.5] }
        });
        let m = sky(&b);
        let wrong = (0..480).step_by(4).flat_map(|x| (0..360).step_by(4).map(move |y| (x, y))).filter(|(x, y)| (m.get(*x, *y) > 127) != ((*y as f32) < hill(*x as f32))).count();
        assert!(wrong < 120, "{wrong} von 10800");
        // Ohne ruhige Fläche am oberen Rand gibt es keinen Himmel.
        assert!(sky(&paint(200, 200, |x, y| [rnd(x as i32, y as i32, 1) * 255.0; 3])).bounds().is_empty());
    }
    #[test]
    fn focus_finds_the_sharp_part() {
        let b = paint(600, 400, |x, y| [40.0 + fbm(x / 3.0, y / 3.0, 5) * 180.0, 60.0 + fbm(x / 4.0, y / 4.0, 8) * 160.0, 90.0]);
        let mut o = gaussian(&b, 6.0);
        o.blit(&b.crop(IRect::new(200, 100, 420, 320)), 200, 100);
        let m = focus(&o);
        let share = |r: IRect| (r.y0..r.y1).flat_map(|y| (r.x0..r.x1).map(move |x| (x, y))).filter(|(x, y)| m.get(*x, *y) > 127).count() as f32 / (r.w() * r.h()) as f32;
        assert!(share(IRect::new(220, 120, 400, 300)) > 0.95 && share(IRect::new(0, 0, 160, 400)) < 0.03, "{} {}", share(IRect::new(220, 120, 400, 300)), share(IRect::new(0, 0, 160, 400)));
    }
    #[test]
    fn single_hairs_are_found() {
        // Dunkler Kopf mit abstehenden Haaren vor hellem Verlauf.
        let b = paint(300, 200, |x, y| {
            if y > 100.0 || y > 70.0 && x as i32 % 12 < 2 { [50.0, 35.0, 25.0] } else { [190.0 + x * 0.1, 210.0, 225.0] }
        });
        let rough = crate::selection::rect(300, 200, IRect::new(0, 100, 300, 200));
        let m = matte(&rough, &b, 40.0);
        assert!(m.get(120, 80) > 200 && m.get(121, 90) > 200, "{} {}", m.get(120, 80), m.get(121, 90));
        assert!(m.get(126, 80) < 25 && m.get(126, 50) == 0 && m.get(150, 150) == 255, "{} {}", m.get(126, 80), m.get(126, 50));
    }
}
