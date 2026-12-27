//! Sichtbare und verdeckte Linien einer Ansicht, genau gerechnet statt aus einem Bild gelesen.
//!
//! Jede Kante wird an den Rändern der Dreiecke geteilt, die vor ihr liegen. Doppelte Linien fallen weg,
//! Stücke eines Kreises werden wieder echte Bögen.

use super::Path;
use crate::math::*;
use crate::model::circle_of;
use crate::refs::BodyId;
use crate::solid::Solid;
use rayon::prelude::*;
use std::collections::HashMap;

/// Woher eine Linie stammt: Kante oder Umriss einer Fläche.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Src {
    Edge(BodyId, usize),
    Face(BodyId, u32),
}
impl Src {
    pub fn body(self) -> BodyId {
        match self {
            Src::Edge(b, _) | Src::Face(b, _) => b,
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Sort {
    Seen,
    /// Weicher Übergang zwischen zwei Flächen.
    Soft,
    Hidden,
}
/// Linie in Millimetern des Modells, gemessen von der Mitte der Ansicht.
#[derive(Clone, Debug)]
pub struct Stroke {
    pub path: Path,
    pub sort: Sort,
    pub src: Src,
}

/// Zug aus Punkten, bevor geprüft ist, was davon zu sehen ist.
struct Chain {
    pts: Vec<V3>,
    src: Src,
    soft: bool,
    /// Umrisse runder Flächen; echte Kanten gehen vor.
    rim: bool,
}
/// Dreieck, das zum Betrachter zeigt.
struct Tri {
    p: [V2; 3],
    /// Tiefe als `z = a·x + b·y + c`.
    z: V3,
    /// Geht es an dieser Seite mit einem Dreieck weiter, das auch nach vorn zeigt?
    on: [bool; 3],
}
struct Grid {
    o: V2,
    cell: f64,
    n: [usize; 2],
    cells: Vec<Vec<u32>>,
}
impl Grid {
    fn new(lo: V2, hi: V2, count: usize) -> Grid {
        let s = sub2(hi, lo).map(|v| v.max(1e-6));
        let cell = (s[0] * s[1] / (count.clamp(16, 250_000) as f64)).sqrt().max(s[0].max(s[1]) / 800.0);
        let n = s.map(|v| (v / cell) as usize + 1);
        Grid { o: lo, cell, n, cells: vec![vec![]; n[0] * n[1]] }
    }
    fn at(&self, v: f64, k: usize) -> usize {
        (((v - self.o[k]) / self.cell).max(0.0) as usize).min(self.n[k] - 1)
    }
    fn put(&mut self, lo: V2, hi: V2, id: u32) {
        let (a, b) = ([self.at(lo[0], 0), self.at(lo[1], 1)], [self.at(hi[0], 0), self.at(hi[1], 1)]);
        for y in a[1]..=b[1] {
            for x in a[0]..=b[0] {
                self.cells[y * self.n[0] + x].push(id);
            }
        }
    }
    /// Alles in den Zellen, die eine Strecke berührt.
    fn along(&self, a: V2, b: V2, pad: f64) -> Vec<u32> {
        let (a, b) = if a[0] <= b[0] { (a, b) } else { (b, a) };
        let (x0, x1) = (self.at(a[0] - pad, 0), self.at(b[0] + pad, 0));
        let mut out = vec![];
        for x in x0..=x1 {
            // Höhen, die die Strecke in dieser Spalte durchläuft
            let w = b[0] - a[0];
            let y = |at: f64| if w < 1e-12 { None } else { Some(a[1] + (b[1] - a[1]) * ((at - a[0]) / w).clamp(0.0, 1.0)) };
            let left = self.o[0] + x as f64 * self.cell;
            let (p, q) = (y(left - pad).unwrap_or(a[1]), y(left + self.cell + pad).unwrap_or(b[1]));
            for y in self.at(p.min(q) - pad, 1)..=self.at(p.max(q) + pad, 1) {
                out.extend_from_slice(&self.cells[y * self.n[0] + x]);
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }
}
/// Zieht aus `[0, 1]` alle Abschnitte ab.
fn open(mut cut: Vec<[f64; 2]>, least: f64) -> Vec<[f64; 2]> {
    cut.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let (mut at, mut out) = (0.0, vec![]);
    for [a, b] in cut {
        if a - at > least {
            out.push([at, a]);
        }
        at = b.max(at);
    }
    if 1.0 - at > least {
        out.push([at, 1.0]);
    }
    out
}
/// Engt `[lo, hi]` auf den Teil ein, in dem eine Größe mindestens `least` ist; sie läuft gleichmäßig von `a` nach `b`.
fn clip(r: &mut [f64; 2], a: f64, b: f64, least: f64) {
    let (a, b) = (a - least, b - least);
    match (a >= 0.0, b >= 0.0) {
        (true, true) => {}
        (false, false) => r[1] = -1.0,
        (true, false) => r[1] = r[1].min(a / (a - b)),
        (false, true) => r[0] = r[0].max(a / (a - b)),
    }
}

/// Alle Linien der Körper, gesehen auf den Rahmen: x nach rechts, y nach oben. `skip` lässt Kanten zwischen zwei Flächen weg.
pub fn draw(parts: &[(BodyId, &Solid)], f: &Frame, hidden: bool, soft: bool, skip: &(dyn Fn(&Solid, usize) -> bool + Sync)) -> Vec<Stroke> {
    let n = f.n();
    let eye = |p: V3| {
        let q = f.to2(p);
        [q[0], q[1], f.height(p)]
    };
    let flat = |p: V3| [p[0], p[1]];
    let all = Bounds::of(parts.iter().flat_map(|p| &p.1.verts).map(|p| eye(*p)));
    if all.is_empty() {
        return vec![];
    }
    let size = len(all.size()).max(1e-3);
    let (tol, deep) = (size * 2e-7, size * 1e-5);
    let mut tris: Vec<Tri> = vec![];
    let mut chains: Vec<Chain> = vec![];
    for (id, s) in parts {
        let v: Vec<V3> = s.verts.par_iter().map(|p| eye(*p)).collect();
        let slope: Vec<f64> = (0..s.tris.len()).into_par_iter().map(|i| dot(s.tri_normal(i), n)).collect();
        let front = |i: usize| slope[i] > 1e-6;
        let mut half: HashMap<(u32, u32), u32> = HashMap::with_capacity(s.tris.len() * 3);
        for (i, t) in s.tris.iter().enumerate() {
            (0..3).for_each(|k| _ = half.insert((t[k], t[(k + 1) % 3]), i as u32));
        }
        let across = |t: &[u32; 3], k: usize| half.get(&(t[(k + 1) % 3], t[k])).map(|i| *i as usize);
        // Kanten zwischen Flächen, dazu Umrisse, an denen die Fläche sich wegdreht
        let feature = |i: usize| !s.edges()[i].smooth && !skip(s, i);
        let mut taken: std::collections::HashSet<(u32, u32)> = Default::default();
        for (i, e) in s.edges().iter().enumerate() {
            let sharp = feature(i);
            if sharp || !e.smooth {
                e.pts.windows(2).for_each(|w| _ = taken.insert((w[0].min(w[1]), w[0].max(w[1]))));
                if let (true, Some(a), Some(b)) = (e.closed, e.pts.first(), e.pts.last()) {
                    taken.insert((*a.min(b), *a.max(b)));
                }
            }
            if sharp || (soft && e.smooth) {
                chains.push(Chain { pts: s.edge_pts(e).into_iter().map(eye).collect(), src: Src::Edge(*id, i), soft: !sharp, rim: false });
            }
        }
        let mut rims: HashMap<u32, Vec<(u32, u32)>> = HashMap::new();
        for (i, t) in s.tris.iter().enumerate().filter(|x| front(x.0)) {
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                if across(t, k).is_some_and(|j| !front(j)) && !taken.contains(&(a.min(b), a.max(b))) {
                    // Gehört zur runden der beiden Flächen
                    let j = across(t, k).unwrap_or(i);
                    let round = |t: usize| !matches!(s.faces[s.of[t] as usize].surf, crate::solid::Surf::Plane { .. });
                    rims.entry(s.of[if round(i) || !round(j) { i } else { j }]).or_default().push((a, b));
                }
            }
            let p = t.map(|v_| v[v_ as usize]);
            let q = p.map(flat);
            let d = cross2(sub2(q[1], q[0]), sub2(q[2], q[0]));
            if d > 1e-14 {
                // Ebene durch die drei Ecken
                let (u, w) = (sub(p[1], p[0]), sub(p[2], p[0]));
                let (a, b) = ((u[2] * w[1] - w[2] * u[1]) / d, (w[2] * u[0] - u[2] * w[0]) / d);
                tris.push(Tri { p: q, z: [a, b, p[0][2] - a * p[0][0] - b * p[0][1]], on: [0, 1, 2].map(|k| across(t, k).is_some_and(front)) });
            }
        }
        let mut rims: Vec<_> = rims.into_iter().collect();
        rims.sort_unstable_by_key(|r| r.0);
        for (face, segs) in rims {
            for pts in join(&segs) {
                chains.push(Chain { pts: pts.into_iter().map(|p| v[p as usize]).collect(), src: Src::Face(*id, face), soft: false, rim: true });
            }
        }
    }
    // Liegen Linien aufeinander, bleibt die gerade.
    chains.sort_by_key(|c| (c.soft, c.rim, c.pts.len() > 2));
    let mut grid = Grid::new(flat(all.min), flat(all.max), tris.len());
    for (i, t) in tris.iter().enumerate() {
        let (lo, hi) = (|k: usize| t.p.iter().map(|p| p[k]).fold(f64::INFINITY, f64::min), |k: usize| t.p.iter().map(|p| p[k]).fold(f64::NEG_INFINITY, f64::max));
        grid.put([lo(0), lo(1)], [hi(0), hi(1)], i as u32);
    }
    // Was liegt davor?
    let seen: Vec<Vec<Vec<[f64; 2]>>> = chains
        .par_iter()
        .map(|c| {
            c.pts
                .windows(2)
                .map(|w| {
                    let (a, b) = (flat(w[0]), flat(w[1]));
                    let l = dist2(a, b);
                    if l < tol * 4.0 {
                        return vec![];
                    }
                    let mut cut = vec![];
                    for i in grid.along(a, b, tol) {
                        let t = &tris[i as usize];
                        let mut r = [0.0, 1.0];
                        for k in 0..3 {
                            let (p, d) = (t.p[k], sub2(t.p[(k + 1) % 3], t.p[k]));
                            let d = unit2(d);
                            clip(&mut r, cross2(d, sub2(a, p)), cross2(d, sub2(b, p)), if t.on[k] { -tol * 0.01 } else { tol });
                        }
                        let z = |p: V3| t.z[0] * p[0] + t.z[1] * p[1] + t.z[2] - p[2];
                        clip(&mut r, z(w[0]), z(w[1]), deep);
                        if r[1] > r[0] {
                            cut.push(r);
                        }
                    }
                    // Stummel, die nur aus der Schwelle für die Tiefe entstehen, zählen nicht.
                    open(cut, (deep * 4.0 / l).min(0.5))
                })
                .collect()
        })
        .collect();
    // Deckungsgleiche Linien nur einmal: erst die sichtbaren, dann was von den verdeckten übrig bleibt
    let near = size * 1e-5;
    let mut done: Vec<[V2; 2]> = vec![];
    let mut kept = Grid::new(flat(all.min), flat(all.max), chains.iter().map(|c| c.pts.len()).sum());
    let mut out = vec![];
    for back in [false, true] {
        if back && !hidden {
            break;
        }
        for (c, vis) in chains.iter().zip(&seen) {
            if back && c.soft {
                continue;
            }
            let mut pieces: Vec<(usize, [f64; 2])> = vec![];
            for (i, w) in c.pts.windows(2).enumerate() {
                let (a, b) = (flat(w[0]), flat(w[1]));
                let l = dist2(a, b);
                if l < tol * 4.0 {
                    continue;
                }
                let least = (tol * 8.0 / l).min(0.5);
                let mut cut: Vec<[f64; 2]> = if back { vis[i].clone() } else { open(vis[i].clone(), least) };
                for j in kept.along(a, b, near) {
                    let [p, q] = done[j as usize];
                    let (d, m) = (unit2(sub2(q, p)), dist2(p, q));
                    let (h0, h1) = (cross2(d, sub2(a, p)), cross2(d, sub2(b, p)));
                    if (h1 - h0).abs() > l * 1e-3 {
                        continue;
                    }
                    let (s0, s1) = (dot2(d, sub2(a, p)), dot2(d, sub2(b, p)));
                    let mut r = [0.0, 1.0];
                    for (x, y, least) in [(h0, h1, -near), (-h0, -h1, -near), (s0, s1, 0.0), (-s0, -s1, -m)] {
                        clip(&mut r, x, y, least);
                    }
                    if r[1] > r[0] {
                        cut.push(r);
                    }
                }
                for r in open(cut, least) {
                    // Gleich merken: Ein Kreis von der Seite läuft auf sich selbst zurück.
                    let s = [lerp2(a, b, r[0]), lerp2(a, b, r[1])];
                    kept.put([s[0][0].min(s[1][0]), s[0][1].min(s[1][1])], [s[0][0].max(s[1][0]), s[0][1].max(s[1][1])], done.len() as u32);
                    done.push(s);
                    pieces.push((i, r));
                }
            }
            let sort = if back { Sort::Hidden } else if c.soft { Sort::Soft } else { Sort::Seen };
            out.extend(shapes(c, &pieces, tol).into_iter().map(|path| Stroke { path, sort, src: c.src }));
        }
    }
    out
}
/// Verbindet gerichtete Strecken zu Zügen.
pub fn join(segs: &[(u32, u32)]) -> Vec<Vec<u32>> {
    let mut next: HashMap<u32, Vec<usize>> = HashMap::new();
    let mut into: HashMap<u32, usize> = HashMap::new();
    for (i, (a, b)) in segs.iter().enumerate() {
        next.entry(*a).or_default().push(i);
        *into.entry(*b).or_default() += 1;
    }
    let mut used = vec![false; segs.len()];
    let mut out = vec![];
    // Erst Züge mit freiem Anfang, dann was im Kreis läuft
    let order = (0..segs.len()).filter(|i| !into.contains_key(&segs[*i].0)).chain(0..segs.len());
    for i in order.collect::<Vec<_>>() {
        if used[i] {
            continue;
        }
        let (mut at, mut pts) = (i, vec![segs[i].0]);
        loop {
            used[at] = true;
            pts.push(segs[at].1);
            match next.get(&segs[at].1).and_then(|l| l.iter().find(|j| !used[**j])) {
                Some(j) if segs[at].1 != pts[0] => at = *j,
                _ => break,
            }
        }
        out.push(pts);
    }
    out
}
/// Setzt die Stücke eines Zugs wieder zusammen und erkennt Geraden und Bögen.
fn shapes(c: &Chain, pieces: &[(usize, [f64; 2])], tol: f64) -> Vec<Path> {
    let n = c.pts.len();
    let at = |i: usize, t: f64| lerp2([c.pts[i][0], c.pts[i][1]], [c.pts[i + 1][0], c.pts[i + 1][1]], t);
    let mut runs: Vec<Vec<V2>> = vec![];
    let mut end = None;
    for (i, [a, b]) in pieces {
        if end != Some((*i, *a)) {
            runs.push(vec![at(*i, *a)]);
        }
        if let Some(r) = runs.last_mut() {
            r.push(at(*i, *b));
        }
        end = Some(if *b == 1.0 { (i + 1, 0.0) } else { (*i, *b) });
    }
    let closed = n > 3 && dist(c.pts[0], c.pts[n - 1]) < 1e-9;
    if closed && runs.len() > 1 && pieces[0].0 == 0 && pieces[0].1[0] == 0.0 && end == Some((n - 1, 0.0)) {
        let first = runs.remove(0);
        if let Some(l) = runs.last_mut() {
            l.extend(first.into_iter().skip(1));
        }
    }
    let whole: Vec<V3> = c.pts.iter().map(|p| [p[0], p[1], 0.0]).collect();
    let round = circle_of(&c.pts, closed).filter(|c| c.1[2].abs() > 0.999_999).map(|c| ([c.0[0], c.0[1]], c.2)).or_else(|| if n > 6 { circle_of(&whole, closed).map(|c| ([c.0[0], c.0[1]], c.2)) } else { None });
    runs.into_iter().map(|r| shape(r, round, tol)).collect()
}
fn shape(mut p: Vec<V2>, round: Option<(V2, f64)>, tol: f64) -> Path {
    let last = p.len() - 1;
    if let Some((c, r)) = round {
        let w: f64 = p.windows(2).map(|w| cross2(sub2(w[0], c), sub2(w[1], c)).atan2(dot2(sub2(w[0], c), sub2(w[1], c)))).sum();
        let full = last > 2 && dist2(p[0], p[last]) < tol.max(1e-9) * 10.0;
        return Path::Arc { c, r, a: angle2(sub2(p[0], c)), w: if full { TAU } else { w } };
    }
    // Punkte auf einer Geraden sind überflüssig.
    let mut keep = vec![p[0]];
    for i in 1..last {
        let (a, b) = (keep[keep.len() - 1], p[i + 1]);
        let d = unit2(sub2(b, a));
        if cross2(d, sub2(p[i], a)).abs() > tol * 5.0 || dot2(d, sub2(p[i], a)) < 0.0 || dot2(sub2(b, p[i]), d) < 0.0 {
            keep.push(p[i]);
        }
    }
    keep.push(p[last]);
    p = keep;
    Path::Poly(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::make::{Prim, primitive};
    use crate::solid::{Op, boolean};

    fn count(l: &[Stroke], s: Sort) -> (usize, usize) {
        let v = l.iter().filter(|x| x.sort == s);
        (v.clone().filter(|x| matches!(x.path, Path::Poly(_))).count(), v.filter(|x| matches!(x.path, Path::Arc { .. })).count())
    }
    fn total(l: &[Stroke], s: Sort) -> f64 {
        l.iter().filter(|x| x.sort == s).map(|x| x.path.len()).sum()
    }
    const B: BodyId = BodyId(1, 0);
    fn see(s: &Solid, f: &Frame) -> Vec<Stroke> {
        draw(&[(B, s)], f, true, false, &|_, _| false)
    }

    #[test]
    fn plate_with_a_hole() {
        let plate = primitive(Prim::Box, [40.0, 30.0, 10.0], &Frame::XY, 1).unwrap();
        let pin = primitive(Prim::Cylinder, [12.0, 30.0, 0.0], &Frame::XY.shifted(-5.0), 2).unwrap();
        let s = boolean(&plate, &pin, Op::Cut).unwrap();
        // Von oben: Rechteck und ein echter Kreis, unten liegt alles genau darunter.
        let top = see(&s, &Frame::XY);
        assert_eq!((count(&top, Sort::Seen), count(&top, Sort::Hidden)), ((4, 1), (0, 0)), "{top:?}");
        let Some(Path::Arc { r, w, .. }) = top.iter().map(|x| &x.path).find(|p| matches!(p, Path::Arc { .. })) else { panic!() };
        assert!((r - 6.0).abs() < 1e-6 && (w - TAU).abs() < 1e-9);
        // Von vorn: Die Bohrung ist verdeckt, zu sehen an zwei gestrichelten Linien.
        let front = see(&s, &Frame::XZ);
        assert_eq!(count(&front, Sort::Seen), (4, 0), "{front:?}");
        assert!((total(&front, Sort::Hidden) - 20.0).abs() < 0.01, "{front:?}");
        // Schräg sind drei Kanten des Quaders verdeckt.
        let iso = Frame::on([0.0; 3], [1.0, -1.0, 1.0]);
        let plain = see(&plate, &iso);
        assert_eq!((count(&plain, Sort::Seen).0, count(&plain, Sort::Hidden).0), (9, 3), "{plain:?}");
    }
    #[test]
    fn one_body_covers_another() {
        let a = primitive(Prim::Box, [20.0, 20.0, 20.0], &Frame::XY, 1).unwrap();
        let ball = primitive(Prim::Sphere, [10.0, 0.0, 0.0], &Frame::XY.shifted(-20.0), 2).unwrap();
        let l = draw(&[(B, &a), (BodyId(2, 0), &ball)], &Frame::XY, true, false, &|_, _| false);
        assert!(l.iter().all(|x| (x.sort == Sort::Hidden) == (x.src == Src::Face(BodyId(2, 0), 0))), "{l:?}");
        assert!(l.iter().any(|x| x.sort == Sort::Hidden));
        // Ohne den Quader davor ist die Kugel ein Kreis.
        let l = see(&ball, &Frame::XY);
        assert!((total(&l, Sort::Seen) - TAU * 5.0).abs() < 0.05, "{l:?}");
    }
    #[test]
    fn turned_views_of_round_parts() {
        let s = primitive(Prim::Cylinder, [20.0, 40.0, 0.0], &Frame::XY, 1).unwrap();
        let side = see(&s, &Frame::XZ);
        // Deckel und Boden von der Seite sind Striche, dazu zwei Umrisse.
        assert_eq!((count(&side, Sort::Seen).1, count(&side, Sort::Hidden)), (0, (0, 0)), "{side:?}");
        assert!((total(&side, Sort::Seen) - 120.0).abs() < 0.1, "{}", total(&side, Sort::Seen));
        let iso = see(&s, &Frame::on([0.0; 3], [1.0, -1.0, 1.0]));
        assert!(total(&iso, Sort::Hidden) > 20.0 && total(&iso, Sort::Hidden) < 32.0, "{}", total(&iso, Sort::Hidden));
    }
}
