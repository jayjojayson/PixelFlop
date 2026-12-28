//! Messen und Prüfen: Maße, Masse, Überschneidungen und Druckbarkeit.

use crate::math::*;
use crate::model::circle_of;
use crate::solid::{Op, Solid, Surf, boolean, near_seg, near_tri, ray_tri};
use rayon::prelude::*;
use std::collections::HashMap;

/// Was gemessen wird.
#[derive(Clone, Copy)]
pub enum Thing<'a> {
    Point(V3),
    Edge(&'a Solid, usize),
    Face(&'a Solid, u32),
    Body(&'a Solid),
}
/// Kürzester Abstand mit den beiden Punkten, dazu ein Winkel in Grad, wo es einen gibt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gap {
    pub d: f64,
    pub a: V3,
    pub b: V3,
    pub angle: Option<f64>,
}
impl Thing<'_> {
    fn segs(&self) -> Vec<[V3; 2]> {
        match self {
            Thing::Point(p) => vec![[*p, *p]],
            Thing::Edge(s, e) => s.edge_pts(&s.edges()[*e]).windows(2).map(|w| [w[0], w[1]]).collect(),
            _ => self.tris().iter().flat_map(|t| (0..3).map(|k| [t[k], t[(k + 1) % 3]])).collect(),
        }
    }
    fn tris(&self) -> Vec<[V3; 3]> {
        match self {
            Thing::Face(s, f) => (0..s.tris.len()).filter(|i| s.of[*i] == *f).map(|i| s.tri(i)).collect(),
            Thing::Body(s) => (0..s.tris.len()).map(|i| s.tri(i)).collect(),
            _ => vec![],
        }
    }
    /// Richtung einer Geraden oder Normale einer Ebene (`true`).
    fn dir(&self) -> Option<(V3, bool)> {
        match self {
            Thing::Edge(s, e) => {
                let p = s.edge_pts(&s.edges()[*e]);
                (p.len() == 2).then(|| (unit(sub(p[1], p[0])), false))
            }
            Thing::Face(s, f) => match s.faces[*f as usize].surf {
                Surf::Plane { n, .. } => Some((n, true)),
                Surf::Cylinder { a, .. } => Some((a, false)),
                _ => None,
            },
            _ => None,
        }
    }
}
fn seg_seg(a: [V3; 2], b: [V3; 2]) -> (f64, V3, V3) {
    let (u, v, w) = (sub(a[1], a[0]), sub(b[1], b[0]), sub(a[0], b[0]));
    let (aa, bb, cc, d, e) = (dot(u, u), dot(u, v), dot(v, v), dot(u, w), dot(v, w));
    let k = aa * cc - bb * bb;
    let s = if k > 1e-12 { ((bb * e - cc * d) / k).clamp(0.0, 1.0) } else { 0.0 };
    let mut best = (f64::INFINITY, a[0], b[0]);
    // Innerer Punkt und die vier Enden decken alle Fälle ab.
    let p = mad(a[0], u, s);
    for (p, q) in [(p, near_seg(b[0], b[1], p)), (a[0], near_seg(b[0], b[1], a[0])), (a[1], near_seg(b[0], b[1], a[1])), (near_seg(a[0], a[1], b[0]), b[0]), (near_seg(a[0], a[1], b[1]), b[1])] {
        let q2 = near_seg(a[0], a[1], q);
        for (x, y) in [(p, q), (q2, q)] {
            if dist(x, y) < best.0 {
                best = (dist(x, y), x, y);
            }
        }
    }
    best
}
pub fn gap(a: Thing, b: Thing) -> Gap {
    let (sa, sb) = (a.segs(), b.segs());
    let (ta, tb) = (a.tris(), b.tris());
    let mut best = sa
        .par_iter()
        .map(|x| sb.iter().map(|y| seg_seg(*x, *y)).fold((f64::INFINITY, [0.0; 3], [0.0; 3]), |m, v| if v.0 < m.0 { v } else { m }))
        .reduce(|| (f64::INFINITY, [0.0; 3], [0.0; 3]), |m, v| if v.0 < m.0 { v } else { m });
    // Ecken über Flächen und Strecken, die eine Fläche durchstoßen.
    let mut faces = |segs: &[[V3; 2]], tris: &[[V3; 3]], swap: bool| {
        let r = segs
            .par_iter()
            .map(|s| {
                let mut m = (f64::INFINITY, [0.0; 3], [0.0; 3]);
                for t in tris {
                    let q = near_tri(*t, s[0]);
                    if dist(q, s[0]) < m.0 {
                        m = (dist(q, s[0]), s[0], q);
                    }
                    let d = sub(s[1], s[0]);
                    if len(d) > 0.0 {
                        if let Some(k) = ray_tri(s[0], d, *t).filter(|k| *k <= 1.0) {
                            let p = mad(s[0], d, k);
                            return (0.0, p, p);
                        }
                    }
                }
                m
            })
            .reduce(|| (f64::INFINITY, [0.0; 3], [0.0; 3]), |m, v| if v.0 < m.0 { v } else { m });
        if r.0 < best.0 {
            best = if swap { (r.0, r.2, r.1) } else { r };
        }
    };
    faces(&sa, &tb, false);
    faces(&sb, &ta, true);
    let angle = a.dir().zip(b.dir()).map(|((u, p), (v, q))| {
        let w = dot(u, v).abs().min(1.0).acos().to_degrees();
        if p == q { w } else { 90.0 - w }
    });
    Gap { d: best.0, a: best.1, b: best.2, angle }
}
/// Zwei Dreiecke, die sich nah kommen: ihre Flächen, der Abstand und die beiden Punkte.
#[derive(Clone, Copy, Debug)]
pub struct Close {
    pub fa: u32,
    pub fb: u32,
    pub d: f64,
    pub a: V3,
    pub b: V3,
}
/// Alle Flächenpaare, die näher als `limit` beieinander liegen, je mit ihrer engsten Stelle. `skip` lässt Stellen aus.
pub fn close(a: &Solid, b: &Solid, limit: f64, skip: &(dyn Fn((u32, u32), V3) -> bool + Sync)) -> Vec<Close> {
    let boxed = |t: &[V3; 3]| {
        let mut x = Bounds::default();
        t.iter().for_each(|p| x.add(*p));
        x
    };
    let pick = |s: &Solid, o: &Bounds| (0..s.tris.len()).map(|i| (s.of[i], s.tri(i))).map(|(f, t)| (f, t, boxed(&t))).filter(|t| t.2.touches(o, limit)).collect::<Vec<_>>();
    let (la, lb) = (pick(a, &b.bounds()), pick(b, &a.bounds()));
    let join = |mut m: HashMap<(u32, u32), Close>, c: Close| {
        m.entry((c.fa, c.fb)).and_modify(|x| if c.d < x.d { *x = c }).or_insert(c);
        m
    };
    la.par_iter()
        .fold(HashMap::new, |mut m, (fa, t, bt)| {
            for (fb, u, _) in lb.iter().filter(|u| u.2.touches(bt, limit)) {
                let mut best = (f64::INFINITY, t[0], u[0]);
                let mut put = |d: f64, p: V3, q: V3| if d < best.0 { best = (d, p, q) };
                for k in 0..3 {
                    let (p, q) = (near_tri(*u, t[k]), near_tri(*t, u[k]));
                    put(dist(p, t[k]), t[k], p);
                    put(dist(q, u[k]), q, u[k]);
                    for l in 0..3 {
                        let (d, p, q) = seg_seg([t[k], t[(k + 1) % 3]], [u[l], u[(l + 1) % 3]]);
                        put(d, p, q);
                    }
                }
                if best.0 < limit && !skip((*fa, *fb), lerp(best.1, best.2, 0.5)) {
                    m = join(m, Close { fa: *fa, fb: *fb, d: best.0, a: best.1, b: best.2 });
                }
            }
            m
        })
        .reduce(HashMap::new, |m, n| n.into_values().fold(m, join))
        .into_values()
        .collect()
}
/// Länge einer Kante und, falls rund, ihr Radius.
pub fn edge_size(s: &Solid, e: usize) -> (f64, Option<f64>) {
    let e = &s.edges()[e];
    let p = s.edge_pts(e);
    match circle_of(&p, e.closed) {
        Some((c, n, r)) => {
            // Genaue Bogenlänge statt der Summe der Sehnen.
            let f = Frame::on(c, n);
            let a = |p: V3| angle2(f.to2(p));
            let w = if e.closed { TAU } else { p.windows(2).map(|w| { let d = a(w[1]) - a(w[0]); d - (d / TAU).round() * TAU }).sum::<f64>().abs() };
            (r * w, Some(r))
        }
        None => (p.windows(2).map(|w| dist(w[0], w[1])).sum(), None),
    }
}
/// Gemeinsames Volumen zweier Körper.
pub fn overlap(a: &Solid, b: &Solid) -> f64 {
    if !a.bounds().touches(&b.bounds(), 0.0) {
        return 0.0;
    }
    boolean(a, b, Op::Intersect).map_or(0.0, |s| s.mass().volume)
}

/// Ergebnis der Druckprüfung eines Körpers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Print {
    pub closed: bool,
    pub parts: usize,
    /// Fläche in mm², die ohne Stützen in der Luft hängt.
    pub overhang: f64,
    /// Auflage auf dem Druckbett in mm².
    pub bed: f64,
    /// Dünnste gemessene Wand.
    pub thin: f64,
    pub thin_at: V3,
    /// Passt in den Bauraum?
    pub fits: bool,
}
/// Hängt das Dreieck weiter über als erlaubt? Winkel gegen die Senkrechte, `floor` ist die Höhe des Betts.
pub fn hangs(s: &Solid, i: usize, limit: f64, floor: f64) -> bool {
    let n = s.tri_normal(i);
    n[2] < -limit.to_radians().sin() - 1e-6 && s.tri(i).iter().any(|p| p[2] > floor + 0.05)
}
pub fn print_check(s: &Solid, limit: f64, room: V3) -> Print {
    let b = s.bounds();
    let floor = b.min[2];
    let area = |i: usize| {
        let [p, q, r] = s.tri(i);
        len(cross(sub(q, p), sub(r, p))) / 2.0
    };
    let mut o = Print { closed: s.check().is_ok(), parts: s.parts(), fits: (0..3).all(|i| b.size()[i] <= room[i] + 1e-6), thin: f64::INFINITY, ..Default::default() };
    for i in 0..s.tris.len() {
        if hangs(s, i, limit, floor) {
            o.overhang += area(i);
        } else if s.tri_normal(i)[2] < -0.999 {
            o.bed += area(i);
        }
    }
    let t = thickness(s, 4000);
    if let Some((d, p)) = t.into_iter().min_by(|a, b| a.0.total_cmp(&b.0)) {
        (o.thin, o.thin_at) = (d, p);
    }
    o
}
/// Wandstärke an Stichproben: vom Dreieck senkrecht nach innen bis zur Gegenseite.
pub fn thickness(s: &Solid, samples: usize) -> Vec<(f64, V3)> {
    let n = s.tris.len();
    let step = n.div_ceil(samples.max(1)).max(1);
    let boxes: Vec<Bounds> = (0..n).map(|i| Bounds::of(s.tri(i))).collect();
    (0..n)
        .step_by(step)
        .collect::<Vec<_>>()
        .par_iter()
        .filter_map(|i| {
            let [a, b, c] = s.tri(*i);
            let m = mul(add(add(a, b), c), 1.0 / 3.0);
            let d = mul(s.tri_normal(*i), -1.0);
            let o = mad(m, d, 1e-6);
            let hit = (0..n)
                .filter(|j| j != i && slab_hit(&boxes[*j], o, d))
                // Nur Gegenseiten zählen, keine schräg anlaufenden Nachbarn.
                .filter_map(|j| ray_tri(o, d, s.tri(j)).filter(|_| dot(s.tri_normal(j), d) > 0.5))
                .fold(f64::INFINITY, f64::min);
            (hit.is_finite() && hit > 1e-4).then_some((hit, m))
        })
        .collect()
}
fn slab_hit(b: &Bounds, o: V3, d: V3) -> bool {
    let (mut lo, mut hi) = (0.0f64, f64::INFINITY);
    for k in 0..3 {
        if d[k].abs() < 1e-12 {
            if o[k] < b.min[k] - 1e-9 || o[k] > b.max[k] + 1e-9 {
                return false;
            }
            continue;
        }
        let (x, y) = ((b.min[k] - o[k]) / d[k], (b.max[k] - o[k]) / d[k]);
        lo = lo.max(x.min(y));
        hi = hi.min(x.max(y));
    }
    lo <= hi + 1e-9
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::make::{Prim, primitive};

    #[test]
    fn distances_and_checks() {
        let a = primitive(Prim::Box, [10.0, 10.0, 10.0], &Frame::XY, 1).unwrap();
        let b = primitive(Prim::Cylinder, [10.0, 10.0, 0.0], &Frame { o: [20.0, 0.0, 0.0], ..Frame::XY }, 2).unwrap();
        let g = gap(Thing::Body(&a), Thing::Body(&b));
        assert!((g.d - 10.0).abs() < 1e-6, "{g:?}");
        let top = (0..6).find(|f| matches!(a.faces[*f as usize].surf, Surf::Plane { n, .. } if n[2] > 0.9)).unwrap();
        let side = (0..6).find(|f| matches!(a.faces[*f as usize].surf, Surf::Plane { n, .. } if n[0] > 0.9)).unwrap();
        assert_eq!(gap(Thing::Face(&a, top), Thing::Face(&a, side)).angle, Some(90.0));
        assert!((gap(Thing::Point([0.0, 0.0, 17.0]), Thing::Face(&a, top)).d - 7.0).abs() < 1e-9);
        let rim = b.edges().iter().position(|e| e.closed).unwrap();
        let (l, r) = edge_size(&b, rim);
        assert!((l - PI * 10.0).abs() < 1e-6 && (r.unwrap() - 5.0).abs() < 1e-6);
        assert_eq!(overlap(&a, &b), 0.0);
        let c = primitive(Prim::Box, [10.0, 10.0, 10.0], &Frame { o: [5.0, 0.0, 0.0], ..Frame::XY }, 2).unwrap();
        assert!((overlap(&a, &c) - 500.0).abs() < 1e-6);
        // Pilz: Hut hängt über.
        let cap = primitive(Prim::Box, [30.0, 30.0, 1.5], &Frame::XY.shifted(10.0), 3).unwrap();
        let m = boolean(&a, &cap, Op::Join).unwrap();
        let p = print_check(&m, 45.0, [220.0, 220.0, 250.0]);
        assert!(p.closed && p.parts == 1 && p.fits);
        assert!((p.overhang - 800.0).abs() < 1e-6 && (p.bed - 100.0).abs() < 1e-6 && (p.thin - 1.5).abs() < 1e-3, "{p:?}");
    }
}
