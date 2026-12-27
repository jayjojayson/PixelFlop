//! Trägerflächen und ihre Zerlegung in Dreiecke zwischen festen Rändern.

use super::curve::{Curve, basis, span};
use crate::make::{Loop, Region, area2, inside};
use crate::math::*;
use crate::patch::Patch;
use crate::solid::Surf;
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub enum Skin {
    Plane(Frame),
    Cylinder(Frame, f64),
    /// Spitze als Ursprung, Steigung des Radius.
    Cone(Frame, f64),
    Sphere(Frame, f64),
    Torus(Frame, f64, f64),
    /// Kurve entlang einer Richtung.
    Pull(Curve, V3),
    /// Kurve um die z-Achse des Rahmens.
    Spin(Curve, Frame),
    Net { deg: [usize; 2], k: [Vec<f64>; 2], n: [usize; 2], p: Vec<V3>, w: Vec<f64>, shut: [bool; 2] },
}
/// Ein Randpunkt: Nummer der Ecke und Lage im Raum.
pub type Dot = (u32, V3);

impl Skin {
    /// Netz aus Kontrollpunkten.
    pub fn net(deg: [usize; 2], k: [Vec<f64>; 2], n: [usize; 2], p: Vec<V3>, w: Vec<f64>) -> Skin {
        let s = Skin::Net { deg, k, n, p, w, shut: [false; 2] };
        let ([[a, b], [c, d]], near) = (s.range(), 1e-6 * s.size());
        let same = |f: &dyn Fn(f64, bool) -> V3| (0..=6).all(|i| dist(f(f64::from(i) / 6.0, false), f(f64::from(i) / 6.0, true)) < near);
        let is = [same(&|t, e| s.at(if e { b } else { a }, c + (d - c) * t)), same(&|t, e| s.at(a + (b - a) * t, if e { d } else { c }))];
        match s {
            Skin::Net { deg, k, n, p, w, .. } => Skin::Net { deg, k, n, p, w, shut: is },
            s => s,
        }
    }
    /// Wie `net`, aber nur mit passenden Zahlen.
    pub fn checked(deg: [usize; 2], k: [Vec<f64>; 2], n: [usize; 2], p: Vec<V3>, w: Vec<f64>) -> Option<Skin> {
        let ok = (0..2).all(|d| deg[d] > 0 && n[d] > deg[d] && k[d].len() == n[d] + deg[d] + 1 && k[d].is_sorted() && k[d][n[d]] > k[d][deg[d]]) && p.len() == n[0] * n[1] && w.len() == p.len() && w.iter().all(|w| *w > 0.0);
        ok.then(|| Skin::net(deg, k, n, p, w))
    }
    /// Nichts, wenn die Abbildung runde Formen verzerrt.
    pub fn mapped(&self, m: &Map) -> Option<Skin> {
        let k = m.uniform();
        let f = |f: &Frame| Frame { o: m.at(f.o), x: unit(m.dir(f.x)), y: unit(m.dir(f.y)) };
        Some(match self {
            Skin::Plane(p) => {
                let (x, y) = (unit(m.dir(p.x)), m.dir(p.y));
                Skin::Plane(Frame { o: m.at(p.o), x, y: unit(sub(y, mul(x, dot(x, y)))) })
            }
            Skin::Cylinder(a, r) => Skin::Cylinder(f(a), r * k?),
            Skin::Cone(a, t) => {
                k?;
                // Die Spitze bleibt unten, auch wenn gespiegelt wird.
                let mut g = f(a);
                if dot(g.n(), m.dir(a.n())) < 0.0 {
                    g.y = mul(g.y, -1.0);
                }
                Skin::Cone(g, *t)
            }
            Skin::Sphere(a, r) => Skin::Sphere(f(a), r * k?),
            Skin::Torus(a, r, s) => Skin::Torus(f(a), r * k?, s * k?),
            Skin::Pull(c, d) => Skin::Pull(c.mapped(m), m.dir(*d)),
            Skin::Spin(c, a) => {
                k?;
                Skin::Spin(c.mapped(m), f(a))
            }
            Skin::Net { deg, k, n, p, w, shut } => Skin::Net { deg: *deg, k: k.clone(), n: *n, p: p.iter().map(|p| m.at(*p)).collect(), w: w.clone(), shut: *shut },
        })
    }
    pub fn at(&self, u: f64, v: f64) -> V3 {
        match self {
            Skin::Plane(f) => f.at([u, v]),
            Skin::Cylinder(f, r) => f.up(polar([0.0; 2], *r, u), v),
            Skin::Cone(f, k) => f.up(polar([0.0; 2], k * v, u), v),
            Skin::Sphere(f, r) => f.up(polar([0.0; 2], r * v.cos(), u), r * v.sin()),
            Skin::Torus(f, a, b) => f.up(polar([0.0; 2], a + b * v.cos(), u), b * v.sin()),
            Skin::Pull(c, d) => mad(c.at(u), *d, v),
            Skin::Spin(c, f) => {
                let p = c.at(v);
                let q = f.to2(p);
                f.up(polar([0.0; 2], len2(q), angle2(q) + u), f.height(p))
            }
            Skin::Net { deg, k, n, p, w, shut } => {
                // Rundum geschlossene Richtungen laufen weiter, offene enden am Rand.
                let into = |d: usize, t: f64| {
                    let (a, b) = (k[d][deg[d]], k[d][n[d]]);
                    if shut[d] && !(a..=b).contains(&t) { a + (t - a).rem_euclid(b - a) } else { t.clamp(a, b) }
                };
                let (u, v) = (into(0, u), into(1, v));
                let (s, t) = (span(&k[0], deg[0], n[0], u), span(&k[1], deg[1], n[1], v));
                let (a, b) = (basis(&k[0], deg[0], s, u), basis(&k[1], deg[1], t, v));
                let (mut q, mut sum) = ([0.0; 3], 0.0);
                for (i, x) in a.iter().enumerate() {
                    for (j, y) in b.iter().enumerate() {
                        let m = (s - deg[0] + i) * n[1] + t - deg[1] + j;
                        q = mad(q, p[m], x * y * w[m]);
                        sum += x * y * w[m];
                    }
                }
                mul(q, 1.0 / sum)
            }
        }
    }
    /// Behält die Fläche ihre Außenseite, obwohl die Abbildung spiegelt? Flächen mit eigener Achse tun das, alle anderen wenden sich mit.
    pub fn keeps(&self, m: &Map) -> bool {
        m.det() < 0.0 && matches!(self, Skin::Cylinder(..) | Skin::Cone(..) | Skin::Sphere(..) | Skin::Torus(..))
    }
    /// Erkennt Ebenen, Zylinder, Kegel, Kugeln und Ringe, die als Netz, gezogene oder gedrehte Kurve beschrieben sind.
    /// Zeigt die einfache Form zur anderen Seite, wechselt `turned`.
    pub fn simple(self, turned: &mut bool) -> Skin {
        let r = match &self {
            Skin::Net { .. } => self.range(),
            Skin::Pull(c, _) | Skin::Spin(c, _) => {
                let r = if let Curve::Line { .. } = c { [0.0, 1.0] } else { c.range().0 };
                if let Skin::Pull(..) = self { [r, [0.0, 1.0]] } else { [[0.3, 2.4], r] }
            }
            _ => return self,
        };
        // Stellen im Inneren, Pole und Nähte bleiben außen vor.
        let go = |d: usize, t: f64| r[d][0] + (r[d][1] - r[d][0]) * t;
        let mut l: Vec<(V3, V3)> = vec![];
        for i in 0..7 {
            for j in 0..7 {
                let (s, t) = (0.03 + 0.94 * f64::from(i) / 6.0, 0.03 + 0.94 * f64::from(j) / 6.0);
                let at = |s: f64, t: f64| self.at(go(0, s), go(1, t));
                let e = 1e-4;
                let n = cross(sub(at(s + e, t), at(s - e, t)), sub(at(s, t + e), at(s, t - e)));
                if len(n) > 0.0 {
                    l.push((at(s, t), unit(n)));
                }
            }
        }
        let size = len(Bounds::of(l.iter().map(|p| p.0)).size());
        if l.len() < 40 || size < 1e-9 {
            return self;
        }
        let (p, n) = l[0];
        let far = l.iter().max_by(|a, b| dist(a.1, n).total_cmp(&dist(b.1, n))).copied().unwrap_or(l[0]);
        let mut list: Vec<Skin> = vec![];
        if dist(far.1, n) < 1e-5 {
            list.push(Skin::Plane(Frame::on(p, n)));
        } else {
            // Kugel: alle Normalen gehen durch die Mitte.
            let r = dot(sub(far.0, p), sub(far.1, n)) / dot(sub(far.1, n), sub(far.1, n));
            list.push(Skin::Sphere(Frame { o: mad(p, n, -r), ..Frame::XY }, r.abs()));
            // Zylinder und Kegel: Alle Normalen haben denselben Winkel zur Achse.
            let third = l.iter().map(|q| cross(sub(far.1, n), sub(q.1, n))).max_by(|a, b| len(*a).total_cmp(&len(*b))).unwrap_or(n);
            let a = if len(third) > 1e-6 { unit(third) } else { unit(cross(n, far.1)) };
            let h = dot(n, a);
            let flat = |v: V3| sub(v, mul(a, dot(v, a)));
            if h.abs() < 1e-5 {
                let r = dot(flat(sub(far.0, p)), sub(far.1, n)) / dot(sub(far.1, n), sub(far.1, n));
                list.push(Skin::Cylinder(Frame::on(mad(p, n, -r), a), r.abs()));
            } else if h.abs() < 0.9999 {
                // Die Spitze liegt auf allen Berührebenen.
                let q = l.iter().max_by(|x, y| dot(cross(n, far.1), x.1).abs().total_cmp(&dot(cross(n, far.1), y.1).abs())).copied().unwrap_or(far);
                let det = dot(n, cross(far.1, q.1));
                if det.abs() > 1e-6 {
                    let s = add(add(mul(cross(far.1, q.1), dot(p, n)), mul(cross(q.1, n), dot(far.0, far.1))), mul(cross(n, far.1), dot(q.0, q.1)));
                    let o = mul(s, 1.0 / det);
                    let a = if dot(sub(p, o), a) < 0.0 { mul(a, -1.0) } else { a };
                    list.push(Skin::Cone(Frame::on(o, a), h.abs() / (1.0 - h * h).sqrt()));
                }
            }
            if let Skin::Spin(Curve::Round { c, x, y }, f) = &self {
                let (r, q) = (len(*x), f.to2(*c));
                if (len(*y) - r).abs() < 1e-6 * r && dot(cross(*x, *y), f.n()).abs() < 1e-6 * r * r && len2(q) > r {
                    let (e, o) = (unit(sub(f.at(q), f.o)), mad(f.o, f.n(), f.height(*c)));
                    list.push(Skin::Torus(Frame { o, x: e, y: cross(f.n(), e) }, len2(q), r));
                }
            }
        }
        for s in list {
            let f = s.surf();
            if l.iter().all(|q| f.dist(q.0).is_some_and(|d| d.0.abs() < 1e-6 * size)) {
                *turned ^= f.dist(p).is_some_and(|d| dot(d.1, n) < 0.0);
                return s;
            }
        }
        self
    }
    pub fn surf(&self) -> Surf {
        match self {
            Skin::Plane(f) => Surf::plane(f.o, f.n()),
            Skin::Cylinder(f, r) => Surf::Cylinder { o: f.o, a: f.n(), r: *r },
            Skin::Cone(f, k) => Surf::Cone { o: f.o, a: f.n(), k: *k },
            Skin::Sphere(f, r) => Surf::Sphere { c: f.o, r: *r },
            Skin::Torus(f, a, b) if b < a => Surf::Torus { c: f.o, a: f.n(), big: *a, small: *b },
            _ => Surf::Free,
        }
    }
    /// Dieselbe Fläche als Netz aus Kontrollpunkten, soweit sie keine einfache Form hat. `on` begrenzt offene Richtungen.
    pub fn patch(&self, on: impl Iterator<Item = V3>) -> Option<Patch> {
        match self {
            Skin::Net { deg, k, n, p, w, .. } => Some(Patch::new(*deg, k.clone(), *n, p.clone(), w.clone())),
            Skin::Pull(Curve::Spline { deg, k, p, w }, d) => {
                let (o, l) = (p[0], dot(*d, *d));
                let (lo, hi) = on.map(|q| dot(sub(q, o), *d) / l).fold((f64::INFINITY, f64::NEG_INFINITY), |r, h| (r.0.min(h), r.1.max(h)));
                // Die Kurve darf aus ihrer Ebene ragen; etwas Zugabe deckt das ab.
                let own = p.iter().map(|q| (dot(sub(*q, o), *d) / l).abs()).fold(0.0, f64::max);
                (hi > lo).then(|| Patch::pull((*deg, k, p, w), *d, [lo - own, hi + own]))
            }
            Skin::Spin(Curve::Spline { deg, k, p, w }, f) => Some(Patch::spin((*deg, k, p, w), f.o, f.n())),
            _ => None,
        }
    }
    /// Perioden in beiden Richtungen.
    fn period(&self) -> [Option<f64>; 2] {
        match self {
            Skin::Plane(_) => [None; 2],
            Skin::Cylinder(..) | Skin::Cone(..) | Skin::Sphere(..) => [Some(TAU), None],
            Skin::Torus(..) => [Some(TAU); 2],
            Skin::Pull(c, _) => [c.range().1, None],
            Skin::Spin(c, _) => [Some(TAU), c.range().1],
            Skin::Net { shut, .. } => {
                let r = self.range();
                [0, 1].map(|d| shut[d].then_some(r[d][1] - r[d][0]))
            }
        }
    }
    fn size(&self) -> f64 {
        if let Skin::Net { p, .. } = self { len(Bounds::of(p.iter().copied()).size()) } else { 1.0 }
    }
    fn range(&self) -> [[f64; 2]; 2] {
        match self {
            Skin::Net { deg, k, n, .. } => [[k[0][deg[0]], k[0][n[0]]], [k[1][deg[1]], k[1][n[1]]]],
            Skin::Pull(c, _) => [c.range().0, [f64::NEG_INFINITY, f64::INFINITY]],
            Skin::Spin(c, _) => [[0.0, TAU], c.range().0],
            Skin::Torus(..) => [[0.0, TAU]; 2],
            Skin::Sphere(..) => [[0.0, TAU], [-PI / 2.0, PI / 2.0]],
            _ => [[0.0, TAU], [f64::NEG_INFINITY, f64::INFINITY]],
        }
    }
    /// Parameter zu einem Punkt; `last` ist der vorige am Rand entlang.
    fn uv(&self, p: V3, last: Option<V2>, seeds: &[(V2, V3)]) -> V2 {
        match self {
            Skin::Plane(f) => f.to2(p),
            Skin::Cylinder(f, _) | Skin::Cone(f, _) => [angle2(f.to2(p)), f.height(p)],
            Skin::Sphere(f, _) => {
                let q = f.to2(p);
                [angle2(q), f.height(p).atan2(len2(q))]
            }
            Skin::Torus(f, a, _) => {
                let q = f.to2(p);
                [angle2(q), f.height(p).atan2(len2(q) - a)]
            }
            Skin::Pull(c, d) => {
                // Quer zur Zugrichtung vergleichen; der Fußpunkt auf der Kurve ergibt die Höhe.
                if let Curve::Line { .. } | Curve::Round { .. } = c {
                    if let Curve::Round { x, y, .. } = c {
                        if dot(cross(*x, *y), *d).abs() > 1e-9 {
                            let n = cross(*x, *y);
                            let v = dot(sub(p, c.at(0.0)), n) / dot(*d, n);
                            return [c.find(mad(p, *d, -v)), v];
                        }
                    }
                }
                self.newton(p, last, seeds)
            }
            Skin::Spin(c, f) => {
                // In die Halbebene der Kurve drehen und dort den nächsten Punkt suchen.
                let (r, h) = (len2(f.to2(p)), f.height(p));
                let same = |t: f64| {
                    let q = c.at(t);
                    dist2([len2(f.to2(q)), f.height(q)], [r, h])
                };
                let v = match c {
                    Curve::Line { o, d } => {
                        let (a, b) = ([len2(f.to2(*o)), f.height(*o)], [len2(f.to2(add(*o, *d))), f.height(add(*o, *d))]);
                        let e = sub2(b, a);
                        dot2(sub2([r, h], a), e) / dot2(e, e)
                    }
                    _ => {
                        let [a, b] = c.range().0;
                        let n = 200;
                        let i = (0..=n).min_by(|x, y| same(a + (b - a) * f64::from(*x) / f64::from(n)).total_cmp(&same(a + (b - a) * f64::from(*y) / f64::from(n)))).unwrap_or(0);
                        let (mut lo, mut hi) = (a + (b - a) * f64::from((i - 1).max(0)) / f64::from(n), a + (b - a) * f64::from((i + 1).min(n)) / f64::from(n));
                        for _ in 0..50 {
                            let (x, y) = (lo + (hi - lo) * 0.382, lo + (hi - lo) * 0.618);
                            if same(x) < same(y) { hi = y } else { lo = x }
                        }
                        (lo + hi) / 2.0
                    }
                };
                [angle2(f.to2(p)) - angle2(f.to2(c.at(v))), v]
            }
            Skin::Net { .. } => self.newton(p, last, seeds),
        }
    }
    fn newton(&self, p: V3, last: Option<V2>, seeds: &[(V2, V3)]) -> V2 {
        let [ru, rv] = self.range();
        let step = [if ru[0].is_finite() { (ru[1] - ru[0]) * 1e-5 } else { 1e-4 }, if rv[0].is_finite() { (rv[1] - rv[0]) * 1e-5 } else { 1e-4 }];
        let go = |mut q: V2| {
            for _ in 0..25 {
                let c = self.at(q[0], q[1]);
                let side = |i: usize| {
                    let mut a = q;
                    let r = if i == 0 { ru } else { rv };
                    // Am Ende des Bereichs rückwärts messen.
                    let h = if a[i] + step[i] > r[1] { -step[i] } else { step[i] };
                    a[i] += h;
                    mul(sub(self.at(a[0], a[1]), c), 1.0 / h)
                };
                let (du, dv, e) = (side(0), side(1), sub(p, c));
                let (a, b, d) = (dot(du, du), dot(du, dv), dot(dv, dv));
                let det = a * d - b * b;
                if det.abs() < 1e-18 {
                    break;
                }
                let (x, y) = (dot(du, e), dot(dv, e));
                let m = [(x * d - y * b) / det, (y * a - x * b) / det];
                let n = [(q[0] + m[0]).clamp(ru[0], ru[1]), (q[1] + m[1]).clamp(rv[0], rv[1])];
                let done = dist2(n, q) < 1e-12;
                q = n;
                if done {
                    break;
                }
            }
            (dist(self.at(q[0], q[1]), p), q)
        };
        let mut best = (f64::INFINITY, [0.0; 2]);
        if let Some(l) = last {
            // Zurück in den Bereich, falls der Rand über die Naht gelaufen ist.
            let w = self.period();
            let r = [ru, rv];
            let l = [0, 1].map(|i| if let Some(t) = w[i] { r[i][0] + (l[i] - r[i][0]).rem_euclid(t) } else { l[i] });
            best = go(l);
        }
        if best.0 > 1e-4 * self.size() {
            let mut near: Vec<(f64, V2)> = seeds.iter().map(|s| (dist(s.1, p), s.0)).collect();
            near.sort_by(|a, b| a.0.total_cmp(&b.0));
            for s in near.iter().take(4) {
                let g = go(s.1);
                if g.0 < best.0 {
                    best = g;
                }
            }
        }
        best.1
    }
    /// Punkte auf der Fläche, von denen aus die Suche beginnt.
    fn seeds(&self, on: &[V3]) -> Vec<(V2, V3)> {
        let [u, mut v] = match self {
            Skin::Net { .. } | Skin::Pull(..) => self.range(),
            _ => return vec![],
        };
        let mut u = u;
        if let Skin::Pull(c, d) = self {
            let h: Vec<f64> = on.iter().map(|p| dot(sub(*p, c.at(if u[0].is_finite() { u[0] } else { 0.0 })), *d) / dot(*d, *d)).collect();
            v = [h.iter().copied().fold(f64::INFINITY, f64::min), h.iter().copied().fold(f64::NEG_INFINITY, f64::max)];
            if !u[0].is_finite() {
                let h: Vec<f64> = on.iter().map(|p| c.find(*p)).collect();
                u = [h.iter().copied().fold(f64::INFINITY, f64::min), h.iter().copied().fold(f64::NEG_INFINITY, f64::max)];
            }
        }
        let n = 24;
        (0..=n)
            .flat_map(|i| (0..=n).map(move |j| (i, j)))
            .map(|(i, j)| {
                let q = [u[0] + (u[1] - u[0]) * f64::from(i) / f64::from(n), v[0] + (v[1] - v[0]) * f64::from(j) / f64::from(n)];
                (q, self.at(q[0], q[1]))
            })
            .collect()
    }
    /// Stelle, an der die Fläche in `u` zusammenläuft: ihr `v`.
    fn pole(&self, p: V3, tol: f64) -> Option<f64> {
        match self {
            Skin::Sphere(f, r) => (len2(f.to2(p)) < tol).then(|| f.height(p).signum() * PI / 2.0).filter(|_| (dist(p, f.o) - r).abs() < tol * 4.0),
            Skin::Cone(f, _) => (dist(p, f.o) < tol).then_some(0.0),
            Skin::Spin(c, f) => (len2(f.to2(p)) < tol).then(|| {
                let [a, b] = c.range().0;
                if a.is_finite() && dist(c.at(a), p) < dist(c.at(b), p) { a } else if a.is_finite() { b } else { c.find(p) }
            }),
            _ => None,
        }
    }
    /// Beide Pole als Punkte, soweit vorhanden.
    fn poles(&self) -> [Option<(f64, V3)>; 2] {
        match self {
            Skin::Sphere(f, r) => [Some((-PI / 2.0, f.up([0.0; 2], -r))), Some((PI / 2.0, f.up([0.0; 2], *r)))],
            Skin::Cone(f, _) => [Some((0.0, f.o)), None],
            Skin::Spin(c, f) => {
                let [a, b] = c.range().0;
                [a, b].map(|t| Some(t).filter(|t| t.is_finite()).map(|t| (t, c.at(t))).filter(|p| len2(f.to2(p.1)) < 1e-6))
            }
            _ => [None; 2],
        }
    }
    /// Schrittweiten für Stützpunkte im Inneren; unendlich heißt keine nötig.
    fn steps(&self, b: &[[f64; 2]; 2], tol: f64) -> [f64; 2] {
        let round = |r: f64| TAU / segments(r * 0.01 / tol) as f64;
        match self {
            Skin::Plane(_) | Skin::Cylinder(..) | Skin::Cone(..) => [f64::INFINITY; 2],
            Skin::Sphere(_, r) => [round(*r), round(*r)],
            Skin::Torus(_, a, r) => [round(a + r), round(*r)],
            Skin::Pull(..) => [f64::INFINITY; 2],
            Skin::Spin(Curve::Line { .. }, _) => [f64::INFINITY; 2],
            _ => {
                // So fein teilen, bis die Mitte jeder Strecke nahe genug an der Fläche liegt.
                [0, 1].map(|d| {
                    let (r, o) = (b[d], b[1 - d]);
                    let mut n = 1;
                    while n < 64 {
                        let h = (r[1] - r[0]) / n as f64;
                        let fine = (0..=4).all(|i| {
                            let q = o[0] + (o[1] - o[0]) * f64::from(i) / 4.0;
                            let at = |t: f64| if d == 0 { self.at(t, q) } else { self.at(q, t) };
                            (0..n).all(|j| {
                                let t = r[0] + h * j as f64;
                                let (a, m, c) = (at(t), at(t + h / 2.0), at(t + h));
                                dist(m, crate::solid::near_seg(a, c, m)) < tol * 1.5 && (dist(a, c) < tol * 4.0 || dot(unit(sub(m, a)), unit(sub(c, m))) > 0.985)
                            })
                        });
                        if fine {
                            break;
                        }
                        n *= 2;
                    }
                    if n == 1 { f64::INFINITY } else { (r[1] - r[0]) / n as f64 }
                })
            }
        }
    }

    /// Zerlegt die Fläche zwischen ihren Rändern. `new` vergibt Nummern für Punkte im Inneren.
    /// Die Ränder laufen so, dass die Fläche links liegt, wenn die Normale `du × dv` zum Betrachter zeigt.
    pub fn mesh(&self, loops: &[Vec<Dot>], tol: f64, new: &mut dyn FnMut(V3) -> u32) -> Option<Vec<[u32; 3]>> {
        let all: Vec<V3> = loops.iter().flatten().map(|d| d.1).collect();
        let seeds = self.seeds(&all);
        let w = self.period();
        // Ränder in die Ebene der Parameter abrollen.
        let mut open: Vec<(Vec<(u32, V2)>, V2)> = vec![];
        let mut shut: Vec<Vec<(u32, V2)>> = vec![];
        for l in loops {
            let mut out: Vec<(u32, V2)> = vec![];
            let n = l.len();
            if n == 0 {
                continue;
            }
            // Nicht an einem Pol beginnen, dort ist die Richtung unbekannt.
            let start = (0..n).find(|i| self.pole(l[*i].1, tol).is_none())?;
            let mut held: Option<(u32, f64)> = None;
            for i in 0..=n {
                let d = l[(start + i) % n];
                let last = out.last().map(|x| x.1);
                if let Some(v) = self.pole(d.1, tol) {
                    out.push((d.0, [last?[0], v]));
                    held = Some((d.0, v));
                    continue;
                }
                let mut q = self.uv(d.1, last, &seeds);
                if let Some(o) = last {
                    for k in 0..2 {
                        if let Some(t) = w[k] {
                            q[k] += ((o[k] - q[k]) / t).round() * t;
                        }
                    }
                    if let Some((id, v)) = held.take() {
                        // Am oberen Pol läuft der Rand rückwärts, am unteren vorwärts.
                        let t = w[0].unwrap_or(TAU);
                        let up = out[out.len() - 2].1[1] < v;
                        let turn = (q[0] - o[0]).rem_euclid(t);
                        let turn = if turn > t - 1e-6 { 0.0 } else { turn };
                        q[0] = o[0] + if up { if turn < 1e-6 { -t } else { turn - t } } else if turn < 1e-6 { t } else { turn };
                        out.push((id, [q[0], v]));
                    }
                }
                out.push((d.0, q));
            }
            // Der letzte Punkt ist wieder der erste; der Unterschied zeigt, ob der Rand herumläuft.
            let end = out.pop()?.1;
            let run = sub2(end, out[0].1);
            let turns = [0, 1].map(|k| w[k].map_or(0.0, |t| (run[k] / t).round() * t));
            if turns == [0.0; 2] { shut.push(out) } else { open.push((out, turns)) }
        }
        let mut poly: Vec<Vec<(u32, V2)>> = vec![];
        // Läuft alles in v herum, die Richtungen für die Rechnung tauschen.
        let axis = usize::from(!open.is_empty() && open.iter().all(|o| o.1[0] == 0.0));
        if !open.is_empty() {
            open.sort_by(|a, b| b.1[axis].total_cmp(&a.1[axis]));
            let t = w[axis]?;
            if open.len() == 1 {
                let (l, r) = open.remove(0);
                // Nur ein umlaufender Rand: Die Fläche reicht bis zum Pol auf der linken Seite.
                let up = r[axis] > 0.0;
                let mid = l.iter().map(|p| p.1[1]).sum::<f64>() / l.len() as f64;
                let pole = self.poles().into_iter().flatten().filter(|p| (p.0 > mid) == up).min_by(|a, b| (a.0 - mid).abs().total_cmp(&(b.0 - mid).abs()))?;
                let id = l.iter().find(|p| self.pole(self.at(p.1[0], p.1[1]), tol).is_some()).map_or_else(|| new(pole.1), |p| p.0);
                let first = l[0];
                let mut p = l;
                let end = [first.1[0] + r[0], first.1[1]];
                let side = self.seam(&p, end, [end[0], pole.0], tol, new);
                p.push((first.0, end));
                p.extend(&side);
                p.push((id, [end[0], pole.0]));
                p.push((id, [first.1[0], pole.0]));
                p.extend(side.iter().rev().map(|s| (s.0, sub2(s.1, [r[0], 0.0]))));
                poly.push(p);
            } else {
                if open.len() != 2 || (open[0].1[axis] + open[1].1[axis]).abs() > 1e-6 {
                    return None;
                }
                let (mut b, _) = open.pop()?;
                let (mut a, r) = open.pop()?;
                let first = a[0];
                a.push((first.0, add2(first.1, r)));
                let end = add2(first.1, r);
                // Der Gegenrand läuft zurück; er beginnt dort, wo der erste endet.
                let gap = |q: f64| { let d = (q - end[axis]).rem_euclid(t); d.min(t - d) };
                let k = (0..b.len()).min_by(|x, y| gap(b[*x].1[axis]).total_cmp(&gap(b[*y].1[axis])))?;
                let n = b.len();
                let mut wrap: Vec<(u32, V2)> = vec![];
                for i in 0..=n {
                    let (id, mut q) = b[(k + i) % n];
                    let o = wrap.last().map_or(end[axis], |l| l.1[axis]);
                    q[axis] += ((o - q[axis]) / t).round() * t;
                    if i == n {
                        q[axis] = wrap[0].1[axis] - t;
                        q[1 - axis] = wrap[0].1[1 - axis];
                    }
                    wrap.push((id, q));
                }
                b.clear();
                // Beide Ränder in dieselbe Lage der anderen Richtung bringen.
                if let Some(t) = w[1 - axis] {
                    let m = 1 - axis;
                    let d = wrap[0].1[m] - end[m];
                    // Mit dem Umlauf in u liegt die Fläche darüber, mit dem in v links davon.
                    let want = if axis == 0 { d.rem_euclid(t) } else { -(-d).rem_euclid(t) };
                    wrap.iter_mut().for_each(|q| q.1[m] += want - d);
                }
                let all: Vec<(u32, V2)> = a.iter().chain(&wrap).copied().collect();
                let side = self.seam(&all, end, wrap[0].1, tol, new);
                a.extend(&side);
                a.extend(wrap);
                a.extend(side.iter().rev().map(|s| (s.0, sub2(s.1, r))));
                poly.push(a);
            }
        } else if shut.is_empty() {
            // Ohne Rand: ganze Kugel oder ganzer Ring.
            poly.push(self.full(tol, new)?);
        } else {
            let k = (0..shut.len()).max_by(|a, b| {
                let size = |l: &[(u32, V2)]| area2(&l.iter().map(|p| p.1).collect::<Vec<_>>());
                size(&shut[*a]).total_cmp(&size(&shut[*b]))
            })?;
            poly.push(shut.swap_remove(k));
        }
        let outer: Vec<V2> = poly[0].iter().map(|p| p.1).collect();
        if area2(&outer) <= 0.0 {
            return None;
        }
        // Löcher um ganze Perioden verschieben, bis sie im äußeren Rand liegen.
        for l in shut {
            let hit = (-2..=2).flat_map(|i| (-2..=2).map(move |j| [f64::from(i), f64::from(j)])).filter(|m| (0..2).all(|k| w[k].is_some() || m[k] == 0.0)).map(|m| [m[0] * w[0].unwrap_or(0.0), m[1] * w[1].unwrap_or(0.0)]).find(|m| inside(&outer, add2(l[0].1, *m)))?;
            poly.push(l.into_iter().map(|(i, q)| (i, add2(q, hit))).collect());
        }
        self.fill(&poly, tol, new)
    }
    /// Punkte auf der Naht zwischen zwei Rändern; beide Seiten benutzen dieselben.
    fn seam(&self, all: &[(u32, V2)], p: V2, q: V2, tol: f64, new: &mut dyn FnMut(V3) -> u32) -> Vec<(u32, V2)> {
        let mut b = [0, 1].map(|k| [p[k].min(q[k]), p[k].max(q[k])]);
        all.iter().for_each(|x| (0..2).for_each(|k| b[k] = [b[k][0].min(x.1[k]), b[k][1].max(x.1[k])]));
        let s = self.steps(&b, tol);
        let n = (0..2).map(|k| if s[k].is_finite() { ((q[k] - p[k]).abs() / s[k]).ceil() as usize } else { 1 }).max().unwrap_or(1).min(400);
        (1..n)
            .map(|i| {
                let x = lerp2(p, q, i as f64 / n as f64);
                (new(self.at(x[0], x[1])), x)
            })
            .collect()
    }
    /// Rechteck aller Parameter mit gemeinsamen Nummern an den Nähten.
    fn full(&self, tol: f64, new: &mut dyn FnMut(V3) -> u32) -> Option<Vec<(u32, V2)>> {
        let [[a, b], [c, d]] = self.range();
        if !(a.is_finite() && c.is_finite()) {
            return None;
        }
        let s = self.steps(&[[a, b], [c, d]], tol);
        let w = self.period();
        w[0]?;
        let count = |r: [f64; 2], s: f64| if s.is_finite() { ((r[1] - r[0]) / s).ceil() as usize } else { 8 };
        let (n, m) = (count([a, b], s[0]), count([c, d], s[1]));
        let v = |j: usize| c + (d - c) * j as f64 / m as f64;
        let u = |i: usize| a + (b - a) * i as f64 / n as f64;
        let mut left: Vec<u32> = (0..=m).map(|j| new(self.at(a, v(j)))).collect();
        let mut low: Vec<u32> = (0..=n).map(|i| if self.poles()[0].is_some() || i == 0 || i == n { left[0] } else { new(self.at(u(i), c)) }).collect();
        let high: Vec<u32> = if w[1].is_some() { left[m] = left[0]; low.clone() } else { (0..=n).map(|i| if self.poles()[1].is_some() || i == 0 || i == n { left[m] } else { new(self.at(u(i), d)) }).collect() };
        low[n] = left[0];
        let mut p: Vec<(u32, V2)> = (0..n).map(|i| (low[i], [u(i), c])).collect();
        p.extend((0..m).map(|j| (left[j], [b, v(j)])));
        p.extend((1..=n).rev().map(|i| (high[i], [u(i), d])));
        p.extend((1..=m).rev().map(|j| (left[j], [a, v(j)])));
        Some(p)
    }
    fn fill(&self, poly: &[Vec<(u32, V2)>], tol: f64, new: &mut dyn FnMut(V3) -> u32) -> Option<Vec<[u32; 3]>> {
        let mut b = [[f64::INFINITY, f64::NEG_INFINITY]; 2];
        poly.iter().flatten().map(|p| p.1).for_each(|p| (0..2).for_each(|k| b[k] = [b[k][0].min(p[k]), b[k][1].max(p[k])]));
        let mid = [(b[0][0] + b[0][1]) / 2.0, (b[1][0] + b[1][1]) / 2.0];
        // Maßstab der Parameter, damit gleich lange Wege gleich lang erscheinen.
        let speed = |k: usize| {
            let h = (b[k][1] - b[k][0]).max(1e-12) * 1e-3;
            let mut e = mid;
            e[k] += h;
            (dist(self.at(mid[0], mid[1]), self.at(e[0], e[1])) / h).max(1e-9)
        };
        let step = self.steps(&b, tol);
        // Ein Pol ist hier eine lange Strecke; sie braucht so viele Punkte wie die Reihe daneben.
        let mut poly = poly.to_vec();
        for l in &mut poly {
            let n = l.len();
            let mut out = vec![];
            for i in 0..n {
                let (p, e) = (l[i], l[(i + 1) % n]);
                out.push(p);
                if p.0 == e.0 && step[0].is_finite() {
                    let k = ((e.1[0] - p.1[0]).abs() / step[0]).ceil().max(1.0) as usize;
                    out.extend((1..k).map(|j| (p.0, lerp2(p.1, e.1, j as f64 / k as f64))));
                }
            }
            *l = out;
        }
        let mut ids: Vec<u32> = poly.iter().flatten().map(|p| p.0).collect();
        let mut q: Vec<V2> = poly.iter().flatten().map(|p| p.1).collect();
        let ruled = matches!(self, Skin::Cylinder(..) | Skin::Cone(..) | Skin::Pull(..) | Skin::Spin(Curve::Line { .. }, _));
        let mut m = [speed(0), speed(1)];
        if ruled {
            // Gerade Mantellinien: Kanten sollen ihnen folgen.
            m[1] = m[0] * (b[0][1] - b[0][0]) / (b[1][1] - b[1][0]).max(1e-12) * 1e-3;
        }
        let flat = |p: V2| [p[0] * m[0], p[1] * m[1]];
        let sizes: Vec<usize> = poly.iter().map(Vec::len).collect();
        let mut at = 0;
        let mut l: Vec<Loop> = sizes
            .iter()
            .map(|n| {
                at += n;
                Loop::polygon(q[at - n..at].iter().map(|p| flat(*p)).collect())
            })
            .collect();
        // Region würde Ränder umdrehen; ihre Richtung stimmt schon.
        let r = Region { outer: l.remove(0), holes: l, ..Region::default() };
        let mut t: Vec<[u32; 3]> = r.fill().into_iter().filter(|t| t[0] != t[1] && t[1] != t[2] && t[0] != t[2]).collect();
        if t.is_empty() {
            return None;
        }
        if !matches!(self, Skin::Plane(_)) {
            let mut fixed: HashMap<(u32, u32), ()> = HashMap::new();
            let mut s = 0;
            for n in &sizes {
                (0..*n).for_each(|i| _ = fixed.insert(((s + i) as u32, (s + (i + 1) % n) as u32), ()));
                s += n;
            }
            let mut pts: Vec<V2> = q.iter().map(|p| flat(*p)).collect();
            let mut net = Net::new(&mut t, &fixed);
            net.relax(&pts);
            if step.iter().any(|s| s.is_finite()) {
                let count = |k: usize| if step[k].is_finite() { ((b[k][1] - b[k][0]) / step[k] - 1e-6).ceil().max(1.0) as usize } else { 1 };
                let (n, k) = (count(0).min(400), count(1).min(400));
                let near = |p: V2| {
                    let h = 0.35 * ((b[0][1] - b[0][0]) / n as f64 * m[0]).min((b[1][1] - b[1][0]) / k as f64 * m[1]);
                    r.loops().any(|l| (0..l.pts.len()).any(|i| {
                        let (a, b) = (l.pts[i], l.pts[(i + 1) % l.pts.len()]);
                        let d = sub2(b, a);
                        let t = (dot2(sub2(p, a), d) / dot2(d, d).max(1e-300)).clamp(0.0, 1.0);
                        dist2(p, lerp2(a, b, t)) < h
                    }))
                };
                for i in 0..=n {
                    for j in 0..=k {
                        // Ein wenig versetzt, damit kein Punkt genau auf einer Kante landet.
                        let off = |a: usize| ((i * 7 + j * 13) * a % 17) as f64 * 2e-4 - 1.6e-3;
                        let p = [b[0][0] + (b[0][1] - b[0][0]) * (i as f64 + off(3)) / n as f64, b[1][0] + (b[1][1] - b[1][0]) * (j as f64 + off(5)) / k as f64];
                        let f = flat(p);
                        if r.contains(f) && !near(f) {
                            let id = pts.len() as u32;
                            pts.push(f);
                            if net.insert(&pts, id) {
                                q.push(p);
                                ids.push(new(self.at(p[0], p[1])));
                            } else {
                                pts.pop();
                            }
                        }
                    }
                }
            }
            t = net.done();
        }
        Some(t.into_iter().map(|t| t.map(|i| ids[i as usize])).filter(|t| t[0] != t[1] && t[1] != t[2] && t[0] != t[2]).collect())
    }
}

/// Dreiecksnetz in der Ebene, dessen freie Kanten sich umlegen lassen.
struct Net<'a> {
    t: Vec<[u32; 3]>,
    half: HashMap<(u32, u32), u32>,
    fixed: &'a HashMap<(u32, u32), ()>,
    last: usize,
}
impl<'a> Net<'a> {
    fn new(t: &mut Vec<[u32; 3]>, fixed: &'a HashMap<(u32, u32), ()>) -> Net<'a> {
        let t = std::mem::take(t);
        let mut half = HashMap::new();
        for (i, t) in t.iter().enumerate() {
            (0..3).for_each(|k| _ = half.insert((t[k], t[(k + 1) % 3]), i as u32));
        }
        Net { t, half, fixed, last: 0 }
    }
    fn done(self) -> Vec<[u32; 3]> {
        self.t
    }
    fn set(&mut self, i: u32, t: [u32; 3]) {
        if i as usize == self.t.len() { self.t.push(t) } else { self.t[i as usize] = t }
        (0..3).for_each(|k| _ = self.half.insert((t[k], t[(k + 1) % 3]), i));
    }
    /// Legt eine Kante um, wenn das bessere Dreiecke ergibt.
    fn flip(&mut self, p: &[V2], a: u32, b: u32) -> Option<[(u32, u32); 4]> {
        if self.fixed.contains_key(&(a, b)) || self.fixed.contains_key(&(b, a)) {
            return None;
        }
        let (i, j) = (*self.half.get(&(a, b))?, *self.half.get(&(b, a))?);
        let c = *self.t[i as usize].iter().find(|v| **v != a && **v != b)?;
        let d = *self.t[j as usize].iter().find(|v| **v != a && **v != b)?;
        let at = |v: u32| p[v as usize];
        let turn = |x: V2, y: V2, z: V2| cross2(sub2(y, x), sub2(z, x));
        let least = 1e-12 * (dist2(at(a), at(b)) * dist2(at(c), at(d))).max(1e-300);
        // Nur in einem gewölbten Viereck erlaubt.
        if c == d || turn(at(c), at(d), at(b)) <= least || turn(at(d), at(c), at(a)) <= least || self.half.contains_key(&(c, d)) || self.half.contains_key(&(d, c)) {
            return None;
        }
        let [x, y, z] = [a, b, c].map(|v| sub2(at(v), at(d)));
        let sq = [x, y, z].map(|v| dot2(v, v));
        let det = sq[0] * cross2(y, z) + sq[1] * cross2(z, x) + sq[2] * cross2(x, y);
        let scale = sq[0].max(sq[1]).max(sq[2]);
        if det <= 1e-10 * scale * scale {
            return None;
        }
        self.half.remove(&(a, b));
        self.half.remove(&(b, a));
        self.set(i, [c, d, b]);
        self.set(j, [d, c, a]);
        Some([(a, d), (d, b), (b, c), (c, a)])
    }
    fn relax(&mut self, p: &[V2]) {
        let mut todo: Vec<(u32, u32)> = self.half.keys().copied().filter(|e| e.0 < e.1).collect();
        todo.sort_unstable();
        let mut left = todo.len() * 60 + 1000;
        while let Some((a, b)) = todo.pop() {
            if let Some(e) = self.flip(p, a, b) {
                todo.extend(e);
            }
            left -= 1;
            if left == 0 {
                break;
            }
        }
    }
    /// Fügt einen Punkt im Inneren ein.
    fn insert(&mut self, p: &[V2], v: u32) -> bool {
        let q = p[v as usize];
        let hit = |t: &[u32; 3]| {
            let c = t.map(|i| p[i as usize]);
            (0..3).all(|k| cross2(sub2(c[(k + 1) % 3], c[k]), sub2(q, c[k])) > 1e-9 * dot2(sub2(c[(k + 1) % 3], c[k]), sub2(c[(k + 1) % 3], c[k])))
        };
        // Nachbarn des letzten Treffers zuerst; sonst alle.
        let n = self.t.len();
        let Some(i) = (0..n).map(|k| (self.last + n - k.min(n)) % n).find(|i| hit(&self.t[*i])) else { return false };
        let [a, b, c] = self.t[i];
        self.set(i as u32, [a, b, v]);
        self.set(self.t.len() as u32, [b, c, v]);
        self.set(self.t.len() as u32, [c, a, v]);
        self.last = self.t.len() - 1;
        let mut todo = vec![(a, b), (b, c), (c, a)];
        while let Some((x, y)) = todo.pop() {
            if let Some(e) = self.flip(p, x, y) {
                todo.extend(e.into_iter().filter(|e| e.0 != v && e.1 != v));
            }
        }
        true
    }
}
