//! Löst Skizzen: findet Punkte und Radien, die alle Bedingungen und Maße erfüllen, mit möglichst wenig Bewegung.

use crate::Error;
use crate::expr::Vars;
use crate::math::*;
use crate::sketch::{AXIS_X, AXIS_Y, Gauge, Id, ORIGIN, Rule, Shape, Sketch};
use std::collections::{BTreeMap, BTreeSet};

/// Wert einer Größe: veränderlich an einer Stelle des Vektors oder fest.
#[derive(Clone, Copy)]
enum V {
    At(usize),
    Is(f64),
}
type P = [V; 2];

/// Eine Gleichung in fertiger Form; das Ziel ist immer 0.
#[derive(Clone, Copy)]
enum Eq {
    /// `a - b`
    Diff(V, V),
    /// `a - b - s`
    Gap(V, V, f64),
    Dist(P, P, f64),
    /// Punkt links der Geraden im Abstand `d` (mit Vorzeichen).
    Line(P, P, P, f64),
    /// Abstand Punkt–Gerade gleich Radius mit Vorzeichen; Radius als Größe oder Strecke.
    LineR(P, P, P, R, f64),
    Cross(P, P, P, P),
    Dot(P, P, P, P),
    Angle(P, P, P, P, f64),
    /// Strecke gleich Radius.
    On(P, P, R),
    /// Strecke der Mitten gleich `r + s·q`.
    Touch(P, P, R, R, f64),
    EqualLen(P, P, P, P),
    EqualR(R, R),
    /// Mitte zweier Punkte.
    Mid(V, V, V),
    /// Mitte von a und b liegt auf der Geraden.
    MidOn(P, P, P, P),
    Radius(R, f64),
}
#[derive(Clone, Copy)]
enum R {
    Var(V),
    Len(P, P),
}

struct System {
    x: Vec<f64>,
    eqs: Vec<Eq>,
    /// Punkte und Radien zu ihren Stellen.
    pts: BTreeMap<Id, usize>,
    radii: BTreeMap<Id, usize>,
}

fn g(x: &[f64], v: V) -> f64 {
    match v {
        V::At(i) => x[i],
        V::Is(k) => k,
    }
}
fn gp(x: &[f64], p: P) -> V2 {
    [g(x, p[0]), g(x, p[1])]
}
fn gr(x: &[f64], r: R) -> f64 {
    match r {
        R::Var(v) => g(x, v),
        R::Len(a, b) => dist2(gp(x, a), gp(x, b)),
    }
}
/// Richtungsfehler wirken wie eine Strecke dieser Länge.
const ARM: f64 = 10.0;

impl Eq {
    fn eval(&self, x: &[f64]) -> f64 {
        let p = |p: P| gp(x, p);
        let dir = |a: P, b: P| unit2(sub2(p(b), p(a)));
        match *self {
            Eq::Diff(a, b) => g(x, a) - g(x, b),
            Eq::Gap(a, b, s) => g(x, a) - g(x, b) - s,
            Eq::Dist(a, b, d) => dist2(p(a), p(b)) - d,
            Eq::Line(q, a, b, d) => cross2(dir(a, b), sub2(p(q), p(a))) - d,
            Eq::LineR(q, a, b, r, s) => cross2(dir(a, b), sub2(p(q), p(a))) - s * gr(x, r),
            Eq::Cross(a, b, c, d) => cross2(dir(a, b), dir(c, d)) * ARM,
            Eq::Dot(a, b, c, d) => dot2(dir(a, b), dir(c, d)) * ARM,
            Eq::Angle(a, b, c, d, w) => {
                let (u, v) = (dir(a, b), dir(c, d));
                let e = cross2(u, v).atan2(dot2(u, v)) - w;
                (e - (e / TAU).round() * TAU) * ARM
            }
            Eq::On(a, c, r) => dist2(p(a), p(c)) - gr(x, r),
            Eq::Touch(a, b, r, q, s) => dist2(p(a), p(b)) - (gr(x, r) + s * gr(x, q)).abs(),
            Eq::EqualLen(a, b, c, d) => dist2(p(a), p(b)) - dist2(p(c), p(d)),
            Eq::EqualR(a, b) => gr(x, a) - gr(x, b),
            Eq::Mid(m, a, b) => g(x, m) * 2.0 - g(x, a) - g(x, b),
            Eq::MidOn(a, b, c, d) => cross2(dir(c, d), sub2(mul2(add2(p(a), p(b)), 0.5), p(c))),
            Eq::Radius(r, d) => gr(x, r) - d,
        }
    }
    fn vars(&self) -> Vec<usize> {
        let mut o = vec![];
        let mut v = |x: V| {
            if let V::At(i) = x {
                if !o.contains(&i) {
                    o.push(i);
                }
            }
        };
        let mut all = |ps: &[P], rs: &[R], vs: &[V]| {
            ps.iter().flatten().for_each(|x| v(*x));
            for r in rs {
                match r {
                    R::Var(x) => v(*x),
                    R::Len(a, b) => [a, b].into_iter().flatten().for_each(|x| v(*x)),
                }
            }
            vs.iter().for_each(|x| v(*x));
        };
        match *self {
            Eq::Diff(a, b) | Eq::Gap(a, b, _) => all(&[], &[], &[a, b]),
            Eq::Dist(a, b, _) => all(&[a, b], &[], &[]),
            Eq::Line(a, b, c, _) => all(&[a, b, c], &[], &[]),
            Eq::LineR(a, b, c, r, _) => all(&[a, b, c], &[r], &[]),
            Eq::Cross(a, b, c, d) | Eq::Dot(a, b, c, d) | Eq::Angle(a, b, c, d, _) | Eq::EqualLen(a, b, c, d) | Eq::MidOn(a, b, c, d) => all(&[a, b, c, d], &[], &[]),
            Eq::On(a, b, r) => all(&[a, b], &[r], &[]),
            Eq::Touch(a, b, r, q, _) => all(&[a, b], &[r, q], &[]),
            Eq::EqualR(a, b) => all(&[], &[a, b], &[]),
            Eq::Mid(a, b, c) => all(&[], &[], &[a, b, c]),
            Eq::Radius(r, _) => all(&[], &[r], &[]),
        }
        o
    }
    fn row(&self, x: &mut [f64]) -> Vec<(usize, f64)> {
        self.vars()
            .into_iter()
            .map(|i| {
                let v = x[i];
                let h = 1e-6 * v.abs().max(1.0);
                x[i] = v + h;
                let a = self.eval(x);
                x[i] = v - h;
                let b = self.eval(x);
                x[i] = v;
                (i, (a - b) / (2.0 * h))
            })
            .collect()
    }
}

/// Löst ein symmetrisches Gleichungssystem.
fn cholesky(mut a: Vec<f64>, n: usize, mut b: Vec<f64>) -> Option<Vec<f64>> {
    for j in 0..n {
        let (head, tail) = a.split_at_mut((j + 1) * n);
        let rj = &mut head[j * n..];
        let d = rj[j] - rj[..j].iter().map(|v| v * v).sum::<f64>();
        if d <= 0.0 || !d.is_finite() {
            return None;
        }
        let d = d.sqrt();
        rj[j] = d;
        for ri in tail.chunks_exact_mut(n) {
            let s: f64 = ri[..j].iter().zip(&rj[..j]).map(|(x, y)| x * y).sum();
            ri[j] = (ri[j] - s) / d;
        }
    }
    for i in 0..n {
        let s: f64 = (0..i).map(|k| a[i * n + k] * b[k]).sum();
        b[i] = (b[i] - s) / a[i * n + i];
    }
    for i in (0..n).rev() {
        let s: f64 = (i + 1..n).map(|k| a[k * n + i] * b[k]).sum();
        b[i] = (b[i] - s) / a[i * n + i];
    }
    Some(b)
}

impl System {
    fn of(s: &Sketch, vars: &Vars) -> Result<System, Error> {
        let mut y = System { x: vec![], eqs: vec![], pts: BTreeMap::new(), radii: BTreeMap::new() };
        for (i, p) in &s.points {
            if *i != ORIGIN {
                y.pts.insert(*i, y.x.len());
                y.x.extend(p);
            }
        }
        for (i, c) in &s.curves {
            if let Shape::Circle { r, .. } | Shape::Ellipse { r, .. } = c.shape {
                y.radii.insert(*i, y.x.len());
                y.x.push(r);
            }
            if let Shape::Arc { c, a, b } = c.shape {
                let e = Eq::EqualLen(y.p(c), y.p(a), y.p(c), y.p(b));
                y.eqs.push(e);
            }
        }
        for r in s.rules.values() {
            y.add(s, r, vars)?;
        }
        Ok(y)
    }
    fn p(&self, i: Id) -> P {
        match self.pts.get(&i) {
            Some(k) => [V::At(*k), V::At(k + 1)],
            None => [V::Is(0.0), V::Is(0.0)],
        }
    }
    fn line(&self, s: &Sketch, i: Id) -> Option<(P, P)> {
        match i {
            AXIS_X => Some((self.p(ORIGIN), [V::Is(1.0), V::Is(0.0)])),
            AXIS_Y => Some((self.p(ORIGIN), [V::Is(0.0), V::Is(1.0)])),
            _ => match s.curves.get(&i)?.shape {
                Shape::Line { a, b } => Some((self.p(a), self.p(b))),
                _ => None,
            },
        }
    }
    fn round(&self, s: &Sketch, i: Id) -> Option<(P, R)> {
        match s.curves.get(&i)?.shape {
            Shape::Circle { c, .. } => Some((self.p(c), R::Var(V::At(*self.radii.get(&i)?)))),
            Shape::Arc { c, a, .. } => Some((self.p(c), R::Len(self.p(c), self.p(a)))),
            _ => None,
        }
    }
    fn add(&mut self, s: &Sketch, r: &Rule, vars: &Vars) -> Result<(), Error> {
        let bad = Error::Pick;
        let line = |i: Id| self.line(s, i).ok_or(Error::Pick);
        let round = |i: Id| self.round(s, i).ok_or(Error::Pick);
        let p = |i: Id| self.p(i);
        let sign = |v: f64| if v < 0.0 { -1.0 } else { 1.0 };
        let side = |q: V2, l: Id| s.line(l).map_or(1.0, |(a, b)| sign(cross2(sub2(b, a), sub2(q, a))));
        let new: Vec<Eq> = match r {
            Rule::Same(a, b) => vec![Eq::Diff(p(*a)[0], p(*b)[0]), Eq::Diff(p(*a)[1], p(*b)[1])],
            Rule::On(q, c) => match (line(*c), round(*c)) {
                (Ok((a, b)), _) => vec![Eq::Line(p(*q), a, b, 0.0)],
                (_, Ok((m, r))) => vec![Eq::On(p(*q), m, r)],
                _ => return Err(bad),
            },
            Rule::Horizontal(l) => vec![line(*l).map(|(a, b)| Eq::Diff(a[1], b[1]))?],
            Rule::Vertical(l) => vec![line(*l).map(|(a, b)| Eq::Diff(a[0], b[0]))?],
            Rule::Level(a, b) => vec![Eq::Diff(p(*a)[1], p(*b)[1])],
            Rule::Plumb(a, b) => vec![Eq::Diff(p(*a)[0], p(*b)[0])],
            Rule::Parallel(l, m) => vec![Eq::Cross(line(*l)?.0, line(*l)?.1, line(*m)?.0, line(*m)?.1)],
            Rule::Perpendicular(l, m) => vec![Eq::Dot(line(*l)?.0, line(*l)?.1, line(*m)?.0, line(*m)?.1)],
            Rule::Collinear(l, m) => {
                let ((a, b), (c, d)) = (line(*l)?, line(*m)?);
                // Achsen haben keine beweglichen Punkte, deshalb zählt die andere Linie.
                let ((a, b), (c, d)) = if *m <= AXIS_Y { ((c, d), (a, b)) } else { ((a, b), (c, d)) };
                vec![Eq::Line(c, a, b, 0.0), Eq::Line(d, a, b, 0.0)]
            }
            Rule::Equal(a, b) => match (line(*a), line(*b), round(*a), round(*b)) {
                (Ok(l), Ok(m), ..) => vec![Eq::EqualLen(l.0, l.1, m.0, m.1)],
                (_, _, Ok(c), Ok(d)) => vec![Eq::EqualR(c.1, d.1)],
                _ => return Err(bad),
            },
            Rule::Middle(q, l) => {
                let (a, b) = line(*l)?;
                vec![Eq::Mid(p(*q)[0], a[0], b[0]), Eq::Mid(p(*q)[1], a[1], b[1])]
            }
            Rule::Concentric(a, b) => {
                let (a, b) = (round(*a)?.0, round(*b)?.0);
                vec![Eq::Diff(a[0], b[0]), Eq::Diff(a[1], b[1])]
            }
            Rule::Symmetric(a, b, l) => {
                let (c, d) = line(*l)?;
                vec![Eq::MidOn(p(*a), p(*b), c, d), Eq::Dot(p(*a), p(*b), c, d)]
            }
            Rule::Straight(q, a, b) => vec![Eq::Line(p(*q), p(*a), p(*b), 0.0)],
            Rule::Fix(a, q) => vec![Eq::Diff(p(*a)[0], V::Is(q[0])), Eq::Diff(p(*a)[1], V::Is(q[1]))],
            Rule::Tangent(a, b) if s.joint(*a, *b).is_some_and(|q| s.tip(*a, q).or(s.tip(*b, q)).is_some()) => {
                let q = s.joint(*a, *b).ok_or(bad)?;
                let way = |i: Id| s.tip(i, q).map(|h| (p(q), p(h))).or(line(i).ok());
                match (way(*a), way(*b)) {
                    (Some(u), Some(w)) => vec![Eq::Cross(u.0, u.1, w.0, w.1)],
                    (Some(u), None) => vec![Eq::Dot(u.0, u.1, round(*b)?.0, p(q))],
                    (None, Some(u)) => vec![Eq::Dot(u.0, u.1, round(*a)?.0, p(q))],
                    _ => return Err(Error::Pick),
                }
            }
            Rule::Tangent(a, b) => {
                let (l, c) = if line(*a).is_ok() { (*a, *b) } else { (*b, *a) };
                // Am gemeinsamen Endpunkt steht der Radius senkrecht; das ist genauer als ein Abstand.
                let shared = s.ends(*a).zip(s.ends(*b)).and_then(|(x, y)| x.into_iter().find(|p| y.contains(p)));
                match (line(l), shared) {
                    (Ok((u, v)), Some(q)) => vec![Eq::Dot(u, v, round(c)?.0, p(q))],
                    (Ok((u, v)), None) => {
                        let (m, r) = round(c)?;
                        vec![Eq::LineR(m, u, v, r, side(s.round(c).ok_or(bad)?.0, l))]
                    }
                    (_, Some(q)) => vec![Eq::Cross(round(*a)?.0, p(q), round(*b)?.0, p(q))],
                    _ => {
                        let ((m, r), (n, q)) = (round(*a)?, round(*b)?);
                        let (x, y) = (s.round(*a).ok_or(Error::Pick)?, s.round(*b).ok_or(Error::Pick)?);
                        let d = dist2(x.0, y.0);
                        let k = if (d - x.1 - y.1).abs() <= (d - (x.1 - y.1).abs()).abs() { 1.0 } else { -1.0 };
                        vec![Eq::Touch(m, n, r, q, k)]
                    }
                }
            }
            Rule::Dim { driven: true, .. } => vec![],
            Rule::Dim { gauge, value, .. } => {
                let w = value.get(vars)?;
                let ok = match gauge {
                    Gauge::Angle(..) => w.abs() <= 360.0,
                    Gauge::Radius(_) | Gauge::Diameter(_) => w > 0.0,
                    _ => w >= 0.0,
                };
                if !ok {
                    return Err(Error::Size);
                }
                vec![match *gauge {
                    Gauge::Dist(a, b) => Eq::Dist(p(a), p(b), w),
                    Gauge::DistX(a, b) => Eq::Gap(p(a)[0], p(b)[0], w * sign(s.pt(a)[0] - s.pt(b)[0])),
                    Gauge::DistY(a, b) => Eq::Gap(p(a)[1], p(b)[1], w * sign(s.pt(a)[1] - s.pt(b)[1])),
                    Gauge::ToLine(q, l) => Eq::Line(p(q), line(l)?.0, line(l)?.1, w * side(s.pt(q), l)),
                    Gauge::Radius(c) => Eq::Radius(round(c)?.1, w),
                    Gauge::Diameter(c) => Eq::Radius(round(c)?.1, w / 2.0),
                    Gauge::Angle(l, m, flip) => {
                        let ((a, b), (c, d)) = (line(l)?, line(m)?);
                        let (c, d) = if flip { (d, c) } else { (c, d) };
                        let dir = |i: Id| s.line(i).map_or([1.0, 0.0], |(a, b)| sub2(b, a));
                        let turn = cross2(dir(l), dir(m)) * if flip { -1.0 } else { 1.0 };
                        Eq::Angle(a, b, c, d, w.to_radians() * sign(turn))
                    }
                }]
            }
        };
        self.eqs.extend(new);
        Ok(())
    }
    fn worst(&self, x: &[f64]) -> f64 {
        self.eqs.iter().map(|e| e.eval(x).abs()).fold(0.0, f64::max)
    }
    /// Sucht die nächste Lösung. Was in `soft` steht, bewegt sich ungern: je kleiner die Zahl, desto weniger.
    fn run(&mut self, soft: &BTreeMap<usize, f64>) -> bool {
        let m = self.eqs.len();
        if m == 0 {
            return true;
        }
        let w = |i: usize| soft.get(&i).copied().unwrap_or(1.0);
        let mut err = self.worst(&self.x);
        for _ in 0..100 {
            if err < 1e-10 {
                return true;
            }
            let rows: Vec<Vec<(usize, f64)>> = self.eqs.iter().map(|e| e.row(&mut self.x)).collect();
            let r: Vec<f64> = self.eqs.iter().map(|e| -e.eval(&self.x)).collect();
            // Kürzester Schritt: J·W·Jᵀ · y = r, dx = W·Jᵀ·y.
            let mut by: Vec<Vec<(usize, f64)>> = vec![vec![]; self.x.len()];
            rows.iter().enumerate().for_each(|(k, r)| r.iter().for_each(|(i, v)| by[*i].push((k, *v))));
            let mut a = vec![0.0; m * m];
            for (i, col) in by.iter().enumerate() {
                for (k, v) in col {
                    for (l, u) in col {
                        a[k * m + l] += v * u * w(i);
                    }
                }
            }
            let top = (0..m).map(|i| a[i * m + i]).fold(1e-12, f64::max);
            // Überzählige, aber verträgliche Gleichungen machen das System singulär; etwas Dämpfung genügt.
            (0..m).for_each(|i| a[i * m + i] += top * 1e-11 + a[i * m + i] * 1e-9);
            let Some(y) = cholesky(a, m, r) else { return false };
            let mut dx = vec![0.0; self.x.len()];
            for (k, row) in rows.iter().enumerate() {
                row.iter().for_each(|(i, v)| dx[*i] += v * y[k] * w(*i));
            }
            let mut t = 1.0;
            let mut moved = false;
            for _ in 0..12 {
                let x: Vec<f64> = self.x.iter().zip(&dx).map(|(a, b)| a + b * t).collect();
                let e = self.worst(&x);
                if e.is_finite() && (e < err * (1.0 - 0.1 * t) || e < 1e-10) {
                    (self.x, err, moved) = (x, e, true);
                    break;
                }
                t /= 2.0;
            }
            if !moved {
                // Einmal über den Berg helfen, etwa wenn sich zwei Fehler gegenseitig halten.
                let x: Vec<f64> = self.x.iter().zip(&dx).map(|(a, b)| a + b * 0.5).collect();
                let e = self.worst(&x);
                if err < 1e-7 {
                    return true;
                }
                if !e.is_finite() || e > err * 4.0 {
                    return false;
                }
                (self.x, err) = (x, e);
            }
        }
        err < 1e-7
    }
    /// Zeilenstufenform: Rang und welche Größen eindeutig festliegen.
    fn rank(&mut self) -> (usize, Vec<bool>) {
        let n = self.x.len();
        let mut rows: Vec<Vec<f64>> = self
            .eqs
            .iter()
            .map(|e| {
                let mut v = vec![0.0; n];
                e.row(&mut self.x).iter().for_each(|(i, k)| v[*i] = *k);
                let l = v.iter().map(|x| x * x).sum::<f64>().sqrt();
                v.iter_mut().for_each(|x| *x /= l.max(1e-12));
                v
            })
            .collect();
        let mut rank = 0;
        let mut pivots = vec![];
        for c in 0..n {
            let Some(k) = (rank..rows.len()).max_by(|a, b| rows[*a][c].abs().total_cmp(&rows[*b][c].abs())) else { break };
            if rows[k][c].abs() < 1e-6 {
                continue;
            }
            rows.swap(rank, k);
            let p = std::mem::take(&mut rows[rank]);
            let inv = 1.0 / p[c];
            for (i, r) in rows.iter_mut().enumerate() {
                if i != rank && r.get(c).is_some_and(|v| *v != 0.0) {
                    let f = r[c] * inv;
                    r.iter_mut().zip(&p).for_each(|(a, b)| *a -= b * f);
                    r[c] = 0.0;
                }
            }
            rows[rank] = p.iter().map(|v| v * inv).collect();
            pivots.push(c);
            rank += 1;
        }
        let mut fixed = vec![false; n];
        for (r, c) in pivots.iter().enumerate() {
            fixed[*c] = (0..n).all(|j| j == *c || rows[r][j].abs() < 1e-6);
        }
        (rank, fixed)
    }
    fn write(&self, s: &mut Sketch) {
        for (i, k) in &self.pts {
            s.points.insert(*i, [self.x[*k], self.x[k + 1]]);
        }
        for (i, k) in &self.radii {
            if let Some(c) = s.curves.get_mut(i) {
                if let Shape::Circle { r, .. } | Shape::Ellipse { r, .. } = &mut c.shape {
                    *r = self.x[*k];
                }
            }
        }
    }
    fn sane(&self) -> bool {
        self.x.iter().all(|v| v.is_finite() && v.abs() < 1e7) && self.radii.values().all(|k| self.x[*k] > 1e-7)
    }
}

/// Zustand der Bestimmtheit einer Skizze.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Freedom {
    /// Verbleibende Freiheitsgrade.
    pub dof: usize,
    /// Punkte und Kurven, die sich nicht mehr bewegen können.
    pub fixed: BTreeSet<Id>,
}

impl Sketch {
    /// Erfüllt alle Regeln. Bei einem Fehler bleibt die Skizze, wie sie war.
    pub fn solve(&mut self, vars: &Vars) -> Result<(), Error> {
        let mut y = System::of(self, vars)?;
        if !y.run(&BTreeMap::new()) || !y.sane() {
            return Err(Error::Conflict);
        }
        y.write(self);
        Ok(())
    }
    /// Zieht Punkte an neue Stellen; alles Übrige folgt den Regeln.
    pub fn drag(&mut self, to: &[(Id, V2)], vars: &Vars) -> bool {
        let to: Vec<(Id, V2, f64)> = to.iter().map(|(i, p)| (*i, *p, 1e-6)).collect();
        self.nudge(&to, &[], vars)
    }
    /// Setzt Punkte und Radien und löst; die Zahl je Punkt sagt, wie leicht er noch nachgibt.
    pub(crate) fn nudge(&mut self, to: &[(Id, V2, f64)], radii: &[(Id, f64)], vars: &Vars) -> bool {
        let Ok(mut y) = System::of(self, vars) else { return false };
        let mut soft = BTreeMap::new();
        for (i, r) in radii {
            let Some(k) = y.radii.get(i) else { return false };
            y.x[*k] = *r;
            soft.insert(*k, 1e-6);
        }
        for (i, p, w) in to {
            if let Some(k) = y.pts.get(i) {
                y.x[*k] = p[0];
                y.x[k + 1] = p[1];
                soft.extend([(*k, *w), (k + 1, *w)]);
            }
        }
        // Große Sprünge können den Löser verwirren; dann bleibt alles stehen.
        let ok = y.run(&soft) && y.sane();
        if ok {
            y.write(self);
        }
        ok
    }
    /// Zieht am Radius eines Kreises.
    pub fn drag_radius(&mut self, c: Id, r: f64, vars: &Vars) -> bool {
        self.nudge(&[], &[(c, r)], vars)
    }
    /// Ist eine einzelne Regel gerade erfüllt?
    pub(crate) fn holds(&self, r: &Rule, vars: &Vars) -> bool {
        let one = Sketch { rules: [(1, r.clone())].into(), ..self.clone() };
        System::of(&one, vars).is_ok_and(|y| y.worst(&y.x) < 1e-6)
    }
    pub(crate) fn rank(&self, vars: &Vars) -> usize {
        System::of(self, vars).map_or(0, |mut y| y.rank().0)
    }
    pub fn freedom(&self, vars: &Vars) -> Freedom {
        let Ok(mut y) = System::of(self, vars) else { return Freedom::default() };
        let (rank, fixed) = y.rank();
        let mut f = Freedom { dof: y.x.len() - rank, fixed: [ORIGIN].into() };
        f.fixed.extend(y.pts.iter().filter(|(_, k)| fixed[**k] && fixed[**k + 1]).map(|x| *x.0));
        let done: Vec<Id> = self.curves.keys().copied().filter(|i| self.curve_points(*i).iter().all(|p| f.fixed.contains(p)) && y.radii.get(i).is_none_or(|k| fixed[*k])).collect();
        f.fixed.extend(done);
        f
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::expr::Param;
    use crate::sketch::At;

    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-6, "{a} statt {b}");
    }

    #[test]
    fn rectangle_with_parameters() {
        let mut s = Sketch::default();
        let none = Vars::default();
        let v = s.add_rect([1.0, 2.0], [30.0, 18.0]);
        assert_eq!(s.freedom(&none).dof, 4);
        let [a, b] = s.ends(v[0]).unwrap();
        s.constrain(Rule::Same(a, ORIGIN), &none).unwrap();
        s.dim(Gauge::Dist(a, b), "breite");
        let [_, c] = s.ends(v[1]).unwrap();
        s.dim(Gauge::Dist(b, c), "breite / 2");
        let p = |w: &str| Vars::of(&[Param { name: "breite".into(), expr: w.into(), note: String::new() }]).0;
        for w in ["40", "7", "200"] {
            s.solve(&p(w)).unwrap();
            let w: f64 = w.parse().unwrap();
            near(s.pt(c)[0], w);
            near(s.pt(c)[1], w / 2.0);
        }
        let f = s.freedom(&p("40"));
        assert_eq!(f.dof, 0);
        assert!(v.iter().all(|l| f.fixed.contains(l)));
        let keep = s.clone();
        assert_eq!(s.constrain(Rule::Parallel(v[0], v[2]), &p("40")), Err(Error::Redundant));
        assert_eq!(s.constrain(Rule::Equal(v[0], v[1]), &p("40")), Err(Error::Conflict));
        assert_eq!(s, keep);
        assert!(s.solve(&none).is_err());
    }
    #[test]
    fn tangents_angles_and_drag() {
        let v = Vars::default();
        let mut s = Sketch::default();
        let slot = s.add_slot([0.0, 0.0], [20.0, 0.0], 8.0).unwrap();
        s.solve(&v).unwrap();
        assert_eq!(s.freedom(&v).dof, 5, "Lage zweier Mitten und Breite");
        let r = s.add_polygon(&[At::Old(ORIGIN), At::New([10.0, 1.0]), At::New([4.0, 9.0])]);
        s.constrain(Rule::dim(Gauge::Angle(r[0], r[2], true), "60", [0.0; 2]), &v).unwrap();
        near(s.measure(&Gauge::Angle(r[0], r[2], true)), 60.0);
        s.constrain(Rule::Horizontal(r[0]), &v).unwrap();
        let c = s.add_circle([30.0, 30.0], 5.0);
        s.constrain(Rule::Tangent(c, r[1]), &v).unwrap();
        let (m, q) = s.round(c).unwrap();
        near(s.measure(&Gauge::ToLine(s.curve_points(c)[0], r[1])), q);
        let _ = m;
        s.constrain(Rule::Tangent(c, slot[1]), &v).unwrap();
        s.constrain(Rule::dim(Gauge::Diameter(c), "12", [0.0; 2]), &v).unwrap();
        let p = s.ends(r[0]).unwrap()[1];
        assert!(s.drag(&[(p, [17.0, 5.0])], &v));
        near(s.pt(p)[1], 0.0);
        assert!((s.pt(p)[0] - 17.0).abs() < 1e-3);
        near(s.round(c).unwrap().1, 6.0);
        // Vieleck: nur Mitte, Größe und Drehung bleiben frei.
        let mut s = Sketch::default();
        s.add_ngon([3.0, 4.0], [13.0, 4.0], 6, false);
        s.solve(&v).unwrap();
        assert_eq!(s.freedom(&v).dof, 4);
        let mut s = Sketch::default();
        s.add_ngon([3.0, 4.0], [13.0, 4.0], 5, true);
        s.solve(&v).unwrap();
        assert_eq!(s.freedom(&v).dof, 4);
        let mut s = Sketch::default();
        s.add_rect_center([0.0, 0.0], [10.0, 5.0]);
        assert_eq!(s.freedom(&v).dof, 4);
    }
    #[test]
    fn editing_keeps_rules() {
        let v = Vars::default();
        let mut s = Sketch::default();
        let r = s.add_rect([0.0, 0.0], [20.0, 10.0]);
        let f = s.round_corner(r[0], r[1], 3.0, false).unwrap();
        s.solve(&v).unwrap();
        near(s.round(f).unwrap().1, 3.0);
        near(s.freedom(&v).dof as f64, 4.0);
        let out = s.offset(&s.chain(r[0]), 2.0).unwrap();
        assert_eq!(out.len(), 5);
        assert!(out.iter().any(|i| s.round(*i).is_some_and(|c| (c.1 - 5.0).abs() < 1e-6)));
        s.solve(&v).unwrap();
        // Kreuz trimmen.
        let mut s = Sketch::default();
        let a = s.add_line([-10.0, 0.0], [10.0, 0.0]);
        s.add_line([-3.0, -5.0], [-3.0, 5.0]);
        s.add_line([4.0, -5.0], [4.0, 5.0]);
        s.trim(a, [0.0, 0.0]).unwrap();
        s.solve(&v).unwrap();
        assert_eq!(s.curves.len(), 4);
        near(s.line(a).unwrap().1[0], -3.0);
        s.extend(a, [-4.0, 0.0]).unwrap();
        near(s.line(a).unwrap().1[0], 4.0);
        let c = s.add_circle([4.0, 0.0], 2.0);
        s.trim(c, [6.0, 0.1]).unwrap();
        assert!(matches!(s.curves[&c].shape, Shape::Arc { .. }));
        s.solve(&v).unwrap();
        // Spiegeln hält beide Seiten gleich.
        let mut s = Sketch::default();
        let l = s.add_line([2.0, 1.0], [6.0, 5.0]);
        let m = s.mirror(&[l], AXIS_Y).unwrap();
        let [_, b] = s.ends(l).unwrap();
        assert!(s.drag(&[(b, [8.0, 7.0])], &v));
        assert!((s.line(m[0]).unwrap().1[0] + 8.0).abs() < 1e-4);
        s.delete(&[l]);
        assert!(s.rules.is_empty() && s.curves.len() == 1);
    }
}
