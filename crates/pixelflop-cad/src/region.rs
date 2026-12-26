//! Findet die geschlossenen Flächen einer Skizze, auch wenn sich Kurven kreuzen.

use crate::make::{Loop, Region, Trace, area2, inside};
use crate::math::*;
use crate::refs::PlaneRef;
use crate::sketch::{Id, Shape, Sketch, circle_circle, line_circle, line_line, poly_hits};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Profil einer Skizze: die Kurven am Rand und ein Punkt im Inneren.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RegionRef {
    #[serde(default)]
    pub curves: Vec<Id>,
    pub at: V2,
}
impl RegionRef {
    pub fn to(r: &Region) -> Self {
        Self { curves: r.curves(), at: r.point() }
    }
    pub fn find(&self, all: &[Region]) -> Option<usize> {
        let near = |i: &usize| dist2(all[*i].point(), self.at);
        let same: Vec<usize> = (0..all.len()).filter(|i| all[*i].curves() == self.curves).collect();
        if let Some(i) = same.iter().copied().find(|i| all[*i].contains(self.at)).or_else(|| same.into_iter().min_by(|a, b| near(a).total_cmp(&near(b)))) {
            return Some(i);
        }
        (0..all.len()).find(|i| all[*i].contains(self.at))
    }
}

struct Net {
    pts: Vec<V2>,
    grid: HashMap<[i64; 2], Vec<u32>>,
}
/// Punkte, die näher beieinander liegen, sind derselbe.
const SNAP: f64 = 2e-5;
impl Net {
    fn id(&mut self, p: V2) -> u32 {
        let c = p.map(|v| (v / (SNAP * 4.0)).floor() as i64);
        for x in -1..=1 {
            for y in -1..=1 {
                if let Some(i) = self.grid.get(&[c[0] + x, c[1] + y]).and_then(|v| v.iter().find(|i| dist2(self.pts[**i as usize], p) < SNAP)) {
                    return *i;
                }
            }
        }
        self.pts.push(p);
        let i = self.pts.len() as u32 - 1;
        self.grid.entry(c).or_default().push(i);
        i
    }
}
#[derive(Clone, Copy)]
struct Seg {
    a: u32,
    b: u32,
    src: (u32, Trace),
}

/// Läuft alle Flächen ab, die die Strecken bilden. Halbkante `2i` läuft vorwärts, `2i+1` zurück.
fn cycles(pts: &[V2], segs: &[Seg]) -> Vec<Vec<usize>> {
    let ends = |h: usize| if h.is_multiple_of(2) { (segs[h / 2].a, segs[h / 2].b) } else { (segs[h / 2].b, segs[h / 2].a) };
    let mut out: HashMap<u32, Vec<(f64, usize)>> = HashMap::new();
    for h in 0..segs.len() * 2 {
        let (a, b) = ends(h);
        out.entry(a).or_default().push((angle2(sub2(pts[b as usize], pts[a as usize])), h));
    }
    out.values_mut().for_each(|v| v.sort_by(|a, b| a.0.total_cmp(&b.0)));
    let next = |h: usize| {
        let v = &out[&ends(h).1];
        let k = v.iter().position(|x| x.1 == h ^ 1).unwrap_or(0);
        v[(k + v.len() - 1) % v.len()].1
    };
    let mut seen = vec![false; segs.len() * 2];
    let mut all = vec![];
    for s in 0..seen.len() {
        let (mut h, mut c) = (s, vec![]);
        while !seen[h] {
            seen[h] = true;
            c.push(h);
            h = next(h);
        }
        if !c.is_empty() {
            all.push(c);
        }
    }
    all
}
fn faces(pts: &[V2], mut segs: Vec<Seg>) -> Vec<Region> {
    // Lose Enden und Brücken begrenzen keine Fläche.
    let cy = loop {
        loop {
            let mut n: HashMap<u32, u32> = HashMap::new();
            segs.iter().for_each(|s| [s.a, s.b].iter().for_each(|v| *n.entry(*v).or_default() += 1));
            let before = segs.len();
            segs.retain(|s| n[&s.a] > 1 && n[&s.b] > 1);
            if segs.len() == before {
                break;
            }
        }
        let cy = cycles(pts, &segs);
        let mut of = vec![0; segs.len() * 2];
        cy.iter().enumerate().for_each(|(i, c)| c.iter().for_each(|h| of[*h] = i));
        let before = segs.len();
        let mut k = 0;
        segs.retain(|_| {
            k += 1;
            of[2 * k - 2] != of[2 * k - 1]
        });
        if segs.len() == before {
            break cy;
        }
    };
    let to_loop = |c: &[usize]| Loop {
        pts: c.iter().map(|h| pts[if h % 2 == 0 { segs[h / 2].a } else { segs[h / 2].b } as usize]).collect(),
        src: c.iter().map(|h| segs[h / 2].src).collect(),
    };
    let (mut solid, mut outside): (Vec<Region>, Vec<Loop>) = (vec![], vec![]);
    for c in &cy {
        let l = to_loop(c);
        let a = l.area();
        if a > 1e-9 {
            solid.push(Region { outer: l, ..Region::default() });
        } else if a < -1e-9 {
            outside.push(l);
        }
    }
    // Der Außenrand jeder Gruppe ist ein Loch in der kleinsten Fläche, die sie umgibt.
    let areas: Vec<f64> = solid.iter().map(|r| r.outer.area()).collect();
    for l in outside {
        let p = l.pts[0];
        let own = -l.area();
        let home = (0..solid.len()).filter(|i| areas[*i] > own + 1e-9 && inside(&solid[*i].outer.pts, p) && !solid[*i].outer.pts.contains(&p)).min_by(|a, b| areas[*a].total_cmp(&areas[*b]));
        if let Some(i) = home {
            solid[i].holes.push(l);
        }
    }
    solid.sort_by(|a, b| b.area().total_cmp(&a.area()));
    solid
}

/// Fasst angrenzende Profile zusammen; gemeinsame Ränder verschwinden.
pub fn merge(list: &[&Region]) -> Vec<Region> {
    let mut net = Net { pts: vec![], grid: HashMap::new() };
    let mut segs: HashMap<(u32, u32), Seg> = HashMap::new();
    for l in list.iter().flat_map(|r| r.loops()) {
        let v: Vec<u32> = l.pts.iter().map(|p| net.id(*p)).collect();
        for i in 0..v.len() {
            let (a, b) = (v[i], v[(i + 1) % v.len()]);
            if a != b && segs.remove(&(b, a)).is_none() {
                segs.insert((a, b), Seg { a, b, src: l.src[i] });
            }
        }
    }
    let mut segs: Vec<Seg> = segs.into_values().collect();
    segs.sort_by_key(|s| (s.a, s.b));
    // Nur Flächen behalten, die in einem der Profile liegen, nicht die Löcher dazwischen.
    faces(&net.pts, segs).into_iter().filter(|r| list.iter().any(|l| l.contains(r.point()))).collect()
}

impl Sketch {
    /// Alle geschlossenen Flächen, die größte zuerst.
    pub fn regions(&self) -> Vec<Region> {
        struct Line {
            id: Id,
            /// Lage auf der Kurve und Punkt.
            pts: Vec<(f64, V2)>,
            closed: bool,
            kind: Trace,
        }
        let mut lines: Vec<Line> = vec![];
        for (id, c) in self.curves.iter().filter(|c| !c.1.aux) {
            let mut put = |v: Vec<V2>, closed: bool, kind: Trace| {
                if v.len() > 1 {
                    lines.push(Line { id: *id, pts: v.into_iter().enumerate().map(|(i, p)| (i as f64, p)).collect(), closed, kind });
                }
            };
            match &c.shape {
                Shape::Text { .. } => self.text_loops(*id).into_iter().for_each(|l| put(l, true, Trace::Free)),
                Shape::Line { .. } => put(self.trace(*id), false, Trace::Line),
                Shape::Fixed { p, closed, arc, .. } => put(p.clone(), *closed, arc.map_or(if p.len() == 2 { Trace::Line } else { Trace::Free }, |(c, r)| Trace::Arc { c, r })),
                _ => put(self.trace(*id), self.closed(*id), self.round(*id).map_or(Trace::Free, |(c, r)| Trace::Arc { c, r })),
            }
        }
        // Kreuzungen in beide Linienzüge einsetzen.
        let bounds: Vec<Bounds> = lines.iter().map(|l| Bounds::of(l.pts.iter().map(|p| [p.1[0], p.1[1], 0.0]))).collect();
        let base: Vec<Vec<V2>> = lines.iter().map(|l| l.pts.iter().map(|p| p.1).collect()).collect();
        let exact = |i: Id| self.line(i).is_some() || matches!(self.curves[&i].shape, Shape::Circle { .. } | Shape::Arc { .. });
        let place = |l: &Line, b: &[V2], p: V2| -> f64 {
            let n = if l.closed { b.len() } else { b.len() - 1 };
            let k = (0..n).min_by(|x, y| crate::sketch::seg_dist(b[*x], b[(*x + 1) % b.len()], p).total_cmp(&crate::sketch::seg_dist(b[*y], b[(*y + 1) % b.len()], p))).unwrap_or(0);
            let d = sub2(b[(k + 1) % b.len()], b[k]);
            k as f64 + (dot2(sub2(p, b[k]), d) / dot2(d, d).max(1e-300)).clamp(0.0, 1.0)
        };
        let text = |i: Id| matches!(self.curves[&i].shape, Shape::Text { .. });
        for i in 0..lines.len() {
            for j in i + 1..lines.len() {
                if !bounds[i].touches(&bounds[j], 1e-6) || (lines[i].id == lines[j].id && text(lines[i].id)) {
                    continue;
                }
                let (a, b) = (lines[i].id, lines[j].id);
                let hits = if exact(a) && exact(b) {
                    let v = match (self.line(a), self.round(a), self.line(b), self.round(b)) {
                        (Some(l), _, Some(m), _) => match line_line(l, m) {
                            Some(p) => vec![p],
                            None => vec![l.0, l.1, m.0, m.1],
                        },
                        (Some(l), _, _, Some(r)) | (_, Some(r), Some(l), _) => line_circle(l, r),
                        (_, Some(r), _, Some(s)) => {
                            let mut v = circle_circle(r, s);
                            // Bögen desselben Kreises können sich überdecken.
                            v.extend([a, b].iter().filter_map(|i| self.ends(*i)).flatten().map(|p| self.pt(p)));
                            v
                        }
                        _ => vec![],
                    };
                    v.into_iter().filter(|p| self.near(a, *p) < SNAP && self.near(b, *p) < SNAP).collect()
                } else {
                    poly_hits(&base[i], lines[i].closed, &base[j], lines[j].closed)
                };
                for p in hits {
                    for k in [i, j] {
                        let t = place(&lines[k], &base[k], p);
                        lines[k].pts.push((t, p));
                    }
                }
            }
        }
        let mut net = Net { pts: vec![], grid: HashMap::new() };
        // Kreuzungen und Enden zuerst, damit Zwischenpunkte sich nach ihnen richten.
        for (l, b) in lines.iter().zip(&base) {
            l.pts[b.len()..].iter().for_each(|p| _ = net.id(p.1));
            if !l.closed {
                [b[0], b[b.len() - 1]].iter().for_each(|p| _ = net.id(*p));
            }
        }
        let mut segs: HashMap<(u32, u32), Seg> = HashMap::new();
        for l in &mut lines {
            l.pts.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut v: Vec<u32> = l.pts.iter().map(|p| net.id(p.1)).collect();
            if l.closed {
                v.push(v[0]);
            }
            for w in v.windows(2).filter(|w| w[0] != w[1]) {
                segs.entry((w[0].min(w[1]), w[0].max(w[1]))).or_insert(Seg { a: w[0], b: w[1], src: (l.id, l.kind) });
            }
        }
        let mut segs: Vec<Seg> = segs.into_values().collect();
        segs.sort_by_key(|s| (s.src.0, s.a, s.b));
        faces(&net.pts, segs)
    }
    /// Profile ohne die, die nur als Loch in einem anderen liegen: jede zweite Verschachtelung.
    pub fn solid_regions(&self) -> Vec<Region> {
        let all = self.regions();
        let depth = |r: &Region| {
            let p = r.point();
            all.iter().filter(|o| o.outer.area() > r.outer.area() + 1e-9 && inside(&o.outer.pts, p)).count()
        };
        all.iter().filter(|r| depth(r) % 2 == 0).cloned().collect()
    }
}

/// Skizze aus Linienzügen, etwa aus einem Import.
pub fn from_lines(on: PlaneRef, lines: &[(Vec<V2>, bool)]) -> Sketch {
    let mut s = Sketch::new(on);
    for (p, closed) in lines {
        if p.len() == 2 {
            s.add_line(p[0], p[1]);
        } else if p.len() > 2 && (!closed || area2(p).abs() > 1e-9) {
            s.add(Shape::Fixed { p: p.clone(), closed: *closed, arc: None, link: None });
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sketch::At;

    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 3e-3 * b.abs().max(1.0), "{a} statt {b}");
    }

    #[test]
    fn overlapping_shapes() {
        let mut s = Sketch::default();
        s.add_rect([0.0, 0.0], [10.0, 10.0]);
        s.add_circle([10.0, 5.0], 3.0);
        s.add_circle([4.0, 5.0], 1.0);
        s.add_line([-5.0, 20.0], [30.0, 20.0]);
        let r = s.regions();
        assert_eq!(r.len(), 4);
        let half = PI * 4.5;
        near(r[0].area(), 100.0 - half - PI);
        assert_eq!(r[0].holes.len(), 1);
        near(r[1].area(), half);
        near(r[2].area(), half);
        near(r[3].area(), PI);
        let m = merge(&[&r[0], &r[1], &r[2]]);
        assert_eq!((m.len(), m[0].holes.len()), (1, 1));
        near(m[0].area(), 100.0 + half - PI);
        // Verweise finden dasselbe Profil nach einer Änderung.
        let refs: Vec<RegionRef> = r.iter().map(RegionRef::to).collect();
        s.shift(&s.curves.keys().copied().collect::<Vec<_>>(), [3.0, 1.0]);
        let q = s.regions();
        assert!(refs.iter().enumerate().all(|(i, f)| (q[f.find(&q).unwrap()].area() - r[i].area()).abs() < 1e-6));
    }
    #[test]
    fn slot_ring_and_text() {
        let mut s = Sketch::default();
        s.add_slot([0.0, 0.0], [20.0, 0.0], 8.0).unwrap();
        let r = s.regions();
        assert_eq!(r.len(), 1);
        near(r[0].area(), 160.0 + PI * 16.0);
        assert_eq!(r[0].curves().len(), 4);
        s.add_circle([50.0, 0.0], 5.0);
        s.add_circle([50.0, 0.0], 3.0);
        assert_eq!((s.regions().len(), s.solid_regions().len()), (3, 2));
        // Berührende Kreise und eine Gerade durch die Mitte.
        let mut s = Sketch::default();
        s.add_circle([0.0, 0.0], 5.0);
        s.add_circle([10.0, 0.0], 5.0);
        s.add_line([-6.0, 0.0], [16.0, 0.0]);
        assert_eq!(s.regions().len(), 4);
        let mut s = Sketch::default();
        let at = s.point(At::New([0.0, 0.0]));
        s.add(Shape::Text { at, text: "Bo8".into(), font: String::new(), size: 20.0, bold: false, italic: false, angle: 0.0 });
        let r = s.solid_regions();
        assert_eq!((r.len(), r.iter().map(|r| r.holes.len()).sum::<usize>()), (3, 5));
        assert!(r.iter().map(|r| r.area()).sum::<f64>() > 100.0);
    }
}
