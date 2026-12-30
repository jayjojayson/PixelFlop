//! Maße, die beim Skizzieren an Linien, Bögen und Ecken stehen, ohne als Bemaßung zu zählen.

use crate::Error;
use crate::expr::{Num, Vars};
use crate::math::*;
use crate::sketch::{AXIS_X, AXIS_Y, Gauge, Id, Rule, Shape, Sketch};
use std::collections::BTreeMap;

/// Vorläufer in einer Gruppe verbundener Nummern.
fn root(up: &BTreeMap<Id, Id>, mut i: Id) -> Id {
    while let Some(p) = up.get(&i).filter(|p| **p != i) {
        i = *p;
    }
    i
}
fn join(up: &mut BTreeMap<Id, Id>, a: Id, b: Id) {
    let (a, b) = (root(up, a), root(up, b));
    if a != b {
        up.insert(a, b);
    }
}
/// Messen beide dasselbe?
fn same(a: &Gauge, b: &Gauge) -> bool {
    use Gauge::*;
    match (*a, *b) {
        (Dist(a, b), Dist(c, d)) => (a, b) == (c, d) || (a, b) == (d, c),
        (Angle(a, b, f), Angle(c, d, g)) => f == g && ((a, b) == (c, d) || (a, b) == (d, c)),
        (Radius(a) | Diameter(a), Radius(b) | Diameter(b)) => a == b,
        (a, b) => a == b,
    }
}
fn angular(g: &Gauge) -> bool {
    matches!(g, Gauge::Angle(..))
}

impl Sketch {
    /// Länge jeder Geraden, Durchmesser jedes Kreises und Radius jedes Bogens.
    pub fn lengths(&self) -> Vec<(Id, Gauge)> {
        self.curves
            .iter()
            .filter_map(|(i, c)| {
                Some((*i, match c.shape {
                    Shape::Line { a, b } => Gauge::Dist(a, b),
                    Shape::Circle { .. } => Gauge::Diameter(*i),
                    Shape::Arc { .. } => Gauge::Radius(*i),
                    _ => return None,
                }))
            })
            .collect()
    }
    /// Winkel an den Ecken, an denen genau zwei Geraden zusammentreffen, mit ihrem Eckpunkt.
    /// Ecken, deren Winkel schon aus Bedingungen folgt, fehlen.
    pub fn corners(&self) -> Vec<(Id, Gauge)> {
        let mut at: BTreeMap<Id, Vec<(Id, bool)>> = BTreeMap::new();
        for (i, c) in &self.curves {
            if let Shape::Line { a, b } = c.shape {
                at.entry(a).or_default().push((*i, true));
                at.entry(b).or_default().push((*i, false));
            }
        }
        // Geraden, deren Richtungen aneinander hängen.
        let mut up = BTreeMap::new();
        for r in self.rules.values() {
            match *r {
                Rule::Horizontal(a) | Rule::Vertical(a) => join(&mut up, a, AXIS_X),
                Rule::Parallel(a, b) | Rule::Perpendicular(a, b) | Rule::Collinear(a, b) => {
                    let f = |i| if i == AXIS_Y { AXIS_X } else { i };
                    join(&mut up, f(a), f(b));
                }
                _ => {}
            }
        }
        let twin = |a: Id, b: Id| self.rules.values().any(|r| matches!(*r, Rule::Equal(x, y) if (x, y) == (a, b) || (x, y) == (b, a)));
        at.into_iter()
            .filter_map(|(p, v)| {
                let [(l, a), (m, b)] = v[..] else { return None };
                let g = Gauge::Angle(l, m, a != b);
                let w = self.measure(&g);
                (l != m && root(&up, l) != root(&up, m) && !twin(l, m) && w > 0.05 && w < 179.95).then_some((p, g))
            })
            .collect()
    }
    /// Regel, die genau dieses Maß festlegt oder anzeigt.
    pub fn sized(&self, g: &Gauge) -> Option<Id> {
        self.rules.iter().find(|r| matches!(r.1, Rule::Dim { gauge, .. } if same(gauge, g))).map(|r| *r.0)
    }
    /// Löst mit neuen Regeln, hält dabei aber den zuerst gezeichneten Teil fest, damit sich nur das Ende bewegt.
    fn settle(&mut self, g: &Gauge, v: &Vars) -> Result<(), Error> {
        let mut hold = match *g {
            Gauge::Dist(a, b) | Gauge::DistX(a, b) | Gauge::DistY(a, b) => vec![a.min(b)],
            Gauge::Radius(c) | Gauge::Diameter(c) => self.curve_points(c).first().copied().into_iter().collect(),
            Gauge::Angle(a, b, _) => self.curve_points(if a.min(b) > AXIS_Y { a.min(b) } else { a.max(b) }),
            Gauge::ToLine(..) => vec![],
        };
        if let Gauge::Angle(a, b, _) = *g {
            if a.min(b) <= AXIS_Y {
                hold.truncate(1);
            }
        }
        let mut s = self.clone();
        let tmp: Vec<Id> = hold.into_iter().map(|p| s.rule(Rule::Fix(p, self.pt(p)))).collect();
        if s.solve(v).is_ok() {
            tmp.iter().for_each(|i| _ = s.rules.remove(i));
            s.next = self.next;
            *self = s;
            return Ok(());
        }
        self.solve(v)
    }
    /// Gibt einem Maß einen neuen Wert. Ohne eigene Bemaßung entsteht ein stilles Maß, das nur in der Skizze steht.
    pub fn resize(&mut self, g: Gauge, value: Num, v: &Vars) -> Result<(), Error> {
        let mut value = value;
        let x = value.get(v)?;
        if !x.is_finite() || x <= 0.0 {
            return Err(Error::Size);
        }
        if angular(&g) {
            let w = x.rem_euclid(360.0);
            let w = if w > 180.0 { 360.0 - w } else { w };
            if !(0.01..=179.99).contains(&w) {
                return Err(Error::Size);
            }
            if w != x {
                value = w.into();
            }
        }
        if !self.fits(&Rule::dim(g, value.clone(), [0.0; 2])) {
            return Err(Error::Pick);
        }
        let set = |s: &mut Sketch, i: Id, to: Num| {
            if let Some(Rule::Dim { value, gauge, .. }) = s.rules.get_mut(&i) {
                // Radius und Durchmesser desselben Kreises.
                *value = match (*gauge, g) {
                    (Gauge::Radius(_), Gauge::Diameter(_)) => Num(format!("({}) / 2", to.0)),
                    (Gauge::Diameter(_), Gauge::Radius(_)) => Num(format!("({}) * 2", to.0)),
                    _ => to,
                };
            }
        };
        if let Some(i) = self.sized(&g).filter(|i| matches!(self.rules[i], Rule::Dim { driven: false, .. })) {
            let mut s = self.clone();
            set(&mut s, i, value);
            s.settle(&g, v)?;
            *self = s;
            return Ok(());
        }
        let quiet = Rule::quiet(g, value.clone(), self.label_spot(&g));
        let before = self.rank(v);
        let mut s = self.clone();
        s.rule(quiet.clone());
        let r = s.settle(&g, v);
        if r.is_ok() && s.rank(v) > before {
            *self = s;
            return Ok(());
        }
        // Ein anderes Maß legt die Stelle schon fest: Stille Maße weichen, gleich große Bemaßungen ziehen mit.
        let now = self.measure(&g);
        let dims: Vec<(Id, bool)> = self.rules.iter().filter_map(|(i, r)| match r {
            Rule::Dim { gauge, driven: false, quiet, .. } if angular(gauge) == angular(&g) && (*quiet || (self.measure(gauge) - now).abs() < 1e-6) => Some((*i, *quiet)),
            _ => None,
        }).collect();
        for hidden in [false, true] {
            for (i, _) in dims.iter().filter(|d| d.1 == hidden) {
                let mut s = self.clone();
                if hidden {
                    s.rules.remove(i);
                    s.rule(quiet.clone());
                } else {
                    set(&mut s, *i, value.clone());
                }
                if s.settle(&g, v).is_ok() && (s.measure(&g) - value.get(v)?).abs() < 1e-5 && s.rank(v) >= before {
                    *self = s;
                    return Ok(());
                }
            }
        }
        Err(r.err().unwrap_or(Error::Redundant))
    }
    /// Nimmt ein stilles Maß wieder weg; die Form bleibt.
    pub fn loosen(&mut self, g: &Gauge) -> bool {
        let i = self.rules.iter().find(|r| matches!(r.1, Rule::Dim { gauge, quiet: true, .. } if same(gauge, g))).map(|r| *r.0);
        i.is_some_and(|i| self.rules.remove(&i).is_some())
    }
    /// Maß an einer anderen Kurve derselben Gruppe, das auch dieses festlegt.
    pub fn sized_twin(&self, g: &Gauge) -> Option<Id> {
        let of = |i: Id| self.twins(i).into_iter().filter_map(|j| self.lengths().into_iter().find(|l| l.0 == j)).find_map(|l| self.sized(&l.1));
        match *g {
            Gauge::Radius(i) | Gauge::Diameter(i) => of(i),
            Gauge::Dist(..) => self.lengths().into_iter().find(|l| same(&l.1, g)).and_then(|l| of(l.0)),
            _ => None,
        }
    }
    /// Alle Kurven, die über „Gleich groß“ an einer hängen, sie selbst eingeschlossen.
    pub fn twins(&self, i: Id) -> Vec<Id> {
        let mut up = BTreeMap::new();
        for r in self.rules.values() {
            if let Rule::Equal(a, b) = *r {
                join(&mut up, a, b);
            }
        }
        let o = root(&up, i);
        self.curves.keys().copied().filter(|j| root(&up, *j) == o).collect()
    }
    /// Macht Kurven zu einer Gruppe: Ein neues Maß an einer gilt für alle. Eigene Maße der übrigen weichen dem der ersten.
    pub fn tie(&mut self, ids: &[Id]) {
        let Some((first, rest)) = ids.split_first() else { return };
        for i in rest {
            if !self.fits(&Rule::Equal(*first, *i)) {
                continue;
            }
            let own = self.lengths().into_iter().find(|l| l.0 == *i).and_then(|l| self.sized(&l.1));
            if let Some(r) = own {
                self.rules.remove(&r);
            }
            self.rule(Rule::Equal(*first, *i));
        }
    }
    /// Löst Kurven aus ihren Gruppen; der Rest bleibt gleich groß und behält sein Maß.
    pub fn part(&mut self, ids: &[Id]) {
        for i in ids {
            let rest: Vec<Id> = self.twins(*i).into_iter().filter(|j| j != i).collect();
            if rest.is_empty() {
                continue;
            }
            let gauge = |s: &Sketch, i: Id| s.lengths().into_iter().find(|l| l.0 == i).map(|l| l.1);
            let own = gauge(self, *i).and_then(|g| self.sized(&g)).and_then(|r| self.rules.get(&r).cloned());
            self.rules.retain(|_, r| !matches!(r, Rule::Equal(a, b) if a == i || b == i));
            for w in rest.windows(2) {
                if !self.twins(w[0]).contains(&w[1]) {
                    self.rule(Rule::Equal(w[0], w[1]));
                }
            }
            let bare = rest.iter().all(|j| gauge(self, *j).is_none_or(|g| self.sized(&g).is_none()));
            if let (Some(Rule::Dim { gauge: old, value, driven: false, .. }), true, Some(g)) = (own, bare, gauge(self, rest[0])) {
                // Radius und Durchmesser zählen verschieden.
                let value = match (old, g) {
                    (Gauge::Radius(_), Gauge::Diameter(_)) => Num(format!("({}) * 2", value.0)),
                    (Gauge::Diameter(_), Gauge::Radius(_)) => Num(format!("({}) / 2", value.0)),
                    _ => value,
                };
                self.rule(Rule::quiet(g, value, self.label_spot(&g)));
            }
        }
    }
    /// Mitte des zusammenhängenden Zugs, zu dem jede Kurve gehört.
    pub fn hubs(&self) -> BTreeMap<Id, V2> {
        let mut up = BTreeMap::new();
        for i in self.curves.keys() {
            for w in self.curve_points(*i).windows(2) {
                join(&mut up, w[0], w[1]);
            }
        }
        let mut sum: BTreeMap<Id, (V2, f64)> = BTreeMap::new();
        for (i, p) in &self.points {
            let s = sum.entry(root(&up, *i)).or_default();
            *s = (add2(s.0, *p), s.1 + 1.0);
        }
        self.curves.keys().filter_map(|i| Some((*i, sum.get(&root(&up, *self.curve_points(*i).first()?)).map(|s| mul2(s.0, 1.0 / s.1))?))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-5, "{a} statt {b}");
    }
    #[test]
    fn a_square_becomes_a_rectangle() {
        let v = Vars::default();
        let mut s = Sketch::default();
        let r = s.add_rect([0.0, 0.0], [20.0, 20.0]);
        let g: Vec<Gauge> = s.lengths().into_iter().map(|x| x.1).collect();
        assert_eq!(g.len(), 4);
        assert!(s.corners().is_empty(), "rechte Winkel folgen aus den Bedingungen");
        s.resize(g[0], "50".into(), &v).unwrap();
        near(s.measure(&g[0]), 50.0);
        near(s.measure(&g[1]), 20.0);
        assert!(dist2(s.pt(s.ends(r[0]).unwrap()[0]), [0.0, 0.0]) < 1e-9, "der Anfang bleibt stehen");
        // Die gegenüberliegende Seite ersetzt das stille Maß, statt zu widersprechen.
        s.resize(g[2], "30".into(), &v).unwrap();
        near(s.measure(&g[0]), 30.0);
        assert_eq!(s.rules.values().filter(|r| matches!(r, Rule::Dim { .. })).count(), 1);
        s.resize(g[1], "7,5".into(), &v).unwrap();
        near(s.measure(&g[3]), 7.5);
        assert!(s.loosen(&g[1]) && !s.loosen(&g[1]));
        assert_eq!(s.resize(g[1], "0".into(), &v), Err(Error::Size));
    }
    #[test]
    fn a_tied_group_changes_together_until_one_leaves() {
        let v = Vars::default();
        let mut s = Sketch::default();
        let c: Vec<Id> = [[0.0, 0.0], [40.0, 0.0], [40.0, 30.0], [0.0, 30.0]].into_iter().map(|p| s.add_circle(p, 3.0)).collect();
        s.resize(Gauge::Diameter(c[2]), "6".into(), &v).unwrap();
        s.tie(&c);
        s.solve(&v).unwrap();
        assert_eq!(s.twins(c[3]).len(), 4);
        for (i, d) in [(0, 8.0), (3, 11.0), (1, 5.0)] {
            s.resize(Gauge::Diameter(c[i]), d.into(), &v).unwrap();
            c.iter().for_each(|c| near(s.measure(&Gauge::Diameter(*c)), d));
        }
        s.resize(Gauge::Radius(c[2]), "3".into(), &v).unwrap();
        near(s.measure(&Gauge::Diameter(c[0])), 6.0);
        // Der erste geht, die anderen bleiben zusammen.
        s.part(&[c[0]]);
        s.solve(&v).unwrap();
        assert_eq!((s.twins(c[0]).len(), s.twins(c[1]).len()), (1, 3));
        s.resize(Gauge::Diameter(c[0]), "20".into(), &v).unwrap();
        near(s.measure(&Gauge::Diameter(c[1])), 6.0);
        s.resize(Gauge::Diameter(c[3]), "9".into(), &v).unwrap();
        near(s.measure(&Gauge::Diameter(c[2])), 9.0);
        near(s.measure(&Gauge::Diameter(c[0])), 20.0);
    }
    #[test]
    fn a_real_dimension_follows() {
        let v = Vars::default();
        let mut s = Sketch::default();
        s.add_rect([0.0, 0.0], [20.0, 10.0]);
        let g: Vec<Gauge> = s.lengths().into_iter().map(|x| x.1).collect();
        let i = s.dim(g[0], "20");
        s.resize(g[2], "44".into(), &v).unwrap();
        near(s.measure(&g[0]), 44.0);
        assert!(matches!(&s.rules[&i], Rule::Dim { value, quiet: false, .. } if value.0 == "44"));
        let c = s.add_circle([80.0, 0.0], 5.0);
        let i = s.dim(Gauge::Radius(c), "5");
        s.resize(Gauge::Diameter(c), "30".into(), &v).unwrap();
        near(s.measure(&Gauge::Radius(c)), 15.0);
        assert!(s.rules.contains_key(&i));
    }
    #[test]
    fn corner_angles_turn_the_second_line() {
        let v = Vars::default();
        let mut s = Sketch::default();
        let a = s.add_line([0.0, 0.0], [30.0, 0.0]);
        let end = s.ends(a).unwrap()[1];
        s.add_line(crate::sketch::At::Old(end), [40.0, 25.0]);
        let c = s.corners();
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].0, end);
        assert!(s.measure(&c[0].1) > 90.0);
        s.resize(c[0].1, "60".into(), &v).unwrap();
        near(s.measure(&c[0].1), 60.0);
        near(s.line(a).unwrap().1[0], 30.0);
        s.resize(c[0].1, "120".into(), &v).unwrap();
        near(s.measure(&c[0].1), 120.0);
        // Dreieck: Alle drei Ecken sind lesbar, zwei lassen sich frei setzen, die dritte verdrängt eine davon.
        let mut s = Sketch::default();
        s.add_polygon(&[crate::sketch::At::New([0.0, 0.0]), crate::sketch::At::New([40.0, 3.0]), crate::sketch::At::New([12.0, 30.0])]);
        let c = s.corners();
        near(c.iter().map(|c| s.measure(&c.1)).sum(), 180.0);
        for (i, w) in [(0, "50"), (1, "60"), (2, "80")] {
            s.resize(c[i].1, w.into(), &v).unwrap();
            near(s.measure(&c[i].1), w.parse().unwrap());
        }
    }
}
