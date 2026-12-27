//! Kurven im Raum, wie sie Kanten in STEP-Dateien tragen.

use crate::math::*;

/// Knotenabschnitt, in dem `t` liegt; `n` ist die Zahl der Kontrollpunkte.
pub fn span(k: &[f64], deg: usize, n: usize, t: f64) -> usize {
    let (mut lo, mut hi) = (deg, n);
    while hi - lo > 1 {
        let m = (lo + hi) / 2;
        if k[m] <= t { lo = m } else { hi = m }
    }
    lo
}
/// Die `deg + 1` Basiswerte, die in einem Abschnitt nicht null sind.
pub fn basis(k: &[f64], deg: usize, s: usize, t: f64) -> Vec<f64> {
    let mut b = vec![1.0];
    for d in 1..=deg {
        let mut n = vec![0.0; d + 1];
        for (j, v) in b.iter().enumerate() {
            let i = s + 1 + j - d;
            let (a, c) = (k[i], k[i + d]);
            let w = if c - a > 0.0 { (t - a) / (c - a) } else { 0.0 };
            n[j] += v * (1.0 - w);
            n[j + 1] += v * w;
        }
        b = n;
    }
    b
}

#[derive(Clone, Debug)]
pub enum Curve {
    Line { o: V3, d: V3 },
    /// Kreis oder Ellipse: Mitte und die beiden Halbachsen.
    Round { c: V3, x: V3, y: V3 },
    Spline { deg: usize, k: Vec<f64>, p: Vec<V3>, w: Vec<f64> },
}
impl Curve {
    pub fn mapped(&self, m: &Map) -> Curve {
        match self {
            Curve::Line { o, d } => Curve::Line { o: m.at(*o), d: m.dir(*d) },
            Curve::Round { c, x, y } => Curve::Round { c: m.at(*c), x: m.dir(*x), y: m.dir(*y) },
            Curve::Spline { deg, k, p, w } => Curve::Spline { deg: *deg, k: k.clone(), p: p.iter().map(|p| m.at(*p)).collect(), w: w.clone() },
        }
    }
    pub fn at(&self, t: f64) -> V3 {
        match self {
            Curve::Line { o, d } => mad(*o, *d, t),
            Curve::Round { c, x, y } => mad(mad(*c, *x, t.cos()), *y, t.sin()),
            Curve::Spline { deg, k, p, w } => {
                let t = t.clamp(k[*deg], k[p.len()]);
                let s = span(k, *deg, p.len(), t);
                let (mut q, mut sum) = ([0.0; 3], 0.0);
                for (j, b) in basis(k, *deg, s, t).into_iter().enumerate() {
                    let i = s - deg + j;
                    q = mad(q, p[i], b * w[i]);
                    sum += b * w[i];
                }
                mul(q, 1.0 / sum)
            }
        }
    }
    /// Bereich des Parameters und seine Periode bei geschlossenen Kurven.
    pub fn range(&self) -> ([f64; 2], Option<f64>) {
        match self {
            Curve::Line { .. } => ([f64::NEG_INFINITY, f64::INFINITY], None),
            Curve::Round { .. } => ([0.0, TAU], Some(TAU)),
            Curve::Spline { deg, k, p, .. } => {
                let r = [k[*deg], k[p.len()]];
                let size = Bounds::of(p.iter().copied()).size();
                (r, (dist(self.at(r[0]), self.at(r[1])) < 1e-6 * len(size)).then_some(r[1] - r[0]))
            }
        }
    }
    /// Parameter des nächsten Punkts.
    pub fn find(&self, q: V3) -> f64 {
        match self {
            Curve::Line { o, d } => dot(sub(q, *o), *d) / dot(*d, *d),
            Curve::Round { c, x, y } => {
                let v = sub(q, *c);
                (dot(v, *y) / dot(*y, *y)).atan2(dot(v, *x) / dot(*x, *x)).rem_euclid(TAU)
            }
            Curve::Spline { p, .. } => {
                let [a, b] = self.range().0;
                let n = (p.len() * 4).clamp(16, 400);
                let at = |i: usize| a + (b - a) * i as f64 / n as f64;
                let i = (0..=n).min_by(|x, y| dist(self.at(at(*x)), q).total_cmp(&dist(self.at(at(*y)), q))).unwrap_or(0);
                let (mut lo, mut hi) = (at(i.saturating_sub(1)), at((i + 1).min(n)));
                for _ in 0..60 {
                    let (x, y) = (lo + (hi - lo) * 0.382, lo + (hi - lo) * 0.618);
                    if dist(self.at(x), q) < dist(self.at(y), q) { hi = y } else { lo = x }
                }
                // Enden genau treffen.
                [a, b].into_iter().find(|t| dist(self.at(*t), q) <= dist(self.at((lo + hi) / 2.0), q) + 1e-9).unwrap_or((lo + hi) / 2.0)
            }
        }
    }
    /// Stellen zwischen `a` und `b`, mit denen ein Linienzug höchstens `tol` abweicht.
    pub fn steps(&self, a: f64, b: f64, tol: f64) -> Vec<f64> {
        match self {
            Curve::Line { .. } => vec![a, b],
            Curve::Round { x, y, .. } => {
                // `segments` rechnet mit 0,01 mm.
                let n = ((b - a).abs() / TAU * segments(len(*x).max(len(*y)) * 0.01 / tol) as f64 - 1e-6).ceil().max(1.0) as usize;
                (0..=n).map(|i| a + (b - a) * i as f64 / n as f64).collect()
            }
            Curve::Spline { deg, k, p, .. } => {
                let mut t = vec![a];
                let (lo, hi) = (a.min(b), a.max(b));
                let mut inner: Vec<f64> = k[*deg..=p.len()].iter().copied().filter(|v| *v > lo + 1e-9 * (hi - lo) && *v < hi - 1e-9 * (hi - lo)).collect();
                inner.dedup();
                if a > b {
                    inner.reverse();
                }
                t.extend(inner);
                t.push(b);
                if *deg == 1 {
                    return t;
                }
                let mut out = vec![a];
                for w in t.windows(2) {
                    self.halve(w[0], w[1], tol, 0, &mut out);
                }
                out
            }
        }
    }
    fn halve(&self, a: f64, b: f64, tol: f64, deep: usize, out: &mut Vec<f64>) {
        let (p, q) = (self.at(a), self.at(b));
        let off = |t: f64| {
            let r = self.at(a + (b - a) * t);
            dist(r, crate::solid::near_seg(p, q, r))
        };
        let m = self.at((a + b) / 2.0);
        let bend = dot(unit(sub(m, p)), unit(sub(q, m)));
        if deep < 10 && ([0.25, 0.5, 0.75].into_iter().any(|t| off(t) > tol) || bend < 0.985 && dist(p, q) > tol * 4.0) {
            self.halve(a, (a + b) / 2.0, tol, deep + 1, out);
            self.halve((a + b) / 2.0, b, tol, deep + 1, out);
        } else {
            out.push(b);
        }
    }
}
