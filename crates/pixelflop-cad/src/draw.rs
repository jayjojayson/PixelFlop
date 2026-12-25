//! Weitere Formen für Skizzen, dazu Verschieben, Drehen, Skalieren, Muster und Bänder aus offenen Linien.

use crate::Error;
use crate::expr::{Num, Vars};
use crate::make::Region;
use crate::math::*;
use crate::region::merge;
use crate::sketch::*;
use std::collections::BTreeMap;

/// Lage nach Drehen und Skalieren um `o` und anschließendem Verschieben.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub o: V2,
    /// Drehung in Grad.
    pub turn: f64,
    pub k: f64,
    pub d: V2,
}
impl Place {
    pub const STILL: Place = Place { o: [0.0; 2], turn: 0.0, k: 1.0, d: [0.0; 2] };
    pub fn shift(d: V2) -> Self {
        Place { d, ..Self::STILL }
    }
    pub fn spin(o: V2, turn: f64) -> Self {
        Place { o, turn, ..Self::STILL }
    }
    pub fn at(&self, p: V2) -> V2 {
        add2(add2(self.o, mul2(turn2(sub2(p, self.o), self.turn.to_radians()), self.k)), self.d)
    }
}

/// Kurve aus Stützpunkten und Griffen, siehe [`Flow::Handles`].
pub fn bezier(p: &[V2], closed: bool) -> Vec<V2> {
    const N: usize = 24;
    let n = p.len();
    let parts = n / 3;
    if n < 4 {
        return p.to_vec();
    }
    let mut out = vec![];
    for i in 0..parts {
        let q = [p[3 * i], p[3 * i + 1], p[3 * i + 2], p[(3 * i + 3) % n]];
        // Gerade Stücke brauchen keine Zwischenpunkte.
        let bend = seg_dist(q[0], q[3], q[1]).max(seg_dist(q[0], q[3], q[2]));
        let n = if bend < 1e-9 { 1 } else { N };
        out.extend((0..n).map(|s| cube(q, s as f64 / n as f64)));
    }
    if !closed {
        out.push(p[3 * parts]);
    }
    out
}
fn cube(q: [V2; 4], t: f64) -> V2 {
    let u = 1.0 - t;
    let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
    (0..4).fold([0.0; 2], |s, i| add2(s, mul2(q[i], w[i])))
}
/// Kurve, die von Kontrollpunkten angezogen wird, höchstens dritten Grades.
pub fn control(p: &[V2], closed: bool) -> Vec<V2> {
    const N: usize = 16;
    let n = p.len();
    if n < 3 {
        return p.to_vec();
    }
    let deg = 3.min(n - 1);
    if closed {
        return (0..n)
            .flat_map(|i| {
                (0..N).map(move |s| {
                    let t = s as f64 / N as f64;
                    let u = 1.0 - t;
                    let w = [u * u * u / 6.0, (3.0 * t * t * t - 6.0 * t * t + 4.0) / 6.0, (-3.0 * t * t * t + 3.0 * t * t + 3.0 * t + 1.0) / 6.0, t * t * t / 6.0];
                    (0..4).fold([0.0; 2], |a, k| add2(a, mul2(p[(i + k) % n], w[k])))
                })
            })
            .collect();
    }
    let spans = n - deg;
    let knot = |i: usize| (i as f64 - deg as f64).clamp(0.0, spans as f64);
    let at = |x: f64| {
        let k = deg + (x.floor() as usize).min(spans - 1);
        let mut d: Vec<V2> = (0..=deg).map(|j| p[j + k - deg]).collect();
        for r in 1..=deg {
            for j in (r..=deg).rev() {
                let (a, b) = (knot(j + k - deg), knot(j + 1 + k - r));
                d[j] = lerp2(d[j - 1], d[j], (x - a) / (b - a));
            }
        }
        d[deg]
    };
    let mut v: Vec<V2> = (0..spans * N).map(|s| at(s as f64 / N as f64)).collect();
    v.push(p[n - 1]);
    v
}
/// Kegelschnitt: unter 0,5 eine Ellipse, bei 0,5 eine Parabel, darüber eine Hyperbel.
pub fn conic(a: V2, b: V2, k: V2, rho: f64) -> Vec<V2> {
    const N: usize = 48;
    let rho = rho.clamp(0.01, 0.99);
    let w = rho / (1.0 - rho);
    (0..=N)
        .map(|i| {
            let t = i as f64 / N as f64;
            let u = 1.0 - t;
            let (x, y, z) = (u * u, 2.0 * u * t * w, t * t);
            mul2(add2(add2(mul2(a, x), mul2(k, y)), mul2(b, z)), 1.0 / (x + y + z))
        })
        .collect()
}
/// Griffe, mit denen eine Kurve mit Stützpunkten so verläuft wie die weiche Kurve durch dieselben Punkte.
pub fn handles(p: &[V2], closed: bool) -> Vec<V2> {
    let n = p.len();
    let g = |i: isize| -> V2 {
        if closed {
            p[i.rem_euclid(n as isize) as usize]
        } else if i < 0 {
            sub2(mul2(p[0], 2.0), p[1])
        } else if i >= n as isize {
            sub2(mul2(p[n - 1], 2.0), p[n - 2])
        } else {
            p[i as usize]
        }
    };
    let mut out = vec![];
    for i in 0..if closed { n } else { n - 1 } as isize {
        let q = [g(i - 1), g(i), g(i + 1), g(i + 2)];
        let k = |a: V2, b: V2| dist2(a, b).sqrt().max(1e-6);
        let (r, s, t) = (k(q[0], q[1]), k(q[1], q[2]), k(q[2], q[3]));
        // Steigungen der zentripetalen Kurve, auf ein Drittel des Abschnitts gerechnet.
        let slope = |a: V2, b: V2, c: V2, x: f64, y: f64| add2(sub2(mul2(sub2(b, a), 1.0 / x), mul2(sub2(c, a), 1.0 / (x + y))), mul2(sub2(c, b), 1.0 / y));
        let (m, l) = (slope(q[0], q[1], q[2], r, s), slope(q[1], q[2], q[3], s, t));
        out.extend([q[1], add2(q[1], mul2(m, s / 3.0)), sub2(q[2], mul2(l, s / 3.0))]);
    }
    if !closed {
        out.push(p[n - 1]);
    }
    out
}
/// Punkte einer Kurve mit Griffen ohne die gelöschten Stützpunkte.
pub(crate) fn without(p: &[Id], closed: bool, gone: &[Id]) -> Option<Vec<Id>> {
    let n = p.len();
    // Ein Griff allein lässt sich nicht löschen.
    if (0..n).any(|i| i % 3 != 0 && gone.contains(&p[i])) {
        return None;
    }
    let keep: Vec<usize> = (0..n).step_by(3).filter(|i| !gone.contains(&p[*i])).collect();
    if keep.len() < 2 + usize::from(closed) {
        return None;
    }
    let mut out = vec![];
    for (j, i) in keep.iter().enumerate() {
        out.push(p[*i]);
        if closed || j + 1 < keep.len() {
            let next = keep[(j + 1) % keep.len()];
            out.extend([p[i + 1], p[(next + n - 1) % n]]);
        }
    }
    Some(out)
}

/// Kreis, der drei Geraden berührt; von den vier möglichen der, der den Klicks am nächsten liegt.
pub fn circle_lines3(l: [(V2, V2); 3], near: [V2; 3]) -> Option<(V2, f64)> {
    let row = l.map(|(a, b)| {
        let n = perp(unit2(sub2(b, a)));
        [n[0], n[1], dot2(n, a)]
    });
    let det = |m: [[f64; 3]; 3]| m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0]) + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    let mut best: Option<(f64, V2, f64)> = None;
    for s in 0..4 {
        let sign = [1.0, if s & 1 == 0 { 1.0 } else { -1.0 }, if s & 2 == 0 { 1.0 } else { -1.0 }];
        // n·c - s·r = d
        let m = [0, 1, 2].map(|i| [row[i][0], row[i][1], -sign[i]]);
        let d = det(m);
        if d.abs() < 1e-9 {
            continue;
        }
        let solve = |c: usize| {
            let mut x = m;
            (0..3).for_each(|i| x[i][c] = row[i][2]);
            det(x) / d
        };
        let (c, r) = ([solve(0), solve(1)], solve(2).abs());
        let off: f64 = (0..3).map(|i| dist2(near[i], sub2(c, mul2([row[i][0], row[i][1]], dot2([row[i][0], row[i][1]], c) - row[i][2])))).sum();
        if r > 1e-6 && best.is_none_or(|b| off < b.0) {
            best = Some((off, c, r));
        }
    }
    best.map(|b| (b.1, b.2))
}
/// Kreis, der zwei Geraden berührt und dessen Mitte auf Höhe von `p` liegt; mit `r` steht die Größe fest.
pub fn circle_lines2(l: (V2, V2), m: (V2, V2), p: V2, r: Option<f64>) -> Option<(V2, f64)> {
    let (u, v) = (unit2(sub2(l.1, l.0)), unit2(sub2(m.1, m.0)));
    let k = cross2(u, v);
    if k.abs() < 1e-6 {
        let n = perp(u);
        let gap = dot2(sub2(m.0, l.0), n);
        let c = add2(add2(l.0, mul2(u, dot2(sub2(p, l.0), u))), mul2(n, gap / 2.0));
        return (gap.abs() > 1e-6).then_some((c, gap.abs() / 2.0));
    }
    let o = line_line(l, m)?;
    let w = sub2(p, o);
    // Der Winkel, in dem der Zeiger steht.
    let u = if cross2(w, v) / k < 0.0 { mul2(u, -1.0) } else { u };
    let v = if cross2(mul2(w, -1.0), sub2(l.1, l.0)) / cross2(sub2(l.1, l.0), v) < 0.0 { mul2(v, -1.0) } else { v };
    let b = unit2(add2(u, v));
    let sin = cross2(b, v).abs();
    let s = r.map_or(dot2(w, b), |r| r / sin);
    (s * sin > 1e-6).then(|| (add2(o, mul2(b, s)), s * sin))
}

impl Sketch {
    /// Gemeinsamer Endpunkt zweier Kurven.
    pub fn joint(&self, a: Id, b: Id) -> Option<Id> {
        let (x, y) = (self.ends(a)?, self.ends(b)?);
        x.into_iter().find(|p| y.contains(p))
    }
    /// Punkt, der am Ende `q` einer weichen Kurve ihre Richtung vorgibt.
    pub fn tip(&self, i: Id, q: Id) -> Option<Id> {
        match &self.curves.get(&i)?.shape {
            Shape::Spline { p, closed: false, flow: Flow::Handles | Flow::Control } if p.len() > 2 => {
                if p[0] == q {
                    Some(p[1])
                } else {
                    (p[p.len() - 1] == q).then(|| p[p.len() - 2])
                }
            }
            Shape::Conic { a, b, k, .. } if *a == q || *b == q => Some(*k),
            _ => None,
        }
    }
    /// Richtung, in der eine Kurve über ihr Ende `q` hinaus weiterliefe.
    pub fn heading(&self, i: Id, q: Id) -> Option<V2> {
        let [a, b] = self.ends(i)?;
        if a != q && b != q {
            return None;
        }
        if let Shape::Arc { c, .. } = self.curves[&i].shape {
            let r = perp(unit2(sub2(self.pt(q), self.pt(c))));
            return Some(if q == b { r } else { mul2(r, -1.0) });
        }
        if let Some(h) = self.tip(i, q) {
            return Some(unit2(sub2(self.pt(q), self.pt(h))));
        }
        let t = self.trace(i);
        let n = t.len();
        Some(unit2(if q == b { sub2(t[n - 1], t[n - 2]) } else { sub2(t[0], t[1]) }))
    }
    /// Kurve, die an einem Punkt endet; die jüngste zuerst.
    pub fn ending(&self, q: Id) -> Option<Id> {
        self.curves.iter().rev().find(|(i, c)| !c.aux && self.ends(**i).is_some_and(|e| e.contains(&q))).map(|x| *x.0)
    }

    /// Bogen, der eine Kurve an ihrem Ende `q` ohne Knick bis `to` fortsetzt.
    pub fn add_arc_on(&mut self, i: Id, q: Id, to: impl Into<At>) -> Result<Id, Error> {
        let dir = self.heading(i, q).ok_or(Error::Pick)?;
        let e = self.point(to);
        let (p, d) = (self.pt(q), sub2(self.pt(e), self.pt(q)));
        let n = perp(dir);
        let h = 2.0 * dot2(d, n);
        // Geradeaus gibt es keinen Bogen.
        if h.abs() < 1e-6 * len2(d).max(1e-6) {
            return Err(Error::Size);
        }
        let h = dot2(d, d) / h;
        let c = self.point(add2(p, mul2(n, h)));
        let k = self.add(if h > 0.0 { Shape::Arc { c, a: q, b: e } } else { Shape::Arc { c, a: e, b: q } });
        let r = Rule::Tangent(i, k);
        if self.fits(&r) {
            self.rule(r);
        }
        Ok(k)
    }
    /// Kreis an zwei Geraden.
    pub fn add_circle_on2(&mut self, l: Id, m: Id, p: V2, r: Option<f64>) -> Result<Id, Error> {
        let (x, y) = (self.line(l).ok_or(Error::Pick)?, self.line(m).ok_or(Error::Pick)?);
        let (c, r) = circle_lines2(x, y, p, r).ok_or(Error::Size)?;
        let k = self.add_circle(c, r);
        [l, m].iter().for_each(|l| _ = self.rule(Rule::Tangent(*l, k)));
        Ok(k)
    }
    /// Kreis an drei Geraden.
    pub fn add_circle_on3(&mut self, l: [Id; 3], near: [V2; 3]) -> Result<Id, Error> {
        let x = [self.line(l[0]), self.line(l[1]), self.line(l[2])];
        let [Some(a), Some(b), Some(c)] = x else { return Err(Error::Pick) };
        let (c, r) = circle_lines3([a, b, c], near).ok_or(Error::Size)?;
        let k = self.add_circle(c, r);
        l.iter().for_each(|l| _ = self.rule(Rule::Tangent(*l, k)));
        Ok(k)
    }
    /// Langloch entlang eines Bogens: Mitte, Anfang, Ende und Breite. Zuerst der äußere, dann der innere Bogen.
    pub fn add_slot_arc(&mut self, c: impl Into<At>, a: impl Into<At>, to: V2, ccw: bool, width: f64) -> Result<[Id; 4], Error> {
        let mid = self.add_arc(c, a, to, ccw);
        self.set_aux(&[mid], true);
        let Shape::Arc { c, a, b } = self.curves[&mid].shape else { return Err(Error::Pick) };
        let (m, r) = self.round(mid).ok_or(Error::Pick)?;
        let w = width / 2.0;
        if w < 1e-6 || w > r - 1e-6 || dist2(self.pt(a), self.pt(b)) < 1e-6 {
            return Err(Error::Size);
        }
        let [oa, ob, ia, ib] = [(a, w), (b, w), (a, -w), (b, -w)].map(|(p, d)| {
            let q = add2(m, mul2(sub2(self.pt(p), m), (r + d) / r));
            self.point(q)
        });
        let v = [Shape::Arc { c, a: oa, b: ob }, Shape::Arc { c, a: ia, b: ib }, Shape::Arc { c: b, a: ob, b: ib }, Shape::Arc { c: a, a: ia, b: oa }].map(|s| self.add(s));
        for (x, y) in [(0, 2), (0, 3), (1, 2), (1, 3)] {
            self.rule(Rule::Tangent(v[x], v[y]));
        }
        Ok(v)
    }
    /// Vieleck über einer Seite; es liegt links ihrer Laufrichtung.
    pub fn add_ngon_side(&mut self, a: impl Into<At>, b: impl Into<At>, n: usize) -> Result<Vec<Id>, Error> {
        let (a, b) = (self.point(a), self.point(b));
        let (p, q) = (self.pt(a), self.pt(b));
        let n = n.clamp(3, 128);
        let s = dist2(p, q);
        if s < 1e-6 {
            return Err(Error::Size);
        }
        let half = PI / n as f64;
        let c = add2(lerp2(p, q, 0.5), mul2(perp(unit2(sub2(q, p))), s / 2.0 / half.tan()));
        let (r, w) = (dist2(c, p), angle2(sub2(p, c)));
        let mut at = vec![At::Old(a), At::Old(b)];
        at.extend((2..n).map(|i| At::New(polar(c, r, w + TAU * i as f64 / n as f64))));
        let v = self.add_polygon(&at);
        let k = self.add_circle(c, r);
        self.set_aux(&[k], true);
        for i in 0..n {
            if let Some([a, _]) = self.ends(v[i]) {
                self.rule(Rule::On(a, k));
            }
            if i > 0 {
                self.rule(Rule::Equal(v[0], v[i]));
            }
        }
        Ok(v)
    }
    /// Weiche Kurve mit Griffen; an den Stützpunkten bleiben beide Griffe auf einer Geraden.
    pub fn add_handles(&mut self, at: &[At], closed: bool) -> Result<Id, Error> {
        if at.len() < 2 + usize::from(closed) {
            return Err(Error::Size);
        }
        let ids: Vec<Id> = at.iter().map(|a| self.point(*a)).collect();
        let v = handles(&ids.iter().map(|i| self.pt(*i)).collect::<Vec<_>>(), closed);
        let p: Vec<Id> = v.iter().enumerate().map(|(i, q)| if i % 3 == 0 { ids[i / 3] } else { self.point(*q) }).collect();
        let n = p.len();
        for i in (0..n).step_by(3).filter(|i| closed || (*i > 0 && i + 1 < n)) {
            self.rule(Rule::Straight(p[i], p[(i + n - 1) % n], p[(i + 1) % n]));
        }
        Ok(self.add(Shape::Spline { p, closed, flow: Flow::Handles }))
    }
    /// Wechselt die Art einer weichen Kurve. Ihre Stützpunkte bleiben.
    pub fn reflow(&mut self, i: Id, to: Flow) -> Result<(), Error> {
        let Some(Curve { shape: Shape::Spline { p, closed, flow }, aux }) = self.curves.get(&i).cloned() else { return Err(Error::Pick) };
        if flow == to {
            return Ok(());
        }
        let main: Vec<Id> = if flow == Flow::Handles { p.iter().step_by(3).copied().collect() } else { p.clone() };
        let shape = if to == Flow::Handles {
            let n = self.add_handles(&main.iter().map(|i| At::Old(*i)).collect::<Vec<_>>(), closed)?;
            self.curves.remove(&n).ok_or(Error::Pick)?.shape
        } else {
            Shape::Spline { p: main.clone(), closed, flow: to }
        };
        self.curves.insert(i, Curve { shape, aux });
        if flow == Flow::Handles {
            let loose: Vec<Id> = p.into_iter().filter(|q| !main.contains(q) && !self.curves.keys().any(|c| self.curve_points(*c).contains(q))).collect();
            loose.iter().for_each(|q| _ = self.points.remove(q));
        }
        self.tidy();
        Ok(())
    }
    pub fn add_conic(&mut self, a: impl Into<At>, b: impl Into<At>, k: impl Into<At>, rho: f64) -> Result<Id, Error> {
        let (a, b, k) = (self.point(a), self.point(b), self.point(k));
        if seg_dist(self.pt(a), self.pt(b), self.pt(k)) < 1e-6 || !(0.01..=0.99).contains(&rho) {
            return Err(Error::Size);
        }
        Ok(self.add(Shape::Conic { a, b, k, rho }))
    }
    /// Verbindet die Enden zweier Kurven, die den Stellen `p` und `q` am nächsten sind, ohne Knick.
    pub fn add_blend(&mut self, i: Id, p: V2, j: Id, q: V2) -> Result<Id, Error> {
        let end = |i: Id, p: V2| self.ends(i).map(|e| if dist2(self.pt(e[0]), p) <= dist2(self.pt(e[1]), p) { e[0] } else { e[1] }).ok_or(Error::Pick);
        let (a, b) = (end(i, p)?, end(j, q)?);
        if i == j || a == b {
            return Err(Error::Pick);
        }
        let (u, v) = (self.heading(i, a).ok_or(Error::Pick)?, self.heading(j, b).ok_or(Error::Pick)?);
        let (pa, pb) = (self.pt(a), self.pt(b));
        let l = dist2(pa, pb) * 0.4;
        let (h, g) = (self.point(add2(pa, mul2(u, l))), self.point(add2(pb, mul2(v, l))));
        let k = self.add(Shape::Spline { p: vec![a, h, g, b], closed: false, flow: Flow::Handles });
        for r in [Rule::Tangent(i, k), Rule::Tangent(j, k)] {
            if self.fits(&r) {
                self.rule(r);
            }
        }
        Ok(k)
    }

    /// Stutzt alles, was ein gezogener Strich überquert. Gibt an, wie viele Stücke weg sind.
    pub fn trim_path(&mut self, path: &[V2]) -> usize {
        let mut n = 0;
        for w in path.windows(2) {
            for i in self.curves.keys().copied().collect::<Vec<_>>() {
                let Some(c) = self.curves.get(&i) else { continue };
                if matches!(c.shape, Shape::Text { .. }) {
                    continue;
                }
                if let Some(p) = poly_hits(w, false, &self.trace(i), self.closed(i)).first() {
                    n += usize::from(self.trim(i, *p).is_ok());
                }
            }
        }
        n
    }

    /// Punkte, die sich mit einer Auswahl bewegen.
    pub fn moved_points(&self, ids: &[Id]) -> Vec<Id> {
        let mut p: Vec<Id> = ids.iter().flat_map(|i| self.curve_points(*i)).chain(ids.iter().copied().filter(|i| self.points.contains_key(i))).collect();
        p.sort_unstable();
        p.dedup();
        p
    }
    /// Mitte der Auswahl.
    pub fn middle(&self, ids: &[Id]) -> V2 {
        let b = Bounds::of(ids.iter().flat_map(|i| if self.points.contains_key(i) { vec![self.pt(*i)] } else { self.trace(*i) }).map(|p| [p[0], p[1], 0.0]));
        if b.is_empty() { [0.0; 2] } else { [b.center()[0], b.center()[1]] }
    }
    /// Verschiebt, dreht und skaliert eine Auswahl. Maße ziehen mit, Bedingungen, die danach nicht mehr stimmen, entfallen.
    pub fn transform(&mut self, ids: &[Id], m: &Place, v: &Vars) -> Result<(), Error> {
        if m.k <= 1e-6 || !m.k.is_finite() {
            return Err(Error::Size);
        }
        let mut s = self.clone();
        let mut pts = s.moved_points(ids);
        // Der Ursprung bleibt liegen; Kurven daran bekommen einen eigenen Punkt.
        let own = pts.contains(&ORIGIN) && dist2(m.at([0.0; 2]), [0.0; 2]) < 1e-9;
        if pts.contains(&ORIGIN) && !own {
            let n = s.point([0.0; 2]);
            for i in ids {
                if let Some(c) = s.curves.get_mut(i) {
                    rename(&mut c.shape, ORIGIN, n);
                }
            }
            pts.push(n);
        }
        pts.retain(|p| *p != ORIGIN);
        for p in &pts {
            let q = m.at(s.pt(*p));
            s.points.insert(*p, q);
        }
        for i in ids {
            match s.curves.get_mut(i).map(|c| &mut c.shape) {
                Some(Shape::Circle { r, .. } | Shape::Ellipse { r, .. }) => *r *= m.k,
                Some(Shape::Text { size, angle, .. }) => {
                    *size *= m.k;
                    *angle += m.turn;
                }
                Some(Shape::Fixed { p, arc, link, .. }) => {
                    p.iter_mut().for_each(|p| *p = m.at(*p));
                    if let Some(a) = arc {
                        *a = (m.at(a.0), a.1 * m.k);
                    }
                    *link = None;
                }
                _ => {}
            }
        }
        let inside = |i: &Id| pts.contains(i) || ids.contains(i) || (own && *i == ORIGIN);
        s.square(ids, m.turn);
        let rules: Vec<(Id, Rule)> = s.rules.iter().filter(|r| r.1.uses().iter().any(inside)).map(|r| (*r.0, r.1.clone())).collect();
        for (i, mut r) in rules {
            if s.holds(&r, v) && !matches!(r, Rule::Dim { driven: true, .. }) {
                continue;
            }
            let now = if let Rule::Dim { gauge, .. } = &r { s.measure(gauge) } else { 0.0 };
            match &mut r {
                Rule::Dim { gauge, value, at, .. } => {
                    let all = r_uses_all(gauge, &inside);
                    if all {
                        *at = m.at(*at);
                    }
                    *value = match (value.plain(), all && !matches!(gauge, Gauge::Angle(..))) {
                        (None, true) if m.k != 1.0 && m.turn % 90.0 == 0.0 => Num(format!("({}) * {}", value.0, crate::expr::show(m.k))),
                        _ => now.into(),
                    };
                    s.rules.insert(i, r);
                }
                Rule::Fix(p, q) => {
                    *q = s.pt(*p);
                    s.rules.insert(i, r);
                }
                _ => _ = s.rules.remove(&i),
            }
        }
        // Mitgezogene Maßzahlen, deren Wert gleich blieb.
        for (i, r) in self.rules.iter() {
            if let (Rule::Dim { gauge, at, .. }, Some(Rule::Dim { at: to, .. })) = (r, s.rules.get_mut(i)) {
                if r_uses_all(gauge, &inside) {
                    *to = m.at(*at);
                }
            }
        }
        s.tidy();
        s.solve(v)?;
        *self = s;
        Ok(())
    }
    /// Ersetzt Waagerechte und Senkrechte vor dem Drehen durch gleichwertige Bedingungen untereinander.
    fn square(&mut self, ids: &[Id], turn: f64) {
        let t = turn.rem_euclid(180.0);
        if !(1e-9..180.0 - 1e-9).contains(&t) {
            return;
        }
        let quarter = (t - 90.0).abs() < 1e-9;
        let mut first: Option<(Id, bool)> = None;
        for r in self.rules.values_mut() {
            let (l, flat) = match r {
                Rule::Horizontal(l) => (*l, true),
                Rule::Vertical(l) => (*l, false),
                _ => continue,
            };
            if !ids.contains(&l) {
                continue;
            }
            *r = if quarter {
                if flat { Rule::Vertical(l) } else { Rule::Horizontal(l) }
            } else {
                match first {
                    None => {
                        first = Some((l, flat));
                        // Platzhalter ohne Wirkung, gleich darunter entfernt.
                        Rule::Parallel(l, l)
                    }
                    Some((f, g)) if g == flat => Rule::Parallel(f, l),
                    Some((f, _)) => Rule::Perpendicular(f, l),
                }
            };
        }
        self.rules.retain(|_, r| !matches!(r, Rule::Parallel(a, b) if a == b));
    }
    /// Legt Kopien einer Auswahl an. Kreise behalten die Größe des Originals.
    pub fn repeat(&mut self, ids: &[Id], at: &[Place]) -> Result<Vec<Id>, Error> {
        if ids.is_empty() {
            return Err(Error::Pick);
        }
        if at.is_empty() || at.len() > 500 {
            return Err(Error::Count);
        }
        let mut out = vec![];
        for m in at {
            let list = self.copy(ids, &|p| m.at(p));
            for (i, n) in ids.iter().filter(|i| self.curves.contains_key(i)).copied().collect::<Vec<_>>().iter().zip(&list) {
                if m.k == 1.0 && matches!(self.curves[i].shape, Shape::Circle { .. }) {
                    self.rule(Rule::Equal(*i, *n));
                }
            }
            out.extend(list);
        }
        Ok(out)
    }
    /// Reihen und Spalten: Anzahl und Abstand je Richtung, die erste Richtung um `turn` Grad gedreht.
    pub fn grid(n: [usize; 2], gap: [f64; 2], turn: f64) -> Vec<Place> {
        let (u, v) = (polar([0.0; 2], 1.0, turn.to_radians()), polar([0.0; 2], 1.0, turn.to_radians() + PI / 2.0));
        (0..n[1]).flat_map(|j| (0..n[0]).map(move |i| (i, j))).skip(1).map(|(i, j)| Place::shift(add2(mul2(u, gap[0] * i as f64), mul2(v, gap[1] * j as f64)))).collect()
    }
    /// Kopien rund um eine Mitte; eine volle Runde verteilt gleichmäßig.
    pub fn ring(o: V2, n: usize, angle: f64) -> Vec<Place> {
        let step = if angle.abs() > 359.999 { angle / n as f64 } else { angle / (n.max(2) - 1) as f64 };
        (1..n).map(|i| Place::spin(o, step * i as f64)).collect()
    }

    /// Bänder der Breite `t` um Linienzüge, ob offen oder geschlossen. `side` verschiebt sie: -1 links, 0 mittig, 1 rechts.
    pub fn bands(&self, ids: &[Id], t: f64, side: f64) -> Result<Vec<Region>, Error> {
        if t < 1e-6 || !t.is_finite() {
            return Err(Error::Thickness);
        }
        let mut rest: Vec<Id> = ids.iter().copied().filter(|i| !matches!(self.curves.get(i).map(|c| &c.shape), None | Some(Shape::Text { .. }))).collect();
        if rest.is_empty() {
            return Err(Error::Empty);
        }
        let mut out: Vec<Region> = vec![];
        while !rest.is_empty() {
            let run = self.run(&rest);
            rest.retain(|i| !run.contains(i));
            out.extend(self.band(&run, [(side - 1.0) * t / 2.0, (side + 1.0) * t / 2.0])?);
        }
        Ok(out)
    }
    /// Längster zusammenhängender Zug ohne Abzweig, beginnend an einem freien Ende.
    pub(crate) fn run(&self, ids: &[Id]) -> Vec<Id> {
        let at = |p: Id| ids.iter().filter(|i| self.ends(**i).is_some_and(|e| e.contains(&p))).count();
        let Some(first) = ids.iter().copied().find(|i| self.ends(*i).is_some_and(|e| e.iter().any(|p| at(*p) != 2))).or(ids.first().copied()) else { return vec![] };
        let mut v = vec![first];
        let Some(e) = self.ends(first) else { return v };
        let mut p = if at(e[0]) == 2 && at(e[1]) != 2 { e[0] } else { e[1] };
        while at(p) == 2 {
            let Some(n) = ids.iter().copied().find(|i| !v.contains(i) && self.ends(*i).is_some_and(|e| e.contains(&p))) else { break };
            v.push(n);
            p = self.ends(n).map_or(p, |e| if e[0] == p { e[1] } else { e[0] });
        }
        v
    }
    /// Verbundene Kurven als Punktfolge; ein geschlossener Zug endet vor seinem Anfang.
    pub(crate) fn polyline(&self, run: &[Id]) -> Result<(Vec<V2>, bool), Error> {
        let (path, closed) = self.path(run)?;
        let mut pts: Vec<V2> = vec![];
        for (i, back) in &path {
            let mut t = self.trace(*i);
            if *back {
                t.reverse();
            }
            pts.extend(t);
        }
        pts.dedup_by(|a, b| dist2(*a, *b) < 1e-6);
        if closed && pts.len() > 1 && dist2(pts[0], pts[pts.len() - 1]) < 1e-6 {
            pts.pop();
        }
        if pts.len() < 2 { Err(Error::Empty) } else { Ok((pts, closed)) }
    }
    fn band(&self, run: &[Id], off: [f64; 2]) -> Result<Vec<Region>, Error> {
        let exact = run.iter().all(|i| matches!(self.curves[i].shape, Shape::Line { .. } | Shape::Arc { .. } | Shape::Circle { .. }));
        let mut s = Sketch { rules: BTreeMap::new(), ..self.clone() };
        s.curves.retain(|i, _| run.contains(i));
        s.curves.values_mut().for_each(|c| c.aux = false);
        if !exact {
            // Andere Kurven werden erst zum Linienzug.
            let (pts, closed) = self.polyline(run)?;
            s.curves.clear();
            let v: Vec<Id> = pts.iter().map(|p| s.point(*p)).collect();
            for i in 0..if closed { v.len() } else { v.len() - 1 } {
                s.add(Shape::Line { a: v[i], b: v[(i + 1) % v.len()] });
            }
        }
        let ids: Vec<Id> = s.curves.keys().copied().collect();
        let (path, closed) = s.path(&ids)?;
        let ends = |s: &Sketch, v: &[Id]| -> Result<[V2; 2], Error> {
            let e = |k: usize, last: bool| s.ends(v[k]).map(|e| s.pt(e[usize::from(path[k].1 != last)])).ok_or(Error::Pick);
            Ok([e(0, false)?, e(v.len() - 1, true)?])
        };
        let mut rims = vec![];
        for d in off {
            rims.push(if d.abs() < 1e-9 { path.iter().map(|p| p.0).collect() } else { s.offset(&ids, d)? });
        }
        if !closed {
            let (a, b) = (ends(&s, &rims[0])?, ends(&s, &rims[1])?);
            for k in 0..2 {
                s.add_line(a[k], b[k]);
            }
        }
        let keep: Vec<Id> = rims.concat();
        let caps = s.next - 2;
        s.curves.retain(|i, _| keep.contains(i) || (!closed && *i >= caps.saturating_sub(4)));
        let mut all = s.solid_regions();
        if closed {
            // Der Ring ist die Fläche mit dem Loch.
            all.retain(|r| !r.holes.is_empty());
        }
        if all.is_empty() { Err(Error::Thickness) } else { Ok(if all.len() > 1 { merge(&all.iter().collect::<Vec<_>>()) } else { all }) }
    }
}
fn r_uses_all(g: &Gauge, inside: &dyn Fn(&Id) -> bool) -> bool {
    Rule::dim(*g, 0.0, [0.0; 2]).uses().iter().all(inside)
}
fn rename(s: &mut Shape, from: Id, to: Id) {
    let f = |x: &mut Id| {
        if *x == from {
            *x = to
        }
    };
    match s {
        Shape::Line { a, b } => [a, b].into_iter().for_each(f),
        Shape::Circle { c, .. } => f(c),
        Shape::Arc { c, a, b } | Shape::Conic { a, b, k: c, .. } => [c, a, b].into_iter().for_each(f),
        Shape::Ellipse { c, a, .. } => [c, a].into_iter().for_each(f),
        Shape::Spline { p, .. } => p.iter_mut().for_each(f),
        Shape::Text { at, .. } => f(at),
        Shape::Fixed { .. } => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::make::area2;

    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-3 * b.abs().max(1.0), "{a} statt {b}");
    }
    fn dof(s: &Sketch) -> usize {
        s.freedom(&Vars::default()).dof
    }

    #[test]
    fn arcs_circles_and_slots() {
        let v = Vars::default();
        let mut s = Sketch::default();
        let l = s.add_line([0.0, 0.0], [10.0, 0.0]);
        let e = s.ends(l).unwrap()[1];
        let a = s.add_arc_on(l, e, [20.0, 10.0]).unwrap();
        near(s.round(a).unwrap().1, 10.0);
        let q = s.joint(l, a).unwrap();
        assert_eq!(q, e);
        let far = s.ends(a).unwrap()[1];
        // Am Ende eines Viertelkreises geht es senkrecht nach oben weiter.
        near(s.heading(a, far).unwrap()[1], 1.0);
        let b = s.add_arc_on(a, far, [10.0, 20.0]).unwrap();
        s.solve(&v).unwrap();
        near(s.round(b).unwrap().1, 10.0);
        assert_eq!(s.add_arc_on(l, e, [30.0, 0.0]), Err(Error::Size));

        let mut s = Sketch::default();
        let t = s.add_polygon(&[At::New([0.0, 0.0]), At::New([30.0, 0.0]), At::New([0.0, 40.0])]);
        let k = s.add_circle_on3([t[0], t[1], t[2]], [[10.0, 0.0], [15.0, 20.0], [0.0, 10.0]]).unwrap();
        near(s.round(k).unwrap().1, 10.0);
        s.solve(&v).unwrap();
        let d = dof(&s);
        assert_eq!(d, 6, "nur das Dreieck ist frei");
        let k = s.add_circle_on2(t[0], t[2], [3.0, 3.0], Some(2.0)).unwrap();
        near(s.round(k).unwrap().0[0], 2.0);
        s.solve(&v).unwrap();
        assert_eq!(dof(&s), d + 1);

        let mut s = Sketch::default();
        let w = s.add_slot_arc([0.0, 0.0], [20.0, 0.0], [0.0, 5.0], true, 6.0).unwrap();
        s.solve(&v).unwrap();
        near(s.round(w[0]).unwrap().1, 23.0);
        assert_eq!(dof(&s), 6);
        near(s.regions()[0].area(), PI / 4.0 * (23.0f64.powi(2) - 17.0f64.powi(2)) + PI * 9.0);

        let mut s = Sketch::default();
        let n = s.add_ngon_side([0.0, 0.0], [10.0, 0.0], 6).unwrap();
        s.solve(&v).unwrap();
        assert_eq!((n.len(), dof(&s)), (6, 4));
        near(s.regions()[0].area(), 1.5 * 3f64.sqrt() * 100.0);
    }
    #[test]
    fn soft_curves() {
        let v = Vars::default();
        let p = [[0.0, 0.0], [10.0, 8.0], [22.0, 3.0], [30.0, 12.0]];
        // Griffe und weiche Kurve verlaufen gleich.
        let (a, b) = (spline(&p, false), bezier(&handles(&p, false), false));
        assert!(b.iter().all(|q| (0..a.len() - 1).map(|i| seg_dist(a[i], a[i + 1], *q)).fold(f64::INFINITY, f64::min) < 0.02));
        let mut s = Sketch::default();
        let i = s.add_handles(&p.map(At::New), false).unwrap();
        s.solve(&v).unwrap();
        assert_eq!(dof(&s), 18);
        let l = s.add_line([-10.0, 0.0], [-5.0, 0.0]);
        let (x, y) = (s.ends(l).unwrap()[1], s.ends(i).unwrap()[0]);
        s.constrain(Rule::Same(x, y), &v).unwrap();
        s.weld(y, x);
        s.constrain(Rule::Tangent(l, i), &v).unwrap();
        let h = s.tip(i, y).unwrap();
        let (o, at) = (s.line(l).unwrap(), s.pt(h));
        near(cross2(unit2(sub2(o.1, o.0)), unit2(sub2(at, o.1))), 0.0);
        // Ein Stützpunkt geht mit seinen Griffen.
        let mid = s.curve_points(i)[3];
        let n = s.points.len();
        s.delete(&[mid]);
        assert_eq!((s.curve_points(i).len(), s.points.len()), (7, n - 3));
        s.reflow(i, Flow::Control).unwrap();
        assert_eq!(s.curve_points(i).len(), 3);
        s.reflow(i, Flow::Handles).unwrap();
        assert_eq!(s.curve_points(i).len(), 7);
        // Parabel: Fläche zwei Drittel des Dreiecks.
        let mut c = conic([0.0, 0.0], [10.0, 0.0], [5.0, 10.0], 0.5);
        c.pop();
        c.push([10.0, 0.0]);
        near(area2(&c).abs(), 50.0 * 2.0 / 3.0);
        // Rho eines Viertelkreises.
        let c = conic([10.0, 0.0], [0.0, 10.0], [10.0, 10.0], 2f64.sqrt() - 1.0);
        c.iter().for_each(|p| near(len2(*p), 10.0));
        let round = control(&[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]], true);
        assert!(round.iter().all(|p| (3.0..=7.0).contains(&dist2(*p, [5.0, -5.0 + 5.0])) || inside_box(*p)));
        let c = control(&p, false);
        assert_eq!((c[0], c[c.len() - 1]), (p[0], p[3]));
        let mut s = Sketch::default();
        let (l, m) = (s.add_line([0.0, 0.0], [10.0, 0.0]), s.add_line([30.0, 10.0], [40.0, 10.0]));
        let k = s.add_blend(l, [9.0, 0.0], m, [31.0, 10.0]).unwrap();
        s.solve(&v).unwrap();
        assert_eq!(s.path(&[l, k, m]).unwrap().0.len(), 3);
        assert_eq!(s.rules.len(), 2);
    }
    fn inside_box(p: V2) -> bool {
        p.iter().all(|v| (0.0..=10.0).contains(v))
    }
    #[test]
    fn move_repeat_and_trim() {
        let v = Vars([("w".to_string(), 20.0)].into());
        let mut s = Sketch::default();
        let r = s.add_rect(At::Old(ORIGIN), [20.0, 10.0]);
        let e = s.ends(r[0]).unwrap();
        s.constrain(Rule::dim(Gauge::Dist(e[0], e[1]), "w", [0.0; 2]), &v).unwrap();
        let mut t = s.clone();
        t.transform(&r, &Place { o: [0.0; 2], turn: 30.0, k: 2.0, d: [5.0, 0.0] }, &v).unwrap();
        let a = t.regions();
        near(a[0].area(), 800.0);
        near(t.line(r[0]).unwrap().1[1], 20.0);
        assert!(t.points.contains_key(&ORIGIN) && t.pt(ORIGIN) == [0.0; 2]);
        // Nach dem Drehen bleibt es ein Rechteck.
        let c = t.ends(r[1]).unwrap()[1];
        t.drag(&[(c, add2(t.pt(c), [7.0, 9.0]))], &v);
        let (x, y) = (t.line(r[0]).unwrap(), t.line(r[1]).unwrap());
        near(dot2(unit2(sub2(x.1, x.0)), unit2(sub2(y.1, y.0))), 0.0);
        let mut t = s.clone();
        t.transform(&r, &Place { k: 3.0, ..Place::STILL }, &v).unwrap();
        near(t.measure(&Gauge::Dist(e[0], e[1])), 60.0);
        assert!(t.rules.values().any(|r| matches!(r, Rule::Dim { value, .. } if value.0 == "(w) * 3")));
        let c = s.add_circle([5.0, 5.0], 2.0);
        assert_eq!(s.repeat(&[c], &Sketch::grid([3, 2], [6.0, 4.0], 0.0)).unwrap().len(), 5);
        assert_eq!(s.repeat(&[c], &Sketch::ring([0.0; 2], 4, 360.0)).unwrap().len(), 3);
        s.solve(&v).unwrap();
        assert!(s.drag_radius(c, 1.0, &v));
        for i in s.curves.keys().filter(|i| s.line(**i).is_none()) {
            near(s.round(*i).unwrap().1, 1.0);
        }

        let mut s = Sketch::default();
        s.add_line([0.0, 0.0], [30.0, 0.0]);
        for x in [5.0, 10.0, 15.0, 20.0] {
            s.add_line([x, -5.0], [x, 5.0]);
        }
        assert_eq!(s.trim_path(&[[0.0, 3.0], [12.0, 3.0], [30.0, 3.0]]), 4);
        s.solve(&v).unwrap();
        near(s.trace(s.curves.keys().nth(2).copied().unwrap())[1][1], 0.0);
    }
    #[test]
    fn bands_around_open_lines() {
        let mut s = Sketch::default();
        let a = s.add_line([0.0, 0.0], [20.0, 0.0]);
        let e = s.ends(a).unwrap()[1];
        let b = s.add_line(At::Old(e), [20.0, 10.0]);
        let r = s.bands(&[a, b], 2.0, 0.0).unwrap();
        assert_eq!(r.len(), 1);
        near(r[0].area(), 60.0);
        near(s.bands(&[a, b], 2.0, 1.0).unwrap()[0].area(), 2.0 * 30.0 + 4.0);
        near(s.bands(&[a, b], 2.0, -1.0).unwrap()[0].area(), 2.0 * 30.0 - 4.0);
        let c = s.add_line(At::Old(e), [30.0, 0.0]);
        assert_eq!(s.bands(&[a, b, c], 2.0, 0.0).unwrap().len(), 2);
        let k = s.add_circle([60.0, 0.0], 10.0);
        near(s.bands(&[k], 2.0, 0.0).unwrap()[0].area(), PI * (121.0 - 81.0));
        let r = s.add_rect([100.0, 0.0], [120.0, 10.0]);
        near(s.bands(&r, 2.0, 0.0).unwrap()[0].area(), 22.0 * 12.0 - 18.0 * 8.0);
        let w = s.add_handles(&[At::New([0.0, 50.0]), At::New([10.0, 58.0]), At::New([20.0, 50.0])], false).unwrap();
        let t = s.trace(w);
        let len: f64 = t.windows(2).map(|w| dist2(w[0], w[1])).sum();
        near(s.bands(&[w], 1.0, 0.0).unwrap()[0].area(), len);
    }
}
