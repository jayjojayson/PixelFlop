//! Baut Körper aus Querschnitten: Extrudieren, Drehen, Führen, Verbinden, dazu Grundkörper, Gewinde und Reliefs.

use crate::Error;
use crate::math::*;
use crate::patch::Patch;
use crate::solid::{Builder, Name, Op, Solid, Surf, boolean};
use manifold_rust::linalg::Vec2;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Form eines Randstücks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Trace {
    Line,
    Arc { c: V2, r: f64 },
    Free,
}
/// Geschlossener Rand; Abschnitt `i` führt von Punkt `i` zum nächsten.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Loop {
    pub pts: Vec<V2>,
    /// Kurve der Skizze und Form je Abschnitt.
    pub src: Vec<(u32, Trace)>,
}
impl Loop {
    pub fn area(&self) -> f64 {
        area2(&self.pts)
    }
    pub fn flip(&mut self) {
        self.pts.reverse();
        self.src.reverse();
        self.src.rotate_left(1);
    }
    /// Nach außen (bei Gegenuhrzeigersinn) versetzt, mit scharfen Ecken.
    pub fn offset(&self, d: f64) -> Loop {
        let n = self.pts.len();
        let dir = |i: usize| unit2(sub2(self.pts[(i + 1) % n], self.pts[i % n]));
        let pts = (0..n)
            .map(|i| {
                let (a, b) = (dir(i + n - 1), dir(i));
                let (na, nb) = ([a[1], -a[0]], [b[1], -b[0]]);
                let m = add2(na, nb);
                add2(self.pts[i], mul2(m, d / (1.0 + dot2(na, nb)).max(0.05)))
            })
            .collect();
        Loop { pts, src: self.src.clone() }
    }
    pub fn circle(c: V2, r: f64, id: u32) -> Loop {
        let n = segments(r);
        Loop { pts: (0..n).map(|i| polar(c, r, TAU * i as f64 / n as f64)).collect(), src: vec![(id, Trace::Arc { c, r }); n] }
    }
    pub fn polygon(pts: Vec<V2>) -> Loop {
        Loop { src: (0..pts.len() as u32).map(|i| (i, Trace::Line)).collect(), pts }
    }
}
pub fn area2(p: &[V2]) -> f64 {
    (0..p.len()).map(|i| cross2(p[i], p[(i + 1) % p.len()])).sum::<f64>() / 2.0
}
/// Liegt der Punkt im Vieleck?
pub fn inside(p: &[V2], q: V2) -> bool {
    let mut on = false;
    for i in 0..p.len() {
        let (a, b) = (p[i], p[(i + 1) % p.len()]);
        if (a[1] > q[1]) != (b[1] > q[1]) && q[0] < (b[0] - a[0]) * (q[1] - a[1]) / (b[1] - a[1]) + a[0] {
            on = !on;
        }
    }
    on
}

/// Fläche mit Löchern: außen gegen, innen mit dem Uhrzeigersinn.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Region {
    pub outer: Loop,
    pub holes: Vec<Loop>,
    pub sheet: Sheet,
}
/// Wird aus dem Rand ein Körper oder nur eine Fläche?
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sheet {
    #[default]
    Full,
    /// Geschlossener Rand ohne Boden und Deckel.
    Tube,
    /// Offener Linienzug; der letzte Abschnitt fehlt.
    Open,
}
impl Region {
    pub fn new(mut outer: Loop, mut holes: Vec<Loop>) -> Region {
        if outer.area() < 0.0 {
            outer.flip();
        }
        holes.iter_mut().filter(|h| h.area() > 0.0).for_each(Loop::flip);
        Region { outer, holes, sheet: Sheet::Full }
    }
    /// Linienzug, aus dem eine Fläche entsteht.
    pub fn line(outer: Loop, closed: bool) -> Region {
        Region { outer, holes: vec![], sheet: if closed { Sheet::Tube } else { Sheet::Open } }
    }
    /// Teilt gerade Randstücke in so viele Abschnitte, wie `n` für ihre Länge verlangt.
    pub fn split(&self, n: &dyn Fn(f64) -> usize) -> Region {
        let cut = |l: &Loop| {
            let mut o = Loop::default();
            for i in 0..l.pts.len() {
                let (a, b) = (l.pts[i], l.pts[(i + 1) % l.pts.len()]);
                let k = if l.src[i].1 == Trace::Line { n(dist2(a, b)).max(1) } else { 1 };
                for j in 0..k {
                    o.pts.push(if j == 0 { a } else { lerp2(a, b, j as f64 / k as f64) });
                    o.src.push(l.src[i]);
                }
            }
            o
        };
        Region { outer: cut(&self.outer), holes: self.holes.iter().map(cut).collect(), sheet: self.sheet }
    }
    pub fn loops(&self) -> impl Iterator<Item = &Loop> {
        std::iter::once(&self.outer).chain(&self.holes)
    }
    pub fn area(&self) -> f64 {
        self.loops().map(Loop::area).sum()
    }
    pub fn contains(&self, p: V2) -> bool {
        inside(&self.outer.pts, p) && !self.holes.iter().any(|h| inside(&h.pts, p))
    }
    /// Kurven, aus denen der Rand besteht.
    pub fn curves(&self) -> Vec<u32> {
        let mut v: Vec<u32> = self.loops().flat_map(|l| l.src.iter().map(|s| s.0)).collect();
        v.sort_unstable();
        v.dedup();
        v
    }
    /// Dreiecke über den hintereinander gezählten Randpunkten.
    pub fn fill(&self) -> Vec<[u32; 3]> {
        let p: Vec<Vec<Vec2>> = self.loops().map(|l| l.pts.iter().map(|p| Vec2::new(p[0], p[1])).collect()).collect();
        manifold_rust::polygon::triangulate(&p, -1.0, true).into_iter().map(|t| [t.x as u32, t.y as u32, t.z as u32]).collect()
    }
    /// Ein Punkt sicher im Inneren.
    pub fn point(&self) -> V2 {
        let all: Vec<V2> = self.loops().flat_map(|l| l.pts.iter().copied()).collect();
        self.fill()
            .iter()
            .map(|t| t.map(|i| all[i as usize]))
            .max_by(|a, b| area2(a).abs().total_cmp(&area2(b).abs()))
            .map_or([0.0; 2], |[a, b, c]| mul2(add2(add2(a, b), c), 1.0 / 3.0))
    }
}

pub const START: u32 = 1;
pub const END: u32 = 2;
/// Seitenflächen zählen ab hier, je Kurve in 64er-Schritten.
pub const SIDE: u32 = 64;
pub fn side(curve: u32, k: u32) -> u32 {
    SIDE + curve.wrapping_mul(64) + k.min(63)
}
fn name(feat: u32, part: u32) -> Name {
    Name { feat, part, copy: 0 }
}

/// Verbindet Querschnitte gleicher Punktzahl zu einem Körper.
pub(crate) struct Skin<'a> {
    pub region: &'a Region,
    pub rings: Vec<Vec<V3>>,
    /// Geht der letzte Querschnitt wieder in den ersten über?
    pub ring: bool,
    pub feat: u32,
}
impl Skin<'_> {
    pub fn build(&self, face: &dyn Fn(usize, u32, Trace, [V3; 4]) -> (u32, Surf)) -> Result<Solid, Error> {
        let mut b = Builder::default();
        let m = self.rings.len();
        let same = |a: V3, b: V3| dist(a, b) < 1e-9;
        // Punkte, die beim Drehen auf der Achse stehen bleiben, gibt es nur einmal.
        let mut ids: Vec<Vec<u32>> = vec![];
        for (i, r) in self.rings.iter().enumerate() {
            let v = r.iter().enumerate().map(|(k, p)| if i > 0 && same(self.rings[i - 1][k], *p) { ids[i - 1][k] } else { b.vert(*p) }).collect();
            ids.push(v);
        }
        if self.ring {
            for k in 0..self.rings[0].len() {
                if same(self.rings[m - 1][k], self.rings[0][k]) {
                    ids[m - 1][k] = ids[0][k];
                }
            }
        }
        let mut free: BTreeMap<u32, Cells> = BTreeMap::new();
        for i in 0..if self.ring { m } else { m - 1 } {
            let j = (i + 1) % m;
            let mut at = 0;
            for l in self.region.loops() {
                let n = l.pts.len();
                for s in 0..if self.region.sheet == Sheet::Open { n - 1 } else { n } {
                    let (p, q) = (at + s, at + (s + 1) % n);
                    let c = [self.rings[i][p], self.rings[i][q], self.rings[j][q], self.rings[j][p]];
                    let (part, surf) = face(i, l.src[s].0, l.src[s].1, c);
                    let f = b.face(name(self.feat, part), surf);
                    if surf == Surf::Free {
                        free.entry(f).or_insert_with(|| Cells { at, n, rows: vec![], cols: vec![] }).push(i, s);
                    }
                    b.quad(f, ids[i][p], ids[i][q], ids[j][q], ids[j][p]);
                }
                at += n;
            }
        }
        for (f, c) in free {
            b.faces[f as usize].patch = c.patch(&self.rings, self.ring);
        }
        if self.region.sheet != Sheet::Full {
            return Solid::sheet(b.verts, b.tris, b.of, b.faces);
        }
        if !self.ring {
            let tris = self.region.fill();
            for (part, r) in [(START, 0), (END, m - 1)] {
                let ring = &self.rings[r];
                let n = tris.iter().fold([0.0; 3], |s, t| add(s, cross(sub(ring[t[1] as usize], ring[t[0] as usize]), sub(ring[t[2] as usize], ring[t[0] as usize]))));
                let n = if part == START { mul(n, -1.0) } else { n };
                let f = b.face(name(self.feat, part), Surf::plane(ring[0], n));
                for t in &tris {
                    let [x, y, z] = t.map(|i| ids[r][i as usize]);
                    if part == START { b.tri(f, x, z, y) } else { b.tri(f, x, y, z) }
                }
            }
        }
        b.done()
    }
}
/// Vierecke einer freien Seite: welche Querschnitte und welche Abschnitte ihres Rands sie umfasst.
struct Cells {
    at: usize,
    n: usize,
    rows: Vec<usize>,
    cols: Vec<usize>,
}
impl Cells {
    fn push(&mut self, i: usize, s: usize) {
        if self.rows.last() != Some(&i) {
            self.rows.push(i);
        }
        if self.rows.len() == 1 {
            self.cols.push(s);
        }
    }
    /// Reihenfolge ohne Lücke; ein Ring darf irgendwo beginnen. Am Ende steht der Abschluss.
    fn chain(l: &[usize], n: usize, round: bool) -> Option<Vec<usize>> {
        let gaps: Vec<usize> = (0..l.len()).filter(|k| (l[*k] + 1) % n != l[(k + 1) % l.len()]).collect();
        let start = match gaps[..] {
            [] => 0,
            [k] => (k + 1) % l.len(),
            _ => return None,
        };
        if !round && start != 0 {
            return None;
        }
        let mut out: Vec<usize> = (0..l.len()).map(|k| l[(start + k) % l.len()]).collect();
        out.push(if round { (out[out.len() - 1] + 1) % n } else { out[out.len() - 1] + 1 });
        Some(out)
    }
    fn patch(&self, rings: &[Vec<V3>], ring: bool) -> Option<Arc<Patch>> {
        let (rows, cols) = (Self::chain(&self.rows, rings.len(), ring)?, Self::chain(&self.cols, self.n, true)?);
        // Der erste Abschnitt soll nicht mitten in einer geschlossenen Kurve mit Knick beginnen; das regelt `through`.
        let g: Vec<V3> = cols.iter().flat_map(|s| rows.iter().map(move |i| rings[*i][self.at + s])).collect();
        Patch::through(&g, [cols.len(), rows.len()], 1e-3).map(Arc::new)
    }
}
fn flat(c: [V3; 4]) -> Surf {
    let n = cross(sub(c[1], c[0]), sub(c[3], c[0]));
    let n = if len(n) > 1e-12 { n } else { cross(sub(c[2], c[1]), sub(c[3], c[1])) };
    Surf::plane(c[0], n)
}

/// Zieht einen Querschnitt gerade hoch, auf Wunsch mit Schräge in Grad (positiv: nach außen).
pub fn prism(r: &Region, f: &Frame, h: [f64; 2], taper: f64, feat: u32) -> Result<Solid, Error> {
    let up = h[1] - h[0];
    if up.abs() < 1e-7 {
        return Err(Error::ZeroHeight);
    }
    let k = taper.to_radians().tan() * up.abs();
    let top = if taper == 0.0 { r.clone() } else { Region { outer: r.outer.offset(k), holes: r.holes.iter().map(|l| l.offset(k)).collect(), sheet: r.sheet } };
    // Kippt der Rand um, ist die Schräge zu groß.
    if taper != 0.0 {
        for (a, b) in r.loops().zip(top.loops()) {
            let n = a.pts.len();
            if (0..n).any(|i| dot2(sub2(a.pts[(i + 1) % n], a.pts[i]), sub2(b.pts[(i + 1) % n], b.pts[i])) <= 0.0) {
                return Err(Error::Taper);
            }
        }
    }
    let ring = |r: &Region, h: f64| r.loops().flat_map(|l| l.pts.iter().map(|p| f.up(*p, h))).collect::<Vec<_>>();
    let (lo, n) = (f.shifted(h[0]), f.n());
    Skin { region: r, rings: vec![ring(r, h[0]), ring(&top, h[1])], ring: false, feat }.build(&|_, id, t, c| {
        let s = match t {
            Trace::Line => flat(c),
            Trace::Arc { c: m, r } if taper == 0.0 => Surf::Cylinder { o: lo.at(m), a: n, r },
            Trace::Arc { c: m, r } => {
                let r1 = dist(c[3], f.up(m, h[1]));
                Surf::Cone { o: mad(lo.at(m), n, r * up / (r - r1)), a: n, k: ((r - r1) / up).abs() }
            }
            Trace::Free => Surf::Free,
        };
        (side(id, 0), s)
    })
}

/// Zieht einen Querschnitt über Paare aus Höhe und Verdrehung im Bogenmaß; ohne `turn` wird er stattdessen verschoben.
pub fn stack(r: &Region, f: &Frame, levels: &[(f64, f64)], turn: bool, feat: u32) -> Result<Solid, Error> {
    if levels.len() == 2 && levels[0].1 == levels[1].1 {
        return prism(r, f, [levels[0].0, levels[1].0], 0.0, feat);
    }
    // Gerade Kanten teilen, damit die verwundenen Seiten dazwischen nicht durchhängen.
    let bend = levels.windows(2).map(|w| (w[1].1 - w[0].1).abs()).fold(0.0, f64::max);
    let r = &if turn { r.split(&|l| (l * bend / 4.0 / 0.01).ceil().min(64.0) as usize) } else { r.clone() };
    let rings = levels
        .iter()
        .map(|(h, a)| {
            let (s, c) = a.sin_cos();
            r.loops().flat_map(|l| l.pts.iter().map(|p| f.up(if turn { [p[0] * c - p[1] * s, p[0] * s + p[1] * c] } else { [p[0] + a, p[1]] }, *h))).collect()
        })
        .collect();
    Skin { region: r, rings, ring: false, feat }.build(&|_, id, t, c| {
        let s = match t {
            Trace::Arc { c: m, r } if turn && len2(m) < 1e-12 => Surf::Cylinder { o: f.o, a: f.n(), r },
            Trace::Line if !turn => flat(c),
            _ => Surf::Free,
        };
        (side(id, 0), s)
    })
}

/// Dreht einen Querschnitt um eine Achse in seiner Ebene.
pub fn revolve(r: &Region, f: &Frame, o: V2, d: V2, from: f64, angle: f64, feat: u32) -> Result<Solid, Error> {
    let d = unit2(d);
    if len2(d) < 0.5 || angle.abs() < 1e-6 {
        return Err(Error::ZeroHeight);
    }
    let away = |p: V2| cross2(d, sub2(p, o));
    let (lo, hi) = r.outer.pts.iter().fold((0.0f64, 0.0f64), |(a, b), p| (a.min(away(*p)), b.max(away(*p))));
    if lo < -1e-6 && hi > 1e-6 {
        return Err(Error::CrossesAxis);
    }
    let full = angle.abs() > 359.9999;
    let angle = if full { TAU } else { angle.to_radians() };
    let n = ((segments(hi.max(-lo)) as f64 * angle.abs() / TAU).ceil() as usize).max(3);
    let (o3, a3) = (f.at(o), unit(sub(f.at(add2(o, d)), f.at(o))));
    let rings = (0..if full { n } else { n + 1 })
        .map(|i| {
            let m = Map::turn(o3, a3, from.to_radians() + angle * i as f64 / n as f64);
            r.loops().flat_map(|l| l.pts.iter()).map(|p| if away(*p).abs() < 1e-7 { f.at(add2(o, mul2(d, dot2(sub2(*p, o), d)))) } else { m.at(f.at(*p)) }).collect()
        })
        .collect();
    Skin { region: r, rings, ring: full, feat }.build(&|_, id, t, c| {
        let to_axis = |p: V3| {
            let v = sub(p, o3);
            let h = dot(v, a3);
            (len(sub(v, mul(a3, h))), h)
        };
        let s = match t {
            Trace::Line => {
                let ((r0, h0), (r1, h1)) = (to_axis(c[0]), to_axis(c[1]));
                if (h1 - h0).abs() < 1e-7 {
                    Surf::plane(mad(o3, a3, h0), a3)
                } else if (r1 - r0).abs() < 1e-7 {
                    Surf::Cylinder { o: o3, a: a3, r: r0 }
                } else {
                    let k = (r1 - r0) / (h1 - h0);
                    Surf::Cone { o: mad(o3, a3, h0 - r0 / k), a: a3, k: k.abs() }
                }
            }
            Trace::Arc { c: m, r } => {
                let (big, h) = (away(m).abs(), dot2(sub2(m, o), d));
                if big < 1e-7 { Surf::Sphere { c: mad(o3, a3, h), r } } else { Surf::Torus { c: mad(o3, a3, h), a: a3, big, small: r } }
            }
            Trace::Free => Surf::Free,
        };
        (side(id, 0), s)
    })
}

/// Führt einen Querschnitt an einem Weg entlang. An Ecken entsteht ein Gehrungsschnitt.
pub fn sweep_along(r: &Region, f: &Frame, path: &[(V3, u32)], closed: bool, twist: f64, feat: u32) -> Result<Solid, Error> {
    let mut path: Vec<(V3, u32)> = path.to_vec();
    path.dedup_by(|a, b| dist(a.0, b.0) < 1e-7);
    if closed && path.len() > 2 && dist(path[0].0, path[path.len() - 1].0) < 1e-6 {
        path.pop();
    }
    let n = path.len();
    if n < 2 {
        return Err(Error::Empty);
    }
    // Der Querschnitt darf irgendwo auf dem Weg liegen; geführt wird er vom Anfang aus.
    let first = r.loops().flat_map(|l| l.pts.iter()).map(|p| f.at(*p)).collect::<Vec<_>>();
    let near = (0..n).min_by(|a, b| f.height(path[*a].0).abs().total_cmp(&f.height(path[*b].0).abs())).unwrap_or(0);
    if near != 0 && !closed {
        if near == n - 1 {
            path.reverse();
            // Die Kurvennummer gehört zum Abschnitt hinter dem Punkt.
            for i in 0..n - 1 {
                path[i].1 = path[i + 1].1;
            }
            return sweep_along(r, f, &path, closed, twist, feat);
        }
        return Err(Error::PathStart);
    }
    if closed {
        path.rotate_left(near);
    }
    let dir = |i: usize| unit(sub(path[(i + 1) % n].0, path[i % n].0));
    if dot(dir(0), f.n()).abs() < 0.05 {
        return Err(Error::PathStart);
    }
    let project = |ring: &[V3], d: V3, p: V3, m: V3| -> Option<Vec<V3>> {
        let k = dot(d, m);
        (k.abs() > 0.05).then(|| ring.iter().map(|q| mad(*q, d, dot(sub(p, *q), m) / k)).collect())
    };
    let plane = |i: usize| {
        if !closed && i == 0 {
            return if dot(dir(0), f.n()).abs() > 0.999_999 { dir(0) } else { f.n() };
        }
        if !closed && i == n - 1 { dir(n - 2) } else { unit(add(dir(i + n - 1), dir(i))) }
    };
    let total: f64 = (0..n - 1).map(|i| dist(path[i].0, path[i + 1].0)).sum();
    let mut rings = vec![project(&first, dir(0), path[0].0, plane(0)).ok_or(Error::PathStart)?];
    for i in 1..n {
        let d = dir(i - 1);
        let mut ring = project(&rings[i - 1], d, path[i].0, plane(i)).ok_or(Error::PathBend)?;
        if twist != 0.0 {
            let l = dist(path[i - 1].0, path[i].0);
            let m = Map::turn(path[i].0, plane(i), twist.to_radians() * l / total);
            ring.iter_mut().for_each(|p| *p = m.at(*p));
        }
        // Ein zu enger Bogen lässt den Querschnitt rückwärts laufen.
        if twist == 0.0 && ring.iter().zip(&rings[i - 1]).any(|(a, b)| dot(sub(*a, *b), d) < -1e-6) {
            return Err(Error::PathBend);
        }
        rings.push(ring);
    }
    let sharp: Vec<u32> = (0..n)
        .scan(0u32, |k, i| {
            if i > 0 && (path[i].1 != path[i - 1].1 || dot(dir(i - 1), dir(i)) < 0.9) {
                *k += 1;
            }
            Some(*k)
        })
        .collect();
    let lone: Vec<bool> = (0..n).map(|i| sharp.iter().filter(|s| **s == sharp[i]).count() == if i + 1 < n && !closed && sharp[n - 1] == sharp[i] { 2 } else { 1 }).collect();
    Skin { region: r, rings, ring: closed, feat }.build(&|i, id, t, c| {
        let s = match t {
            _ if twist != 0.0 || !lone[i] => Surf::Free,
            Trace::Line => flat(c),
            Trace::Arc { c: m, r } if dot(dir(i), f.n()).abs() > 0.999_999 && i == 0 => Surf::Cylinder { o: f.at(m), a: dir(i), r },
            _ => Surf::Free,
        };
        (side(id, sharp[i]), s)
    })
}

/// Verbindet zwei oder mehr Querschnitte ohne Löcher.
pub fn loft(sections: &[(Region, Frame)], smooth: bool, closed: bool, feat: u32) -> Result<Solid, Error> {
    if sections.len() < 2 || (closed && sections.len() < 3) {
        return Err(Error::Sections);
    }
    if sections.iter().any(|s| !s.0.holes.is_empty()) {
        return Err(Error::SectionHoles);
    }
    let sheet = sections[0].0.sheet;
    if sections.iter().any(|s| s.0.sheet != sheet) {
        return Err(Error::Pick);
    }
    let open = sheet == Sheet::Open;
    let mut loops: Vec<Vec<V3>> = sections.iter().map(|(r, f)| r.outer.pts.iter().map(|p| f.at(*p)).collect()).collect();
    let mid = |l: &[V3]| mul(l.iter().fold([0.0; 3], |s, p| add(s, *p)), 1.0 / l.len() as f64);
    for i in 1..loops.len() {
        if open {
            let (p, q) = (&loops[i - 1], &loops[i]);
            let (a, b, c, d) = (p[0], p[p.len() - 1], q[0], q[q.len() - 1]);
            if dist(a, c) + dist(b, d) > dist(a, d) + dist(b, c) {
                loops[i].reverse();
            }
            continue;
        }
        let (a, b) = (mid(&loops[i - 1]), mid(&loops[i]));
        let turn = |l: &[V3], c: V3| l.windows(2).fold([0.0; 3], |s, w| add(s, cross(sub(w[0], c), sub(w[1], c))));
        if dot(turn(&loops[i - 1], a), turn(&loops[i], b)) < 0.0 {
            loops[i].reverse();
        }
        // Anfangspunkt so wählen, dass sich möglichst wenig verdreht.
        let start = unit(sub(loops[i - 1][0], a));
        let k = (0..loops[i].len()).max_by(|x, y| dot(unit(sub(loops[i][*x], b)), start).total_cmp(&dot(unit(sub(loops[i][*y], b)), start))).unwrap_or(0);
        loops[i].rotate_left(k);
    }
    let lengths: Vec<Vec<f64>> = loops
        .iter()
        .map(|l| {
            let mut s = vec![0.0];
            (0..if open { l.len() - 1 } else { l.len() }).for_each(|i| s.push(s[i] + dist(l[i], l[(i + 1) % l.len()])));
            let t = s[s.len() - 1];
            s.iter().map(|v| v / t).collect()
        })
        .collect();
    // Alle Ecken aller Querschnitte bleiben erhalten.
    let mut ts: Vec<f64> = lengths.iter().flat_map(|l| l[..if open { l.len() } else { l.len() - 1 }].iter().copied()).collect();
    ts.sort_by(f64::total_cmp);
    ts.dedup_by(|a, b| (*a - *b).abs() < 1e-5);
    let at = |i: usize, t: f64| {
        let (l, s) = (&loops[i], &lengths[i]);
        let k = s.partition_point(|v| *v <= t + 1e-9).clamp(1, s.len() - 1) - 1;
        lerp(l[k], l[(k + 1) % l.len()], ((t - s[k]) / (s[k + 1] - s[k]).max(1e-12)).clamp(0.0, 1.0))
    };
    let m = loops.len();
    // In sich verwundene Seiten so fein teilen, dass die Dreiecke ihnen folgen.
    let sag = (0..if closed { m } else { m - 1 })
        .flat_map(|i| (0..ts.len()).map(move |k| (i, k)))
        .map(|(i, k)| {
            let (j, a, b) = ((i + 1) % m, ts[k], if k + 1 < ts.len() { ts[k + 1] } else { 1.0 });
            // Knapp vor dem Umlauf, damit der letzte Abschnitt nicht zum Anfang springt.
            let b = b - 1e-9;
            len(add(sub(at(i, a), at(i, b)), sub(at(j, b), at(j, a)))) / 4.0
        })
        .fold(0.0, f64::max);
    let soft = smooth && m > 2;
    let sag = if soft { sag / 12.0 } else { sag };
    let fine = (sag / 0.02).sqrt().ceil().clamp(1.0, 24.0) as usize;
    if fine > 1 && ts.len() * fine <= 4000 {
        let spans = if open { ts.len() - 1 } else { ts.len() };
        let end = open.then_some(1.0);
        ts = (0..spans).flat_map(|k| { let (a, b) = (ts[k], ts.get(k + 1).copied().unwrap_or(1.0)); (0..fine).map(move |j| a + (b - a) * j as f64 / fine as f64) }).chain(end).collect();
    }
    let base: Vec<Vec<V3>> = (0..m).map(|i| ts.iter().map(|t| at(i, *t)).collect()).collect();
    let mut rings: Vec<Vec<V3>> = vec![];
    let steps = if soft { 12 } else { fine };
    for i in 0..if closed { m } else { m - 1 } {
        let g = |k: isize| {
            let k = i as isize + k;
            &base[if closed { k.rem_euclid(m as isize) as usize } else { k.clamp(0, m as isize - 1) as usize }]
        };
        for s in 0..steps {
            let t = s as f64 / steps as f64;
            let (a, b, c, d) = (g(-1), g(0), g(1), g(2));
            rings.push(
                (0..ts.len())
                    .map(|k| {
                        if s == 0 {
                            return b[k];
                        }
                        if !soft {
                            return lerp(b[k], c[k], t);
                        }
                        let q = |w: [f64; 4]| [a[k], b[k], c[k], d[k]].iter().zip(w).fold([0.0; 3], |s, (p, w)| mad(s, *p, w));
                        q([-0.5 * t + t * t - 0.5 * t * t * t, 1.0 - 2.5 * t * t + 1.5 * t * t * t, 0.5 * t + 2.0 * t * t - 1.5 * t * t * t, -0.5 * t * t + 0.5 * t * t * t])
                    })
                    .collect(),
            );
        }
    }
    if !closed {
        rings.push(base[m - 1].clone());
    }
    let f0 = &sections[0].1;
    let mut outer = Loop { pts: rings[0].iter().map(|p| f0.to2(*p)).collect(), src: vec![(0, Trace::Free); ts.len()] };
    // Seiten zwischen Ecken des ersten Querschnitts bekommen eigene Namen.
    let mut k = 0;
    for i in 0..ts.len() {
        let p = &outer.pts;
        let n = p.len();
        if i > 0 && dot2(unit2(sub2(p[i], p[i - 1])), unit2(sub2(p[(i + 1) % n], p[i]))) < 0.9 {
            k += 1;
        }
        outer.src[i].0 = k;
    }
    let region = Region { outer, holes: vec![], sheet };
    Skin { region: &region, rings, ring: closed, feat }.build(&|i, id, _, c| {
        let s = flat(c);
        let even = |p: V3| s.dist(p).is_some_and(|d| d.0.abs() < 1e-7);
        (side(id, if smooth { 0 } else { (i / steps) as u32 }), if steps == 1 && c.iter().all(|p| even(*p)) && sections.len() == 2 { s } else { Surf::Free })
    })
    .map(|mut s| {
        // Ebene Seiten nur behalten, wenn wirklich alle Dreiecke darauf liegen.
        for f in 0..s.faces.len() {
            let surf = s.faces[f].surf;
            if surf != Surf::Free && (0..s.tris.len()).any(|t| s.of[t] == f as u32 && s.tri(t).iter().any(|p| surf.dist(*p).is_some_and(|d| d.0.abs() > 1e-6))) {
                s.faces[f].surf = Surf::Free;
                s.faces[f].patch = None;
            }
        }
        s
    })
}

/// Grundkörper. Sie stehen mit der Mitte ihrer Unterseite auf der Ebene, die Kugel und der Ring mittig darauf.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Prim {
    Box,
    Cylinder,
    Cone,
    Sphere,
    Torus,
    Prism,
    Wedge,
    Tube,
}
impl Prim {
    pub const ALL: [Prim; 8] = [Prim::Box, Prim::Cylinder, Prim::Cone, Prim::Sphere, Prim::Torus, Prim::Prism, Prim::Wedge, Prim::Tube];
}
/// Maße je nach Körper: siehe `Prim`.
pub fn primitive(p: Prim, v: [f64; 3], f: &Frame, feat: u32) -> Result<Solid, Error> {
    let need = match p {
        Prim::Sphere => 1,
        Prim::Cylinder | Prim::Torus => 2,
        _ => 3,
    };
    if v[..need].iter().enumerate().any(|(i, v)| !v.is_finite() || *v < 0.0 || (*v == 0.0 && !(p == Prim::Cone && i == 1))) {
        return Err(Error::Size);
    }
    let [a, b, c] = v;
    let rect = |w: f64, h: f64| Region::new(Loop::polygon(vec![[-w / 2.0, -h / 2.0], [w / 2.0, -h / 2.0], [w / 2.0, h / 2.0], [-w / 2.0, h / 2.0]]), vec![]);
    let disc = |d: f64| Region::new(Loop::circle([0.0; 2], d / 2.0, 0), vec![]);
    // Drehkörper entstehen in der Ebene aus x und Höhe.
    let lathe = Frame { o: f.o, x: f.x, y: f.n() };
    match p {
        Prim::Box => prism(&rect(a, b), f, [0.0, c], 0.0, feat),
        Prim::Cylinder => prism(&disc(a), f, [0.0, b], 0.0, feat),
        Prim::Cone => {
            let mut l = vec![[0.0, 0.0], [a / 2.0, 0.0], [b / 2.0, c], [0.0, c]];
            l.dedup();
            revolve(&Region::new(Loop::polygon(l), vec![]), &lathe, [0.0; 2], [0.0, 1.0], 0.0, 360.0, feat)
        }
        Prim::Sphere => {
            let r = a / 2.0;
            let n = segments(r) / 2;
            let mut l = Loop { pts: (0..=n).map(|i| polar([0.0; 2], r, PI * i as f64 / n as f64 - PI / 2.0)).collect(), src: vec![(0, Trace::Arc { c: [0.0; 2], r }); n] };
            l.pts[0][0] = 0.0;
            l.pts[n][0] = 0.0;
            l.src.push((1, Trace::Line));
            revolve(&Region::new(l, vec![]), &lathe, [0.0; 2], [0.0, 1.0], 0.0, 360.0, feat)
        }
        Prim::Torus => {
            if b >= a {
                return Err(Error::Size);
            }
            revolve(&Region::new(Loop::circle([a / 2.0, 0.0], b / 2.0, 0), vec![]), &lathe, [0.0; 2], [0.0, 1.0], 0.0, 360.0, feat)
        }
        Prim::Prism => {
            let n = (a.round() as usize).clamp(3, 64);
            let r = b / 2.0 / (PI / n as f64).cos();
            let l = Loop::polygon((0..n).map(|i| polar([0.0; 2], r, TAU * (i as f64 + 0.5) / n as f64)).collect());
            prism(&Region::new(l, vec![]), f, [0.0, c], 0.0, feat)
        }
        Prim::Wedge => {
            let side = Frame { o: mad(f.o, f.y, b / 2.0), x: f.x, y: f.n() };
            prism(&Region::new(Loop::polygon(vec![[-a / 2.0, 0.0], [a / 2.0, 0.0], [-a / 2.0, c]]), vec![]), &side, [0.0, b], 0.0, feat)
        }
        Prim::Tube => {
            if b >= a {
                return Err(Error::Size);
            }
            prism(&Region::new(Loop::circle([0.0; 2], a / 2.0, 0), vec![Loop::circle([0.0; 2], b / 2.0, 1)]), f, [0.0, c], 0.0, feat)
        }
    }
}

/// Große Platte zum Abschneiden; jede ihrer Flächen trägt denselben Namen.
pub fn slab(f: &Frame, r: f64, h: [f64; 2], n: Name) -> Solid {
    let region = Region::new(Loop::polygon(vec![[-r, -r], [r, -r], [r, r], [-r, r]]), vec![]);
    let mut s = prism(&region, f, h, 0.0, n.feat).unwrap_or_default();
    s.faces.iter_mut().for_each(|x| x.name = n);
    s
}

/// Querschnitt einer Spirale.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Wire {
    #[default]
    Round,
    Square,
    Triangle,
}
pub fn coil(f: &Frame, d: f64, pitch: f64, turns: f64, wire: Wire, size: f64, feat: u32) -> Result<Solid, Error> {
    if d <= size || pitch < size || turns <= 0.0 || size <= 0.0 || turns > 500.0 {
        return Err(Error::Size);
    }
    let r = d / 2.0;
    let n = (segments(r) as f64 * turns).ceil() as usize;
    let at = |i: f64| {
        let a = TAU * turns * i / n as f64;
        f.up(polar([0.0; 2], r, a), pitch * a / TAU)
    };
    let path: Vec<(V3, u32)> = (0..=n).map(|i| (at(i as f64), 0)).collect();
    let t = unit(sub(path[1].0, path[0].0));
    let n3 = f.n();
    let y = unit(sub(n3, mul(t, dot(n3, t))));
    let start = Frame { o: path[0].0, x: cross(y, t), y };
    let s = size / 2.0;
    let l = match wire {
        Wire::Round => {
            let k = 24;
            Loop { pts: (0..k).map(|i| polar([0.0; 2], s, TAU * i as f64 / k as f64)).collect(), src: vec![(0, Trace::Free); k] }
        }
        Wire::Square => Loop::polygon(vec![[-s, -s], [s, -s], [s, s], [-s, s]]),
        Wire::Triangle => Loop::polygon(vec![[-s, 0.0], [s, -s], [s, s]]),
    };
    sweep_along(&Region::new(l, vec![]), &start, &path, false, 0.0, feat)
}

/// Gewindestange von `h[0]` bis `h[1]` über der Ebene mit metrischem Profil und Außendurchmesser `d`.
pub fn thread_rod(f: &Frame, d: f64, pitch: f64, left: bool, h: [f64; 2], feat: u32) -> Result<Solid, Error> {
    let deep = 0.6134 * pitch;
    if pitch <= 0.0 || d / 2.0 <= deep * 1.2 || h[1] - h[0] <= 0.0 || (h[1] - h[0]) / pitch > 400.0 {
        return Err(Error::Size);
    }
    let (r1, r0) = (d / 2.0, d / 2.0 - deep);
    // Spitze P/8 breit, Grund P/4 breit, dazwischen die Flanken.
    let shape = [(0.0, r0), (0.25, r0), (0.5625, r1), (0.6875, r1)];
    let (k, n) = (shape.len(), segments(r1).min(96));
    let turns = ((h[1] - h[0]) / pitch).ceil() as usize + 3;
    let low = h[0] - 1.5 * pitch;
    let mut b = Builder::default();
    let (side_f, cap) = (b.face(name(feat, SIDE), Surf::Free), b.face(name(feat, START), Surf::Free));
    // Ein einziges Band läuft als Schraube nach oben.
    let rows = turns * n + 1;
    let id = |row: usize, p: usize| (row * k + p) as u32;
    for row in 0..rows {
        let a = TAU * (row % n) as f64 / n as f64;
        for (u, r) in shape {
            b.vert(f.up(polar([0.0; 2], r, if left { -a } else { a }), low + pitch * (row as f64 / n as f64 + u)));
        }
    }
    for row in 0..rows - 1 {
        for p in 0..k - 1 {
            b.quad(side_f, id(row, p), id(row + 1, p), id(row + 1, p + 1), id(row, p + 1));
        }
        // Obere Kante trifft auf die untere eine Umdrehung später.
        if row + n < rows - 1 {
            b.quad(side_f, id(row, k - 1), id(row + 1, k - 1), id(row + 1 + n, 0), id(row + n, 0));
        }
    }
    let bottom = b.vert(f.up([0.0; 2], low - pitch));
    let top = b.vert(f.up([0.0; 2], low + pitch * (turns as f64 + 2.0)));
    let mut lo: Vec<u32> = (0..=n).map(|r| id(r, 0)).collect();
    lo.extend((1..k).rev().map(|p| id(0, p)));
    for i in 0..lo.len() {
        b.tri(cap, bottom, lo[(i + 1) % lo.len()], lo[i]);
    }
    let last = rows - 1;
    let mut hi: Vec<u32> = (0..=n).map(|r| id(last - n + r, k - 1)).collect();
    hi.extend((0..k - 1).rev().map(|p| id(last, p)));
    // Das Bandende schließt an die Oberkante der vorletzten Umdrehung an.
    for i in 0..hi.len() {
        b.tri(cap, top, hi[i], hi[(i + 1) % hi.len()]);
    }
    let rod = b.done()?;
    boolean(&rod, &slab(f, d, h, name(feat, END)), Op::Intersect)
}

/// Platte, deren Oberseite den Helligkeiten eines Bildes folgt.
pub fn relief(f: &Frame, w: usize, h: usize, gray: &[u8], width: f64, base: f64, high: f64, invert: bool, feat: u32) -> Result<Solid, Error> {
    if w < 2 || h < 2 || gray.len() < w * h || width <= 0.0 || base <= 0.0 || high <= 0.0 {
        return Err(Error::Size);
    }
    let step = width / (w - 1) as f64;
    let deep = step * (h - 1) as f64;
    let mut b = Builder::default();
    let top = b.face(name(feat, END), Surf::Free);
    let p = |x: usize, y: usize| [x as f64 * step - width / 2.0, deep / 2.0 - y as f64 * step];
    for y in 0..h {
        for x in 0..w {
            let g = gray[y * w + x] as f64 / 255.0;
            b.vert(f.up(p(x, y), base + high * if invert { 1.0 - g } else { g }));
        }
    }
    let t = |x: usize, y: usize| (y * w + x) as u32;
    for y in 0..h - 1 {
        for x in 0..w - 1 {
            b.quad(top, t(x, y + 1), t(x + 1, y + 1), t(x + 1, y), t(x, y));
        }
    }
    // Rand einmal herum, unten nur mit den Randpunkten.
    let mut rim: Vec<(usize, usize)> = (0..w).map(|x| (x, h - 1)).collect();
    rim.extend((0..h - 1).rev().map(|y| (w - 1, y)));
    rim.extend((0..w - 1).rev().map(|x| (x, 0)));
    rim.extend((1..h - 1).map(|y| (0, y)));
    let low: Vec<u32> = rim.iter().map(|(x, y)| b.vert(f.at(p(*x, *y)))).collect();
    let n = f.n();
    let walls = [
        b.face(name(feat, side(0, 0)), Surf::plane(f.at(p(0, h - 1)), mul(f.y, -1.0))),
        b.face(name(feat, side(1, 0)), Surf::plane(f.at(p(w - 1, 0)), f.x)),
        b.face(name(feat, side(2, 0)), Surf::plane(f.at(p(0, 0)), f.y)),
        b.face(name(feat, side(3, 0)), Surf::plane(f.at(p(0, 0)), mul(f.x, -1.0))),
    ];
    let m = rim.len();
    for i in 0..m {
        let j = (i + 1) % m;
        let wall = walls[if i < w - 1 { 0 } else if i < w + h - 2 { 1 } else if i < 2 * w + h - 3 { 2 } else { 3 }];
        b.quad(wall, low[i], low[j], t(rim[j].0, rim[j].1), t(rim[i].0, rim[i].1));
    }
    let floor = b.face(name(feat, START), Surf::plane(f.o, mul(n, -1.0)));
    let c = b.vert(f.o);
    (0..m).for_each(|i| b.tri(floor, c, low[(i + 1) % m], low[i]));
    b.done()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64, tol: f64) {
        assert!((a - b).abs() <= tol * b.abs().max(1.0), "{a} statt {b}");
    }
    fn square(w: f64) -> Region {
        Region::new(Loop::polygon(vec![[0.0, 0.0], [w, 0.0], [w, w], [0.0, w]]), vec![])
    }

    #[test]
    fn prisms_and_primitives() {
        let r = Region::new(square(10.0).outer, vec![Loop::circle([5.0, 5.0], 2.0, 9)]);
        let s = prism(&r, &Frame::XY, [0.0, 5.0], 0.0, 1).unwrap();
        close(s.mass().volume, 500.0 - PI * 4.0 * 5.0, 2e-3);
        assert_eq!((s.faces.len(), s.edges().len()), (7, 14));
        assert!(s.edges().iter().filter(|e| e.closed).count() == 2 && s.edges().iter().all(|e| e.convex && !e.smooth));
        let t = prism(&square(10.0), &Frame::XZ, [0.0, 10.0], -10.0, 1).unwrap();
        let k = 10.0 - 2.0 * 10.0 * 10f64.to_radians().tan();
        close(t.mass().volume, 10.0 / 3.0 * (100.0 + k * k + 10.0 * k), 1e-9);
        assert_eq!(prism(&square(10.0), &Frame::XY, [0.0, 50.0], -10.0, 1).unwrap_err(), Error::Taper);
        for (p, v, want) in [
            (Prim::Box, [2.0, 3.0, 4.0], 24.0),
            (Prim::Cylinder, [10.0, 4.0, 0.0], PI * 100.0),
            (Prim::Cone, [10.0, 0.0, 6.0], PI * 50.0),
            (Prim::Cone, [10.0, 4.0, 6.0], PI * 6.0 / 3.0 * (25.0 + 4.0 + 10.0)),
            (Prim::Sphere, [20.0, 0.0, 0.0], 4.0 / 3.0 * PI * 1000.0),
            (Prim::Torus, [40.0, 10.0, 0.0], 2.0 * PI * PI * 20.0 * 25.0),
            (Prim::Prism, [6.0, 10.0, 2.0], 2.0 * 3f64.sqrt() / 2.0 * 100.0),
            (Prim::Wedge, [2.0, 3.0, 4.0], 12.0),
            (Prim::Tube, [10.0, 8.0, 5.0], PI * 45.0),
        ] {
            for f in [Frame::XY, Frame::XZ, Frame::on([1.0, 2.0, 3.0], [1.0, 1.0, 1.0])] {
                close(primitive(p, v, &f, 1).unwrap().mass().volume, want, 6e-3);
            }
        }
        assert!(primitive(Prim::Box, [0.0, 1.0, 1.0], &Frame::XY, 1).is_err());
    }
    #[test]
    fn revolve_sweep_loft() {
        let r = Region::new(Loop::polygon(vec![[5.0, 0.0], [7.0, 0.0], [7.0, 3.0], [5.0, 3.0]]), vec![]);
        close(revolve(&r, &Frame::XZ, [0.0; 2], [0.0, 1.0], 0.0, 360.0, 1).unwrap().mass().volume, PI * 24.0 * 3.0, 2e-3);
        let half = revolve(&r, &Frame::XZ, [0.0; 2], [0.0, 1.0], 0.0, 180.0, 1).unwrap();
        close(half.mass().volume, PI * 36.0, 2e-3);
        assert_eq!(half.faces.len(), 6);
        assert_eq!(revolve(&r, &Frame::XZ, [6.0, 0.0], [0.0, 1.0], 0.0, 90.0, 1).unwrap_err(), Error::CrossesAxis);
        // L-förmiger Weg mit Gehrung.
        let p = [([1.0, 1.0, 0.0], 0), ([1.0, 1.0, 20.0], 1), ([31.0, 1.0, 20.0], 1)];
        let s = sweep_along(&square(2.0), &Frame::XY, &p, false, 0.0, 1).unwrap();
        close(s.mass().volume, 4.0 * 50.0, 1e-9);
        assert_eq!(s.faces.len(), 8);
        let s = loft(&[(square(10.0), Frame::XY), (square(10.0), Frame::XY.shifted(5.0))], false, false, 1).unwrap();
        close(s.mass().volume, 500.0, 1e-9);
        assert_eq!(s.faces.len(), 6);
        let c = Region::new(Loop::circle([5.0, 5.0], 5.0, 0), vec![]);
        let s = loft(&[(square(10.0), Frame::XY), (c.clone(), Frame::XY.shifted(10.0)), (square(10.0), Frame::XY.shifted(20.0))], true, false, 1).unwrap();
        let v = s.mass().volume;
        assert!(v > 1570.0 && v < 2000.0, "{v}");
    }
    #[test]
    fn coils_threads_relief() {
        let c = coil(&Frame::XY, 20.0, 5.0, 3.0, Wire::Round, 2.0, 1).unwrap();
        close(c.mass().volume, PI * 3.0 * ((TAU * 10.0).powi(2) + 25.0).sqrt(), 2e-2);
        for left in [false, true] {
            let t = thread_rod(&Frame::XY, 8.0, 1.25, left, [0.0, 10.0], 1).unwrap();
            let v = t.mass().volume;
            assert!(v > PI * 3.233 * 3.233 * 10.0 && v < PI * 160.0, "{v}");
            let b = t.bounds();
            assert!(b.min[2].abs() < 1e-6 && (b.max[2] - 10.0).abs() < 1e-6 && (b.max[0] - 4.0).abs() < 0.01, "{b:?}");
        }
        let g: Vec<u8> = (0..20 * 10).map(|i| (i % 20 * 12) as u8).collect();
        let r = relief(&Frame::XY, 20, 10, &g, 19.0, 1.0, 2.0, false, 1).unwrap();
        assert_eq!(r.faces.len(), 6);
        close(r.mass().volume, 19.0 * 9.0 * (1.0 + 228.0 / 255.0), 1e-6);
    }
    #[test]
    fn booleans_keep_names() {
        let a = primitive(Prim::Box, [10.0, 10.0, 10.0], &Frame::XY, 1).unwrap();
        let b = primitive(Prim::Cylinder, [4.0, 30.0, 0.0], &Frame::XY.shifted(-5.0), 2).unwrap();
        let c = boolean(&a, &b, Op::Cut).unwrap();
        assert_eq!(c.faces.len(), 7);
        let hole = c.faces.iter().position(|f| f.name.feat == 2).unwrap();
        assert!(matches!(c.faces[hole].surf, Surf::Cylinder { r, .. } if r == 2.0));
        // Bündig angesetzter Quader: Die Oberseiten werden eine Fläche.
        let d = primitive(Prim::Box, [10.0, 10.0, 10.0], &Frame { o: [10.0, 0.0, 0.0], ..Frame::XY }, 3).unwrap();
        let j = boolean(&a, &d, Op::Join).unwrap();
        assert_eq!((j.faces.len(), j.parts()), (6, 1));
        close(j.mass().volume, 2000.0, 1e-9);
        let [up, low] = a.cut_plane(&Frame::XY.shifted(4.0), Name { feat: 5, part: 0, copy: 0 }).unwrap();
        close(up.mass().volume, 600.0, 1e-9);
        close(low.mass().volume, 400.0, 1e-9);
        assert_eq!(up.faces.iter().filter(|f| f.name.feat == 5).count(), 1);
        let s = Solid::from_soup(a.tris.iter().flat_map(|t| t.map(|v| a.verts[v as usize])).collect(), (0..12).map(|i| [3 * i, 3 * i + 1, 3 * i + 2]).collect(), 7).unwrap();
        assert_eq!((s.faces.len(), s.edges().len()), (6, 12));
    }
}
