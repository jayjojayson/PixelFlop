//! Verrunden und Fasen: Entlang jeder Kante entsteht ein Werkzeug, das abgezogen (außen) oder angefügt (innen) wird.

use crate::Error;
use crate::math::*;
use crate::refs::{BodyId, EdgeRef};
use crate::solid::{Builder, Name, Op, Solid, Surf, boolean, unite};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cut {
    Round(f64),
    /// Abstände auf den beiden Flächen.
    Flat(f64, f64),
    /// Radius am Anfang und am Ende des Kantenzugs, dazwischen gleichmäßig.
    Vary(f64, f64),
}
impl Cut {
    fn at(self, t: f64) -> Cut {
        match self {
            Cut::Vary(a, b) => Cut::Round(a + (b - a) * t),
            c => c,
        }
    }
    fn size(self) -> f64 {
        match self {
            Cut::Round(r) => r,
            Cut::Flat(a, b) | Cut::Vary(a, b) => a.max(b),
        }
    }
}
/// Nummern der entstehenden Flächen.
const FACE: u32 = 1000;
const HELP: u32 = 900;

struct Chain {
    /// Kante und ob sie rückwärts durchlaufen wird.
    edges: Vec<(usize, bool)>,
    closed: bool,
}
struct Body<'a> {
    s: &'a Solid,
    /// Kanten an jeder Ecke, an der Kanten enden.
    ends: HashMap<u32, Vec<usize>>,
    /// Dreiecke an jeder Ecke einer Kante.
    fans: HashMap<u32, Vec<u32>>,
}
impl<'a> Body<'a> {
    fn new(s: &'a Solid) -> Self {
        let mut ends: HashMap<u32, Vec<usize>> = HashMap::new();
        let mut fans: HashMap<u32, Vec<u32>> = HashMap::new();
        for (i, e) in s.edges().iter().enumerate() {
            e.pts.iter().for_each(|v| _ = fans.entry(*v).or_default());
            if !e.closed {
                [e.pts[0], e.pts[e.pts.len() - 1]].iter().for_each(|v| ends.entry(*v).or_default().push(i));
            }
        }
        for (i, t) in s.tris.iter().enumerate() {
            t.iter().for_each(|v| _ = fans.get_mut(v).map(|f| f.push(i as u32)));
        }
        Self { s, ends, fans }
    }
    /// Richtung, in der die Kante an einem Ende hinausläuft.
    fn out(&self, e: usize, v: u32) -> V3 {
        let p = &self.s.edges()[e].pts;
        let q = |i: usize| self.s.verts[p[i] as usize];
        let n = p.len();
        if p[0] == v { unit(sub(q(0), q(1))) } else { unit(sub(q(n - 1), q(n - 2))) }
    }
    fn next(&self, e: usize, v: u32) -> Option<usize> {
        let edges = self.s.edges();
        let d = self.out(e, v);
        self.ends
            .get(&v)?
            .iter()
            .copied()
            .filter(|i| *i != e && !edges[*i].smooth && edges[*i].convex == edges[e].convex)
            .map(|i| (dot(self.out(i, v), d), i))
            .filter(|x| x.0 < -0.965)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|x| x.1)
    }
    /// Kanten, die ohne Knick aneinander anschließen.
    fn chain(&self, start: usize) -> Chain {
        let edges = self.s.edges();
        if edges[start].closed {
            return Chain { edges: vec![(start, false)], closed: true };
        }
        let tail = |e: usize, back: bool| {
            let p = &edges[e].pts;
            if back { p[0] } else { p[p.len() - 1] }
        };
        let mut list = vec![(start, false)];
        for back in [false, true] {
            loop {
                let (e, r) = if back { list[0] } else { list[list.len() - 1] };
                let v = tail(e, r != back);
                let Some(n) = self.next(e, v) else { break };
                if list.iter().any(|x| x.0 == n) {
                    let closed = list.len() > 1 && n == if back { list[list.len() - 1].0 } else { list[0].0 };
                    return Chain { edges: list, closed };
                }
                // Rückwärts, wenn die neue Kante hier nicht beginnt (vorn: nicht endet).
                let p = &edges[n].pts;
                if back { list.insert(0, (n, p[p.len() - 1] != v)) } else { list.push((n, p[0] != v)) }
            }
        }
        Chain { edges: list, closed: false }
    }
    /// Äußere Normale einer Fläche in einer Ecke.
    fn normal(&self, f: u32, v: u32) -> V3 {
        let p = self.s.verts[v as usize];
        let n = self.fans[&v].iter().filter(|t| self.s.of[**t as usize] == f).fold([0.0; 3], |s, t| {
            let [a, b, c] = self.s.tri(*t as usize);
            add(s, cross(sub(b, a), sub(c, a)))
        });
        match self.s.faces[f as usize].surf.dist(p) {
            Some((_, g)) if len(g) > 0.5 => mul(g, if dot(g, n) < 0.0 { -1.0 } else { 1.0 }),
            _ => unit(n),
        }
    }
}

/// Eine Fläche nahe einem Kantenpunkt: Abstand mit äußerer Normale, am Kantenpunkt genau 0.
struct Side {
    surf: Surf,
    p: V3,
    n: V3,
    sign: f64,
    zero: f64,
}
impl Side {
    fn new(surf: Surf, p: V3, n: V3) -> Self {
        let (zero, g) = surf.dist(p).unwrap_or((0.0, n));
        let sign = if dot(g, n) < 0.0 { -1.0 } else { 1.0 };
        Self { surf, p, n, sign, zero }
    }
    fn at(&self, q: V3) -> (f64, V3) {
        match self.surf.dist(q) {
            Some((d, g)) if len(g) > 0.5 => ((d - self.zero) * self.sign, mul(g, self.sign)),
            _ => (dot(sub(q, self.p), self.n), self.n),
        }
    }
}

struct Section {
    pts: Vec<V3>,
    center: V3,
}
/// Querschnitt des Werkzeugs an einer Stelle: außen, Berührpunkt A, Bogen, Berührpunkt B, außen, Spitze.
fn section(a: &Side, b: &Side, t: V3, cut: Cut, out: f64, steps: usize) -> Result<Section, Error> {
    let p = a.p;
    let c = dot(a.n, b.n);
    // `out` ist 1 bei erhabenen, -1 bei hohlen Kanten.
    if c > 0.999 || c < -0.98 {
        return Err(Error::FilletEdge);
    }
    let gap = match cut {
        Cut::Round(r) => (r * 0.05).min(0.02),
        Cut::Flat(x, y) | Cut::Vary(x, y) => (x.min(y) * 0.05).min(0.02),
    } * out;
    let (mut arc, mut center) = (vec![], p);
    let (na, nb);
    match cut {
        Cut::Round(r) => {
            let mut m = mad(p, add(a.n, b.n), -out * r / (1.0 + c));
            for _ in 0..12 {
                let ((da, ga), (db, gb)) = (a.at(m), b.at(m));
                let q = meet(&[(t, dot(t, p)), (ga, dot(ga, m) - da - out * r), (gb, dot(gb, m) - db - out * r)]);
                let step = dist(q, m);
                m = q;
                if step < 1e-10 {
                    break;
                }
            }
            let ((da, ga), (db, gb)) = (a.at(m), b.at(m));
            if !m.iter().all(|v| v.is_finite()) || (da + out * r).abs() > r * 0.01 || (db + out * r).abs() > r * 0.01 || dist(m, p) > r * 40.0 {
                return Err(Error::FilletSize);
            }
            (na, nb, center) = (ga, gb, m);
            let (u, v) = (mul(ga, out), mul(gb, out));
            let w = dot(u, v).clamp(-1.0, 1.0).acos();
            for i in 0..=steps {
                let k = i as f64 / steps as f64;
                let d = add(mul(u, ((1.0 - k) * w).sin() / w.sin()), mul(v, (k * w).sin() / w.sin()));
                arc.push(mad(m, d, r));
            }
        }
        Cut::Vary(..) => return Err(Error::Size),
        Cut::Flat(x, y) => {
            // A liegt links der Laufrichtung, B rechts.
            let mut qa = mad(p, unit(cross(a.n, t)), x);
            let mut qb = mad(p, unit(cross(t, b.n)), y);
            for _ in 0..6 {
                let ((da, ga), (db, gb)) = (a.at(qa), b.at(qb));
                qa = mad(qa, ga, -da);
                qb = mad(qb, gb, -db);
            }
            (na, nb) = (a.at(qa).1, b.at(qb).1);
            arc = vec![qa, qb];
        }
    }
    let (first, last) = (arc[0], arc[arc.len() - 1]);
    let mut pts = vec![mad(first, na, gap)];
    pts.extend(&arc);
    pts.push(mad(last, nb, gap));
    pts.push(mad(p, add(a.n, b.n), gap / (1.0 + c)));
    Ok(Section { pts, center })
}
/// Schiebt Punkte entlang `d`, bis sie auf der Fläche liegen (oder um `off` davor).
fn slide(pts: &mut [V3], d: V3, s: &Side, off: f64) {
    for q in pts {
        let from = *q;
        for _ in 0..8 {
            let (h, g) = s.at(*q);
            let k = dot(g, d);
            if k.abs() < 0.05 {
                *q = from;
                break;
            }
            *q = mad(*q, d, (off - h) / k);
        }
    }
}

/// Verrundet oder fast die Kanten und alles, was ohne Knick anschließt.
pub fn blend(s: &Solid, edges: &[usize], cut: Cut, feat: u32) -> Result<Solid, Error> {
    let ok = match cut {
        Cut::Round(r) => r > 1e-4,
        Cut::Flat(a, b) | Cut::Vary(a, b) => a > 1e-4 && b > 1e-4,
    };
    if !ok {
        return Err(Error::Size);
    }
    let all = s.edges();
    if edges.is_empty() || edges.iter().any(|e| *e >= all.len()) {
        return Err(Error::NoEdge);
    }
    if edges.iter().all(|e| all[*e].smooth) {
        return Err(Error::FilletEdge);
    }
    let (inner, outer): (Vec<usize>, Vec<usize>) = edges.iter().copied().filter(|e| !all[*e].smooth).partition(|e| !all[*e].convex);
    let (first, second) = if inner.is_empty() { (outer, inner) } else { (inner, outer) };
    let r = stage(s, &first, cut, feat, 0)?;
    if second.is_empty() {
        return Ok(r);
    }
    // Hohle Kanten zuerst: Danach laufen die äußeren an ihnen glatt vorbei.
    let refs: Vec<EdgeRef> = second.iter().map(|e| EdgeRef::to(BodyId::default(), s, &all[*e])).collect();
    let mut again: Vec<usize> = refs.iter().map(|e| e.find(&r)).collect::<Result<_, _>>()?;
    again.sort_unstable();
    again.dedup();
    stage(&r, &again, cut, feat, 500)
}

fn stage(s: &Solid, edges: &[usize], cut: Cut, feat: u32, first: u32) -> Result<Solid, Error> {
    let body = Body::new(s);
    let all = s.edges();
    let out = if all[edges[0]].convex { 1.0 } else { -1.0 };
    let mut seen: HashSet<usize> = HashSet::new();
    let mut chains = vec![];
    for e in edges {
        if !seen.contains(e) {
            let c = body.chain(*e);
            seen.extend(c.edges.iter().map(|x| x.0));
            chains.push(c);
        }
    }
    let steps = match cut {
        Cut::Round(_) | Cut::Vary(..) => {
            let r = cut.size();
            // Größter Winkel aller Kanten; alle Bögen teilen sich gleich, damit Ecken aufgehen.
            let w = seen.iter().map(|e| dot(body.normal(all[*e].faces[0], all[*e].pts[0]), body.normal(all[*e].faces[1], all[*e].pts[0])).clamp(-1.0, 1.0).acos()).fold(0.0, f64::max);
            ((segments(r).min(128) as f64 * w / TAU).ceil() as usize).clamp(4, 48)
        }
        Cut::Flat(..) => 1,
    };
    // An welchen Ecken enden welche der gewählten Kanten?
    let mut stops: HashMap<u32, Vec<usize>> = HashMap::new();
    for c in chains.iter().filter(|c| !c.closed) {
        for (e, tail) in [(c.edges[0], false), (c.edges[c.edges.len() - 1], true)] {
            let p = &all[e.0].pts;
            stops.entry(if e.1 != tail { p[p.len() - 1] } else { p[0] }).or_default().push(e.0);
        }
    }
    let mut tools: Vec<Arc<Solid>> = vec![];
    let mut part = FACE + first;
    for c in &chains {
        tools.push(Arc::new(tool(&body, c, cut, out, steps, &stops, feat, &mut part)?));
    }
    if let Cut::Round(r) = cut {
        for (v, list) in &stops {
            if let Some(t) = corner(&body, *v, list, r, out, steps, Name { feat, part, copy: 0 })? {
                tools.push(Arc::new(t));
                part += 1;
            }
        }
    }
    let before = s.mass().volume;
    let r = boolean(s, &unite(&tools)?, if out > 0.0 { Op::Cut } else { Op::Join })?;
    if r.is_empty() {
        return Err(Error::FilletSize);
    }
    if (r.mass().volume - before) * out >= 0.0 {
        return Err(Error::FilletSize);
    }
    Ok(r)
}

#[allow(clippy::too_many_arguments)]
fn tool(b: &Body, c: &Chain, cut: Cut, out: f64, steps: usize, stops: &HashMap<u32, Vec<usize>>, feat: u32, part: &mut u32) -> Result<Solid, Error> {
    let s = b.s;
    let all = s.edges();
    // Eckenfolge des Zuges mit den Flächen links und rechts je Abschnitt.
    let mut path: Vec<(u32, usize)> = vec![];
    let mut faces: Vec<[u32; 2]> = vec![];
    for (k, (e, back)) in c.edges.iter().enumerate() {
        let edge = &all[*e];
        let mut p = edge.pts.clone();
        if edge.closed {
            p.push(p[0]);
        }
        if *back {
            p.reverse();
        }
        faces.push(if *back { [edge.faces[1], edge.faces[0]] } else { edge.faces });
        for w in p.windows(2) {
            if dist(s.verts[w[0] as usize], s.verts[w[1] as usize]) > 1e-6 {
                path.push((w[0], k));
            }
        }
        if k + 1 == c.edges.len() && !c.closed {
            path.push((p[p.len() - 1], k));
        }
    }
    let n = path.len();
    if n < 2 {
        return Err(Error::FilletEdge);
    }
    let at = |i: usize| s.verts[path[i % n].0 as usize];
    let dir = |i: usize| unit(sub(at(i + 1), at(i)));
    let side = |f: u32, v: u32| Side::new(s.faces[f as usize].surf, s.verts[v as usize], b.normal(f, v));
    // Zurückgelegter Weg für veränderliche Radien; ein Ring beginnt und endet gleich.
    let way: Vec<f64> = (0..n).scan(0.0, |w, i| { if i > 0 { *w += dist(at(i - 1), at(i)); } Some(*w) }).collect();
    let total = way[n - 1].max(1e-12);
    if c.closed && matches!(cut, Cut::Vary(a, b) if a != b) {
        return Err(Error::Pick);
    }
    let mut rings: Vec<Section> = vec![];
    for i in 0..n {
        let (v, k) = path[i];
        let t = if !c.closed && i == 0 {
            dir(0)
        } else if !c.closed && i == n - 1 {
            dir(n - 2)
        } else {
            unit(add(dir(i + n - 1), dir(i)))
        };
        let (a, b_) = (side(faces[k][0], v), side(faces[k][1], v));
        // Die wahre Tangente liegt in beiden Flächen; die Sehnen des Linienzugs weichen davon etwas ab.
        let true_t = unit(cross(a.n, b_.n));
        let t = [true_t, mul(true_t, -1.0)].into_iter().find(|x| dot(*x, t) > 0.9).unwrap_or(t);
        let mut sec = section(&a, &b_, t, cut.at(way[i] / total), out, steps)?;
        if !c.closed && (i == 0 || i == n - 1) {
            let d = if i == 0 { mul(t, -1.0) } else { t };
            end(b, &mut sec.pts, v, d, faces[k], cut, out, stops);
        }
        rings.push(sec);
    }
    // Passt der Radius auf die Flächen und in die Bögen?
    let m = rings[0].pts.len();
    for i in 0..if c.closed { n } else { n - 1 } {
        let (p, q) = (&rings[i].pts, &rings[(i + 1) % n].pts);
        if (0..m).any(|k| dot(sub(q[k], p[k]), dir(i)) < -1e-7) {
            return Err(Error::FilletSize);
        }
    }
    let size = cut.size();
    for k in 0..c.edges.len() {
        let of: Vec<usize> = (0..if c.closed { n } else { n - 1 }).filter(|i| path[*i].1 == k).collect();
        let Some(&i) = of.get(of.len() / 2) else { continue };
        for (f, j) in [(faces[k][0], 1), (faces[k][1], m - 3)] {
            let q = lerp(rings[i].pts[j], rings[(i + 1) % n].pts[j], 0.5);
            // Glatt anschließende Nachbarflächen zählen mit.
            let near = s.face_dist(f, q).min(s.edges().iter().filter(|e| e.smooth && e.faces.contains(&f)).map(|e| s.face_dist(e.faces[0], q).min(s.face_dist(e.faces[1], q))).fold(f64::INFINITY, f64::min));
            if near > 0.03 + size * 0.01 {
                return Err(Error::FilletSize);
            }
        }
    }
    let mut bld = Builder::default();
    let ids: Vec<Vec<u32>> = rings.iter().map(|r| r.pts.iter().map(|p| bld.vert(*p)).collect()).collect();
    let help = |k: u32| Name { feat, part: HELP + k, copy: *part };
    let base = *part;
    let surfs: Vec<Surf> = (0..c.edges.len()).map(|k| {
        let of: Vec<usize> = (0..n).filter(|i| path[*i].1 == k).collect();
        shape(s, faces[k], &rings, &of, n, cut, dir(of[0]))
    }).collect();
    for i in 0..if c.closed { n } else { n - 1 } {
        let j = (i + 1) % n;
        let k = path[i].1;
        for a in 0..m {
            let z = (a + 1) % m;
            let f = if (1..=steps).contains(&a) { bld.face(Name { feat, part: base + k as u32, copy: 0 }, surfs[k]) } else { bld.face(help(0), Surf::Free) };
            bld.quad(f, ids[i][a], ids[i][z], ids[j][z], ids[j][a]);
        }
    }
    if !c.closed {
        for (i, flip) in [(0, true), (n - 1, false)] {
            // Der Querschnitt ist von der Spitze aus überall sichtbar.
            let r = &rings[i].pts;
            let nn = (1..m - 1).fold([0.0; 3], |v, a| add(v, cross(sub(r[a - 1], r[m - 1]), sub(r[a], r[m - 1]))));
            let flat = r.iter().all(|p| dot(sub(*p, r[m - 1]), unit(nn)).abs() < 1e-6);
            let f = bld.face(help(1 + flip as u32), if flat { Surf::plane(r[m - 1], mul(nn, if flip { -1.0 } else { 1.0 })) } else { Surf::Free });
            for a in 0..m - 2 {
                let (x, y, z) = (ids[i][m - 1], ids[i][a], ids[i][a + 1]);
                if flip { bld.tri(f, x, z, y) } else { bld.tri(f, x, y, z) }
            }
        }
    }
    *part += c.edges.len() as u32;
    let mut t = bld.done().map_err(|_| Error::FilletSize)?;
    orient(&mut t);
    Ok(t)
}
/// Ebenen der Endstücke zeigen nach außen, egal wie herum gebaut wurde.
fn orient(t: &mut Solid) {
    for f in 0..t.faces.len() {
        if let Surf::Plane { n, d } = t.faces[f].surf {
            if let Some(i) = t.of.iter().position(|x| *x == f as u32) {
                if dot(t.tri_normal(i), n) < 0.0 {
                    t.faces[f].surf = Surf::Plane { n: mul(n, -1.0), d: -d };
                }
            }
        }
    }
}

/// Genaue Form der neuen Fläche, soweit sie eine einfache ist.
fn shape(s: &Solid, f: [u32; 2], rings: &[Section], of: &[usize], n: usize, cut: Cut, d: V3) -> Surf {
    let [a, b] = f.map(|f| s.faces[f as usize].surf);
    let straight = of.len() == 1 || (of.len() == 2 && of[1] == n - 1);
    let m = rings[0].pts.len();
    let (r0, r1) = (&rings[of[0]], &rings[(of[0] + 1) % n]);
    if straight {
        return match cut {
            Cut::Round(r) if matches!((a, b), (Surf::Plane { .. }, Surf::Plane { .. })) => Surf::Cylinder { o: r0.center, a: d, r },
            Cut::Flat(..) => Surf::plane(r0.pts[1], cross(sub(r1.pts[1], r0.pts[1]), sub(r0.pts[m - 3], r0.pts[1]))),
            _ => Surf::Free,
        };
    }
    // Ebene quer zur Achse einer runden Fläche: Torus oder Kegel.
    let (n, (o, ax)) = match (a, b, a.axis(), b.axis()) {
        (Surf::Plane { n, .. }, _, _, Some(x)) | (_, Surf::Plane { n, .. }, Some(x), _) => (n, x),
        _ => return Surf::Free,
    };
    if len(cross(n, ax)) > 1e-6 {
        return Surf::Free;
    }
    let polar = |p: V3| {
        let v = sub(p, o);
        let h = dot(v, ax);
        (len(sub(v, mul(ax, h))), h)
    };
    match cut {
        Cut::Round(r) => {
            let (big, h) = polar(r0.center);
            Surf::Torus { c: mad(o, ax, h), a: ax, big, small: r }
        }
        Cut::Vary(..) => Surf::Free,
        Cut::Flat(..) => {
            let ((x, h), (y, g)) = (polar(r0.pts[1]), polar(r0.pts[m - 3]));
            let k = (y - x) / (g - h);
            if (g - h).abs() < 1e-9 || k.abs() < 1e-9 { Surf::Free } else { Surf::Cone { o: mad(o, ax, h - x / k), a: ax, k: k.abs() } }
        }
    }
}

/// Führt das Ende eines Werkzeugs über den Körper hinaus oder bündig an die Endfläche.
#[allow(clippy::too_many_arguments)]
fn end(b: &Body, pts: &mut [V3], v: u32, d: V3, faces: [u32; 2], cut: Cut, out: f64, stops: &HashMap<u32, Vec<usize>>) {
    let s = b.s;
    let p = s.verts[v as usize];
    let size = cut.size();
    // Einspringende Ecke zweier gewählter Kanten: Gehrung.
    for e in stops.get(&v).into_iter().flatten() {
        let f = s.edges()[*e].faces;
        let shared = f.iter().filter(|x| faces.contains(x)).count();
        if shared == 1 {
            let other = f[if faces.contains(&f[0]) { 1 } else { 0 }];
            if dot(d, b.normal(other, v)) * out < -0.05 {
                let n = unit(sub(d, b.out(*e, v)));
                return slide(pts, d, &Side::new(Surf::plane(p, n), p, n), 0.0);
            }
        }
    }
    let mut others: Vec<u32> = b.fans[&v].iter().map(|t| s.of[*t as usize]).filter(|f| !faces.contains(f)).collect();
    others.sort_unstable();
    others.dedup();
    let best = others.into_iter().map(|f| (f, b.normal(f, v))).max_by(|x, y| dot(x.1, d).abs().total_cmp(&dot(y.1, d).abs()));
    let Some((f, n)) = best.filter(|x| dot(x.1, d).abs() > 0.2) else {
        return pts.iter_mut().for_each(|q| *q = mad(*q, d, size * 0.02));
    };
    let surf = s.faces[f as usize].surf;
    let through = dot(n, d) * out > 0.0;
    let past = if matches!(surf, Surf::Plane { .. }) { size * 0.05 + 0.01 } else { size };
    let side = if surf == Surf::Free { Side::new(Surf::plane(p, n), p, n) } else { Side::new(surf, p, n) };
    slide(pts, d, &side, if through { past * out } else { 0.0 });
}

/// Kugelstück, wo drei Kanten gleicher Art zusammentreffen.
fn corner(b: &Body, v: u32, list: &[usize], r: f64, out: f64, n: usize, name: Name) -> Result<Option<Solid>, Error> {
    let s = b.s;
    let mut faces: Vec<u32> = b.fans[&v].iter().map(|t| s.of[*t as usize]).collect();
    faces.sort_unstable();
    faces.dedup();
    if list.len() != 3 || faces.len() != 3 || b.ends[&v].len() != 3 {
        return Ok(None);
    }
    let p = s.verts[v as usize];
    let mut ns: Vec<V3> = faces.iter().map(|f| b.normal(*f, v)).collect();
    if dot(cross(ns[0], ns[1]), ns[2]) < 0.0 {
        ns.swap(1, 2);
    }
    if dot(cross(ns[0], ns[1]), ns[2]).abs() < 0.05 {
        return Ok(None);
    }
    let c = meet(&ns.iter().map(|n| (*n, dot(*n, p) - out * r)).collect::<Vec<_>>());
    let q = mad(p, sub(p, c), 0.02);
    let mut m = Builder::default();
    let u: Vec<V3> = ns.iter().map(|n| mul(*n, out)).collect();
    let arc = |a: V3, b: V3, k: f64| {
        let w = dot(a, b).clamp(-1.0, 1.0).acos();
        add(mul(a, ((1.0 - k) * w).sin() / w.sin()), mul(b, (k * w).sin() / w.sin()))
    };
    let (ball, help) = (m.face(name, Surf::Sphere { c, r }), m.face(Name { part: HELP + 9, copy: name.part, ..name }, Surf::Free));
    // Zeilen von Ecke 0 zur Seite 1–2; die Ränder liegen genau auf den Bögen der Kanten.
    let mut rows: Vec<Vec<u32>> = vec![];
    for i in 0..=n {
        let k = i as f64 / n as f64;
        let (a, z) = (arc(u[0], u[1], k), arc(u[0], u[2], k));
        rows.push(
            (0..=i)
                .map(|j| {
                    let d = if i == 0 {
                        u[0]
                    } else if i == n {
                        arc(u[1], u[2], j as f64 / n as f64)
                    } else {
                        arc(a, z, j as f64 / i as f64)
                    };
                    m.vert(mad(c, unit(d), r))
                })
                .collect(),
        );
    }
    for i in 0..n {
        for j in 0..=i {
            m.tri(ball, rows[i][j], rows[i + 1][j], rows[i + 1][j + 1]);
            if j < i {
                m.tri(ball, rows[i][j], rows[i + 1][j + 1], rows[i][j + 1]);
            }
        }
    }
    let tip = m.vert(q);
    for i in 0..n {
        m.tri(help, tip, rows[i + 1][0], rows[i][0]);
        m.tri(help, tip, rows[i][i], rows[i + 1][i + 1]);
        m.tri(help, tip, rows[n][i + 1], rows[n][i]);
    }
    m.done().map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::make::*;

    fn cube() -> Solid {
        primitive(Prim::Box, [20.0, 20.0, 20.0], &Frame::XY, 1).unwrap()
    }
    fn near(a: f64, b: f64, tol: f64) {
        assert!((a - b).abs() <= tol * b.abs(), "{a} statt {b}");
    }
    fn pick(s: &Solid, p: V3) -> usize {
        (0..s.edges().len()).min_by(|a, b| s.edge_dist(&s.edges()[*a], p).total_cmp(&s.edge_dist(&s.edges()[*b], p))).unwrap()
    }
    const LOST: f64 = 1.0 - PI / 4.0;

    #[test]
    fn box_edges_and_corners() {
        let s = cube();
        let one = blend(&s, &[pick(&s, [10.0, 10.0, 10.0])], Cut::Round(3.0), 2).unwrap();
        near(one.mass().volume, 8000.0 - LOST * 9.0 * 20.0, 2e-4);
        assert_eq!(one.faces.len(), 7);
        assert!(one.faces.iter().any(|f| matches!(f.surf, Surf::Cylinder { r, .. } if r == 3.0)));
        let ch = blend(&s, &[pick(&s, [10.0, 0.0, 20.0])], Cut::Flat(2.0, 2.0), 2).unwrap();
        near(ch.mass().volume, 8000.0 - 40.0, 1e-9);
        // Alle Kanten: Kugelecken.
        let all: Vec<usize> = (0..12).collect();
        let r = 4.0;
        let round = blend(&s, &all, Cut::Round(r), 2).unwrap();
        let want = 12f64.powi(3) + 6.0 * 144.0 * r + 12.0 * 12.0 * PI * r * r / 4.0 + 4.0 / 3.0 * PI * r.powi(3);
        near(round.mass().volume, want, 2e-3);
        assert_eq!(round.faces.len(), 6 + 12 + 8, "{:?}", round.faces);
        // Oberseite rundum: Gehrung an scharfen Ecken.
        let top: Vec<usize> = (0..12).filter(|e| s.edge_pts(&s.edges()[*e]).iter().all(|p| p[2] > 19.0)).collect();
        assert_eq!(blend(&s, &top, Cut::Round(3.0), 2).unwrap().faces.len(), 10);
        assert_eq!(blend(&s, &[0], Cut::Round(25.0), 2).unwrap_err(), Error::FilletSize);
    }
    #[test]
    fn varying_radius() {
        let s = cube();
        let r = blend(&s, &[pick(&s, [10.0, 10.0, 10.0])], Cut::Vary(2.0, 5.0), 2).unwrap();
        // Mittel von r² über einen linearen Verlauf.
        near(r.mass().volume, 8000.0 - LOST * 20.0 * (4.0 + 25.0 + 10.0) / 3.0, 2e-4);
        let l = primitive(Prim::Cylinder, [20.0, 10.0, 0.0], &Frame::XY, 1).unwrap();
        assert!(blend(&l, &[pick(&l, [10.0, 0.0, 10.0])], Cut::Vary(1.0, 2.0), 2).is_err());
    }
    #[test]
    fn round_edges_and_hollows() {
        let c = primitive(Prim::Cylinder, [20.0, 10.0, 0.0], &Frame::XY, 1).unwrap();
        let e = pick(&c, [10.0, 0.0, 10.0]);
        let r = blend(&c, &[e], Cut::Round(2.0), 2).unwrap();
        // Pappus: abgezogener Zwickel mit Schwerpunkt nahe der Kante.
        let gone = |r: f64, big: f64| {
            let a = LOST * r * r;
            let bar = (r * r * r / 2.0 - (PI * r * r / 4.0) * (4.0 * r / (3.0 * PI))) / a;
            a * TAU * (big - r + bar)
        };
        near(r.mass().volume, c.mass().volume - gone(2.0, 10.0), 1e-3);
        assert_eq!(r.faces.len(), 4);
        assert!(r.faces.iter().any(|f| matches!(f.surf, Surf::Torus { .. })));
        // L-Profil: hohle Kante, dann alle Kanten der Stirnseite mit einspringender Ecke.
        let l = Region::new(Loop::polygon(vec![[0.0, 0.0], [30.0, 0.0], [30.0, 10.0], [10.0, 10.0], [10.0, 30.0], [0.0, 30.0]]), vec![]);
        let s = prism(&l, &Frame::XY, [0.0, 15.0], 0.0, 1).unwrap();
        let v = s.mass().volume;
        let inner = pick(&s, [10.0, 10.0, 7.0]);
        assert!(!s.edges()[inner].convex);
        let h = blend(&s, &[inner], Cut::Round(4.0), 2).unwrap();
        near(h.mass().volume, v + LOST * 16.0 * 15.0, 1e-4);
        assert_eq!(h.faces.len(), 9);
        let top: Vec<usize> = (0..s.edges().len()).filter(|e| s.edge_pts(&s.edges()[*e]).iter().all(|p| p[2] > 14.0)).collect();
        let t = blend(&s, &top, Cut::Round(2.0), 2).unwrap();
        assert_eq!(t.faces.len(), 14);
        // Beides auf einmal.
        let mut both = top.clone();
        both.push(inner);
        let t = blend(&s, &both, Cut::Round(2.0), 2).unwrap();
        assert_eq!(t.faces.len(), 8 + 1 + 7, "{:?}", t.faces);
        assert!(t.mass().volume < v);
    }
    #[test]
    fn boss_and_chain() {
        let s = cube();
        let boss = primitive(Prim::Cylinder, [8.0, 10.0, 0.0], &Frame::XY.shifted(20.0), 3).unwrap();
        let j = boolean(&s, &boss, Op::Join).unwrap();
        let e = pick(&j, [4.0, 0.0, 20.0]);
        assert!(!j.edges()[e].convex);
        let r = blend(&j, &[e], Cut::Round(2.0), 4).unwrap();
        assert!(r.mass().volume > j.mass().volume + 20.0);
        assert_eq!(r.faces.len(), 9);
        // Erst senkrechte Kanten, dann läuft die obere von selbst rundherum.
        let up: Vec<usize> = (0..12).filter(|e| { let p = s.edge_pts(&s.edges()[*e]); (p[0][2] - p[1][2]).abs() > 1.0 }).collect();
        let a = blend(&s, &up, Cut::Round(5.0), 2).unwrap();
        let b = blend(&a, &[pick(&a, [10.0, 0.0, 20.0])], Cut::Round(2.0), 3).unwrap();
        assert_eq!(b.faces.len(), 10 + 8, "{:?}", b.faces);
        let c = blend(&a, &[pick(&a, [10.0, 0.0, 20.0])], Cut::Flat(2.0, 1.0), 3).unwrap();
        assert_eq!(c.faces.len(), 10 + 8);
        // Loch durch den Würfel, Rand gefast.
        let d = boolean(&s, &primitive(Prim::Cylinder, [6.0, 30.0, 0.0], &Frame::XY.shifted(-5.0), 5).unwrap(), Op::Cut).unwrap();
        let k = blend(&d, &[pick(&d, [3.0, 0.0, 20.0])], Cut::Flat(1.0, 1.0), 6).unwrap();
        near(d.mass().volume - k.mass().volume, TAU * (3.0 + 1.0 / 3.0) * 0.5, 5e-3);
    }
}
