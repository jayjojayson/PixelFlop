//! Skizze: Punkte, Kurven, Bedingungen und Maße in einer Ebene.

use crate::Error;
use crate::expr::{Num, Vars};
use crate::math::*;
use crate::refs::{EdgeRef, PlaneRef};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub type Id = u32;
/// Der Ursprung ist immer da und unbeweglich, ebenso die beiden Achsen.
pub const ORIGIN: Id = 0;
pub const AXIS_X: Id = 1;
pub const AXIS_Y: Id = 2;
const FIRST: Id = 10;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    Line { a: Id, b: Id },
    Circle { c: Id, r: f64 },
    /// Gegen den Uhrzeigersinn von `a` nach `b`.
    Arc { c: Id, a: Id, b: Id },
    /// Endpunkt der langen Achse und Länge der kurzen Halbachse.
    Ellipse { c: Id, a: Id, r: f64 },
    /// Weiche Kurve durch die Punkte.
    Spline { p: Vec<Id>, closed: bool, #[serde(default, skip_serializing_if = "Flow::plain")] flow: Flow },
    /// Kegelschnitt von `a` nach `b`; `k` ist der Schnittpunkt der Tangenten, `rho` die Fülle von 0 bis 1.
    Conic { a: Id, b: Id, k: Id, rho: f64 },
    Text { at: Id, text: String, font: String, size: f64, bold: bool, italic: bool, angle: f64 },
    /// Feste Linie, etwa eine übernommene Körperkante oder ein Import.
    Fixed { p: Vec<V2>, closed: bool, arc: Option<(V2, f64)>, link: Option<EdgeRef> },
}
/// Wie eine weiche Kurve ihren Punkten folgt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Flow {
    #[default]
    Through,
    /// Stützpunkt, Griff, Griff, Stützpunkt und so weiter; geschlossen ohne den letzten Stützpunkt.
    Handles,
    /// Kontrollpunkte ziehen die Kurve an, nur die Enden liegen darauf.
    Control,
}
impl Flow {
    fn plain(&self) -> bool {
        *self == Flow::Through
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Curve {
    #[serde(flatten)]
    pub shape: Shape,
    /// Hilfslinie, die kein Profil begrenzt.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub aux: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Gauge {
    Dist(Id, Id),
    DistX(Id, Id),
    DistY(Id, Id),
    ToLine(Id, Id),
    Radius(Id),
    Diameter(Id),
    /// Winkel zwischen zwei Geraden; `true` misst zur Gegenrichtung der zweiten.
    Angle(Id, Id, bool),
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rule {
    Same(Id, Id),
    On(Id, Id),
    Horizontal(Id),
    Vertical(Id),
    /// Zwei Punkte auf gleicher Höhe oder übereinander.
    Level(Id, Id),
    Plumb(Id, Id),
    Parallel(Id, Id),
    Perpendicular(Id, Id),
    Tangent(Id, Id),
    Equal(Id, Id),
    Middle(Id, Id),
    Concentric(Id, Id),
    Collinear(Id, Id),
    Symmetric(Id, Id, Id),
    /// Der erste Punkt liegt auf der Geraden durch die beiden anderen.
    Straight(Id, Id, Id),
    Fix(Id, V2),
    Dim {
        gauge: Gauge,
        value: Num,
        /// Zeigt nur an, statt festzulegen.
        #[serde(default)]
        driven: bool,
        /// Platz der Maßzahl.
        #[serde(default)]
        at: V2,
        /// Zulässige Abweichung nach oben und unten, nur zur Anzeige.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tol: Option<[f64; 2]>,
        /// Steht nur beim Skizzieren an der Linie und zählt nicht als Bemaßung.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        quiet: bool,
    },
}
impl Rule {
    pub fn dim(gauge: Gauge, value: impl Into<Num>, at: V2) -> Rule {
        Rule::Dim { gauge, value: value.into(), driven: false, at, tol: None, quiet: false }
    }
    /// Maß, das nur beim Skizzieren zu sehen ist.
    pub fn quiet(gauge: Gauge, value: impl Into<Num>, at: V2) -> Rule {
        Rule::Dim { gauge, value: value.into(), driven: false, at, tol: None, quiet: true }
    }
    /// Punkte und Kurven, auf die sich die Regel bezieht.
    pub fn uses(&self) -> Vec<Id> {
        use Gauge::*;
        use Rule::*;
        match self {
            Same(a, b) | On(a, b) | Level(a, b) | Plumb(a, b) | Parallel(a, b) | Perpendicular(a, b) | Tangent(a, b) | Equal(a, b) | Middle(a, b) | Concentric(a, b) | Collinear(a, b) => vec![*a, *b],
            Horizontal(a) | Vertical(a) | Fix(a, _) => vec![*a],
            Symmetric(a, b, l) | Straight(a, b, l) => vec![*a, *b, *l],
            Dim { gauge, .. } => match gauge {
                Dist(a, b) | DistX(a, b) | DistY(a, b) | ToLine(a, b) | Angle(a, b, _) => vec![*a, *b],
                Radius(c) | Diameter(c) => vec![*c],
            },
        }
    }
    pub fn swap(&mut self, from: Id, to: Id) {
        use Gauge::*;
        use Rule::*;
        let f = |x: &mut Id| {
            if *x == from {
                *x = to
            }
        };
        match self {
            Same(a, b) | On(a, b) | Level(a, b) | Plumb(a, b) | Parallel(a, b) | Perpendicular(a, b) | Tangent(a, b) | Equal(a, b) | Middle(a, b) | Concentric(a, b) | Collinear(a, b) => [a, b].into_iter().for_each(f),
            Horizontal(a) | Vertical(a) | Fix(a, _) => f(a),
            Symmetric(a, b, l) | Straight(a, b, l) => [a, b, l].into_iter().for_each(f),
            Dim { gauge, .. } => match gauge {
                Dist(a, b) | DistX(a, b) | DistY(a, b) | ToLine(a, b) | Angle(a, b, _) => [a, b].into_iter().for_each(f),
                Radius(c) | Diameter(c) => f(c),
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sketch {
    pub on: PlaneRef,
    #[serde(with = "keyed", default)]
    pub points: BTreeMap<Id, V2>,
    #[serde(with = "keyed", default)]
    pub curves: BTreeMap<Id, Curve>,
    #[serde(with = "keyed", default)]
    pub rules: BTreeMap<Id, Rule>,
    pub next: Id,
}
impl Default for Sketch {
    fn default() -> Self {
        Self::new(PlaneRef::Xy)
    }
}

/// Nummern als Schlüssel stehen in JSON als Text; innerhalb der Schritte muss das ausdrücklich gelesen werden.
mod keyed {
    use super::*;
    use serde::{Deserializer, Serializer, de::Error};
    pub fn serialize<T: Serialize, S: Serializer>(m: &BTreeMap<Id, T>, s: S) -> Result<S::Ok, S::Error> {
        s.collect_map(m.iter().map(|(k, v)| (k.to_string(), v)))
    }
    pub fn deserialize<'de, T: Deserialize<'de>, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<Id, T>, D::Error> {
        BTreeMap::<String, T>::deserialize(d)?.into_iter().map(|(k, v)| Ok((k.parse().map_err(D::Error::custom)?, v))).collect()
    }
}

/// Wo ein neuer Punkt entsteht: frei oder an einem vorhandenen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum At {
    New(V2),
    Old(Id),
}
impl From<V2> for At {
    fn from(p: V2) -> Self {
        At::New(p)
    }
}

impl Sketch {
    pub fn new(on: PlaneRef) -> Self {
        Self { on, points: [(ORIGIN, [0.0; 2])].into(), curves: BTreeMap::new(), rules: BTreeMap::new(), next: FIRST }
    }
    pub fn is_empty(&self) -> bool {
        self.curves.is_empty() && self.points.len() < 2
    }
    pub(crate) fn id(&mut self) -> Id {
        self.next += 1;
        self.next - 1
    }
    pub fn pt(&self, i: Id) -> V2 {
        self.points.get(&i).copied().unwrap_or_default()
    }
    pub fn point(&mut self, at: impl Into<At>) -> Id {
        match at.into() {
            At::Old(i) => i,
            At::New(p) => {
                let i = self.id();
                self.points.insert(i, p);
                i
            }
        }
    }
    pub fn add(&mut self, shape: Shape) -> Id {
        let i = self.id();
        self.curves.insert(i, Curve { shape, aux: false });
        i
    }
    /// Fügt eine Regel ungeprüft hinzu, etwa beim Zeichnen fertiger Formen.
    pub fn rule(&mut self, r: Rule) -> Id {
        let i = self.id();
        self.rules.insert(i, r);
        i
    }
    pub fn dim(&mut self, gauge: Gauge, value: impl Into<Num>) -> Id {
        let at = self.label_spot(&gauge);
        self.rule(Rule::dim(gauge, value, at))
    }
    /// Fügt eine Regel hinzu und löst. Widersprüche und Doppeltes werden abgelehnt.
    pub fn constrain(&mut self, r: Rule, v: &Vars) -> Result<Id, Error> {
        if r.uses().iter().any(|i| *i > AXIS_Y && !self.points.contains_key(i) && !self.curves.contains_key(i)) || !self.fits(&r) {
            return Err(Error::Pick);
        }
        let loose = matches!(r, Rule::Dim { driven: true, .. });
        let before = if loose { 0 } else { self.rank(v) };
        let mut s = self.clone();
        let id = s.rule(r);
        s.solve(v)?;
        if !loose && s.rank(v) <= before {
            return Err(Error::Redundant);
        }
        *self = s;
        Ok(id)
    }
    /// Passen die Arten der beteiligten Kurven zur Regel?
    /// Passt eine Regel zu den Arten ihrer Punkte und Kurven?
    pub fn fits(&self, r: &Rule) -> bool {
        use Rule::*;
        let line = |i: &Id| self.line(*i).is_some();
        let round = |i: &Id| matches!(self.curves.get(i).map(|c| &c.shape), Some(Shape::Circle { .. } | Shape::Arc { .. }));
        let pt = |i: &Id| self.points.contains_key(i);
        // Weiche Kurven mit Griffen haben an ihren Enden eine feste Richtung.
        let bent = |i: &Id| self.ends(*i).is_some_and(|e| self.tip(*i, e[0]).is_some());
        match r {
            Tangent(a, b) if bent(a) || bent(b) => a != b && self.joint(*a, *b).is_some() && [a, b].iter().all(|i| line(i) || round(i) || bent(i)),
            Same(a, b) | Level(a, b) | Plumb(a, b) => a != b && pt(a) && pt(b),
            On(p, c) => pt(p) && (line(c) || round(c)),
            Horizontal(a) | Vertical(a) => line(a) && *a > AXIS_Y,
            Parallel(a, b) | Perpendicular(a, b) | Collinear(a, b) => a != b && line(a) && line(b),
            Tangent(a, b) => a != b && ((line(a) && round(b)) || (round(a) && line(b)) || (round(a) && round(b))),
            Equal(a, b) => a != b && ((line(a) && line(b)) || (round(a) && round(b))),
            Middle(p, l) => pt(p) && line(l) && *l > AXIS_Y,
            Concentric(a, b) => a != b && round(a) && round(b),
            Symmetric(a, b, l) => a != b && pt(a) && pt(b) && line(l),
            Straight(a, b, c) => a != b && b != c && a != c && pt(a) && pt(b) && pt(c),
            Fix(p, _) => pt(p) && *p != ORIGIN,
            Dim { gauge, .. } => match gauge {
                Gauge::Dist(a, b) | Gauge::DistX(a, b) | Gauge::DistY(a, b) => a != b && pt(a) && pt(b),
                Gauge::ToLine(p, l) => pt(p) && line(l),
                Gauge::Radius(c) | Gauge::Diameter(c) => round(c),
                Gauge::Angle(a, b, _) => a != b && line(a) && line(b),
            },
        }
    }

    /// Endpunkte einer Geraden; die Achsen gelten als solche.
    pub fn line(&self, i: Id) -> Option<(V2, V2)> {
        match i {
            AXIS_X => Some(([0.0; 2], [1.0, 0.0])),
            AXIS_Y => Some(([0.0; 2], [0.0, 1.0])),
            _ => match self.curves.get(&i)?.shape {
                Shape::Line { a, b } => Some((self.pt(a), self.pt(b))),
                _ => None,
            },
        }
    }
    /// Mitte und Radius von Kreis und Bogen.
    pub fn round(&self, i: Id) -> Option<(V2, f64)> {
        match &self.curves.get(&i)?.shape {
            Shape::Circle { c, r } => Some((self.pt(*c), *r)),
            Shape::Arc { c, a, .. } => Some((self.pt(*c), dist2(self.pt(*c), self.pt(*a)))),
            Shape::Fixed { arc, .. } => *arc,
            _ => None,
        }
    }
    /// Punkte, von denen eine Kurve abhängt.
    pub fn curve_points(&self, i: Id) -> Vec<Id> {
        match self.curves.get(&i).map(|c| &c.shape) {
            Some(Shape::Line { a, b }) => vec![*a, *b],
            Some(Shape::Circle { c, .. }) => vec![*c],
            Some(Shape::Arc { c, a, b }) => vec![*c, *a, *b],
            Some(Shape::Ellipse { c, a, .. }) => vec![*c, *a],
            Some(Shape::Spline { p, .. }) => p.clone(),
            Some(Shape::Conic { a, b, k, .. }) => vec![*a, *b, *k],
            Some(Shape::Text { at, .. }) => vec![*at],
            _ => vec![],
        }
    }
    /// Offene Enden einer Kurve.
    pub fn ends(&self, i: Id) -> Option<[Id; 2]> {
        match &self.curves.get(&i)?.shape {
            Shape::Line { a, b } | Shape::Arc { a, b, .. } | Shape::Conic { a, b, .. } => Some([*a, *b]),
            Shape::Spline { p, closed: false, .. } => Some([*p.first()?, *p.last()?]),
            _ => None,
        }
    }

    /// Kurve als Linienzug. Geschlossene Kurven wiederholen den ersten Punkt nicht.
    pub fn trace(&self, i: Id) -> Vec<V2> {
        let Some(c) = self.curves.get(&i) else { return vec![] };
        match &c.shape {
            Shape::Line { a, b } => vec![self.pt(*a), self.pt(*b)],
            Shape::Circle { c, r } => {
                let n = segments(*r);
                (0..n).map(|i| polar(self.pt(*c), *r, TAU * i as f64 / n as f64)).collect()
            }
            Shape::Arc { c, a, b } => arc_pts(self.pt(*c), self.pt(*a), self.pt(*b)),
            Shape::Ellipse { c, a, r } => {
                let (c, a) = (self.pt(*c), self.pt(*a));
                let (u, big) = (unit2(sub2(a, c)), dist2(a, c));
                let n = segments(big.max(*r));
                (0..n)
                    .map(|i| {
                        let q = polar([0.0; 2], 1.0, TAU * i as f64 / n as f64);
                        add2(c, add2(mul2(u, big * q[0]), mul2(perp(u), r * q[1])))
                    })
                    .collect()
            }
            Shape::Spline { p, closed, flow } => {
                let v: Vec<V2> = p.iter().map(|i| self.pt(*i)).collect();
                match flow {
                    Flow::Through => spline(&v, *closed),
                    Flow::Handles => crate::draw::bezier(&v, *closed),
                    Flow::Control => crate::draw::control(&v, *closed),
                }
            }
            Shape::Conic { a, b, k, rho } => crate::draw::conic(self.pt(*a), self.pt(*b), self.pt(*k), *rho),
            Shape::Fixed { p, .. } => p.clone(),
            Shape::Text { .. } => self.text_loops(i).into_iter().flatten().collect(),
        }
    }
    pub fn closed(&self, i: Id) -> bool {
        match self.curves.get(&i).map(|c| &c.shape) {
            Some(Shape::Circle { .. } | Shape::Ellipse { .. }) => true,
            Some(Shape::Spline { closed, .. } | Shape::Fixed { closed, .. }) => *closed,
            _ => false,
        }
    }
    /// Umrisse einer Schrift, in Millimetern und mit y nach oben.
    pub fn text_loops(&self, i: Id) -> Vec<Vec<V2>> {
        let Some(Shape::Text { at, text, font, size, bold, italic, angle }) = self.curves.get(&i).map(|c| &c.shape) else { return vec![] };
        text_outline(text, font, *bold, *italic, *size).into_iter().map(|l| l.into_iter().map(|p| add2(self.pt(*at), turn2(p, angle.to_radians()))).collect()).collect()
    }

    /// Kurve zum Zeichnen: Linienzüge, bei geschlossenen steht der erste Punkt noch einmal am Ende.
    pub fn strokes(&self, i: Id) -> Vec<Vec<V2>> {
        let text = matches!(self.curves.get(&i).map(|c| &c.shape), Some(Shape::Text { .. }));
        let mut v = if text { self.text_loops(i) } else { vec![self.trace(i)] };
        if text || self.closed(i) {
            v.iter_mut().for_each(|l| l.extend(l.first().copied()));
        }
        v
    }

    /// Löscht Kurven, Punkte und Regeln und alles, was davon abhängt.
    pub fn delete(&mut self, ids: &[Id]) {
        let mut gone: Vec<Id> = ids.iter().copied().filter(|i| *i >= FIRST).collect();
        let hit: Vec<Id> = self.curves.keys().copied().filter(|c| self.curve_points(*c).iter().any(|p| gone.contains(p))).collect();
        for c in hit {
            // Eine Spline verliert nur den Punkt, solange genug übrig bleiben.
            if let Some(Curve { shape: Shape::Spline { p, closed, flow: Flow::Handles }, .. }) = self.curves.get_mut(&c) {
                if !gone.contains(&c) {
                    if let Some(rest) = crate::draw::without(p, *closed, &gone) {
                        let old = std::mem::replace(p, rest);
                        gone.extend(old.into_iter().filter(|i| !p.contains(i)));
                        continue;
                    }
                }
            } else if let Some(Curve { shape: Shape::Spline { p, .. }, .. }) = self.curves.get_mut(&c) {
                if !gone.contains(&c) && p.iter().filter(|i| !gone.contains(i)).count() >= 2 {
                    p.retain(|i| !gone.contains(i));
                    continue;
                }
            }
            gone.push(c);
        }
        let mut loose: Vec<Id> = gone.iter().flat_map(|c| self.curve_points(*c)).collect();
        for g in &gone {
            self.curves.remove(g);
            self.points.remove(g);
            self.rules.remove(g);
        }
        // Punkte gelöschter Kurven gehen mit, wenn sonst nichts an ihnen hängt.
        loose.retain(|p| *p != ORIGIN && !self.curves.keys().any(|c| self.curve_points(*c).contains(p)));
        loose.iter().for_each(|p| _ = self.points.remove(p));
        self.tidy();
    }
    /// Entfernt Regeln, deren Bezug fehlt.
    pub(crate) fn tidy(&mut self) {
        let ok = |i: &Id| *i <= AXIS_Y || self.points.contains_key(i) || self.curves.contains_key(i);
        let bad: Vec<Id> = self.rules.iter().filter(|r| !r.1.uses().iter().all(ok) || !self.fits(r.1)).map(|r| *r.0).collect();
        bad.iter().for_each(|i| _ = self.rules.remove(i));
    }
    /// Macht aus zwei Punkten einen; `b` verschwindet.
    pub fn weld(&mut self, a: Id, b: Id) {
        if a == b || b == ORIGIN {
            return;
        }
        for c in self.curves.values_mut() {
            let f = |x: &mut Id| {
                if *x == b {
                    *x = a
                }
            };
            match &mut c.shape {
                Shape::Line { a, b } => [a, b].into_iter().for_each(f),
                Shape::Circle { c, .. } => f(c),
                Shape::Arc { c, a, b } => [c, a, b].into_iter().for_each(f),
                Shape::Ellipse { c, a, .. } => [c, a].into_iter().for_each(f),
                Shape::Spline { p, .. } => p.iter_mut().for_each(f),
                Shape::Conic { a, b, k, .. } => [a, b, k].into_iter().for_each(f),
                Shape::Text { at, .. } => f(at),
                Shape::Fixed { .. } => {}
            }
        }
        self.rules.values_mut().for_each(|r| r.swap(b, a));
        self.points.remove(&b);
        self.tidy();
    }

    // Fertige Formen mit ihren üblichen Bedingungen

    pub fn add_line(&mut self, a: impl Into<At>, b: impl Into<At>) -> Id {
        let (a, b) = (self.point(a), self.point(b));
        self.add(Shape::Line { a, b })
    }
    /// Geschlossener Linienzug.
    pub fn add_polygon(&mut self, p: &[At]) -> Vec<Id> {
        let v: Vec<Id> = p.iter().map(|p| self.point(*p)).collect();
        (0..v.len()).map(|i| self.add(Shape::Line { a: v[i], b: v[(i + 1) % v.len()] })).collect()
    }
    /// Achsparalleles Rechteck: unten, rechts, oben, links.
    pub fn add_rect(&mut self, a: impl Into<At>, b: impl Into<At>) -> [Id; 4] {
        let (a, b) = (self.point(a), self.point(b));
        let (p, q) = (self.pt(a), self.pt(b));
        let (c, d) = (self.point([q[0], p[1]]), self.point([p[0], q[1]]));
        let v = [(a, c), (c, b), (b, d), (d, a)].map(|(a, b)| self.add(Shape::Line { a, b }));
        for (i, l) in v.iter().enumerate() {
            self.rule(if i % 2 == 0 { Rule::Horizontal(*l) } else { Rule::Vertical(*l) });
        }
        v
    }
    /// Rechteck um eine Mitte; zwei Diagonalen als Hilfslinien halten sie fest.
    pub fn add_rect_center(&mut self, c: impl Into<At>, corner: V2) -> [Id; 4] {
        let c = self.point(c);
        let m = self.pt(c);
        let v = self.add_rect(sub2(mul2(m, 2.0), corner), corner);
        if let (Some(Shape::Line { a, .. }), Some(Shape::Line { a: b, .. })) = (self.curves.get(&v[0]).map(|c| c.shape.clone()), self.curves.get(&v[2]).map(|c| c.shape.clone())) {
            let d = self.add(Shape::Line { a, b });
            self.set_aux(&[d], true);
            self.rule(Rule::Middle(c, d));
        }
        v
    }
    /// Rechteck aus einer Seite und der Tiefe quer dazu.
    pub fn add_rect_turned(&mut self, a: impl Into<At>, b: impl Into<At>, p: V2) -> Vec<Id> {
        let (a, b) = (self.point(a), self.point(b));
        let (pa, pb) = (self.pt(a), self.pt(b));
        let n = perp(unit2(sub2(pb, pa)));
        let h = mul2(n, dot2(sub2(p, pa), n));
        let v = self.add_polygon(&[At::Old(a), At::Old(b), At::New(add2(pb, h)), At::New(add2(pa, h))]);
        self.rule(Rule::Perpendicular(v[0], v[1]));
        self.rule(Rule::Parallel(v[0], v[2]));
        self.rule(Rule::Parallel(v[1], v[3]));
        v
    }
    pub fn add_circle(&mut self, c: impl Into<At>, r: f64) -> Id {
        let c = self.point(c);
        self.add(Shape::Circle { c, r })
    }
    /// Bogen durch drei Punkte, der letzte liegt dazwischen.
    pub fn add_arc3(&mut self, a: impl Into<At>, b: impl Into<At>, on: V2) -> Result<Id, Error> {
        let (a, b) = (self.point(a), self.point(b));
        let (pa, pb) = (self.pt(a), self.pt(b));
        let (c, _) = circle3(pa, pb, on).ok_or(Error::Size)?;
        let c = self.point(c);
        Ok(self.add(if cross2(sub2(pb, pa), sub2(on, pa)) < 0.0 { Shape::Arc { c, a, b } } else { Shape::Arc { c, a: b, b: a } }))
    }
    /// Bogen um eine Mitte, `ccw` dreht gegen den Uhrzeigersinn.
    pub fn add_arc(&mut self, c: impl Into<At>, a: impl Into<At>, to: V2, ccw: bool) -> Id {
        let (c, a) = (self.point(c), self.point(a));
        let (m, p) = (self.pt(c), self.pt(a));
        let b = self.point(polar(m, dist2(m, p), angle2(sub2(to, m))));
        self.add(if ccw { Shape::Arc { c, a, b } } else { Shape::Arc { c, a: b, b: a } })
    }
    /// Regelmäßiges Vieleck mit einer Ecke (oder Seitenmitte) bei `p`.
    pub fn add_ngon(&mut self, c: impl Into<At>, p: V2, n: usize, flat: bool) -> Vec<Id> {
        let c = self.point(c);
        let m = self.pt(c);
        let n = n.clamp(3, 128);
        let (r, a) = (dist2(m, p), angle2(sub2(p, m)));
        let (ro, a) = if flat { (r / (PI / n as f64).cos(), a + PI / n as f64) } else { (r, a) };
        let v = self.add_polygon(&(0..n).map(|i| At::New(polar(m, ro, a + TAU * i as f64 / n as f64))).collect::<Vec<_>>());
        let k = self.add(Shape::Circle { c, r: ro });
        self.set_aux(&[k], true);
        // Gleiche Seiten auf einem gemeinsamen Kreis: Es bleiben Mitte, Größe und Drehung.
        for i in 0..n {
            if let Some([a, _]) = self.ends(v[i]) {
                self.rule(Rule::On(a, k));
            }
            if i > 0 {
                self.rule(Rule::Equal(v[0], v[i]));
            }
        }
        if flat {
            let k = self.add(Shape::Circle { c, r });
            self.set_aux(&[k], true);
            self.rule(Rule::Tangent(v[0], k));
        }
        v
    }
    /// Langloch zwischen zwei Mittelpunkten.
    pub fn add_slot(&mut self, a: impl Into<At>, b: impl Into<At>, width: f64) -> Result<[Id; 4], Error> {
        let (a, b) = (self.point(a), self.point(b));
        let (p, q) = (self.pt(a), self.pt(b));
        let r = width / 2.0;
        if dist2(p, q) < 1e-6 || r < 1e-6 {
            return Err(Error::Size);
        }
        let n = mul2(perp(unit2(sub2(q, p))), r);
        let [a1, a2, b1, b2] = [sub2(p, n), add2(p, n), sub2(q, n), add2(q, n)].map(|p| self.point(p));
        let v = [Shape::Line { a: a1, b: b1 }, Shape::Arc { c: b, a: b1, b: b2 }, Shape::Line { a: b2, b: a2 }, Shape::Arc { c: a, a: a2, b: a1 }].map(|s| self.add(s));
        for (x, y) in [(0, 1), (1, 2), (2, 3), (3, 0)] {
            self.rule(Rule::Tangent(v[x], v[y]));
        }
        let m = self.add(Shape::Line { a, b });
        self.set_aux(&[m], true);
        self.rule(Rule::Equal(v[1], v[3]));
        Ok(v)
    }
    pub fn set_aux(&mut self, ids: &[Id], on: bool) {
        ids.iter().for_each(|i| {
            if let Some(c) = self.curves.get_mut(i) {
                c.aux = on;
            }
        });
    }

    // Bearbeiten

    /// Stellen, an denen andere Kurven diese schneiden oder berühren, als Lage auf der Kurve.
    fn cuts(&self, i: Id) -> Vec<f64> {
        let mut v = vec![];
        let me = self.trace(i);
        for (j, c) in &self.curves {
            if *j == i || matches!(c.shape, Shape::Text { .. }) {
                continue;
            }
            let hits = match (self.line(i), self.round(i), self.line(*j), self.round(*j)) {
                (Some(l), _, Some(m), _) => line_line(l, m).into_iter().collect(),
                (Some(l), _, _, Some(r)) => line_circle(l, r),
                (_, Some(r), Some(l), _) => line_circle(l, r),
                (_, Some(r), _, Some(s)) => circle_circle(r, s),
                _ => poly_hits(&me, self.closed(i), &self.trace(*j), self.closed(*j)),
            };
            v.extend(hits.into_iter().filter(|p| self.near(*j, *p) < 1e-4 && self.near(i, *p) < 1e-4).map(|p| self.param(i, p)));
        }
        v.sort_by(f64::total_cmp);
        v.dedup_by(|a, b| (*a - *b).abs() < 1e-7);
        v
    }
    /// Lage eines Punkts auf der Kurve: 0 bis 1 vom Anfang zum Ende, bei Kreisen der Winkel in Umdrehungen.
    pub fn param(&self, i: Id, p: V2) -> f64 {
        match self.curves.get(&i).map(|c| &c.shape) {
            Some(Shape::Line { a, b }) => {
                let (a, b) = (self.pt(*a), self.pt(*b));
                let d = sub2(b, a);
                dot2(sub2(p, a), d) / dot2(d, d).max(1e-300)
            }
            Some(Shape::Circle { c, .. }) => (angle2(sub2(p, self.pt(*c))) / TAU).rem_euclid(1.0),
            Some(Shape::Arc { c, a, b }) => {
                let c = self.pt(*c);
                let [s, e, q] = [self.pt(*a), self.pt(*b), p].map(|p| angle2(sub2(p, c)));
                let w = sweep(s, e);
                let t = (q - s).rem_euclid(TAU);
                // Knapp vor dem Anfang heißt nicht kurz vor einer vollen Runde.
                if t > (w + TAU) / 2.0 { (t - TAU) / w } else { t / w }
            }
            _ => {
                let v = self.trace(i);
                let n = v.len().max(2) - 1;
                let k = (0..n).min_by(|a, b| seg_dist(v[*a], v[*a + 1], p).total_cmp(&seg_dist(v[*b], v[*b + 1], p))).unwrap_or(0);
                k as f64 / n as f64
            }
        }
    }
    pub fn at(&self, i: Id, t: f64) -> V2 {
        match self.curves.get(&i).map(|c| &c.shape) {
            Some(Shape::Line { a, b }) => lerp2(self.pt(*a), self.pt(*b), t),
            Some(Shape::Circle { c, r }) => polar(self.pt(*c), *r, t * TAU),
            Some(Shape::Arc { c, a, b }) => {
                let c = self.pt(*c);
                let (s, e) = (angle2(sub2(self.pt(*a), c)), angle2(sub2(self.pt(*b), c)));
                polar(c, dist2(c, self.pt(*a)), s + sweep(s, e) * t)
            }
            _ => self.trace(i).get((t * (self.trace(i).len().max(1) - 1) as f64) as usize).copied().unwrap_or_default(),
        }
    }
    /// Abstand eines Punkts von der Kurve.
    pub fn near(&self, i: Id, p: V2) -> f64 {
        match (self.line(i), self.round(i)) {
            (Some((a, b)), _) => seg_dist(a, b, p),
            (_, Some((c, r))) if !matches!(self.curves.get(&i).map(|c| &c.shape), Some(Shape::Fixed { .. })) => {
                let d = (dist2(c, p) - r).abs();
                match self.ends(i) {
                    Some(e) if !(0.0..=1.0).contains(&self.param(i, p)) => e.iter().map(|e| dist2(self.pt(*e), p)).fold(f64::INFINITY, f64::min),
                    _ => d,
                }
            }
            _ => {
                let loops = if matches!(self.curves.get(&i).map(|c| &c.shape), Some(Shape::Text { .. })) { self.text_loops(i) } else { vec![self.trace(i)] };
                let closed = self.closed(i) || loops.len() > 1;
                loops.iter().flat_map(|v| (0..if closed { v.len() } else { v.len().max(1) - 1 }).map(move |k| seg_dist(v[k], v[(k + 1) % v.len()], p))).fold(f64::INFINITY, f64::min)
            }
        }
    }
    /// Schneidet das Stück bei `p` bis zu den nächsten Kreuzungen weg.
    pub fn trim(&mut self, i: Id, p: V2) -> Result<(), Error> {
        let Some(c) = self.curves.get(&i).cloned() else { return Err(Error::Pick) };
        let cuts = self.cuts(i);
        let t = self.param(i, p);
        match c.shape {
            Shape::Line { a, b } | Shape::Arc { a, b, .. } => {
                let lo = cuts.iter().copied().rfind(|x| *x < t && *x > 1e-6);
                let hi = cuts.iter().copied().find(|x| *x > t && *x < 1.0 - 1e-6);
                let (pl, ph) = (lo.map(|t| self.at(i, t)), hi.map(|t| self.at(i, t)));
                match (pl, ph) {
                    (None, None) => self.delete(&[i]),
                    (Some(q), None) => self.reroute(i, b, q),
                    (None, Some(q)) => self.reroute(i, a, q),
                    (Some(l), Some(h)) => {
                        let (np, nq) = (self.point(l), self.point(h));
                        let (first, second) = match c.shape {
                            Shape::Arc { c, .. } => (Shape::Arc { c, a, b: np }, Shape::Arc { c, a: nq, b }),
                            _ => (Shape::Line { a, b: np }, Shape::Line { a: nq, b }),
                        };
                        let line = matches!(second, Shape::Line { .. });
                        if let Some(k) = self.curves.get_mut(&i) {
                            k.shape = first;
                        }
                        let j = self.add(second);
                        self.set_aux(&[j], c.aux);
                        // Maße an den alten Enden bleiben, die beiden Hälften bleiben auf einer Linie.
                        self.rules.retain(|_, r| !matches!(r, Rule::Middle(_, l) if *l == i) && !matches!(r, Rule::Equal(x, y) if line && (*x == i || *y == i)));
                        if line {
                            self.rule(Rule::Collinear(i, j));
                        }
                        self.stick(np, i);
                        self.stick(nq, i);
                    }
                }
            }
            Shape::Circle { c: m, .. } => {
                if cuts.len() < 2 {
                    self.delete(&[i]);
                    return Ok(());
                }
                let hi = cuts.iter().copied().find(|x| *x > t).unwrap_or(cuts[0]);
                let lo = cuts.iter().copied().rfind(|x| *x < t).unwrap_or(cuts[cuts.len() - 1]);
                let (h, l) = (self.at(i, hi), self.at(i, lo));
                let (a, b) = (self.point(h), self.point(l));
                if let Some(k) = self.curves.get_mut(&i) {
                    k.shape = Shape::Arc { c: m, a, b };
                }
                self.stick(a, i);
                self.stick(b, i);
            }
            _ => self.delete(&[i]),
        }
        self.tidy();
        Ok(())
    }
    /// Hält einen neuen Endpunkt auf der Kurve, die ihn erzeugt hat.
    pub(crate) fn stick(&mut self, p: Id, not: Id) {
        let q = self.pt(p);
        if let Some(j) = self.points.iter().find(|x| *x.0 != p && *x.0 != ORIGIN && dist2(*x.1, q) < 1e-6).map(|x| *x.0) {
            return self.weld(j, p);
        }
        let on = self.curves.keys().copied().find(|j| *j != not && (self.line(*j).is_some() || matches!(self.curves[j].shape, Shape::Circle { .. } | Shape::Arc { .. })) && !self.curve_points(*j).contains(&p) && self.near(*j, q) < 1e-5);
        if let Some(j) = on {
            self.rule(Rule::On(p, j));
        }
    }
    /// Setzt ein Ende der Kurve an eine neue Stelle, ohne den alten Punkt anderer Kurven mitzunehmen.
    fn reroute(&mut self, i: Id, old: Id, to: V2) {
        let new = self.point(to);
        if let Some(c) = self.curves.get_mut(&i) {
            match &mut c.shape {
                Shape::Line { a, b } | Shape::Arc { a, b, .. } => *if *a == old { a } else { b } = new,
                _ => {}
            }
        }
        if old != ORIGIN && !self.curves.keys().any(|c| self.curve_points(*c).contains(&old)) {
            self.points.remove(&old);
        }
        self.rules.retain(|_, r| !matches!(r, Rule::Middle(_, l) if *l == i));
        self.tidy();
        self.stick(new, i);
    }
    /// Verlängert das Ende nahe `p` bis zur nächsten Kurve.
    pub fn extend(&mut self, i: Id, p: V2) -> Result<(), Error> {
        let Some([a, b]) = self.ends(i) else { return Err(Error::Pick) };
        let end = self.param(i, p) > 0.5;
        let from = self.pt(if end { b } else { a });
        let mut best: Option<(f64, V2)> = None;
        for j in self.curves.keys().copied().filter(|j| *j != i) {
            let hits = match (self.line(i), self.round(i), self.line(j), self.round(j)) {
                (Some(l), _, Some(m), _) => line_line(l, m).into_iter().collect(),
                (Some(l), _, _, Some(r)) => line_circle(l, r),
                (_, Some(r), Some(l), _) => line_circle(l, r),
                (_, Some(r), _, Some(s)) => circle_circle(r, s),
                _ => vec![],
            };
            for q in hits {
                let t = self.param(i, q);
                let t = if self.line(i).is_none() && t < 0.0 && end { t + TAU / self.arc_sweep(i) } else { t };
                let d = if end { t - 1.0 } else { -t };
                if d > 1e-6 && self.near(j, q) < 1e-4 && best.is_none_or(|b| d < b.0) {
                    best = Some((d, q));
                }
            }
        }
        let Some((_, q)) = best else { return Err(Error::Nothing) };
        let _ = from;
        self.reroute(i, if end { b } else { a }, q);
        Ok(())
    }
    fn arc_sweep(&self, i: Id) -> f64 {
        match (self.ends(i), self.round(i)) {
            (Some([a, b]), Some((c, _))) => sweep(angle2(sub2(self.pt(a), c)), angle2(sub2(self.pt(b), c))),
            _ => TAU,
        }
    }
    /// Teilt eine Linie oder einen Bogen.
    pub fn split(&mut self, i: Id, p: V2) -> Result<Id, Error> {
        let t = self.param(i, p);
        if !(1e-6..1.0 - 1e-6).contains(&t) {
            return Err(Error::Pick);
        }
        let q = self.at(i, t);
        let Some(c) = self.curves.get(&i).cloned() else { return Err(Error::Pick) };
        let m = self.point(q);
        let (x, y) = match c.shape {
            Shape::Line { a, b } => (Shape::Line { a, b: m }, Shape::Line { a: m, b }),
            Shape::Arc { c, a, b } => (Shape::Arc { c, a, b: m }, Shape::Arc { c, a: m, b }),
            _ => return Err(Error::Pick),
        };
        if let Some(k) = self.curves.get_mut(&i) {
            k.shape = x;
        }
        let j = self.add(y);
        self.set_aux(&[j], c.aux);
        self.rules.retain(|_, r| !matches!(r, Rule::Middle(_, l) if *l == i));
        Ok(j)
    }
    /// Gemeinsame Ecke zweier Linien.
    pub fn corner(&self, l: Id, m: Id) -> Option<Id> {
        let (a, b) = (self.ends(l)?, self.ends(m)?);
        a.into_iter().find(|p| b.contains(p))
    }
    /// Rundet die Ecke zweier Linien ab oder schrägt sie ab.
    pub fn round_corner(&mut self, l: Id, m: Id, size: f64, chamfer: bool) -> Result<Id, Error> {
        let p = self.corner(l, m).ok_or(Error::Pick)?;
        let (Some([a, b]), Some([c, d])) = (self.ends(l), self.ends(m)) else { return Err(Error::Pick) };
        if self.line(l).is_none() || self.line(m).is_none() {
            return Err(Error::Pick);
        }
        let (u, v) = (self.pt(if a == p { b } else { a }), self.pt(if c == p { d } else { c }));
        let o = self.pt(p);
        let (du, dv) = (unit2(sub2(u, o)), unit2(sub2(v, o)));
        let half = dot2(du, dv).clamp(-1.0, 1.0).acos() / 2.0;
        let back = if chamfer { size } else { size / half.tan().max(1e-9) };
        if size <= 0.0 || back > dist2(u, o).min(dist2(v, o)) - 1e-6 || !(0.01..PI / 2.0 - 0.01).contains(&half) {
            return Err(Error::FilletSize);
        }
        let (pu, pv) = (add2(o, mul2(du, back)), add2(o, mul2(dv, back)));
        let (nu, nv) = (self.point(pu), self.point(pv));
        for (i, n) in [(l, nu), (m, nv)] {
            if let Some(Curve { shape: Shape::Line { a, b }, .. }) = self.curves.get_mut(&i) {
                *if *a == p { a } else { b } = n;
            }
        }
        // Hängen Maße an der Ecke, bleibt sie als Schnittpunkt der verlängerten Linien erhalten.
        if self.curves.keys().any(|c| self.curve_points(*c).contains(&p)) || self.rules.values().any(|r| r.uses().contains(&p)) {
            self.rule(Rule::On(p, l));
            self.rule(Rule::On(p, m));
        } else if p != ORIGIN {
            self.points.remove(&p);
        }
        self.tidy();
        if chamfer {
            return Ok(self.add(Shape::Line { a: nu, b: nv }));
        }
        let c = self.point(add2(o, mul2(unit2(add2(du, dv)), size / half.sin())));
        let ccw = cross2(sub2(pu, self.pt(c)), sub2(pv, self.pt(c))) > 0.0;
        let i = self.add(if ccw { Shape::Arc { c, a: nu, b: nv } } else { Shape::Arc { c, a: nv, b: nu } });
        self.rule(Rule::Tangent(l, i));
        self.rule(Rule::Tangent(m, i));
        self.dim(Gauge::Radius(i), size);
        Ok(i)
    }
    /// Kurven, die an ihren Enden aneinanderhängen.
    pub fn chain(&self, i: Id) -> Vec<Id> {
        let (mut v, mut k) = (vec![i], 0);
        while k < v.len() {
            if let Some(e) = self.ends(v[k]) {
                let aux = self.curves[&v[k]].aux;
                for j in self.curves.keys() {
                    if !v.contains(j) && self.curves[j].aux == aux && self.ends(*j).is_some_and(|f| f.iter().any(|p| e.contains(p))) {
                        v.push(*j);
                    }
                }
            }
            k += 1;
        }
        v
    }
    /// Kettet Kurven zu einem Weg: Kurve und ob sie rückwärts durchlaufen wird, dazu ob er sich schließt.
    pub fn path(&self, ids: &[Id]) -> Result<(Vec<(Id, bool)>, bool), Error> {
        if let [i] = ids {
            return Ok((vec![(*i, false)], self.closed(*i)));
        }
        let ends = |i: Id| self.ends(i).ok_or(Error::Pick);
        let count = |p: Id| ids.iter().filter(|i| self.ends(**i).is_some_and(|e| e.contains(&p))).count();
        let mut rest: Vec<Id> = ids.to_vec();
        // Bei einem offenen Weg an einem freien Ende beginnen.
        let start = (0..rest.len()).find_map(|k| self.ends(rest[k])?.iter().position(|p| count(*p) == 1).map(|e| (k, e == 1)));
        let (k, back) = start.unwrap_or((0, false));
        let first = *rest.get(k).ok_or(Error::Empty)?;
        rest.remove(k);
        let mut out = vec![(first, back)];
        let begin = ends(first)?[back as usize];
        let mut at = ends(first)?[!back as usize];
        while !rest.is_empty() {
            let k = rest.iter().position(|i| self.ends(*i).is_some_and(|e| e.contains(&at))).ok_or(Error::Pick)?;
            let i = rest.remove(k);
            let e = ends(i)?;
            let back = e[1] == at;
            at = e[!back as usize];
            out.push((i, back));
        }
        Ok((out, at == begin))
    }
    /// Parallele zu Linienzügen, Bögen und Kreisen. Positiv liegt rechts der Laufrichtung, bei geschlossenen Zügen außen.
    pub fn offset(&mut self, ids: &[Id], d: f64) -> Result<Vec<Id>, Error> {
        let (path, closed) = self.path(ids)?;
        if let [(i, _)] = path[..] {
            if let Some(Shape::Circle { c, r }) = self.curves.get(&i).map(|c| c.shape.clone()) {
                if r + d <= 1e-6 {
                    return Err(Error::Thickness);
                }
                return Ok(vec![self.add(Shape::Circle { c, r: r + d })]);
            }
        }
        // Umlaufsinn aus dem Linienzug, damit außen immer außen ist.
        let mut poly = vec![];
        for (i, back) in &path {
            let mut t = self.trace(*i);
            if *back {
                t.reverse();
            }
            poly.extend(t);
        }
        let d = if closed && crate::make::area2(&poly) < 0.0 { -d } else { d };
        enum Part {
            Line(V2, V2),
            Arc(Id, V2, f64, V2, V2, bool),
        }
        let mut parts = vec![];
        for (i, back) in &path {
            match self.curves.get(i).map(|c| c.shape.clone()) {
                Some(Shape::Line { a, b }) => {
                    let (p, q) = if *back { (self.pt(b), self.pt(a)) } else { (self.pt(a), self.pt(b)) };
                    let n = mul2(perp(unit2(sub2(q, p))), -d);
                    parts.push(Part::Line(add2(p, n), add2(q, n)));
                }
                Some(Shape::Arc { c, a, b }) => {
                    let (m, r) = (self.pt(c), dist2(self.pt(c), self.pt(a)));
                    let r2 = if *back { r - d } else { r + d };
                    if r2 <= 1e-6 {
                        return Err(Error::Thickness);
                    }
                    let f = |p: Id| add2(m, mul2(sub2(self.pt(p), m), r2 / r));
                    let (p, q) = if *back { (f(b), f(a)) } else { (f(a), f(b)) };
                    parts.push(Part::Arc(c, m, r2, p, q, *back));
                }
                _ => return Err(Error::Pick),
            }
        }
        let n = parts.len();
        let ends = |p: &Part| match p {
            Part::Line(a, b) | Part::Arc(_, _, _, a, b, _) => (*a, *b),
        };
        // Ecken: Schnitt der verschobenen Nachbarn.
        let mut joints: Vec<V2> = vec![];
        for k in 0..n {
            let j = (k + 1) % n;
            let (e, s) = (ends(&parts[k]).1, ends(&parts[j]).0);
            if k + 1 == n && !closed {
                joints.push(e);
                break;
            }
            let hits = match (&parts[k], &parts[j]) {
                _ if dist2(e, s) < 1e-7 => vec![e],
                (Part::Line(a, b), Part::Line(c, d)) => line_line((*a, *b), (*c, *d)).into_iter().collect(),
                (Part::Line(a, b), Part::Arc(_, m, r, ..)) | (Part::Arc(_, m, r, ..), Part::Line(a, b)) => line_circle((*a, *b), (*m, *r)),
                (Part::Arc(_, m, r, ..), Part::Arc(_, o, q, ..)) => circle_circle((*m, *r), (*o, *q)),
            };
            joints.push(hits.into_iter().min_by(|x, y| (dist2(*x, e) + dist2(*x, s)).total_cmp(&(dist2(*y, e) + dist2(*y, s)))).ok_or(Error::Thickness)?);
        }
        let first = if closed { joints[n - 1] } else { ends(&parts[0]).0 };
        let mut pts: Vec<V2> = vec![first];
        pts.extend(&joints);
        for (k, p) in parts.iter().enumerate() {
            if let Part::Line(a, b) = p {
                if dot2(sub2(*b, *a), sub2(pts[k + 1], pts[k])) <= 0.0 {
                    return Err(Error::Thickness);
                }
            }
        }
        let mut id: Vec<Id> = joints.iter().map(|p| self.point(*p)).collect();
        let start = if closed { id[n - 1] } else { self.point(first) };
        id.insert(0, start);
        Ok(parts
            .iter()
            .enumerate()
            .map(|(k, p)| match p {
                Part::Line(..) => {
                    let l = self.add(Shape::Line { a: id[k], b: id[k + 1] });
                    self.rule(Rule::Parallel(path[k].0, l));
                    l
                }
                Part::Arc(c, _, _, _, _, back) => self.add(if *back { Shape::Arc { c: *c, a: id[k + 1], b: id[k] } } else { Shape::Arc { c: *c, a: id[k], b: id[k + 1] } }),
            })
            .collect())
    }
    /// Kopiert Kurven mit einer Abbildung. Regeln innerhalb der Auswahl gelten auch für die Kopie, Maße nicht.
    pub fn copy(&mut self, ids: &[Id], f: &dyn Fn(V2) -> V2) -> Vec<Id> {
        let flips = cross2(sub2(f([1.0, 0.0]), f([0.0; 2])), sub2(f([0.0, 1.0]), f([0.0; 2]))) < 0.0;
        let k = dist2(f([1.0, 0.0]), f([0.0; 2]));
        let turn = angle2(sub2(f([1.0, 0.0]), f([0.0; 2])));
        let mut map: BTreeMap<Id, Id> = BTreeMap::new();
        let mut pts: Vec<Id> = ids.iter().flat_map(|i| self.curve_points(*i)).chain(ids.iter().copied().filter(|i| self.points.contains_key(i))).collect();
        pts.sort_unstable();
        pts.dedup();
        for p in pts {
            let q = f(self.pt(p));
            // Punkte, die liegen bleiben, werden geteilt.
            let n = if dist2(q, self.pt(p)) < 1e-9 { p } else { self.point(q) };
            map.insert(p, n);
        }
        let g = |i: &Id| map.get(i).copied().unwrap_or(*i);
        let mut out = vec![];
        let mut curves: BTreeMap<Id, Id> = BTreeMap::new();
        for i in ids {
            let Some(c) = self.curves.get(i).cloned() else { continue };
            let shape = match &c.shape {
                Shape::Line { a, b } => Shape::Line { a: g(a), b: g(b) },
                Shape::Circle { c, r } => Shape::Circle { c: g(c), r: r * k },
                Shape::Arc { c, a, b } if flips => Shape::Arc { c: g(c), a: g(b), b: g(a) },
                Shape::Arc { c, a, b } => Shape::Arc { c: g(c), a: g(a), b: g(b) },
                Shape::Ellipse { c, a, r } => Shape::Ellipse { c: g(c), a: g(a), r: r * k },
                Shape::Spline { p, closed, flow } => Shape::Spline { p: p.iter().map(g).collect(), closed: *closed, flow: *flow },
                Shape::Conic { a, b, k, rho } => Shape::Conic { a: g(a), b: g(b), k: g(k), rho: *rho },
                Shape::Text { at, text, font, size, bold, italic, angle } => {
                    Shape::Text { at: g(at), text: text.clone(), font: font.clone(), size: size * k, bold: *bold, italic: *italic, angle: angle + turn.to_degrees() }
                }
                Shape::Fixed { p, closed, arc, .. } => Shape::Fixed { p: p.iter().map(|p| f(*p)).collect(), closed: *closed, arc: arc.map(|(c, r)| (f(c), r * k)), link: None },
            };
            let n = self.add(shape);
            self.set_aux(&[n], c.aux);
            curves.insert(*i, n);
            out.push(n);
        }
        // Beim reinen Verschieben bleiben auch Waagerechte und Senkrechte, was sie sind.
        let still = !flips && turn.abs() < 1e-9 && (k - 1.0).abs() < 1e-9;
        let keep: Vec<Rule> = self.rules.values().filter(|r| still && matches!(r, Rule::Horizontal(_) | Rule::Vertical(_)) || matches!(r, Rule::Straight(..) | Rule::Tangent(..) | Rule::Equal(..) | Rule::Parallel(..) | Rule::Perpendicular(..) | Rule::Middle(..) | Rule::On(..) | Rule::Concentric(..))).cloned().collect();
        for mut r in keep {
            let u = r.uses();
            let known = |i: &Id| curves.contains_key(i) || map.contains_key(i);
            if u.iter().all(known) && u.iter().any(|i| curves.contains_key(i)) {
                let to: Vec<Id> = u.iter().map(|i| *curves.get(i).unwrap_or(&g(i))).collect();
                // Erst auf unbenutzte Nummern, damit sich Tausch und Ziel nicht überschneiden.
                u.iter().enumerate().for_each(|(k, i)| r.swap(*i, u32::MAX - k as u32));
                to.iter().enumerate().for_each(|(k, i)| r.swap(u32::MAX - k as u32, *i));
                self.rule(r);
            }
        }
        out
    }
    /// Spiegelt Kurven an einer Geraden; Linienenden bleiben symmetrisch.
    pub fn mirror(&mut self, ids: &[Id], axis: Id) -> Result<Vec<Id>, Error> {
        let (a, b) = self.line(axis).ok_or(Error::Pick)?;
        let d = unit2(sub2(b, a));
        let f = move |p: V2| {
            let v = sub2(p, a);
            add2(a, sub2(mul2(d, 2.0 * dot2(v, d)), v))
        };
        let before: Vec<Id> = ids.iter().flat_map(|i| self.curve_points(*i)).collect();
        let out = self.copy(ids, &f);
        let mut done = vec![];
        for (i, n) in ids.iter().zip(&out) {
            for (p, q) in self.curve_points(*i).into_iter().zip(self.curve_points(*n)) {
                // Beim Bogen tauschen Anfang und Ende.
                let q = if dist2(f(self.pt(p)), self.pt(q)) < 1e-6 { q } else { *self.curve_points(*n).iter().find(|q| dist2(f(self.pt(p)), self.pt(**q)) < 1e-6).unwrap_or(&q) };
                if p != q && !done.contains(&p) && before.contains(&p) {
                    done.push(p);
                    self.rule(Rule::Symmetric(p, q, axis));
                }
            }
            if matches!(self.curves[i].shape, Shape::Circle { .. }) {
                self.rule(Rule::Equal(*i, *n));
            }
        }
        // Doppelt festgelegte Regeln stören den Löser nicht, werden aber nicht gebraucht.
        self.rules.retain(|_, r| !matches!(r, Rule::Tangent(a, b) | Rule::Parallel(a, b) | Rule::Perpendicular(a, b) if out.contains(a) && out.contains(b)));
        Ok(out)
    }
    /// Verschiebt Punkte und Kurven um eine Strecke, ohne zu lösen.
    pub fn shift(&mut self, ids: &[Id], d: V2) {
        let mut p: Vec<Id> = ids.iter().flat_map(|i| self.curve_points(*i)).chain(ids.iter().copied()).filter(|i| *i != ORIGIN).collect();
        p.sort_unstable();
        p.dedup();
        for i in p {
            if let Some(q) = self.points.get_mut(&i) {
                *q = add2(*q, d);
            }
        }
        for i in ids {
            if let Some(Curve { shape: Shape::Fixed { p, arc, link, .. }, .. }) = self.curves.get_mut(i) {
                p.iter_mut().for_each(|p| *p = add2(*p, d));
                if let Some(a) = arc {
                    a.0 = add2(a.0, d);
                }
                *link = None;
            }
        }
    }

    /// Gemessener Wert eines Maßes.
    pub fn measure(&self, g: &Gauge) -> f64 {
        match *g {
            Gauge::Dist(a, b) => dist2(self.pt(a), self.pt(b)),
            Gauge::DistX(a, b) => (self.pt(a)[0] - self.pt(b)[0]).abs(),
            Gauge::DistY(a, b) => (self.pt(a)[1] - self.pt(b)[1]).abs(),
            Gauge::ToLine(p, l) => self.line(l).map_or(0.0, |(a, b)| cross2(unit2(sub2(b, a)), sub2(self.pt(p), a)).abs()),
            Gauge::Radius(c) => self.round(c).map_or(0.0, |c| c.1),
            Gauge::Diameter(c) => self.round(c).map_or(0.0, |c| c.1 * 2.0),
            Gauge::Angle(l, m, flip) => match (self.line(l), self.line(m)) {
                (Some(l), Some(m)) => {
                    let (u, v) = (unit2(sub2(l.1, l.0)), unit2(sub2(m.1, m.0)));
                    let v = if flip { mul2(v, -1.0) } else { v };
                    cross2(u, v).abs().atan2(dot2(u, v)).to_degrees()
                }
                _ => 0.0,
            },
        }
    }
    /// Üblicher Platz einer Maßzahl.
    pub fn label_spot(&self, g: &Gauge) -> V2 {
        let size = Bounds::of(self.points.values().map(|p| [p[0], p[1], 0.0])).size();
        let gap = (size[0].max(size[1]) * 0.08).clamp(2.0, 40.0);
        match *g {
            Gauge::Dist(a, b) => {
                let (p, q) = (self.pt(a), self.pt(b));
                add2(lerp2(p, q, 0.5), mul2(perp(unit2(sub2(q, p))), -gap))
            }
            Gauge::DistX(a, b) => [(self.pt(a)[0] + self.pt(b)[0]) / 2.0, self.pt(a)[1].min(self.pt(b)[1]) - gap],
            Gauge::DistY(a, b) => [self.pt(a)[0].max(self.pt(b)[0]) + gap, (self.pt(a)[1] + self.pt(b)[1]) / 2.0],
            Gauge::ToLine(p, l) => self.line(l).map_or([0.0; 2], |(a, b)| {
                let d = unit2(sub2(b, a));
                add2(lerp2(self.pt(p), add2(a, mul2(d, dot2(sub2(self.pt(p), a), d))), 0.5), mul2(d, gap))
            }),
            Gauge::Radius(c) | Gauge::Diameter(c) => self.round(c).map_or([0.0; 2], |(m, r)| polar(m, r + gap, 0.7)),
            Gauge::Angle(l, m, _) => match (self.line(l), self.line(m)) {
                (Some(l), Some(m)) => {
                    let o = line_line(l, m).unwrap_or(l.0);
                    let far = |s: (V2, V2)| if dist2(s.0, o) > dist2(s.1, o) { s.0 } else { s.1 };
                    let d = add2(unit2(sub2(far(l), o)), unit2(sub2(far(m), o)));
                    add2(o, mul2(unit2(d), gap * 2.0))
                }
                _ => [0.0; 2],
            },
        }
    }
}

pub fn turn2(p: V2, a: f64) -> V2 {
    let (s, c) = a.sin_cos();
    [p[0] * c - p[1] * s, p[0] * s + p[1] * c]
}
pub fn seg_dist(a: V2, b: V2, p: V2) -> f64 {
    let d = sub2(b, a);
    let l = dot2(d, d);
    let t = if l > 0.0 { (dot2(sub2(p, a), d) / l).clamp(0.0, 1.0) } else { 0.0 };
    dist2(add2(a, mul2(d, t)), p)
}
/// Bogen gegen den Uhrzeigersinn; Teilung wie beim vollen Kreis, die Enden genau.
pub fn arc_pts(c: V2, a: V2, b: V2) -> Vec<V2> {
    let r = dist2(c, a);
    let (s, e) = (angle2(sub2(a, c)), angle2(sub2(b, c)));
    let w = sweep(s, e);
    let n = ((segments(r) as f64 * w / TAU).ceil() as usize).max(3);
    let mut v: Vec<V2> = (0..=n).map(|i| polar(c, r, s + w * i as f64 / n as f64)).collect();
    v[0] = a;
    v[n] = b;
    v
}
pub fn circle3(a: V2, b: V2, c: V2) -> Option<(V2, f64)> {
    let (u, v) = (sub2(b, a), sub2(c, a));
    let d = 2.0 * cross2(u, v);
    if d.abs() < 1e-9 * (len2(u) * len2(v)).max(1e-9) {
        return None;
    }
    let (p, q) = (dot2(u, u), dot2(v, v));
    let o = [(v[1] * p - u[1] * q) / d, (u[0] * q - v[0] * p) / d];
    Some((add2(a, o), len2(o)))
}
/// Zentripetale Kurve durch alle Punkte, ohne Schleifen bei ungleichen Abständen.
pub fn spline(p: &[V2], closed: bool) -> Vec<V2> {
    let n = p.len();
    if n < 3 {
        return p.to_vec();
    }
    let g = |i: isize| -> V2 {
        if closed {
            return p[i.rem_euclid(n as isize) as usize];
        }
        if i < 0 {
            sub2(mul2(p[0], 2.0), p[1])
        } else if i >= n as isize {
            sub2(mul2(p[n - 1], 2.0), p[n - 2])
        } else {
            p[i as usize]
        }
    };
    let steps = 24;
    let mut out = vec![];
    for i in 0..if closed { n } else { n - 1 } as isize {
        let q = [g(i - 1), g(i), g(i + 1), g(i + 2)];
        let k = |a: V2, b: V2| dist2(a, b).sqrt().max(1e-6);
        let t = [0.0, k(q[0], q[1]), k(q[0], q[1]) + k(q[1], q[2]), k(q[0], q[1]) + k(q[1], q[2]) + k(q[2], q[3])];
        for s in 0..steps {
            let x = t[1] + (t[2] - t[1]) * s as f64 / steps as f64;
            let m = |a: V2, b: V2, u: f64, v: f64| lerp2(a, b, (x - u) / (v - u));
            let (a1, a2, a3) = (m(q[0], q[1], t[0], t[1]), m(q[1], q[2], t[1], t[2]), m(q[2], q[3], t[2], t[3]));
            let (b1, b2) = (m(a1, a2, t[0], t[2]), m(a2, a3, t[1], t[3]));
            out.push(m(b1, b2, t[1], t[2]));
        }
    }
    if !closed {
        out.push(p[n - 1]);
    }
    out
}
/// Schnittpunkt zweier Geraden, auch außerhalb der Strecken.
pub fn line_line((a, b): (V2, V2), (c, d): (V2, V2)) -> Option<V2> {
    let (u, v) = (sub2(b, a), sub2(d, c));
    let k = cross2(u, v);
    (k.abs() > 1e-10 * len2(u) * len2(v)).then(|| add2(a, mul2(u, cross2(sub2(c, a), v) / k)))
}
pub fn line_circle((a, b): (V2, V2), (c, r): (V2, f64)) -> Vec<V2> {
    let d = unit2(sub2(b, a));
    let m = add2(a, mul2(d, dot2(sub2(c, a), d)));
    let h = r * r - dot2(sub2(m, c), sub2(m, c));
    // Berührung zählt als ein Punkt, auch wenn sie durch Rundung knapp verfehlt wird.
    if h.abs() < 1e-6 * r.max(1e-3) {
        vec![m]
    } else if h < 0.0 {
        vec![]
    } else {
        vec![add2(m, mul2(d, h.sqrt())), sub2(m, mul2(d, h.sqrt()))]
    }
}
pub fn circle_circle((a, r): (V2, f64), (b, s): (V2, f64)) -> Vec<V2> {
    let d = dist2(a, b);
    if d < 1e-9 {
        return vec![];
    }
    let u = mul2(sub2(b, a), 1.0 / d);
    let x = (d * d + r * r - s * s) / (2.0 * d);
    let h = r * r - x * x;
    let m = add2(a, mul2(u, x));
    if h.abs() < 1e-6 * r.max(1e-3) {
        vec![m]
    } else if h < 0.0 {
        vec![]
    } else {
        vec![add2(m, mul2(perp(u), h.sqrt())), sub2(m, mul2(perp(u), h.sqrt()))]
    }
}
/// Schnittpunkte zweier Linienzüge.
pub fn poly_hits(a: &[V2], ca: bool, b: &[V2], cb: bool) -> Vec<V2> {
    let segs = |v: &[V2], c: bool| (0..if c { v.len() } else { v.len().max(1) - 1 }).map(|i| (v[i], v[(i + 1) % v.len()])).collect::<Vec<_>>();
    let (a, b) = (segs(a, ca), segs(b, cb));
    let mut out = vec![];
    for s in &a {
        let (x0, x1, y0, y1) = (s.0[0].min(s.1[0]) - 1e-6, s.0[0].max(s.1[0]) + 1e-6, s.0[1].min(s.1[1]) - 1e-6, s.0[1].max(s.1[1]) + 1e-6);
        for t in &b {
            if t.0[0].max(t.1[0]) < x0 || t.0[0].min(t.1[0]) > x1 || t.0[1].max(t.1[1]) < y0 || t.0[1].min(t.1[1]) > y1 {
                continue;
            }
            if let Some(p) = line_line(*s, *t) {
                if seg_dist(s.0, s.1, p) < 1e-7 && seg_dist(t.0, t.1, p) < 1e-7 {
                    out.push(p);
                }
            }
            // Endpunkte, die auf der anderen Strecke liegen, auch bei parallelen Strecken.
            out.extend([s.0, s.1].into_iter().filter(|p| seg_dist(t.0, t.1, *p) < 1e-7));
            out.extend([t.0, t.1].into_iter().filter(|p| seg_dist(s.0, s.1, *p) < 1e-7));
        }
    }
    out
}

/// Umrisse eines Textes; `size` ist die Schriftgröße in Millimetern, die Grundlinie beginnt im Ursprung.
pub fn text_outline(text: &str, font: &str, bold: bool, italic: bool, size: f64) -> Vec<Vec<V2>> {
    use pixelflop_core::shape::{SubPath, subpaths};
    use pixelflop_core::text::{TextSpec, default_family, outlines};
    const PX: f32 = 200.0;
    let spec = TextSpec { text: text.into(), family: if font.is_empty() { default_family() } else { font.into() }, size: PX, bold, italic, ..Default::default() };
    let k = size / PX as f64;
    let mut out = vec![];
    for (_, path) in outlines(&spec) {
        for SubPath { anchors, .. } in subpaths(&path) {
            let n = anchors.len();
            let mut l: Vec<V2> = vec![];
            for i in 0..n {
                let (a, b) = (&anchors[i], &anchors[(i + 1) % n]);
                let q = [a.p, a.hout, b.hin, b.p].map(|p| [p[0] as f64 * k, -p[1] as f64 * k]);
                let bend = seg_dist(q[0], q[3], q[1]).max(seg_dist(q[0], q[3], q[2]));
                let steps = if bend < 1e-4 { 1 } else { ((bend / 0.01).sqrt().ceil() as usize).clamp(3, 16) };
                for s in 0..steps {
                    let t = s as f64 / steps as f64;
                    let u = 1.0 - t;
                    let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
                    l.push((0..4).fold([0.0; 2], |s, i| add2(s, mul2(q[i], w[i]))));
                }
            }
            l.dedup_by(|a, b| dist2(*a, *b) < 1e-6);
            while l.len() > 1 && dist2(l[0], l[l.len() - 1]) < 1e-6 {
                l.pop();
            }
            if l.len() > 2 {
                out.push(l);
            }
        }
    }
    out
}
