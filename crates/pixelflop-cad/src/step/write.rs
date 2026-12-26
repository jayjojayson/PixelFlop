//! Schreibt Körper mit ebenen, runden und freien Flächen (AP214).

use crate::Error;
use crate::io::Part;
use crate::math::*;
use crate::model::circle_of;
use crate::offset::rim;
use crate::patch::Patch;
use crate::solid::{Face, Solid, Surf, ray_tri};
use std::collections::HashMap;
use std::fmt::Write;

/// So weit dürfen Netzpunkte neben der gedachten Fläche liegen.
const NEAR: f64 = 0.05;

#[derive(Default)]
struct Out {
    text: String,
    n: usize,
    seen: HashMap<String, usize>,
}
fn num(v: f64) -> String {
    let s = format!("{:.9}", if v.abs() < 5e-10 { 0.0 } else { v });
    s.trim_end_matches('0').to_string()
}
fn list(v: impl IntoIterator<Item = usize>) -> String {
    let v: Vec<String> = v.into_iter().map(|i| format!("#{i}")).collect();
    format!("({})", v.join(","))
}
/// Text nach Norm: Hochkommas doppelt, alles außerhalb von ASCII als UTF-16.
fn text(s: &str) -> String {
    let mut r = String::new();
    for c in s.chars() {
        match c {
            '\'' => r.push_str("''"),
            '\\' => r.push_str("\\\\"),
            ' '..='~' => r.push(c),
            c if c.is_control() => r.push(' '),
            c => {
                r.push_str("\\X2\\");
                c.encode_utf16(&mut [0; 2]).iter().for_each(|u| _ = write!(r, "{u:04X}"));
                r.push_str("\\X0\\");
            }
        }
    }
    r
}
/// Knoten ohne Wiederholung und wie oft jeder vorkommt.
fn knots(k: &[f64]) -> (String, String) {
    let mut out: Vec<(f64, usize)> = vec![];
    for v in k {
        match out.last_mut() {
            Some(l) if (v - l.0).abs() < 1e-9 => l.1 += 1,
            _ => out.push((*v, 1)),
        }
    }
    let join = |f: &dyn Fn(&(f64, usize)) -> String| out.iter().map(f).collect::<Vec<_>>().join(",");
    (join(&|k| format!("{:.12}", k.0).trim_end_matches('0').to_string()), join(&|k| k.1.to_string()))
}
impl Out {
    fn put(&mut self, s: &str) -> usize {
        self.n += 1;
        _ = writeln!(self.text, "#{}={s};", self.n);
        self.n
    }
    /// Gleiche Punkte und Richtungen nur einmal.
    fn once(&mut self, s: String) -> usize {
        if let Some(i) = self.seen.get(&s) {
            return *i;
        }
        let i = self.put(&s);
        self.seen.insert(s, i);
        i
    }
    fn point(&mut self, p: V3) -> usize {
        self.once(format!("CARTESIAN_POINT('',({},{},{}))", num(p[0]), num(p[1]), num(p[2])))
    }
    fn dir(&mut self, d: V3) -> usize {
        let d = unit(d);
        self.once(format!("DIRECTION('',({},{},{}))", num(d[0]), num(d[1]), num(d[2])))
    }
    fn axis(&mut self, o: V3, z: V3, x: V3) -> usize {
        let (o, z, x) = (self.point(o), self.dir(z), self.dir(x));
        self.once(format!("AXIS2_PLACEMENT_3D('',#{o},#{z},#{x})"))
    }
    fn line(&mut self, a: V3, b: V3) -> usize {
        let (p, d) = (self.point(a), self.dir(sub(b, a)));
        let v = self.put(&format!("VECTOR('',#{d},1.)"));
        self.put(&format!("LINE('',#{p},#{v})"))
    }
    fn circle(&mut self, c: V3, n: V3, r: f64, x: V3) -> usize {
        let a = self.axis(c, n, x);
        self.put(&format!("CIRCLE('',#{a},{})", num(r)))
    }
    /// Kubische Kurve durch alle Punkte.
    fn spline(&mut self, p: &[V3]) -> usize {
        let (c, k) = crate::patch::curve(p);
        let c: Vec<usize> = c.into_iter().map(|p| self.point(p)).collect();
        let deg = c.len().min(4) - 1;
        let (knots, mult) = knots(&k);
        self.put(&format!("B_SPLINE_CURVE_WITH_KNOTS('',{deg},{},.UNSPECIFIED.,.F.,.F.,({mult}),({knots}),.UNSPECIFIED.)", list(c)))
    }
    /// Freie Fläche mit ihren Kontrollpunkten.
    fn net(&mut self, s: &Patch) -> usize {
        let p: Vec<usize> = s.p.iter().map(|p| self.point(*p)).collect();
        let net = p.chunks(s.n[1]).map(|r| list(r.iter().copied())).collect::<Vec<_>>().join(",");
        let ([u, a], [v, b]) = (s.k.each_ref().map(|k| knots(k)).map(|(k, m)| [k, m])).into();
        let shut = [0, 1].map(|d| if s.shut(d) { 'T' } else { 'F' });
        let form = format!("{},{},({net}),.UNSPECIFIED.,.{}.,.{}.,.F.", s.deg[0], s.deg[1], shut[0], shut[1]);
        let ks = format!("({a}),({b}),({u}),({v}),.UNSPECIFIED.");
        if s.w.is_empty() {
            return self.put(&format!("B_SPLINE_SURFACE_WITH_KNOTS('',{form},{ks})"));
        }
        let w = s.w.chunks(s.n[1]).map(|r| format!("({})", r.iter().map(|w| num(*w)).collect::<Vec<_>>().join(","))).collect::<Vec<_>>().join(",");
        self.put(&format!("(BOUNDED_SURFACE() B_SPLINE_SURFACE({form}) B_SPLINE_SURFACE_WITH_KNOTS({ks}) GEOMETRIC_REPRESENTATION_ITEM() RATIONAL_B_SPLINE_SURFACE(({w})) REPRESENTATION_ITEM('') SURFACE())"))
    }
    fn vertex(&mut self, p: V3) -> usize {
        let p = self.point(p);
        self.put(&format!("VERTEX_POINT('',#{p})"))
    }
    fn edge(&mut self, a: usize, b: usize, c: usize) -> usize {
        self.put(&format!("EDGE_CURVE('',#{a},#{b},#{c},.T.)"))
    }
    fn bound(&mut self, edges: &[(usize, bool)], outer: bool) -> usize {
        let l: Vec<usize> = edges.iter().map(|(e, f)| self.put(&format!("ORIENTED_EDGE('',*,*,#{e},.{}.)", if *f { 'T' } else { 'F' }))).collect();
        let l = self.put(&format!("EDGE_LOOP('',{})", list(l)));
        self.put(&format!("{}('',#{l},.T.)", if outer { "FACE_OUTER_BOUND" } else { "FACE_BOUND" }))
    }
}

/// Abstand eines Punkts von seiner Fläche, auch seitlich über ihren Rand hinaus.
fn off(f: &Face, p: V3) -> Option<f64> {
    f.dist(p).map(|d| d.0.abs())
}
/// Nächster Punkt, der auf allen Flächen zugleich liegt.
fn onto(p: V3, on: &[&Face]) -> V3 {
    let mut q = p;
    for _ in 0..12 {
        // Flächen, die hier glatt ineinander übergehen, stellen fast dieselbe Bedingung.
        let rows: Vec<(V3, f64)> = on.iter().filter_map(|f| f.dist(q)).map(|(d, n)| (n, -d)).collect();
        let d = meet(&rows);
        q = add(q, d);
        if len(d) < 1e-10 {
            break;
        }
    }
    if q.iter().all(|v| v.is_finite()) { q } else { p }
}

struct Shape<'a> {
    s: &'a Solid,
    /// Flächen, die nicht als ganze Fläche geschrieben werden können.
    rough: Vec<bool>,
    verts: Vec<V3>,
}
impl<'a> Shape<'a> {
    fn new(s: &'a Solid) -> Shape<'a> {
        let mut rough: Vec<bool> = s.faces.iter().map(|f| (f.surf == Surf::Free && f.patch.is_none()) || matches!(f.surf, Surf::Torus { big, small, .. } if small >= big * 0.999)).collect();
        for (t, f) in s.tris.iter().zip(&s.of) {
            let f = *f as usize;
            if !rough[f] && t.iter().any(|v| off(&s.faces[f], s.verts[*v as usize]).is_none_or(|d| d > NEAR)) {
                rough[f] = true;
            }
        }
        // Kegel über beide Seiten der Spitze gibt es nicht als eine Fläche.
        for (i, f) in s.faces.iter().enumerate() {
            if let Surf::Cone { o, a, .. } = f.surf {
                let (lo, hi) = (0..s.tris.len()).filter(|t| s.of[*t] as usize == i).flat_map(|t| s.tri(t)).map(|p| dot(sub(p, o), a)).fold((0.0f64, 0.0f64), |r, h| (r.0.min(h), r.1.max(h)));
                if lo < -1e-6 && hi > 1e-6 {
                    rough[i] = true;
                }
            }
        }
        let mut on: Vec<Vec<u32>> = vec![vec![]; s.verts.len()];
        for (t, f) in s.tris.iter().zip(&s.of) {
            for v in t {
                let l = &mut on[*v as usize];
                if !rough[*f as usize] && !l.contains(f) {
                    l.push(*f);
                }
            }
        }
        let verts = s
            .verts
            .iter()
            .zip(&on)
            .map(|(p, l)| {
                let q = onto(*p, &l.iter().map(|f| &s.faces[*f as usize]).collect::<Vec<_>>());
                if dist(*p, q) < NEAR * 2.0 { q } else { *p }
            })
            .collect();
        Shape { s, rough, verts }
    }
    /// Ecken entlang der Naht eines geschlossenen Netzes, wenn sie dort noch Kanten bilden.
    fn seam(&self, f: u32) -> Option<Vec<u32>> {
        let s = self.s.faces[f as usize].patch.as_ref().filter(|_| self.s.faces[f as usize].surf == Surf::Free)?;
        let d = match [s.shut(0), s.shut(1)] {
            [true, false] => 0,
            [false, true] => 1,
            _ => return None,
        };
        let r = s.range();
        let size = len(Bounds::of(s.p.iter().copied()).size());
        let tris: Vec<[u32; 3]> = self.s.tris.iter().zip(&self.s.of).filter(|t| *t.1 == f).map(|t| *t.0).collect();
        let mut on: HashMap<u32, f64> = HashMap::new();
        for v in tris.iter().flatten() {
            if !on.contains_key(v) {
                let p = self.verts[*v as usize];
                let t = s.near(p)[1 - d];
                let q = if d == 0 { [r[0][0], t] } else { [t, r[1][0]] };
                on.insert(*v, if dist(s.at(q), p) < 1e-5 * size { t } else { f64::NAN });
            }
        }
        let mut up: HashMap<u32, u32> = HashMap::new();
        for t in &tris {
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                for (a, b) in [(a, b), (b, a)] {
                    if on[&a] < on[&b] && up.insert(a, b).is_some_and(|o| o != b) {
                        return None;
                    }
                }
            }
        }
        let low = *up.keys().min_by(|a, b| on[a].total_cmp(&on[b]))?;
        let mut l = vec![low];
        while let Some(n) = up.get(&l[l.len() - 1]) {
            l.push(*n);
        }
        (l.len() == up.len() + 1).then_some(l)
    }
    /// Dreiecke je zusammenhängender Hülle.
    fn shells(&self) -> Vec<Vec<u32>> {
        let mut up: Vec<u32> = (0..self.verts.len() as u32).collect();
        fn root(up: &mut [u32], mut i: u32) -> u32 {
            while up[i as usize] != i {
                up[i as usize] = up[up[i as usize] as usize];
                i = up[i as usize];
            }
            i
        }
        for t in &self.s.tris {
            for k in 1..3 {
                let (a, b) = (root(&mut up, t[0]), root(&mut up, t[k]));
                up[a.max(b) as usize] = a.min(b);
            }
        }
        let mut by: HashMap<u32, usize> = HashMap::new();
        let mut out: Vec<Vec<u32>> = vec![];
        for (i, t) in self.s.tris.iter().enumerate() {
            let r = root(&mut up, t[0]);
            let k = *by.entry(r).or_insert_with(|| {
                out.push(vec![]);
                out.len() - 1
            });
            out[k].push(i as u32);
        }
        out
    }
    fn write(&self, o: &mut Out) -> Vec<usize> {
        let s = self.s;
        let mut dots: HashMap<u32, usize> = HashMap::new();
        let mut dot_of = |o: &mut Out, v: u32| *dots.entry(v).or_insert_with(|| o.vertex(self.verts[v as usize]));
        // Nähte in sich geschlossener Netze: Weg von einem Rand zum anderen.
        let seams: HashMap<u32, Vec<u32>> = (0..s.faces.len() as u32).filter(|f| !self.rough[*f as usize]).filter_map(|f| Some((f, self.seam(f)?))).collect();
        let ends: Vec<u32> = seams.values().flat_map(|l| [l[0], l[l.len() - 1]]).collect();
        // Kanten zwischen ganzen Flächen; jede kennt ihre Abschnitte in Laufrichtung.
        let mut whole: HashMap<(u32, u32), (usize, bool)> = HashMap::new();
        let mut made: Vec<usize> = vec![];
        for e in s.edges() {
            if e.faces.iter().any(|f| self.rough[*f as usize]) {
                continue;
            }
            let mut pts = e.pts.clone();
            if e.closed {
                // Umlaufende Kanten beginnen an der Naht.
                let k = pts.iter().position(|v| ends.contains(v)).unwrap_or(0);
                pts.rotate_left(k);
            }
            let p: Vec<V3> = pts.iter().map(|v| self.verts[*v as usize]).collect();
            let (a, b) = (pts[0], if e.closed { pts[0] } else { pts[pts.len() - 1] });
            let id = [dot_of(o, a), dot_of(o, b)];
            let flat = !e.closed && p.iter().all(|q| len(cross(unit(sub(p[p.len() - 1], p[0])), sub(*q, p[0]))) < 1e-5);
            let c = if flat {
                o.line(p[0], p[p.len() - 1])
            } else if let Some((c, n, r)) = circle_of(&p, e.closed) {
                o.circle(c, n, r, sub(p[0], c))
            } else {
                let mut p = p;
                if e.closed {
                    p.push(p[0]);
                }
                o.spline(&p)
            };
            let k = made.len();
            made.push(o.edge(id[0], id[1], c));
            let n = pts.len();
            for i in 0..if e.closed { n } else { n - 1 } {
                let (x, y) = (pts[i], pts[(i + 1) % n]);
                whole.insert((x, y), (k, true));
                whole.insert((y, x), (k, false));
            }
        }
        let mut sewn: HashMap<u32, (usize, u32, u32)> = HashMap::new();
        for (f, l) in &seams {
            let p: Vec<V3> = l.iter().map(|v| self.verts[*v as usize]).collect();
            let id = [dot_of(o, l[0]), dot_of(o, l[l.len() - 1])];
            let c = if p.len() == 2 { o.line(p[0], p[1]) } else { o.spline(&p) };
            sewn.insert(*f, (o.edge(id[0], id[1], c), l[0], l[l.len() - 1]));
        }
        // Alle übrigen Kanten Stück für Stück.
        let mut bits: HashMap<(u32, u32), usize> = HashMap::new();
        let mut bit = |o: &mut Out, a: u32, b: u32| -> (usize, bool) {
            let k = (a.min(b), a.max(b));
            let e = *bits.entry(k).or_insert_with(|| {
                let (x, y) = (dot_of(o, k.0), dot_of(o, k.1));
                let l = o.line(self.verts[k.0 as usize], self.verts[k.1 as usize]);
                o.edge(x, y, l)
            });
            (e, a < b)
        };
        let mut solids: Vec<(usize, Vec<u32>)> = vec![];
        let mut hollow: Vec<(usize, u32)> = vec![];
        let mut open: Vec<usize> = vec![];
        for shell in self.shells() {
            let mut faces: Vec<usize> = vec![];
            let mut by: HashMap<u32, Vec<[u32; 3]>> = HashMap::new();
            let mut order = vec![];
            for t in &shell {
                let f = s.of[*t as usize];
                by.entry(f).or_insert_with(|| { order.push(f); vec![] }).push(s.tris[*t as usize]);
            }
            for f in order {
                let tris = &by[&f];
                if self.rough[f as usize] {
                    for t in tris {
                        let p = t.map(|v| self.verts[v as usize]);
                        let n = cross(sub(p[1], p[0]), sub(p[2], p[0]));
                        if len(n) < 1e-14 {
                            continue;
                        }
                        let l = [0, 1, 2].map(|k| bit(o, t[k], t[(k + 1) % 3]));
                        let b = o.bound(&l, true);
                        let a = o.axis(p[0], n, sub(p[1], p[0]));
                        let g = o.put(&format!("PLANE('',#{a})"));
                        faces.push(o.put(&format!("ADVANCED_FACE('',(#{b}),#{g},.T.)")));
                    }
                    continue;
                }
                let mut loops: Vec<(f64, Vec<(usize, bool)>)> = vec![];
                let mut rims = rim(tris);
                // Mit Naht wird aus zwei umlaufenden Rändern einer.
                let sew = sewn.get(&f).copied().filter(|(_, a, b)| {
                    let at = |v: &u32| rims.iter().position(|l| l.contains(v));
                    rims.len() == 2 && at(a).is_some() && at(b).is_some() && at(a) != at(b)
                });
                if let Some((_, a, _)) = sew {
                    if !rims[0].contains(&a) {
                        rims.swap(0, 1);
                    }
                }
                for (r, l) in rims.into_iter().enumerate() {
                    let n = l.len();
                    let key = |i: usize| (l[i % n], l[(i + 1) % n]);
                    // An einem Kantenwechsel beginnen, damit jede Kante am Stück erscheint.
                    let first = sew.and_then(|(_, a, b)| l.iter().position(|v| *v == if r == 0 { a } else { b }));
                    let start = first.or_else(|| (0..n).find(|i| whole.get(&key(*i)).map(|e| e.0) != whole.get(&key(i + n - 1)).map(|e| e.0))).unwrap_or(0);
                    let mut run: Vec<(usize, bool)> = vec![];
                    let mut last = None;
                    for i in start..start + n {
                        match whole.get(&key(i)) {
                            Some(e) => {
                                if last != Some(e.0) {
                                    run.push((made[e.0], e.1));
                                }
                                last = Some(e.0);
                            }
                            None => {
                                run.push(bit(o, key(i).0, key(i).1));
                                last = None;
                            }
                        }
                    }
                    let p: Vec<V3> = l.iter().map(|v| self.verts[*v as usize]).collect();
                    let area = (1..n - 1).fold([0.0; 3], |s, i| add(s, cross(sub(p[i], p[0]), sub(p[i + 1], p[0]))));
                    loops.push((len(area), run));
                }
                if let Some((e, ..)) = sew {
                    let (_, back) = loops.pop().unwrap_or_default();
                    loops[0].1.push((e, true));
                    loops[0].1.extend(back);
                    loops[0].1.push((e, false));
                }
                loops.sort_by(|a, b| b.0.total_cmp(&a.0));
                let flat = matches!(s.faces[f as usize].surf, Surf::Plane { .. });
                let mut bounds: Vec<usize> = loops.iter().enumerate().map(|(i, l)| o.bound(&l.1, flat && i == 0)).collect();
                let (g, same, extra) = self.surface(o, f, tris, bounds.is_empty());
                bounds.extend(extra);
                faces.push(o.put(&format!("ADVANCED_FACE('',{},#{g},.{}.)", list(bounds), if same { 'T' } else { 'F' })));
            }
            if s.is_open() {
                let c = o.put(&format!("OPEN_SHELL('',{})", list(faces)));
                open.push(o.put(&format!("SHELL_BASED_SURFACE_MODEL('',(#{c}))")));
                continue;
            }
            let volume: f64 = shell.iter().map(|t| { let t = s.tri(*t as usize); dot(t[0], cross(t[1], t[2])) }).sum();
            let c = o.put(&format!("CLOSED_SHELL('',{})", list(faces)));
            if volume > 0.0 { solids.push((c, shell)) } else { hollow.push((c, s.tris[shell[0] as usize][0])) }
        }
        if s.is_open() {
            return open;
        }
        // Hohlräume der Hülle zuordnen, in der sie liegen.
        let mut voids: Vec<Vec<usize>> = vec![vec![]; solids.len()];
        for (c, v) in hollow {
            let d = unit([0.267_31, 0.534_17, 0.802_93]);
            let inside = |t: &[u32]| t.iter().filter(|i| ray_tri(s.verts[v as usize], d, s.tri(**i as usize)).is_some()).count() % 2 == 1;
            let k = if solids.len() == 1 { 0 } else { solids.iter().position(|x| inside(&x.1)).unwrap_or(0) };
            if let Some(l) = voids.get_mut(k) {
                l.push(o.put(&format!("ORIENTED_CLOSED_SHELL('',*,#{c},.T.)")));
            }
        }
        solids.iter().zip(voids).map(|((c, _), v)| if v.is_empty() { o.put(&format!("MANIFOLD_SOLID_BREP('',#{c})")) } else { o.put(&format!("BREP_WITH_VOIDS('',#{c},{})", list(v))) }).collect()
    }
    /// Trägerfläche, ob ihre Normale nach außen zeigt, und zusätzliche Ränder für Flächen ohne Rand.
    fn surface(&self, o: &mut Out, f: u32, tris: &[[u32; 3]], bare: bool) -> (usize, bool, Vec<usize>) {
        let t = tris.iter().max_by(|a, b| {
            let size = |t: &[u32; 3]| { let p = t.map(|v| self.verts[v as usize]); len(cross(sub(p[1], p[0]), sub(p[2], p[0]))) };
            size(a).total_cmp(&size(b))
        });
        let p = t.map_or([[0.0; 3]; 3], |t| t.map(|v| self.verts[v as usize]));
        let n = cross(sub(p[1], p[0]), sub(p[2], p[0]));
        let surf = self.s.faces[f as usize].surf;
        let mid = mul(add(add(p[0], p[1]), p[2]), 1.0 / 3.0);
        let same = self.s.faces[f as usize].dist(mid).is_none_or(|d| dot(d.1, n) > 0.0);
        let mut extra = vec![];
        let g = match surf {
            Surf::Plane { n: m, d } => {
                let a = o.axis(mul(m, d), n, across(unit(n)));
                return (o.put(&format!("PLANE('',#{a})")), true, extra);
            }
            Surf::Cylinder { o: c, a, r } => {
                let a = o.axis(c, a, across(a));
                o.put(&format!("CYLINDRICAL_SURFACE('',#{a},{})", num(r)))
            }
            Surf::Cone { o: c, a, k } => {
                let hs: Vec<f64> = tris.iter().flatten().map(|v| dot(sub(self.verts[*v as usize], c), a)).collect();
                let far = hs.iter().copied().fold(0.0, |m: f64, h| if h.abs() > m.abs() { h } else { m });
                let (a, h) = if far < 0.0 { (mul(a, -1.0), -far) } else { (a, far) };
                // Reicht die Fläche bis zur Spitze, gehört sie als Punkt zum Rand.
                if hs.iter().any(|h| h.abs() < 1e-6) {
                    let v = o.vertex(c);
                    let l = o.put(&format!("VERTEX_LOOP('',#{v})"));
                    extra.push(o.put(&format!("FACE_BOUND('',#{l},.T.)")));
                }
                let x = o.axis(mad(c, a, h), a, across(a));
                o.put(&format!("CONICAL_SURFACE('',#{x},{},{})", num(k * h), num(k.atan())))
            }
            Surf::Sphere { c, r } => {
                let (z, x) = ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
                if bare {
                    // Ganze Kugel: ein halber Kreis von Pol zu Pol als Naht.
                    let (lo, hi) = (o.vertex(mad(c, z, -r)), o.vertex(mad(c, z, r)));
                    let k = o.circle(c, [0.0, -1.0, 0.0], r, mul(z, -1.0));
                    let e = o.edge(lo, hi, k);
                    extra.push(o.bound(&[(e, true), (e, false)], false));
                }
                let a = o.axis(c, z, x);
                o.put(&format!("SPHERICAL_SURFACE('',#{a},{})", num(r)))
            }
            Surf::Torus { c, a, big, small } => {
                let x = across(a);
                if bare {
                    let p = mad(c, x, big + small);
                    let v = o.vertex(p);
                    let k = o.circle(c, a, big + small, x);
                    let e = o.edge(v, v, k);
                    let k = o.circle(mad(c, x, big), cross(x, a), small, x);
                    let h = o.edge(v, v, k);
                    extra.push(o.bound(&[(e, true), (h, true), (e, false), (h, false)], false));
                }
                let a = o.axis(c, a, x);
                o.put(&format!("TOROIDAL_SURFACE('',#{a},{},{})", num(big), num(small)))
            }
            Surf::Free => match &self.s.faces[f as usize].patch {
                Some(p) => o.net(p),
                None => unreachable!("freie Flächen ohne genaue Form werden als Dreiecke geschrieben"),
            },
        };
        (g, same, extra)
    }
}

/// Schreibt jeden Teil als eigenes Produkt mit Namen und Farbe.
pub fn write(parts: &[Part]) -> Result<Vec<u8>, Error> {
    if parts.is_empty() {
        return Err(Error::Empty);
    }
    let mut o = Out::default();
    let app = o.put("APPLICATION_CONTEXT('core data for automotive mechanical design processes')");
    o.put(&format!("APPLICATION_PROTOCOL_DEFINITION('international standard','automotive_design',2000,#{app})"));
    let (pc, dc) = (o.put(&format!("PRODUCT_CONTEXT('',#{app},'mechanical')")), o.put(&format!("PRODUCT_DEFINITION_CONTEXT('part definition',#{app},'design')")));
    let mm = o.put("(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.))");
    let rad = o.put("(NAMED_UNIT(*) PLANE_ANGLE_UNIT() SI_UNIT($,.RADIAN.))");
    let sr = o.put("(NAMED_UNIT(*) SI_UNIT($,.STERADIAN.) SOLID_ANGLE_UNIT())");
    let fine = o.put(&format!("UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-3),#{mm},'distance_accuracy_value','')"));
    let ctx = o.put(&format!(
        "(GEOMETRIC_REPRESENTATION_CONTEXT(3) GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#{fine})) GLOBAL_UNIT_ASSIGNED_CONTEXT((#{mm},#{rad},#{sr})) REPRESENTATION_CONTEXT('',''))"
    ));
    let mut styled = vec![];
    for (i, p) in parts.iter().enumerate() {
        let s = Shape::new(&p.solid);
        let mut items = s.write(&mut o);
        o.seen.clear();
        if items.is_empty() {
            return Err(Error::Empty);
        }
        let c = p.color.map(|c| num(f64::from(c) / 255.0));
        let c = o.put(&format!("COLOUR_RGB('',{},{},{})", c[0], c[1], c[2]));
        let c = o.put(&format!("FILL_AREA_STYLE_COLOUR('',#{c})"));
        let c = o.put(&format!("FILL_AREA_STYLE('',(#{c}))"));
        let c = o.put(&format!("SURFACE_STYLE_FILL_AREA(#{c})"));
        let c = o.put(&format!("SURFACE_SIDE_STYLE('',(#{c}))"));
        let c = o.put(&format!("SURFACE_STYLE_USAGE(.BOTH.,#{c})"));
        let c = o.put(&format!("PRESENTATION_STYLE_ASSIGNMENT((#{c}))"));
        for b in &items {
            styled.push(o.put(&format!("STYLED_ITEM('color',(#{c}),#{b})")));
        }
        items.insert(0, o.axis([0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]));
        let name = text(if p.name.is_empty() { "Body" } else { &p.name });
        let pr = o.put(&format!("PRODUCT('{}','{name}','',(#{pc}))", i + 1));
        o.put(&format!("PRODUCT_RELATED_PRODUCT_CATEGORY('part','',(#{pr}))"));
        let f = o.put(&format!("PRODUCT_DEFINITION_FORMATION('','',#{pr})"));
        let d = o.put(&format!("PRODUCT_DEFINITION('design','',#{f},#{dc})"));
        let ds = o.put(&format!("PRODUCT_DEFINITION_SHAPE('','',#{d})"));
        let rep = if p.solid.is_open() { "MANIFOLD_SURFACE_SHAPE_REPRESENTATION" } else { "ADVANCED_BREP_SHAPE_REPRESENTATION" };
        let r = o.put(&format!("{rep}('{name}',{},#{ctx})", list(items)));
        o.put(&format!("SHAPE_DEFINITION_REPRESENTATION(#{ds},#{r})"));
    }
    o.put(&format!("MECHANICAL_DESIGN_GEOMETRIC_PRESENTATION_REPRESENTATION('',{},#{ctx})", list(styled)));
    Ok(format!(
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('PixelFlop'),'2;1');\nFILE_NAME('','1970-01-01T00:00:00',(''),(''),'PixelFlop {0}','PixelFlop','');\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN {{ 1 0 10303 214 1 1 1 1 }}'));\nENDSEC;\nDATA;\n{1}ENDSEC;\nEND-ISO-10303-21;\n",
        env!("CARGO_PKG_VERSION"),
        o.text
    )
    .into_bytes())
}
