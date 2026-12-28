//! Ein Gelenk durchfahren: Wo berühren sich Teile zuerst, wo kommen sie sich zu nah?

use crate::asm::{Values, solve};
use crate::expr::Vars;
use crate::inspect::{close, overlap};
use crate::math::*;
use crate::model::{Model, State};
use crate::refs::BodyId;
use crate::solid::{Op, Solid, boolean};
use rayon::prelude::*;
use std::collections::HashSet;
use std::sync::Arc;

/// Stelle, an der sich zwei Körper treffen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Meet {
    /// Stellung des Gelenks.
    pub at: f64,
    pub pair: [BodyId; 2],
    pub p: V3,
    /// Abstand, 0 bei einer Berührung.
    pub gap: f64,
}
/// Eine Bewegung, von der jetzigen Stellung aus in beide Richtungen; zuerst nach unten.
#[derive(Clone, Debug, PartialEq)]
pub struct Sweep {
    pub axis: usize,
    pub range: [f64; 2],
    pub start: f64,
    pub near: [Option<Meet>; 2],
    pub hit: [Option<Meet>; 2],
    /// Hier geht eine geschlossene Kette nicht weiter.
    pub stuck: [Option<f64>; 2],
    /// Was schon in der Ausgangslage ineinander steckt; das zählt nicht als Berührung.
    pub base: Vec<[BodyId; 2]>,
}
impl Sweep {
    /// Bereich ohne Berührung und, wenn `air`, auch ohne zu geringen Abstand.
    pub fn free(&self, air: bool) -> [f64; 2] {
        [0, 1].map(|k| {
            let near = self.near[k].filter(|_| air).map(|m| m.at);
            near.or(self.hit[k].map(|m| m.at)).or(self.stuck[k]).unwrap_or(self.range[k])
        })
    }
}

struct Item<'a> {
    id: BodyId,
    comp: Option<u32>,
    s: &'a Arc<Solid>,
}
struct Pair {
    a: usize,
    b: usize,
    /// Volumen und nahe Flächen in der Ausgangslage.
    vol: f64,
    slack: f64,
    near: HashSet<(u32, u32)>,
    /// So weit um die Drehachse reiben die beiden ohnehin aneinander.
    rub: f64,
}
fn boxed(b: &Bounds, m: &Map) -> Bounds {
    let mut o = Bounds::default();
    for i in 0..8 {
        o.add(m.at(std::array::from_fn(|k| if i >> k & 1 == 0 { b.min[k] } else { b.max[k] })));
    }
    o
}
/// Durchfährt Bewegung `axis` des Gelenks. `air` ist der kleinste erlaubte Abstand, 0 prüft nur Berührungen.
#[allow(clippy::too_many_arguments)]
pub fn sweep(m: &Model, st: &State, vars: &Vars, joint: u32, axis: usize, range: Option<[f64; 2]>, air: f64, skip: &dyn Fn(BodyId) -> bool, go: &(dyn Fn(f32) -> bool + Sync)) -> Option<Sweep> {
    let j = m.asm.joint(joint).filter(|j| !j.off && j.follow.is_none())?;
    let turn = *j.way.free().get(axis)?;
    let now = *solve(m, st, vars, &Values::new(), None).values.get(&joint)?;
    // Grenzen des Gelenks sollen das Ergebnis sein, nicht die Vorgabe.
    let mut m = m.clone();
    if let Some(j) = m.asm.joint_mut(joint) {
        (j.min[axis], j.max[axis]) = (None, None);
    }
    let m = &m;
    let copies = m.asm.comps.iter().filter(|c| c.of.is_some()).flat_map(|c| m.asm.members(c.id));
    let list: Vec<Item> = st.bodies.iter().map(|b| b.id).chain(copies).filter(|b| !skip(*b)).filter_map(|id| Some(Item { id, comp: m.asm.owner(id), s: &st.body(m.asm.source(id)).ok()?.solid })).collect();
    let mut all = Bounds::default();
    list.iter().for_each(|i| all.join(&i.s.bounds()));
    if list.is_empty() {
        return None;
    }
    let far = len(all.size()).max(1.0);
    let lim = m.asm.joint(joint).map(|_| j.range(axis, vars))?;
    let full = if turn { 180.0 } else { far };
    let mut range = range.unwrap_or([lim[0].unwrap_or(-full), lim[1].unwrap_or(full)]);
    if range[0] > range[1] {
        range.reverse();
    }
    let start = now[axis].clamp(range[0], range[1]);
    let pose = |x: f64| {
        let mut v = now;
        v[axis] = x;
        let p = solve(m, st, vars, &Values::from([(joint, v)]), Some(joint));
        let maps: Vec<Map> = list.iter().map(|i| i.comp.and_then(|c| p.maps.get(&c)).copied().unwrap_or(Map::ONE)).collect();
        (maps, p.errors.is_empty())
    };
    let (first, whole) = pose(start);
    let put = |i: usize, maps: &[Map]| if maps[i] == Map::ONE { list[i].s.clone() } else { Arc::new(list[i].s.moved(&maps[i])) };
    let mut pairs: Vec<Pair> = vec![];
    for a in 0..list.len() {
        for b in a + 1..list.len() {
            if list[a].comp != list[b].comp {
                let slack = 0.01 + list[a].s.mass().volume.min(list[b].s.mass().volume).abs() * 2e-4;
                pairs.push(Pair { a, b, vol: 0.0, slack, near: HashSet::new(), rub: 0.0 });
            }
        }
    }
    // Um die Achse herum liegen Teile eines Drehgelenks immer nah beieinander.
    let axle = if turn { j.at.frame(st).ok().map(|f| (f, solve(m, st, vars, &Values::new(), None).maps.get(&j.a).copied().unwrap_or(Map::ONE))).map(|(f, m)| (m.at(f.o), m.dir(f.n()))) } else { None };
    let off = |x: &(V3, V3), p: V3| { let v = sub(p, x.0); len(sub(v, mul(x.1, dot(v, x.1)))) };
    pairs.par_iter_mut().for_each(|p| {
        if boxed(&list[p.a].s.bounds(), &first[p.a]).touches(&boxed(&list[p.b].s.bounds(), &first[p.b]), air * 1.5) {
            let (a, b) = (put(p.a, &first), put(p.b, &first));
            p.vol = overlap(&a, &b);
            if air > 0.0 {
                p.near = close(&a, &b, air * 1.5, &|_, _| false).into_iter().map(|c| (c.fa, c.fb)).collect();
                if let Some(x) = &axle {
                    let reach = |s: &Solid, f: u32| (0..s.tris.len()).filter(|i| s.of[*i] == f).flat_map(|i| s.tri(i)).map(|v| off(x, v)).fold(0.0, f64::max);
                    p.rub = p.near.iter().map(|(f, g)| reach(&a, *f).min(reach(&b, *g)) + air).fold(0.0, f64::max);
                }
            }
        }
    });
    let base = pairs.iter().filter(|p| p.vol > p.slack).map(|p| [list[p.a].id, list[p.b].id]).collect();
    let ids = |p: &Pair| [list[p.a].id, list[p.b].id];
    // Paare, die sich gegeneinander nicht bewegt haben, brauchen keinen Blick.
    let moved = |p: &Pair, maps: &[Map]| maps[p.a] != first[p.a] || maps[p.b] != first[p.b];
    let could = |p: &Pair, maps: &[Map], air: f64| moved(p, maps) && boxed(&list[p.a].s.bounds(), &maps[p.a]).touches(&boxed(&list[p.b].s.bounds(), &maps[p.b]), air);
    let touch = |p: &Pair, x: f64, maps: &[Map]| -> Option<Meet> {
        if !could(p, maps, 0.0) {
            return None;
        }
        let s = boolean(&put(p.a, maps), &put(p.b, maps), Op::Intersect).ok()?;
        (s.mass().volume > p.vol * 1.1 + p.slack).then(|| Meet { at: x, pair: ids(p), p: s.bounds().center(), gap: 0.0 })
    };
    let tight = |p: &Pair, x: f64, maps: &[Map]| -> Option<Meet> {
        if !could(p, maps, air) {
            return None;
        }
        let c = close(&put(p.a, maps), &put(p.b, maps), air, &|f, q| p.near.contains(&f) || axle.as_ref().is_some_and(|x| off(x, q) < p.rub)).into_iter().min_by(|a, b| a.d.total_cmp(&b.d))?;
        Some(Meet { at: x, pair: ids(p), p: lerp(c.a, c.b, 0.5), gap: c.d })
    };
    type Test<'a> = &'a (dyn Fn(&Pair, f64, &[Map]) -> Option<Meet> + Sync);
    let any = |t: Test, x: f64, maps: &[Map]| pairs.iter().enumerate().find_map(|(i, p)| Some((i, t(p, x, maps)?)));
    // Grenze zwischen frei und nicht frei; das zuerst getroffene Paar kann ein anderes sein als beim groben Schritt.
    let refine = |t: Test, mut lo: f64, mut hi: Meet| {
        for _ in 0..14 {
            if (hi.at - lo).abs() < 0.01 {
                break;
            }
            let x = (lo + hi.at) / 2.0;
            match any(t, x, &pose(x).0) {
                Some((_, h)) => hi = h,
                None => lo = x,
            }
        }
        hi
    };
    let mut out = Sweep { axis, range, start, near: [None; 2], hit: [None; 2], stuck: [None; 2], base };
    let step = {
        let one = (far / 150.0).max(0.3);
        if turn { (one / (far / 2.0)).to_degrees().clamp(0.5, 2.0) } else { one }
    };
    let total = ((range[1] - range[0]) / step).ceil().max(1.0);
    let mut done = 0.0;
    for (k, dir) in [-1.0, 1.0].into_iter().enumerate() {
        let way = (range[k] - start) * dir;
        let n = (way / step).ceil().clamp(0.0, 4000.0) as usize;
        let at = |i: usize| start + dir * way * i as f64 / n.max(1) as f64;
        let mut i = 1;
        'go: while i <= n {
            if !go((done / total) as f32) {
                return None;
            }
            // Einige Stellungen zugleich, ausgewertet wird der Reihe nach.
            let some: Vec<_> = (i..(i + 16).min(n + 1))
                .into_par_iter()
                .map(|i| {
                    let (maps, ok) = pose(at(i));
                    let near = if air > 0.0 { any(&tight, at(i), &maps) } else { None };
                    (i, ok || !whole, near, any(&touch, at(i), &maps))
                })
                .collect();
            i += some.len();
            done += some.len() as f64;
            for (i, ok, near, hit) in some {
                if !ok {
                    out.stuck[k] = Some(at(i - 1));
                    break 'go;
                }
                if out.near[k].is_none() {
                    out.near[k] = near.map(|h| refine(&tight, at(i - 1), h.1));
                }
                if let Some(h) = hit {
                    out.hit[k] = Some(refine(&touch, at(i - 1), h.1));
                    break 'go;
                }
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asm::{Comp, Joint, Spot, Way};
    use crate::make::Prim;
    use crate::model::{Design, Kind};
    use crate::refs::PlaneRef;

    fn bar(d: &mut Design, at: [f64; 3], size: [f64; 3]) -> BodyId {
        BodyId(d.add("", Kind::Primitive { shape: Prim::Box, on: PlaneRef::Xy, at: at.map(Into::into), size: size.map(Into::into), turn: 0.0.into(), op: Default::default(), targets: vec![] }).unwrap(), 0)
    }
    /// Ein Arm von x = 0 bis 40 dreht sich um z, ein Pfosten steht bei 90 Grad im Weg.
    fn arm() -> (Design, BodyId, BodyId) {
        let mut d = Design::default();
        let base = bar(&mut d, [0.0, 0.0, -10.0], [10.0, 10.0, 10.0]);
        let arm = bar(&mut d, [20.0, 0.0, 0.0], [40.0, 4.0, 4.0]);
        // Lose Körper stehen auch im Weg.
        let post = bar(&mut d, [0.0, 30.0, 0.0], [4.0, 4.0, 10.0]);
        for (id, b) in [(80, base), (81, arm)] {
            d.model.asm.comps.push(Comp::new(id, String::new(), vec![b]));
        }
        d.model.asm.comps[0].fixed = true;
        let z = || Spot::Free(Frame::on([0.0; 3], [0.0, 0.0, 1.0]));
        d.model.asm.joints.push(Joint::new(90, Way::Turn, 80, 81, z(), z()));
        (d, arm, post)
    }
    #[test]
    fn first_touch_from_both_sides() {
        let (d, arm, post) = arm();
        let s = sweep(&d.model, &d.state(), &d.vars, 90, 0, None, 1.0, &|_| false, &|_| true).unwrap();
        assert_eq!((s.range, s.start), ([-180.0, 180.0], 0.0));
        // Obere Kante des Arms (y = 2) trifft die Ecke des Pfostens bei (2, 28).
        let want = (28f64.atan2(2.0) - (2.0 / 28f64.hypot(2.0)).asin()).to_degrees();
        let h = s.hit[1].unwrap();
        assert!((h.at - want).abs() < 0.15, "{h:?} {want}");
        assert_eq!(h.pair, [arm, post]);
        assert!(dist([h.p[0], h.p[1], 0.0], [2.0, 28.0, 0.0]) < 0.5, "{h:?}");
        let n = s.near[1].unwrap();
        let near = (28f64.atan2(2.0) - (3.0 / 28f64.hypot(2.0)).asin()).to_degrees();
        assert!((n.at - near).abs() < 0.1 && n.gap > 0.9, "{n:?} {near}");
        // Rückwärts kommt der Arm erst hinter -180 Grad an den Pfosten.
        assert!(s.hit[0].is_none() && s.near[0].is_none(), "{s:?}");
        assert_eq!(s.free(false)[0], -180.0);
        assert!((s.free(true)[1] - n.at).abs() < 1e-9);
        // Der Sockel liegt am Arm an und zählt trotzdem nicht.
        assert!(s.base.is_empty());
    }
    #[test]
    fn range_and_hidden_bodies() {
        let (d, _, post) = arm();
        let go = |range, skip: Option<BodyId>| sweep(&d.model, &d.state(), &d.vars, 90, 0, range, 0.0, &|b| Some(b) == skip, &|_| true).unwrap();
        assert!(go(Some([0.0, 60.0]), None).hit[1].is_none());
        assert!(go(None, Some(post)).hit == [None; 2]);
        assert!(sweep(&d.model, &d.state(), &d.vars, 90, 1, None, 0.0, &|_| false, &|_| true).is_none());
    }
}
