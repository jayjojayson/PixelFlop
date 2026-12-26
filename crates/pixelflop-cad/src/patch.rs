//! Freie Flächen als B-Spline-Netz: So bleiben sie genau, auch wenn der Körper selbst aus Dreiecken besteht.

use crate::math::*;
use crate::step::curve::{basis, span};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// Fläche aus Kontrollpunkten; `p` zählt zuerst in der zweiten Richtung.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Patch {
    pub deg: [usize; 2],
    pub k: [Vec<f64>; 2],
    pub n: [usize; 2],
    pub p: Vec<V3>,
    /// Gewichte, leer bei gewöhnlichen Netzen.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub w: Vec<f64>,
    #[serde(skip)]
    tree: OnceLock<Vec<(V3, V2)>>,
}
impl PartialEq for Patch {
    fn eq(&self, o: &Self) -> bool {
        (self.deg, self.n) == (o.deg, o.n) && self.k == o.k && self.p == o.p && self.w == o.w
    }
}

/// Werte und Ableitungen der Basis in einem Abschnitt.
fn slopes(k: &[f64], deg: usize, s: usize, t: f64) -> Vec<(f64, f64)> {
    let b = basis(k, deg, s, t);
    let low = basis(k, deg - 1, s, t);
    let part = |i: isize| -> f64 {
        // N(i, deg−1) geteilt durch seine Knotenspanne
        let j = i - (s as isize - deg as isize + 1);
        if j < 0 || j >= low.len() as isize {
            return 0.0;
        }
        let i = i as usize;
        let d = k[i + deg] - k[i];
        if d > 0.0 { low[j as usize] / d } else { 0.0 }
    };
    b.into_iter().enumerate().map(|(j, v)| { let i = (s - deg + j) as isize; (v, deg as f64 * (part(i) - part(i + 1))) }).collect()
}
/// Knoten zu den Stellen `t` als Mittel benachbarter Stellen, damit das Gleichungssystem gut lösbar bleibt.
fn knots(t: &[f64], deg: usize) -> Vec<f64> {
    let n = t.len();
    let mut k = vec![t[0]; deg + 1];
    (1..n - deg).for_each(|j| k.push(t[j..j + deg].iter().sum::<f64>() / deg as f64));
    k.extend(vec![t[n - 1]; deg + 1]);
    k
}
/// Kontrollpunkte so, dass die Kurven an den Stellen `t` durch die Punkte laufen. Jede Zeile ist eine Stelle.
fn solve(t: &[f64], k: &[f64], deg: usize, y: &mut [Vec<V3>]) {
    let n = t.len();
    // Bandmatrix ohne Tausch der Zeilen; sie ist total positiv.
    let mut rows: Vec<[f64; 7]> = vec![[0.0; 7]; n];
    for (i, t) in t.iter().enumerate() {
        let s = span(k, deg, n, *t);
        for (j, b) in basis(k, deg, s, *t).iter().enumerate() {
            let c = (s - deg + j) as isize - i as isize + 3;
            if (0..7).contains(&c) {
                rows[i][c as usize] = *b;
            }
        }
    }
    for i in 0..n {
        for r in i + 1..(i + 4).min(n) {
            let f = rows[r][3 + i - r] / rows[i][3];
            if f != 0.0 {
                for c in 0..4 {
                    if 3 + i + c >= r && 3 + i + c - r < 7 {
                        rows[r][3 + i + c - r] -= f * rows[i][3 + c];
                    }
                }
                let (a, b) = y.split_at_mut(r);
                b[0].iter_mut().zip(&a[i]).for_each(|(q, p)| *q = mad(*q, *p, -f));
            }
        }
    }
    for i in (0..n).rev() {
        for c in 1..4 {
            if i + c < n {
                let (a, b) = y.split_at_mut(i + 1);
                a[i].iter_mut().zip(&b[c - 1]).for_each(|(q, p)| *q = mad(*q, *p, -rows[i][3 + c]));
            }
        }
        y[i].iter_mut().for_each(|q| *q = mul(*q, 1.0 / rows[i][3]));
    }
}
/// Kürzt Kurven mit gemeinsamen Knoten auf den Bereich von `a` bis `b`.
fn trim(k: &mut Vec<f64>, y: &mut Vec<Vec<V3>>, deg: usize, a: f64, b: f64) {
    for t in [a, b] {
        while k.iter().filter(|v| (**v - t).abs() < 1e-12).count() < deg {
            let s = span(k, deg, y.len(), t);
            let mut n = Vec::with_capacity(y.len() + 1);
            for i in 0..=y.len() {
                n.push(if i + deg <= s {
                    y[i].clone()
                } else if i > s {
                    y[i - 1].clone()
                } else {
                    let w = (t - k[i]) / (k[i + deg] - k[i]);
                    y[i - 1].iter().zip(&y[i]).map(|(p, q)| lerp(*p, *q, w)).collect()
                });
            }
            k.insert(s + 1, t);
            *y = n;
        }
    }
    let near = |v: f64, t: f64| (v - t).abs() < 1e-12;
    let first = k.iter().position(|v| near(*v, a)).unwrap_or(0);
    let last = k.iter().rposition(|v| near(*v, b)).unwrap_or(k.len() - 1);
    *y = y[first - 1..last - deg + 1].to_vec();
    let mut n = vec![a];
    n.extend(&k[first..=last]);
    n.push(b);
    *k = n;
}
/// Stellen nach Weglänge, gemittelt über alle Linien `at(linie, punkt)`, von 0 bis 1.
fn places(lines: usize, n: usize, at: &dyn Fn(usize, usize) -> V3) -> Option<Vec<f64>> {
    let mut sum = vec![0.0; n];
    let mut count = 0.0;
    for l in 0..lines {
        let s: Vec<f64> = (1..n).map(|i| dist(at(l, i - 1), at(l, i))).collect();
        let all: f64 = s.iter().sum();
        if all < 1e-9 {
            continue;
        }
        count += 1.0;
        s.iter().enumerate().for_each(|(i, v)| sum[i + 1] += v / all);
    }
    if count == 0.0 {
        return None;
    }
    let mut t = vec![0.0];
    (1..n).for_each(|i| t.push(t[i - 1] + (sum[i] / count).max(1e-9)));
    let end = t[n - 1];
    t.iter_mut().for_each(|v| *v /= end);
    t[n - 1] = 1.0;
    Some(t)
}
/// Kontrollpunkte und Knoten einer kubischen Kurve, die durch alle Punkte läuft.
pub fn curve(p: &[V3]) -> (Vec<V3>, Vec<f64>) {
    let mut t = vec![0.0];
    for w in p.windows(2) {
        t.push(t[t.len() - 1] + dist(w[0], w[1]).max(1e-9));
    }
    let deg = 3.min(p.len() - 1);
    let k = knots(&t, deg);
    let mut y: Vec<Vec<V3>> = p.iter().map(|p| vec![*p]).collect();
    solve(&t, &k, deg, &mut y);
    (y.into_iter().map(|r| r[0]).collect(), k)
}

impl Patch {
    pub fn new(deg: [usize; 2], k: [Vec<f64>; 2], n: [usize; 2], p: Vec<V3>, w: Vec<f64>) -> Patch {
        let w = if w.iter().all(|v| (v - w[0]).abs() < 1e-12) { vec![] } else { w };
        Patch { deg, k, n, p, w, tree: OnceLock::new() }
    }
    /// Fläche durch ein Gitter von Punkten, `n[0]` Reihen zu `n[1]` Punkten.
    /// Stützpunkte, auf die es bei `tol` nicht ankommt, fallen weg. Knicke bleiben Knicke.
    pub fn through(g: &[V3], n: [usize; 2], tol: f64) -> Option<Patch> {
        if n[0] < 2 || n[1] < 2 || g.len() != n[0] * n[1] {
            return None;
        }
        let at = |i: usize, j: usize| g[i * n[1] + j];
        let t = [places(n[1], n[0], &|l, i| at(i, l))?, places(n[0], n[1], &|l, i| at(l, i))?];
        let bent = |a: V3, b: V3, c: V3| { let (u, v) = (sub(b, a), sub(c, b)); len(u) > 1e-7 && len(v) > 1e-7 && dot(unit(u), unit(v)) < 0.8 };
        let kink = [(1..n[0] - 1).any(|i| (0..n[1]).any(|j| bent(at(i - 1, j), at(i, j), at(i + 1, j)))), (1..n[1] - 1).any(|j| (0..n[0]).any(|i| bent(at(i, j - 1), at(i, j), at(i, j + 1))))];
        let top = [0, 1].map(|d| if kink[d] { 1 } else { 3 });
        // Läuft das Gitter rund, soll auch die Naht glatt sein.
        let size = len(Bounds::of(g.iter().copied()).size());
        let shut = |d: usize| {
            let p = |i: usize, l: usize| if d == 0 { at(i, l) } else { at(l, i) };
            let e = n[d] - 1;
            !kink[d] && e >= 6 && (0..n[1 - d]).all(|l| dist(p(0, l), p(e, l)) < 1e-7 * size && !bent(p(e - 1, l), p(0, l), p(1, l)))
        };
        let shut = [shut(0), shut(1)];
        let make = |by: [usize; 2]| {
            // Stützstellen; bei runden Gittern drei über jedes Ende hinaus.
            let pick = |d: usize| -> Vec<(usize, f64)> {
                let l: Vec<(usize, f64)> = (0..n[d]).step_by(by[d]).map(|i| (i, t[d][i])).collect();
                let m = l.len() - 1;
                if !shut[d] || m < 4 {
                    return l;
                }
                let low = l[m - 3..m].iter().map(|x| (x.0, x.1 - 1.0));
                let high = l[1..4].iter().map(|x| (x.0, x.1 + 1.0));
                low.chain(l.iter().copied()).chain(high).collect()
            };
            let fit = |l: &[(usize, f64)], top: usize, y: &mut Vec<Vec<V3>>| {
                let s: Vec<f64> = l.iter().map(|x| x.1).collect();
                let deg = top.min(s.len() - 1);
                let mut k = knots(&s, deg);
                solve(&s, &k, deg, y);
                if s[0] < -1e-12 {
                    trim(&mut k, y, deg, 0.0, 1.0);
                }
                (deg, k)
            };
            let (a, b) = (pick(0), pick(1));
            let mut y: Vec<Vec<V3>> = a.iter().map(|i| b.iter().map(|j| at(i.0, j.0)).collect()).collect();
            let (du, ku) = fit(&a, top[0], &mut y);
            let nu = y.len();
            let mut y: Vec<Vec<V3>> = (0..b.len()).map(|j| y.iter().map(|r| r[j]).collect()).collect();
            let (dv, kv) = fit(&b, top[1], &mut y);
            let p = (0..nu).flat_map(|i| y.iter().map(move |c| c[i])).collect();
            Patch::new([du, dv], [ku, kv], [nu, y.len()], p, vec![])
        };
        let good = |p: &Patch, by: [usize; 2]| (0..n[0]).all(|i| (0..n[1]).all(|j| (i % by[0] == 0 && j % by[1] == 0) || dist(p.at([t[0][i], t[1][j]]), at(i, j)) < tol));
        let mut by = [1, 1];
        for d in [1, 0] {
            for s in [32, 16, 8, 4, 2] {
                if !(n[d] - 1).is_multiple_of(s) || (n[d] - 1) / s < 1 || (kink[d] && (n[d] - 1) / s < 1) {
                    continue;
                }
                let mut test = by;
                test[d] = s;
                if good(&make(test), test) {
                    by = test;
                    break;
                }
            }
        }
        Some(make(by)).filter(|p| p.p.iter().all(|v| v.iter().all(|v| v.is_finite())))
    }
    pub fn range(&self) -> [[f64; 2]; 2] {
        [0, 1].map(|d| [self.k[d][self.deg[d]], self.k[d][self.n[d]]])
    }
    /// Punkt mit beiden Ableitungen.
    pub fn slope(&self, q: V2) -> [V3; 3] {
        let r = self.range();
        let q = [q[0].clamp(r[0][0], r[0][1]), q[1].clamp(r[1][0], r[1][1])];
        let s = [0, 1].map(|d| span(&self.k[d], self.deg[d], self.n[d], q[d]));
        let (a, b) = (slopes(&self.k[0], self.deg[0], s[0], q[0]), slopes(&self.k[1], self.deg[1], s[1], q[1]));
        let (mut c, mut m) = ([[0.0; 3]; 3], [0.0; 3]);
        for (i, x) in a.iter().enumerate() {
            for (j, y) in b.iter().enumerate() {
                let at = (s[0] - self.deg[0] + i) * self.n[1] + s[1] - self.deg[1] + j;
                let w = self.w.get(at).copied().unwrap_or(1.0);
                for (l, f) in [x.0 * y.0, x.1 * y.0, x.0 * y.1].into_iter().enumerate() {
                    c[l] = mad(c[l], self.p[at], f * w);
                    m[l] += f * w;
                }
            }
        }
        if self.w.is_empty() {
            return c;
        }
        let p = mul(c[0], 1.0 / m[0]);
        [p, mul(mad(c[1], p, -m[1]), 1.0 / m[0]), mul(mad(c[2], p, -m[2]), 1.0 / m[0])]
    }
    pub fn at(&self, q: V2) -> V3 {
        self.slope(q)[0]
    }
    /// Normale; an zusammengezogenen Rändern die von knapp daneben.
    pub fn normal(&self, q: V2) -> V3 {
        let [_, u, v] = self.slope(q);
        let n = cross(u, v);
        if len(n) > 1e-9 * (len(u) * len(v)).max(1e-12) && len(u) > 1e-9 && len(v) > 1e-9 {
            return unit(n);
        }
        let r = self.range();
        let q = [0, 1].map(|d| q[d] + ((r[d][0] + r[d][1]) / 2.0 - q[d]) * 1e-3);
        let [_, u, v] = self.slope(q);
        unit(cross(u, v))
    }
    /// Läuft die Fläche in dieser Richtung in sich zurück?
    pub fn shut(&self, d: usize) -> bool {
        let r = self.range();
        let size = len(Bounds::of(self.p.iter().copied()).size());
        (0..=8).all(|i| {
            let t = r[1 - d][0] + (r[1 - d][1] - r[1 - d][0]) * f64::from(i) / 8.0;
            let q = |e: f64| if d == 0 { self.at([e, t]) } else { self.at([t, e]) };
            dist(q(r[d][0]), q(r[d][1])) < 1e-6 * size
        })
    }
    /// Stellen in einer Richtung, `fine` je Knotenabschnitt.
    pub fn marks(&self, d: usize, fine: usize) -> Vec<f64> {
        let mut k: Vec<f64> = self.k[d][self.deg[d]..=self.n[d]].to_vec();
        k.dedup_by(|a, b| (*a - *b).abs() < 1e-12);
        let mut out = vec![k[0]];
        for w in k.windows(2) {
            (1..=fine).for_each(|i| out.push(w[0] + (w[1] - w[0]) * i as f64 / fine as f64));
        }
        out
    }
    fn tree(&self) -> &[(V3, V2)] {
        self.tree.get_or_init(|| {
            let fine = |d: usize| {
                let spans = self.n[d] - self.deg[d];
                if self.deg[d] == 1 { if spans > 6 { 1 } else { 6 } } else { (24 / spans).max(2) }
            };
            let (u, v) = (self.marks(0, fine(0)), self.marks(1, fine(1)));
            let mut l: Vec<(V3, V2)> = u.iter().flat_map(|a| v.iter().map(move |b| [*a, *b])).map(|q| (self.at(q), q)).collect();
            sort(&mut l, 0);
            l
        })
    }
    /// Nächste Stelle der Fläche zu einem Punkt.
    pub fn near(&self, p: V3) -> V2 {
        let mut best = (f64::INFINITY, [0.0; 2]);
        find(self.tree(), 0, p, &mut best);
        let r = self.range();
        let (mut q, mut off) = self.descend(p, best.1, best.0);
        // Runde Flächen gehen über ihre Naht hinaus auf der anderen Seite weiter.
        for d in 0..2 {
            if (q[d] <= r[d][0] || q[d] >= r[d][1]) && off > 1e-9 && self.shut(d) {
                let mut o = q;
                o[d] = if q[d] <= r[d][0] { r[d][1] } else { r[d][0] };
                let n = self.descend(p, o, dist(self.at(o), p));
                if n.1 < off {
                    (q, off) = n;
                }
            }
        }
        q
    }
    /// Läuft von `q` aus zur nächsten Stelle; `off` ist der Abstand dort.
    fn descend(&self, p: V3, mut q: V2, mut off: f64) -> (V2, f64) {
        let r = self.range();
        for _ in 0..30 {
            let [c, u, v] = self.slope(q);
            let e = sub(p, c);
            let (a, b, d) = (dot(u, u), dot(u, v), dot(v, v));
            // Etwas Dämpfung hält den Schritt auch an entarteten Stellen klein.
            let (a, d) = (a * (1.0 + 1e-9) + 1e-14, d * (1.0 + 1e-9) + 1e-14);
            let det = a * d - b * b;
            if det <= 0.0 {
                break;
            }
            let (x, y) = (dot(u, e), dot(v, e));
            let mut m = [(x * d - y * b) / det, (y * a - x * b) / det];
            // Am Rand nur noch entlang des Rands suchen.
            for i in 0..2 {
                let shut = (q[i] <= r[i][0] && m[i] < 0.0) || (q[i] >= r[i][1] && m[i] > 0.0);
                if shut {
                    m = if i == 0 { [0.0, y / d] } else { [x / a, 0.0] };
                }
            }
            let mut k = 1.0;
            let mut hit = false;
            while k > 1e-3 {
                let n = [0, 1].map(|i| (q[i] + m[i] * k).clamp(r[i][0], r[i][1]));
                let o = dist(self.at(n), p);
                if o < off {
                    hit = off - o > 1e-13 * (1.0 + off);
                    (q, off) = (n, o);
                    break;
                }
                k *= 0.4;
            }
            if !hit {
                break;
            }
        }
        (q, off)
    }
    /// Abstand mit Vorzeichen und Normale an der nächsten Stelle.
    pub fn dist(&self, p: V3) -> (f64, V3) {
        let q = self.near(p);
        let (c, n) = (self.at(q), self.normal(q));
        let d = sub(p, c);
        (len(d) * if dot(d, n) < 0.0 { -1.0 } else { 1.0 }, n)
    }
    pub fn mapped(&self, m: &Map) -> Patch {
        let mut s = Patch { p: self.p.iter().map(|p| m.at(*p)).collect(), tree: OnceLock::new(), k: self.k.clone(), w: self.w.clone(), ..*self };
        // Beim Spiegeln dreht die Normale mit; die zweite Richtung läuft dann rückwärts.
        if m.det() < 0.0 {
            s.turn();
        }
        s
    }
    /// Kehrt die Normale um.
    pub fn turn(&mut self) {
        let n = self.n[1];
        self.p.chunks_exact_mut(n).for_each(<[V3]>::reverse);
        if !self.w.is_empty() {
            self.w.chunks_exact_mut(n).for_each(<[f64]>::reverse);
        }
        let (a, b) = (self.k[1][0], self.k[1][self.k[1].len() - 1]);
        self.k[1].reverse();
        self.k[1].iter_mut().for_each(|v| *v = a + b - *v);
        self.tree = OnceLock::new();
    }
    /// Fläche im Abstand `d` entlang der Normalen.
    pub fn offset(&self, d: f64) -> Option<Patch> {
        let fine = |d: usize| if self.deg[d] == 1 && self.deg[1 - d] == 1 { 1 } else { (12 / (self.n[d] - self.deg[d])).clamp(2, 12) };
        let (u, v) = (self.marks(0, fine(0)), self.marks(1, fine(1)));
        let mut g: Vec<V3> = u.iter().flat_map(|a| v.iter().map(move |b| [*a, *b])).map(|q| mad(self.at(q), self.normal(q), d)).collect();
        // Geschlossene Flächen müssen an der Naht wieder genau zusammentreffen.
        let (n, m) = (u.len(), v.len());
        let mut join = |a: usize, b: usize| { let c = lerp(g[a], g[b], 0.5); (g[a], g[b]) = (c, c) };
        if self.shut(0) {
            (0..m).for_each(|j| join(j, (n - 1) * m + j));
        }
        if self.shut(1) {
            (0..n).for_each(|i| join(i * m, i * m + m - 1));
        }
        Patch::through(&g, [u.len(), v.len()], 1e-3)
    }
    /// Kurve entlang einer Richtung, von `h[0]` bis `h[1]`.
    pub fn pull(c: (usize, &[f64], &[V3], &[f64]), d: V3, h: [f64; 2]) -> Patch {
        let (deg, k, p, w) = c;
        let q = p.iter().flat_map(|p| h.map(|h| mad(*p, d, h))).collect();
        Patch::new([deg, 1], [k.to_vec(), vec![h[0], h[0], h[1], h[1]]], [p.len(), 2], q, w.iter().flat_map(|w| [*w; 2]).collect())
    }
    /// Kurve einmal ganz um eine Achse gedreht.
    pub fn spin(c: (usize, &[f64], &[V3], &[f64]), o: V3, a: V3) -> Patch {
        let (deg, k, p, w) = c;
        let h = std::f64::consts::FRAC_1_SQRT_2;
        let (mut q, mut m) = (vec![], vec![]);
        for i in 0..9 {
            let t = Map::turn(o, a, PI / 4.0 * f64::from(i));
            for (p, w) in p.iter().zip(w) {
                let foot = mad(o, a, dot(sub(*p, o), a));
                let e = sub(t.at(*p), foot);
                q.push(if i % 2 == 1 { mad(foot, e, 1.0 / h) } else { add(foot, e) });
                m.push(w * if i % 2 == 1 { h } else { 1.0 });
            }
        }
        let s = PI / 2.0;
        let ring = vec![0.0, 0.0, 0.0, s, s, 2.0 * s, 2.0 * s, 3.0 * s, 3.0 * s, TAU, TAU, TAU];
        Patch::new([2, deg], [ring, k.to_vec()], [9, p.len()], q, m)
    }
}

/// Sortiert zu einem Suchbaum: Die Mitte jeder Hälfte teilt entlang einer Achse.
fn sort(l: &mut [(V3, V2)], axis: usize) {
    if l.len() < 2 {
        return;
    }
    let m = l.len() / 2;
    l.select_nth_unstable_by(m, |a, b| a.0[axis].total_cmp(&b.0[axis]));
    let (a, b) = l.split_at_mut(m);
    sort(a, (axis + 1) % 3);
    sort(&mut b[1..], (axis + 1) % 3);
}
fn find(l: &[(V3, V2)], axis: usize, p: V3, best: &mut (f64, V2)) {
    if l.is_empty() {
        return;
    }
    let m = l.len() / 2;
    let d = dist(l[m].0, p);
    if d < best.0 {
        *best = (d, l[m].1);
    }
    let s = p[axis] - l[m].0[axis];
    let (a, b) = (&l[..m], &l[m + 1..]);
    let (first, then) = if s < 0.0 { (a, b) } else { (b, a) };
    find(first, (axis + 1) % 3, p, best);
    if s.abs() < best.0 {
        find(then, (axis + 1) % 3, p, best);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wave(n: usize) -> Vec<V3> {
        (0..n).flat_map(|i| (0..n).map(move |j| [i as f64, j as f64])).map(|[a, b]| { let (x, y) = (a * 40.0 / (n - 1) as f64, b * 30.0 / (n - 1) as f64); [x, y, 3.0 * (x / 9.0).sin() * (y / 7.0).cos()] }).collect()
    }
    #[test]
    fn fits_finds_and_offsets() {
        let g = wave(33);
        let p = Patch::through(&g, [33, 33], 1e-3).unwrap();
        // Weniger Kontrollpunkte als Stützpunkte, trotzdem genau.
        assert!(p.p.len() < g.len() / 2, "{}", p.p.len());
        for q in &g {
            assert!(p.dist(*q).0.abs() < 1.1e-3);
        }
        let q = [0.31, 0.62];
        let [c, u, v] = p.slope(q);
        let e = 1e-6;
        assert!(dist(mul(sub(p.at([q[0] + e, q[1]]), c), 1.0 / e), u) < 1e-2 && dist(mul(sub(p.at([q[0], q[1] + e]), c), 1.0 / e), v) < 1e-2);
        let far = mad(c, p.normal(q), 2.5);
        let (d, n) = p.dist(far);
        assert!((d - 2.5).abs() < 1e-6 && dist(n, p.normal(q)) < 1e-4);
        let o = p.offset(1.0).unwrap();
        assert!(o.dist(mad(c, p.normal(q), 1.0)).0.abs() < 2e-3);
        let m = p.mapped(&Map::mirror([0.0; 3], [1.0, 0.0, 0.0]));
        let c = [-far[0], far[1], far[2]];
        assert!((m.dist(c).0 - 2.5).abs() < 1e-6);
        // Runde Gitter schließen sich glatt.
        let g: Vec<V3> = (0..=48).flat_map(|i| [0.0, 5.0].map(|z| { let a = TAU * f64::from(i % 48) / 48.0; [9.0 * a.cos(), 6.0 * a.sin(), z] })).collect();
        let p = Patch::through(&g, [49, 2], 1e-3).unwrap();
        assert!(p.shut(0) && dist(p.normal([0.0, 0.5]), p.normal([1.0, 0.5])) < 1e-3 && p.n[0] < 60, "{} {:?} {:?}", p.n[0], p.normal([0.0, 0.5]), p.normal([1.0, 0.5]));
        for (i, q) in g.iter().enumerate() {
            assert!(p.dist(*q).0.abs() < 1.1e-3, "{i}");
        }
        // Knick bleibt Knick.
        let g: Vec<V3> = (0..9).flat_map(|i| [[i as f64, 0.0, (i as f64 - 4.0).abs()], [i as f64, 5.0, (i as f64 - 4.0).abs()]]).collect();
        let p = Patch::through(&g, [9, 2], 1e-3).unwrap();
        assert_eq!((p.deg, p.n), ([1, 1], [3, 2]));
    }
    #[test]
    fn turned_curves_are_exact() {
        let (c, k) = curve(&[[5.0, 0.0, 0.0], [7.0, 0.0, 4.0], [4.0, 0.0, 9.0], [6.0, 0.0, 12.0]]);
        let w = vec![1.0; c.len()];
        let p = Patch::spin((3, &k, &c, &w), [0.0; 3], [0.0, 0.0, 1.0]);
        assert!(p.shut(0) && !p.shut(1));
        let r = |q: V2| { let c = p.at(q); c[0].hypot(c[1]) };
        for i in 0..20 {
            assert!((r([TAU * f64::from(i) / 20.0, k[4] / 2.0]) - r([0.0, k[4] / 2.0])).abs() < 1e-9);
        }
        let p = Patch::pull((3, &k, &c, &w), [0.0, 1.0, 0.0], [-2.0, 8.0]);
        assert!(p.dist([7.0, 3.0, 4.0]).0.abs() < 1e-9);
    }
}
