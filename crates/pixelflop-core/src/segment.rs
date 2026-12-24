//! Objektauswahl: trennt innerhalb eines groben Rahmens den Gegenstand vom Hintergrund.
//! Farbverteilungen von innen und außen werden abwechselnd geschätzt und mit einem minimalen Schnitt getrennt.

use crate::buffer::{IRect, Mask, PixelBuf};
use crate::selection::refine_edge;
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
    // Durchsichtiges zählt als eigene Farbe weit außerhalb.
    let px: Vec<[f32; 3]> = small
        .data
        .chunks_exact(4)
        .map(|p| {
            let a = p[3] as f32 / 255.0;
            let v = [p[0], p[1], p[2]].map(|v| (v as f32 / 255.0).powf(0.9));
            let l = v[0] * 0.3 + v[1] * 0.59 + v[2] * 0.11;
            [l * a - (1.0 - a), (v[0] - l) * 1.2 * a, (v[2] - l) * 0.9 * a]
        })
        .collect();
    let inside: Vec<bool> = area.data.iter().map(|v| *v > 127).collect();
    // Startannahme: Die Mitte des Rahmens gehört eher zum Gegenstand als sein Rand.
    let depth = crate::selection::distance_to(w, h, |i| !inside[i]);
    let deepest = depth.iter().copied().fold(0.0, f32::max).max(1.0);
    let mut fg: Vec<bool> = (0..w * h).map(|i| inside[i] && depth[i] > deepest * 0.12).collect();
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
            if inside[i] {
                // Nahe am Rand des Rahmens ist Hintergrund wahrscheinlicher.
                let edge = 1.5 * (1.0 - (depth[i] / (deepest * 0.25)).min(1.0));
                let (a, b) = (g.cost(&px[i]), f.cost(&px[i]) + edge);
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
        let same = new == fg;
        fg = new;
        if same {
            break;
        }
    }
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
