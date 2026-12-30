//! Ziehen an einem einzelnen Teil einer Form: Die Form ändert dort ihre Größe, der Rest bleibt stehen.

use crate::expr::Vars;
use crate::math::*;
use crate::sketch::{Gauge, Id, Rule, Shape, Sketch};
use std::collections::{BTreeMap, BTreeSet};

/// Gezogene Punkte bewegen sich fast nicht mehr, gehaltene ungern.
const LEAD: f64 = 1e-6;
const HOLD: f64 = 1e-3;

impl Sketch {
    /// Nur an der Zahl neben der Linie eingetippte feste Werte dürfen sich beim Ziehen ändern.
    /// Eigene Bemaßungen und Formeln mit Parametern gelten weiter.
    fn typed(r: &Rule) -> bool {
        matches!(r, Rule::Dim { value, quiet: true, .. } if value.plain().is_some())
    }
    /// Mitten von Kreisen, Bögen und Rechtecken folgen der Form, statt sie festzuhalten.
    fn hearts(&self) -> BTreeSet<Id> {
        let c = self.curves.values().filter_map(|c| match c.shape {
            Shape::Circle { c, .. } | Shape::Arc { c, .. } | Shape::Ellipse { c, .. } => Some(c),
            _ => None,
        });
        c.chain(self.rules.values().filter_map(|r| if let Rule::Middle(p, _) = r { Some(*p) } else { None })).collect()
    }
    fn body_ends(&self) -> impl Iterator<Item = (Id, [Id; 2])> {
        self.curves.iter().filter(|c| !c.1.aux).filter_map(|c| Some((*c.0, self.ends(*c.0)?)))
    }
    /// Hängen beide Punkte zusammen?
    fn met(&self, a: Id, b: Id) -> bool {
        a == b || self.rules.values().any(|r| matches!(r, Rule::Same(x, y) if (*x, *y) == (a, b) || (*x, *y) == (b, a)))
    }
    /// Kreis eines regelmäßigen Vielecks, zu dem diese Punkte gehören.
    fn round_of(&self, p: &[Id]) -> Option<Id> {
        let on = |p: Id| self.rules.values().filter_map(move |r| if let Rule::On(q, k) = r { (*q == p).then_some(*k) } else { None }).collect::<Vec<_>>();
        let k = on(*p.first()?).into_iter().find(|k| p.iter().all(|q| on(*q).contains(k)))?;
        let n = self.rules.values().filter(|r| matches!(r, Rule::On(_, j) if *j == k)).count();
        (n > 2 && matches!(self.curves.get(&k)?.shape, Shape::Circle { .. }) && self.curves[&k].aux).then_some(k)
    }
    /// Nimmt Maße heraus, löst und trägt sie mit ihren neuen Werten wieder ein.
    fn without(&self, drop: &[Id], f: impl FnOnce(&mut Sketch) -> bool) -> Option<Sketch> {
        let mut s = self.clone();
        drop.iter().for_each(|i| _ = s.rules.remove(i));
        if !f(&mut s) {
            return None;
        }
        for i in drop {
            let mut r = self.rules[i].clone();
            if let Rule::Dim { gauge, value, .. } = &mut r {
                let (old, now) = (self.measure(gauge), s.measure(gauge));
                if now < 1e-6 {
                    return None;
                }
                if (old - now).abs() > 1e-6 {
                    *value = ((now * 1e6).round() / 1e6).into();
                }
            }
            s.rules.insert(*i, r);
        }
        Some(s)
    }
    /// Gibt einem Kreis einen anderen Radius; getippte Durchmesser gehen mit, die Mitte bleibt.
    pub fn pull_radius(&self, c: Id, r: f64, vars: &Vars) -> Option<Sketch> {
        let mid = *self.curve_points(c).first()?;
        // Beim Vieleck zählen auch der innere Kreis und die Seiten.
        let near: Vec<Id> = self.curves.keys().copied().filter(|i| matches!(self.curves[i].shape, Shape::Circle { c, .. } if c == mid)).flat_map(|i| self.twins(i)).collect();
        let sides: Vec<Id> = self.rules.values().filter_map(|r| if let Rule::On(p, k) = r { near.contains(k).then_some(*p) } else { None }).collect();
        let drop: Vec<Id> = self
            .rules
            .iter()
            .filter(|(_, r)| Self::typed(r))
            .filter(|(_, r)| match r {
                Rule::Dim { gauge: Gauge::Radius(i) | Gauge::Diameter(i), .. } => near.contains(i),
                Rule::Dim { gauge: Gauge::Dist(a, b), .. } => sides.contains(a) && sides.contains(b),
                _ => false,
            })
            .map(|r| *r.0)
            .collect();
        self.without(&drop, |s| s.nudge(&[(mid, self.pt(mid), LEAD)], &[(c, r)], vars))
    }
    /// Zieht eine Kurve oder einen Punkt von `from` um `d`. `None`, wenn die Form das nicht zulässt.
    pub fn pull(&self, i: Id, from: V2, d: V2, vars: &Vars) -> Option<Sketch> {
        if len2(d) < 1e-9 {
            return Some(self.clone());
        }
        let hearts = self.hearts();
        let mut d = d;
        let ends = self.ends(i);
        let mut lead: Vec<Id> = if self.points.contains_key(&i) { vec![i] } else { self.curve_points(i) };
        lead.sort_unstable();
        lead.dedup();
        let body: BTreeSet<Id> = self.body_ends().flat_map(|e| e.1).collect();
        if self.points.contains_key(&i) {
            // Eine Mitte nimmt die ganze Form mit.
            if hearts.contains(&i) && !body.contains(&i) {
                return None;
            }
            if let Some(k) = self.round_of(&[i]) {
                let o = self.round(k)?.0;
                return self.pull_radius(k, dist2(add2(self.pt(i), d), o), vars);
            }
        }
        let tied = |p: Id| self.body_ends().any(|(j, e)| j != i && e.iter().any(|q| self.met(*q, p)));
        let mut to: Vec<(Id, V2)> = vec![];
        match (self.curves.get(&i).map(|c| &c.shape), ends) {
            (Some(Shape::Line { .. }), Some([a, b])) => {
                let (p, q) = (self.pt(a), self.pt(b));
                let n = perp(unit2(sub2(q, p)));
                if let Some(k) = self.round_of(&[a, b]) {
                    // Seite eines Vielecks: Es wächst um seine Mitte.
                    let (o, r) = self.round(k)?;
                    let h = dot2(sub2(p, o), n);
                    let r = r * (h + dot2(d, n)) / h;
                    return if r > 1e-3 { self.pull_radius(k, r, vars) } else { None };
                }
                if tied(a) && tied(b) {
                    // Quer zur Seite, sonst wandert die Form mit.
                    d = mul2(n, dot2(d, n));
                }
            }
            (Some(Shape::Arc { c, a, b }), _) if !(tied(*a) && tied(*b)) => {
                let o = self.pt(*c);
                let k = dist2(add2(from, d), o) / dist2(from, o).max(1e-9);
                to = [a, b].map(|p| (*p, add2(o, mul2(sub2(self.pt(*p), o), k)))).to_vec();
                to.push((*c, o));
            }
            (Some(Shape::Ellipse { c, a, r }), _) => {
                let (o, x) = (self.pt(*c), sub2(self.pt(*a), self.pt(*c)));
                let far = |p: V2| {
                    let q = sub2(p, o);
                    (dot2(q, x) / dot2(x, x)).hypot(cross2(unit2(x), q) / r)
                };
                let k = far(add2(from, d)) / far(from).max(1e-9);
                if !(1e-3..1e4).contains(&k) {
                    return None;
                }
                to = vec![(*c, o), (*a, add2(o, mul2(x, k)))];
                let mut s = self.clone();
                if let Some(Shape::Ellipse { r, .. }) = s.curves.get_mut(&i).map(|c| &mut c.shape) {
                    *r *= k;
                }
                return s.reach(&to, &[], vars, [false; 2]);
            }
            _ => {}
        }
        if to.is_empty() {
            to = lead.iter().map(|p| (*p, add2(self.pt(*p), d))).collect();
        }
        if len2(d) < 1e-9 {
            return Some(self.clone());
        }
        // Erst sollen angrenzende Rundungen ihren Radius behalten, sonst darf auch er sich ändern.
        let near: Vec<Id> = self.curves.iter().filter(|(j, c)| **j != i && matches!(c.shape, Shape::Arc { a, b, .. } if lead.contains(&a) || lead.contains(&b))).map(|c| *c.0).collect();
        // Zuletzt zählen auch getippte Maße mit, die nicht direkt an der Stelle hängen, etwa beim Ziehen an einer Ecke.
        [false, true].into_iter().find_map(|wide| self.reach(&to, &near, vars, [true, wide]).or_else(|| if near.is_empty() { None } else { self.reach(&to, &near, vars, [false, wide]) }))
    }
    /// Bringt Punkte an ihr Ziel und hält den Rest der Form fest.
    fn reach(&self, to: &[(Id, V2)], arcs: &[Id], vars: &Vars, [keep, wide]: [bool; 2]) -> Option<Sketch> {
        let lead: BTreeSet<Id> = to.iter().map(|t| t.0).collect();
        let hearts = self.hearts();
        let group: BTreeSet<Id> = lead.iter().flat_map(|p| self.body_ends().filter(|e| e.1.contains(p)).map(|e| e.0).collect::<Vec<_>>()).flat_map(|c| self.chain(c)).flat_map(|c| self.curve_points(c)).collect();
        let split = |r: &Rule| {
            let mut v: Vec<Id> = r.uses().iter().flat_map(|i| if self.curves.contains_key(i) { self.curve_points(*i) } else { vec![*i] }).collect();
            v.sort_unstable();
            v.dedup();
            if wide {
                return v.iter().any(|p| group.contains(p)) && !v.iter().all(|p| lead.contains(p));
            }
            v.iter().any(|p| lead.contains(p)) && !v.iter().all(|p| lead.contains(p))
        };
        let rings: Vec<Id> = arcs.iter().chain(self.curves.keys().filter(|c| !keep && matches!(self.curves[c].shape, Shape::Arc { a, b, .. } if lead.contains(&a) && lead.contains(&b)))).flat_map(|i| self.twins(*i)).collect();
        let drop: Vec<Id> = self
            .rules
            .iter()
            .filter(|(_, r)| Self::typed(r))
            .filter(|(_, r)| match r {
                Rule::Dim { gauge: Gauge::Radius(i) | Gauge::Diameter(i), .. } => !keep && rings.contains(i),
                r => split(r),
            })
            .map(|r| *r.0)
            .collect();
        let next: BTreeSet<Id> = arcs.iter().flat_map(|i| self.curve_points(*i)).collect();
        let body: BTreeMap<Id, V2> = self.body_ends().flat_map(|e| e.1).filter(|p| !lead.contains(p)).map(|p| (p, self.pt(p))).collect();
        let mut pts: Vec<(Id, V2, f64)> = to.iter().map(|t| (t.0, t.1, LEAD)).collect();
        pts.extend(body.iter().filter(|p| !(hearts.contains(p.0) || keep && next.contains(p.0))).map(|p| (*p.0, *p.1, HOLD)));
        let s = self.without(&drop, |s| {
            let fixed: Vec<Id> = if keep { arcs.iter().filter_map(|i| Some(s.rule(Rule::dim(Gauge::Radius(*i), self.round(*i)?.1, [0.0; 2])))).collect() } else { vec![] };
            // Was stehen bleibt, soll genau stehen bleiben, und was gezogen wird, genau ankommen. Passt nicht beides,
            // gibt erst der Rest nach, dann alles ein wenig.
            let few = pts.len() < 80;
            let ok = few && [true, false].into_iter().any(|both| {
                let mut firm = s.clone();
                let pins: Vec<Id> = pts.iter().filter(|p| p.2 == LEAD || both && group.contains(&p.0)).map(|p| firm.rule(Rule::Fix(p.0, p.1))).collect();
                let ok = firm.nudge(&pts, &[], vars);
                if ok {
                    pins.iter().for_each(|i| _ = firm.rules.remove(i));
                    *s = firm;
                }
                ok
            }) || s.nudge(&pts, &[], vars);
            fixed.iter().for_each(|i| _ = s.rules.remove(i));
            s.next = self.next;
            ok
        })?;
        // Ist alles mitgewandert, war es kein Vergrößern.
        let way = to.iter().map(|t| dist2(t.1, self.pt(t.0))).fold(0.0, f64::max);
        let mut rest = body.iter().filter(|p| group.contains(p.0)).peekable();
        (rest.peek().is_none() || rest.any(|(p, q)| dist2(s.pt(*p), *q) < way * 0.02 + 1e-6)).then_some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-3, "{a} statt {b}");
    }
    fn at(s: &Sketch, i: Id) -> [V2; 2] {
        s.ends(i).unwrap().map(|p| s.pt(p))
    }
    fn quiet(s: &mut Sketch, g: Gauge, v: &str) {
        s.rule(Rule::quiet(g, v, [0.0; 2]));
        s.solve(&Vars::default()).unwrap();
    }

    #[test]
    fn one_side_of_a_rectangle_grows() {
        let v = Vars::default();
        for typed in [false, true] {
            let mut s = Sketch::default();
            let r = s.add_rect([0.0, 0.0], [40.0, 20.0]);
            if typed {
                for i in [0, 1] {
                    let [a, b] = s.ends(r[i]).unwrap();
                    quiet(&mut s, Gauge::Dist(a, b), ["40", "20"][i]);
                }
            }
            // Rechte Seite schräg gezogen: nur die Breite ändert sich.
            let t = s.pull(r[1], [40.0, 10.0], [12.0, 5.0], &v).unwrap();
            assert_eq!(at(&t, r[3])[1], [0.0, 0.0]);
            near(at(&t, r[1])[0][0], 52.0);
            near(at(&t, r[1])[0][1], 0.0);
            near(at(&t, r[1])[1][1], 20.0);
            t.clone().solve(&v).unwrap();
            if typed {
                let mut n: Vec<&str> = t.rules.values().filter_map(|r| if let Rule::Dim { value, .. } = r { Some(value.0.as_str()) } else { None }).collect();
                n.sort_unstable();
                assert_eq!(n, ["20", "52"]);
            }
            // An der Ecke gezogen bleibt die gegenüberliegende stehen.
            let c = s.ends(r[1]).unwrap()[1];
            let t = s.pull(c, [40.0, 20.0], [5.0, 7.0], &v).unwrap();
            near(dist2(t.pt(c), [45.0, 27.0]), 0.0);
            near(dist2(at(&t, r[0])[0], [0.0, 0.0]), 0.0);
        }
        // Eigene Bemaßung gilt weiter.
        let mut s = Sketch::default();
        let r = s.add_rect([0.0, 0.0], [40.0, 20.0]);
        let [a, b] = s.ends(r[0]).unwrap();
        s.dim(Gauge::Dist(a, b), "40");
        assert!(s.pull(r[1], [40.0, 10.0], [12.0, 0.0], &v).is_none());
        // Rechteck aus der Mitte
        let mut s = Sketch::default();
        let r = s.add_rect_center([0.0, 0.0], [20.0, 10.0]);
        let t = s.pull(r[1], [20.0, 0.0], [6.0, 0.0], &v).unwrap();
        near(at(&t, r[1])[0][0], 26.0);
        near(at(&t, r[3])[0][0], -20.0);
    }

    #[test]
    fn slots_polygons_and_rounded_corners_grow() {
        let v = Vars::default();
        let mut s = Sketch::default();
        let k = s.add_slot([0.0, 0.0], [40.0, 0.0], 10.0).unwrap();
        quiet(&mut s, Gauge::Diameter(k[1]), "10");
        let mid = s.curve_points(k[1])[0];
        let o = s.curve_points(k[3])[0];
        quiet(&mut s, Gauge::Dist(o, mid), "40");
        // Seite: breiter, Ende: länger
        let t = s.pull(k[0], [20.0, -5.0], [0.0, -4.0], &v).unwrap();
        near(t.round(k[1]).unwrap().1, 7.0);
        near(at(&t, k[2])[0][1], 5.0);
        let t = s.pull(k[1], [45.0, 0.0], [9.0, 0.0], &v).unwrap();
        near(t.pt(mid)[0], 49.0);
        near(t.pt(o)[0], 0.0);
        near(t.round(k[1]).unwrap().1, 5.0);

        let mut s = Sketch::default();
        let c = s.point([0.0, 0.0]);
        let l = s.add_ngon(crate::sketch::At::Old(c), [10.0, 0.0], 6, true);
        let ring = *s.curves.keys().next_back().unwrap();
        quiet(&mut s, Gauge::Diameter(ring), "20");
        let [a, b] = at(&s, l[0]);
        let m = lerp2(a, b, 0.5);
        let t = s.pull(l[0], m, mul2(unit2(m), 5.0), &v).unwrap();
        near(t.round(ring).unwrap().1, 15.0);
        near(len2(t.pt(c)), 0.0);

        let mut s = Sketch::default();
        let r = s.add_rect([0.0, 0.0], [40.0, 20.0]);
        let a = s.round_corner(r[0], r[1], 4.0, false).unwrap();
        let b = s.round_corner(r[1], r[2], 4.0, false).unwrap();
        s.solve(&v).unwrap();
        let t = s.pull(r[1], [40.0, 10.0], [10.0, 0.0], &v).unwrap();
        near(at(&t, r[1])[0][0], 50.0);
        near(at(&t, r[3])[0][0], 0.0);
        [a, b].iter().for_each(|i| near(t.round(*i).unwrap().1, 4.0));
    }

    #[test]
    fn round_shapes_and_loose_lines() {
        let v = Vars::default();
        let mut s = Sketch::default();
        let c = s.add_circle([0.0, 0.0], 5.0);
        let e = s.add_circle([30.0, 0.0], 5.0);
        s.tie(&[c, e]);
        quiet(&mut s, Gauge::Diameter(c), "10");
        let t = s.pull_radius(e, 8.0, &v).unwrap();
        near(t.round(c).unwrap().1, 8.0);
        near(t.round(e).unwrap().0[0], 30.0);
        // Freie Linie: der Strich wandert, ihr Ende allein verlängert sie.
        let mut s = Sketch::default();
        let l = s.add_line([0.0, 0.0], [30.0, 0.0]);
        let [a, b] = s.ends(l).unwrap();
        quiet(&mut s, Gauge::Dist(a, b), "30");
        let t = s.pull(l, [10.0, 0.0], [3.0, 4.0], &v).unwrap();
        assert_eq!(t.measure(&Gauge::Dist(a, b)), 30.0);
        near(dist2(t.pt(a), [3.0, 4.0]), 0.0);
        let t = s.pull(b, [30.0, 0.0], [10.0, 0.0], &v).unwrap();
        near(t.measure(&Gauge::Dist(a, b)), 40.0);
        near(len2(t.pt(a)), 0.0);
        // Ellipse und Bogen wachsen um ihre Mitte.
        let (c, a) = (s.point([0.0, 50.0]), s.point([20.0, 50.0]));
        let i = s.add(Shape::Ellipse { c, a, r: 10.0 });
        let t = s.pull(i, [0.0, 60.0], [0.0, 5.0], &v).unwrap();
        near(t.pt(a)[0], 30.0);
        assert!(matches!(t.curves[&i].shape, Shape::Ellipse { r, .. } if (r - 15.0).abs() < 1e-6));
        let i = s.add_arc([0.0, -50.0], [10.0, -50.0], [0.0, -40.0], true);
        let t = s.pull(i, [0.0, -40.0], [0.0, 10.0], &v).unwrap();
        near(t.round(i).unwrap().1, 20.0);
        // Offener Linienzug: die mittlere Linie geht quer, die Enden bleiben.
        let mut s = Sketch::default();
        let l = s.add_line([0.0, 0.0], [0.0, 20.0]);
        let p = s.ends(l).unwrap()[1];
        let m = s.add_line(crate::sketch::At::Old(p), [30.0, 20.0]);
        let q = s.ends(m).unwrap()[1];
        let n = s.add_line(crate::sketch::At::Old(q), [30.0, 0.0]);
        let t = s.pull(m, [10.0, 20.0], [5.0, 8.0], &v).unwrap();
        near(dist2(t.pt(q), [30.0, 28.0]), 0.0);
        near(dist2(at(&t, n)[1], [30.0, 0.0]), 0.0);
    }
}
