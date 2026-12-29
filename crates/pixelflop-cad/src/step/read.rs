//! Liest Körper, Baugruppen, Namen und Farben.

use super::curve::Curve;
use super::parse::{Entity, Val, parse};
use super::skin::{Dot, Skin};
use crate::Error;
use crate::math::*;
use crate::solid::{Face, Name, Solid, Surf};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

/// Ein gelesener Körper.
#[derive(Clone, Debug)]
pub struct Piece {
    pub name: String,
    pub solid: Solid,
    pub color: Option<[u8; 3]>,
    /// Flächen, die fehlen oder nur angenähert wurden.
    pub mended: bool,
}
/// Obergrenze für Exemplare einer Baugruppe.
const MOST: usize = 5000;

#[derive(Default)]
pub(super) struct File {
    pub e: HashMap<u32, Entity>,
    /// Fertige Kurven und Flächen aus anderen Formaten; sie gehen den Einträgen vor.
    pub curves: HashMap<u32, Curve>,
    pub skins: HashMap<u32, Skin>,
}
impl File {
    fn get(&self, i: u32) -> &[(String, Vec<Val>)] {
        self.e.get(&i).map_or(&[], Vec::as_slice)
    }
    /// Werte eines Eintrags oder eines Teils davon.
    fn part(&self, i: u32, n: &str) -> Option<&[Val]> {
        self.get(i).iter().find(|p| p.0 == n).map(|p| p.1.as_slice())
    }
    fn first(&self, i: u32) -> Option<(&str, &[Val])> {
        self.get(i).first().map(|p| (p.0.as_str(), p.1.as_slice()))
    }
    fn all<'a>(&'a self, n: &'a str) -> impl Iterator<Item = (u32, &'a [Val])> + 'a {
        let mut v: Vec<(u32, &[Val])> = self.e.iter().filter_map(|(i, e)| e.iter().find(|p| p.0 == n).map(|p| (*i, p.1.as_slice()))).collect();
        v.sort_by_key(|x| x.0);
        v.into_iter()
    }
    fn vec(&self, i: u32) -> Option<V3> {
        let (n, a) = self.first(i)?;
        if n == "VECTOR" {
            let d = self.vec(a.get(1)?.id()?)?;
            return Some(mul(unit(d), a.get(2)?.num()?));
        }
        let v = a.get(1)?.nums();
        (n == "CARTESIAN_POINT" || n == "DIRECTION").then(|| [v.first().copied().unwrap_or(0.0), v.get(1).copied().unwrap_or(0.0), v.get(2).copied().unwrap_or(0.0)])
    }
    fn frame(&self, i: u32) -> Option<Frame> {
        let (_, a) = self.first(i)?;
        let o = self.vec(a.get(1)?.id()?)?;
        let z = a.get(2).and_then(Val::id).and_then(|i| self.vec(i)).map_or([0.0, 0.0, 1.0], unit);
        let x = a.get(3).and_then(Val::id).and_then(|i| self.vec(i)).unwrap_or_else(|| across(z));
        let x = sub(x, mul(z, dot(x, z)));
        let x = if len(x) < 1e-9 { across(z) } else { unit(x) };
        Some(Frame { o, x, y: cross(z, x) })
    }
    fn curve(&self, i: u32, deep: usize) -> Option<Curve> {
        if deep > 8 {
            return None;
        }
        if let Some(c) = self.curves.get(&i) {
            return Some(c.clone());
        }
        if self.part(i, "B_SPLINE_CURVE").is_some() || self.first(i).is_some_and(|p| matches!(p.0, "B_SPLINE_CURVE_WITH_KNOTS" | "BEZIER_CURVE" | "QUASI_UNIFORM_CURVE" | "UNIFORM_CURVE")) {
            return self.spline(i);
        }
        let (n, a) = self.first(i)?;
        Some(match n {
            "LINE" => Curve::Line { o: self.vec(a.get(1)?.id()?)?, d: self.vec(a.get(2)?.id()?)? },
            "CIRCLE" => {
                let (f, r) = (self.frame(a.get(1)?.id()?)?, a.get(2)?.num()?);
                Curve::Round { c: f.o, x: mul(f.x, r), y: mul(f.y, r) }
            }
            "ELLIPSE" => {
                let f = self.frame(a.get(1)?.id()?)?;
                Curve::Round { c: f.o, x: mul(f.x, a.get(2)?.num()?), y: mul(f.y, a.get(3)?.num()?) }
            }
            "POLYLINE" => {
                let p: Vec<V3> = a.get(1)?.ids().into_iter().filter_map(|i| self.vec(i)).collect();
                if p.len() < 2 {
                    return None;
                }
                let mut k: Vec<f64> = (0..p.len()).map(|i| i as f64).collect();
                k.insert(0, 0.0);
                k.push((p.len() - 1) as f64);
                Curve::Spline { deg: 1, w: vec![1.0; p.len()], k, p }
            }
            "TRIMMED_CURVE" | "SURFACE_CURVE" | "SEAM_CURVE" | "INTERSECTION_CURVE" => return self.curve(a.get(1)?.id()?, deep + 1),
            _ => return None,
        })
    }
    fn spline(&self, i: u32) -> Option<Curve> {
        let whole = self.first(i)?;
        let base = self.part(i, "B_SPLINE_CURVE");
        // Einfache Einträge tragen vorn noch den Namen.
        let a = base.unwrap_or(whole.1.get(1..)?);
        let deg = a.first()?.num()? as usize;
        let p: Vec<V3> = a.get(1)?.ids().into_iter().filter_map(|i| self.vec(i)).collect();
        let k = match (base, self.part(i, "B_SPLINE_CURVE_WITH_KNOTS")) {
            (Some(_), Some(k)) => knots(k.first()?, k.get(1)?),
            (None, Some(k)) => knots(k.get(6)?, k.get(7)?),
            _ => even(deg, p.len(), self.get(i).iter().any(|p| p.0 == "BEZIER_CURVE"), self.get(i).iter().any(|p| p.0 == "UNIFORM_CURVE")),
        };
        let w = self.part(i, "RATIONAL_B_SPLINE_CURVE").and_then(|r| r.first()).map_or_else(|| vec![1.0; p.len()], Val::nums);
        (deg > 0 && p.len() > deg && k.len() == p.len() + deg + 1 && w.len() == p.len() && w.iter().all(|w| *w > 0.0)).then_some(Curve::Spline { deg, k, p, w })
    }
    fn skin(&self, i: u32, angle: f64, deep: usize) -> Option<Skin> {
        if deep > 8 {
            return None;
        }
        if let Some(s) = self.skins.get(&i) {
            return Some(s.clone());
        }
        if self.part(i, "B_SPLINE_SURFACE").is_some() || self.first(i).is_some_and(|p| matches!(p.0, "B_SPLINE_SURFACE_WITH_KNOTS" | "BEZIER_SURFACE" | "QUASI_UNIFORM_SURFACE" | "UNIFORM_SURFACE")) {
            return self.net(i);
        }
        let (n, a) = self.first(i)?;
        let f = || self.frame(a.get(1)?.id()?);
        let num = |k: usize| a.get(k).and_then(Val::num);
        Some(match n {
            "PLANE" => Skin::Plane(f()?),
            "CYLINDRICAL_SURFACE" => Skin::Cylinder(f()?, num(2)?),
            "CONICAL_SURFACE" => {
                let (f, r, t) = (f()?, num(2)?, (num(3)? * angle).tan());
                if t.abs() < 1e-9 {
                    return Some(Skin::Cylinder(f, r));
                }
                // Öffnet sich der Kegel nach unten, die Achse umdrehen.
                let f = if t < 0.0 { Frame { y: mul(f.y, -1.0), ..f } } else { f };
                let t = t.abs();
                Skin::Cone(Frame { o: mad(f.o, f.n(), -r / t), ..f }, t)
            }
            "SPHERICAL_SURFACE" => Skin::Sphere(f()?, num(2)?),
            "TOROIDAL_SURFACE" | "DEGENERATE_TOROIDAL_SURFACE" => Skin::Torus(f()?, num(2)?, num(3)?),
            "SURFACE_OF_LINEAR_EXTRUSION" => Skin::Pull(self.curve(a.get(1)?.id()?, 0)?, self.vec(a.get(2)?.id()?)?),
            "SURFACE_OF_REVOLUTION" => {
                let (_, x) = self.first(a.get(2)?.id()?)?;
                let (o, z) = (self.vec(x.get(1)?.id()?)?, x.get(2).and_then(Val::id).and_then(|i| self.vec(i)).unwrap_or([0.0, 0.0, 1.0]));
                Skin::Spin(self.curve(a.get(1)?.id()?, 0)?, Frame::on(o, z))
            }
            "RECTANGULAR_TRIMMED_SURFACE" | "CURVE_BOUNDED_SURFACE" => return self.skin(a.get(1)?.id()?, angle, deep + 1),
            _ => return None,
        })
    }
    fn net(&self, i: u32) -> Option<Skin> {
        let base = self.part(i, "B_SPLINE_SURFACE");
        let a = base.unwrap_or(self.first(i)?.1.get(1..)?);
        let deg = [a.first()?.num()? as usize, a.get(1)?.num()? as usize];
        let rows = a.get(2)?.list();
        let n = [rows.len(), rows.first()?.list().len()];
        let p: Vec<V3> = rows.iter().flat_map(Val::ids).filter_map(|i| self.vec(i)).collect();
        let k = match (base, self.part(i, "B_SPLINE_SURFACE_WITH_KNOTS")) {
            (Some(_), Some(k)) => [knots(k.first()?, k.get(2)?), knots(k.get(1)?, k.get(3)?)],
            (None, Some(k)) => [knots(k.get(8)?, k.get(10)?), knots(k.get(9)?, k.get(11)?)],
            _ => {
                let is = |n: &str| self.get(i).iter().any(|p| p.0 == n);
                [0, 1].map(|d| even(deg[d], n[d], is("BEZIER_SURFACE"), is("UNIFORM_SURFACE")))
            }
        };
        let w = self.part(i, "RATIONAL_B_SPLINE_SURFACE").and_then(|r| r.first()).map_or_else(|| vec![1.0; p.len()], |r| r.list().iter().flat_map(Val::nums).collect());
        let ok = (0..2).all(|d| deg[d] > 0 && n[d] > deg[d] && k[d].len() == n[d] + deg[d] + 1) && p.len() == n[0] * n[1] && w.len() == p.len() && w.iter().all(|w| *w > 0.0);
        ok.then(|| Skin::net(deg, k, n, p, w))
    }
    /// Faktoren für Millimeter und Bogenmaß zu einem Zusammenhang.
    fn units(&self, ctx: u32) -> (f64, f64) {
        let (mut mm, mut rad) = (1.0, 1.0);
        let Some(u) = self.part(ctx, "GLOBAL_UNIT_ASSIGNED_CONTEXT") else { return (mm, rad) };
        for i in u.first().map(Val::ids).unwrap_or_default() {
            let v = self.unit(i, 0);
            if self.part(i, "LENGTH_UNIT").is_some() {
                mm = v * 1000.0;
            } else if self.part(i, "PLANE_ANGLE_UNIT").is_some() {
                rad = v;
            }
        }
        (mm, rad)
    }
    /// Größe einer Einheit in Metern oder Bogenmaß.
    fn unit(&self, i: u32, deep: usize) -> f64 {
        if let Some(s) = self.part(i, "SI_UNIT") {
            let k = match s.first() {
                Some(Val::Enum(p)) => match p.as_str() {
                    "MICRO" => 1e-6,
                    "MILLI" => 1e-3,
                    "CENTI" => 1e-2,
                    "DECI" => 0.1,
                    "KILO" => 1e3,
                    "NANO" => 1e-9,
                    _ => 1.0,
                },
                _ => 1.0,
            };
            return k;
        }
        let factor = self.part(i, "CONVERSION_BASED_UNIT").and_then(|c| c.get(1)?.id()).filter(|_| deep < 4).and_then(|m| {
            let a = &self.first(m)?.1;
            Some(a.first()?.num()? * self.unit(a.get(1)?.id()?, deep + 1))
        });
        factor.filter(|k| *k > 0.0).unwrap_or(1.0)
    }
}
fn knots(m: &Val, k: &Val) -> Vec<f64> {
    m.nums().into_iter().zip(k.nums()).flat_map(|(m, k)| std::iter::repeat_n(k, (m.max(0.0) as usize).min(64))).collect()
}
fn even(deg: usize, n: usize, bezier: bool, plain: bool) -> Vec<f64> {
    if plain {
        return (0..n + deg + 1).map(|i| i as f64).collect();
    }
    (0..n + deg + 1)
        .map(|i| {
            if bezier {
                return ((i + deg - 1) / deg.max(1)).saturating_sub(1).min((n - 1) / deg.max(1)) as f64;
            }
            i.saturating_sub(deg).min(n - deg) as f64
        })
        .collect()
}

/// Sammelt Ecken und Dreiecke eines Körpers.
pub(super) struct Mesher<'a> {
    f: &'a File,
    feat: u32,
    angle: f64,
    tol: f64,
    verts: Vec<V3>,
    dots: HashMap<u32, u32>,
    edges: HashMap<u32, Vec<Dot>>,
    tris: Vec<[u32; 3]>,
    of: Vec<u32>,
    faces: Vec<Face>,
    bad: bool,
}
impl<'a> Mesher<'a> {
    pub fn new(f: &'a File, feat: u32, angle: f64, tol: f64) -> Self {
        Mesher { f, feat, angle, tol, verts: vec![], dots: HashMap::new(), edges: HashMap::new(), tris: vec![], of: vec![], faces: vec![], bad: false }
    }
    pub fn count(&self) -> usize {
        self.faces.len()
    }
    pub fn faces(&mut self, list: &[(u32, bool)]) {
        for (f, flip) in list {
            if self.face(*f, *flip).is_none() {
                self.bad = true;
            }
        }
    }
    /// Zerlegt in zusammenhängende Stücke mit einheitlicher Außenseite, jeweils mit der Nummer ihrer ersten Fläche.
    pub fn pieces(mut self) -> Vec<(usize, Self)> {
        let first: Vec<Option<usize>> = (0..self.faces.len()).map(|f| self.of.iter().position(|o| *o as usize == f)).collect();
        let was: Vec<Option<[u32; 3]>> = first.iter().map(|i| i.map(|i| self.tris[i])).collect();
        crate::io::align(&mut self.tris);
        for (f, (i, t)) in first.iter().zip(&was).enumerate() {
            // Gewendete Flächen nehmen ihre genaue Form mit.
            if i.map(|i| self.tris[i]) != *t {
                if let Some(p) = &mut self.faces[f].patch {
                    Arc::make_mut(p).turn();
                }
            }
        }
        let mut up: Vec<usize> = (0..self.faces.len()).collect();
        fn root(up: &mut [usize], mut i: usize) -> usize {
            while up[i] != i {
                up[i] = up[up[i]];
                i = up[i];
            }
            i
        }
        let mut seen: HashMap<(u32, u32), usize> = HashMap::new();
        for (t, f) in self.tris.iter().zip(&self.of) {
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                let o = *seen.entry((a.min(b), a.max(b))).or_insert(*f as usize);
                let (x, y) = (root(&mut up, o), root(&mut up, *f as usize));
                up[x.max(y)] = x.min(y);
            }
        }
        let mut out: BTreeMap<usize, Self> = BTreeMap::new();
        let mut at: HashMap<u32, u32> = HashMap::new();
        let mut to: HashMap<u32, u32> = HashMap::new();
        for (t, f) in self.tris.iter().zip(&self.of) {
            let m = out.entry(root(&mut up, *f as usize)).or_insert_with(|| Mesher { bad: self.bad, ..Mesher::new(self.f, self.feat, self.angle, self.tol) });
            let g = *at.entry(*f).or_insert_with(|| {
                m.faces.push(self.faces[*f as usize].clone());
                m.faces.len() as u32 - 1
            });
            let t = t.map(|i| *to.entry(i).or_insert_with(|| m.vert(self.verts[i as usize])));
            m.tris.push(t);
            m.of.push(g);
        }
        out.into_iter().collect()
    }
    fn vert(&mut self, p: V3) -> u32 {
        self.verts.push(p);
        self.verts.len() as u32 - 1
    }
    /// Ecke zu einem VERTEX_POINT oder einem Punkt.
    fn dot(&mut self, i: u32) -> Option<Dot> {
        let c = match self.f.first(i)? {
            ("VERTEX_POINT", a) => a.get(1)?.id()?,
            _ => i,
        };
        if let Some(v) = self.dots.get(&i) {
            return Some((*v, self.verts[*v as usize]));
        }
        let p = self.f.vec(c)?;
        let v = self.vert(p);
        self.dots.insert(i, v);
        Some((v, p))
    }
    /// Punkte einer Kante einschließlich beider Enden.
    fn edge(&mut self, i: u32) -> Option<Vec<Dot>> {
        if let Some(e) = self.edges.get(&i) {
            return Some(e.clone());
        }
        let a = self.f.part(i, "EDGE_CURVE")?;
        let (s, e) = (self.dot(a.get(1)?.id()?)?, self.dot(a.get(2)?.id()?)?);
        let same = !a.get(4).is_some_and(|v| v.is("F"));
        let mut out = vec![s];
        match a.get(3).and_then(Val::id).and_then(|c| self.f.curve(c, 0)) {
            Some(Curve::Line { .. }) => {}
            Some(c) => {
                let (r, w) = c.range();
                let (t0, mut t1) = (c.find(s.1), c.find(e.1));
                let mut t0 = t0;
                if let Some(w) = w {
                    // Bei geschlossenen Kurven entscheidet die Richtung, welcher Bogen gemeint ist.
                    if s.0 == e.0 || (t1 - t0).abs() < 1e-9 * w {
                        t1 = t0 + if same { w } else { -w };
                    } else if same && t1 < t0 {
                        t1 += w;
                    } else if !same && t1 > t0 {
                        t1 -= w;
                    }
                } else if (t1 - t0).abs() < 1e-12 {
                    (t0, t1) = (r[0], r[1]);
                }
                let steps = match (&c, w) {
                    // Splines über die Naht hinweg in zwei Teilen.
                    (Curve::Spline { .. }, Some(w)) if t1 > r[1] + 1e-9 * w || t1 < r[0] - 1e-9 * w => {
                        let (a, b) = if t1 > r[1] { ([t0, r[1]], [r[0], t1 - w]) } else { ([t0, r[0]], [r[1], t1 + w]) };
                        let mut l = if (a[1] - a[0]).abs() > 1e-9 * w { c.steps(a[0], a[1], self.tol) } else { vec![a[0]] };
                        if (b[1] - b[0]).abs() > 1e-9 * w {
                            l.extend(c.steps(b[0], b[1], self.tol).into_iter().skip(1));
                        }
                        l
                    }
                    _ => c.steps(t0, t1, self.tol),
                };
                for t in &steps[1..steps.len().max(2) - 1] {
                    let p = c.at(*t);
                    let v = self.vert(p);
                    out.push((v, p));
                }
            }
            None => self.bad = true,
        }
        out.push(e);
        self.edges.insert(i, out.clone());
        Some(out)
    }
    fn bound(&mut self, i: u32) -> Option<Vec<Dot>> {
        let (_, a) = self.f.first(i)?;
        let l = a.get(1)?.id()?;
        let forward = !a.get(2).is_some_and(|v| v.is("F"));
        let (n, b) = self.f.first(l)?;
        let mut out: Vec<Dot> = vec![];
        match n {
            "POLY_LOOP" => {
                for p in b.get(1)?.ids() {
                    out.push(self.dot(p)?);
                }
            }
            "VERTEX_LOOP" => return Some(vec![]),
            _ => {
                for o in b.get(1)?.ids() {
                    let (_, c) = self.f.first(o)?;
                    let mut e = self.edge(c.get(3)?.id()?)?;
                    if c.get(4).is_some_and(|v| v.is("F")) {
                        e.reverse();
                    }
                    // Einträge mit vertauschter Richtung kommen vor; dann passt nur das andere Ende.
                    if let Some(last) = out.last() {
                        if e[0].0 != last.0 && e[e.len() - 1].0 == last.0 {
                            e.reverse();
                        }
                    }
                    if out.last().is_some_and(|l| l.0 == e[0].0) {
                        out.pop();
                    }
                    out.extend(e);
                }
                if out.len() > 1 && out[0].0 == out[out.len() - 1].0 {
                    out.pop();
                }
            }
        }
        if !forward {
            out.reverse();
        }
        Some(out)
    }
    fn face(&mut self, i: u32, flip: bool) -> Option<()> {
        let (n, a) = self.f.first(i)?;
        if n == "ORIENTED_FACE" {
            return self.face(a.get(2)?.id()?, flip ^ a.get(3).is_some_and(|v| v.is("F")));
        }
        let mut loops = vec![];
        for b in a.get(1)?.ids() {
            let l = self.bound(b)?;
            if !l.is_empty() {
                loops.push(l);
            }
        }
        let same = !a.get(3).is_some_and(|v| v.is("F"));
        let skin = match a.get(2).and_then(Val::id) {
            Some(s) => self.f.skin(s, self.angle, 0),
            // Facetten ohne Fläche: Ebene aus dem Rand.
            None => loops.first().map(|l| Skin::Plane(level(l))),
        };
        let part = self.faces.len() as u32;
        let mut fresh: Vec<V3> = vec![];
        let base = self.verts.len() as u32;
        let mut turned = loops.clone();
        if !same {
            turned.iter_mut().for_each(|l| l.reverse());
        }
        let mut out = None;
        if let Some(s) = &skin {
            let tol = self.tol;
            let mut mesh = |l: &[Vec<Dot>]| {
                fresh.clear();
                s.mesh(l, tol, &mut |p| {
                    fresh.push(p);
                    base + fresh.len() as u32 - 1
                })
            };
            out = mesh(&turned).or_else(|| {
                // Manche Programme schreiben die Ränder andersherum.
                turned.iter_mut().for_each(|l| l.reverse());
                mesh(&turned)
            });
        }
        let surf = match (&out, &skin) {
            (Some(_), Some(s)) => s.surf(),
            _ => {
                self.bad = true;
                fresh.clear();
                Surf::Free
            }
        };
        let (tris, same) = match out {
            Some(t) => (t, same),
            None => {
                // Notfalls den Rand in seiner mittleren Ebene füllen.
                let l = loops.iter().max_by_key(|l| l.len())?;
                let f = level(l);
                let t = Skin::Plane(f).mesh(std::slice::from_ref(l), self.tol, &mut |_| 0)?;
                (t, true)
            }
        };
        self.verts.extend(fresh);
        let patch = skin.as_ref().filter(|_| surf == Surf::Free && !self.bad).and_then(|s| s.patch(turned.iter().flatten().map(|d| d.1))).map(|p| Arc::new(if same { p } else { let mut p = p; p.turn(); p }));
        self.faces.push(Face { patch, ..Face::new(Name { feat: self.feat, part, copy: 0 }, surf) });
        for mut t in tris {
            if same == flip {
                t.swap(1, 2);
            }
            self.tris.push(t);
            self.of.push(part);
        }
        Some(())
    }
    fn shell(&mut self, i: u32, flip: bool) {
        let Some((n, a)) = self.f.first(i) else { return };
        if n.starts_with("ORIENTED_") {
            if let Some(s) = a.get(2).and_then(Val::id) {
                self.shell(s, flip ^ a.get(3).is_some_and(|v| v.is("F")));
            }
            return;
        }
        for f in a.get(1).map(Val::ids).unwrap_or_default() {
            if self.face(f, flip).is_none() {
                self.bad = true;
            }
        }
    }
    /// Hülle eines Körpers; Hohlräume zeigen nach innen, auch wenn die Datei es anders sagt.
    fn closed(&mut self, i: u32, hollow: bool) {
        self.hull(hollow, |m| m.shell(i, false));
    }
    pub fn hull(&mut self, hollow: bool, f: impl FnOnce(&mut Self)) {
        let from = self.tris.len();
        f(self);
        let v: f64 = self.tris[from..].iter().map(|t| { let p = t.map(|i| self.verts[i as usize]); dot(p[0], cross(p[1], p[2])) }).sum();
        if (v < 0.0) != hollow {
            self.tris[from..].iter_mut().for_each(|t| t.swap(1, 2));
        }
    }
    pub fn done(self, k: f64, open: bool) -> Result<(Solid, bool), Error> {
        let Mesher { verts, tris, of, faces, bad, feat, .. } = self;
        if tris.is_empty() {
            return Err(Error::Empty);
        }
        // Ecken zusammenlegen, die am selben Ort liegen, auf Wunsch mit gröberem Raster.
        let size = len(Bounds::of(tris.iter().flatten().map(|v| verts[*v as usize])).size()).max(1e-9);
        let weld = |g: f64| {
            let mut seen: HashMap<[i64; 3], u32> = HashMap::new();
            let mut keep: Vec<V3> = vec![];
            let to: Vec<u32> = verts.iter().map(|p| *seen.entry(p.map(|v| (v / g).round() as i64)).or_insert_with(|| { keep.push(mul(*p, k)); keep.len() as u32 - 1 })).collect();
            let (mut t, mut o) = (vec![], vec![]);
            for (x, f) in tris.iter().zip(&of) {
                let x = x.map(|v| to[v as usize]);
                if x[0] != x[1] && x[1] != x[2] && x[0] != x[2] {
                    t.push(x);
                    o.push(*f);
                }
            }
            (keep, t, o)
        };
        let big = |s: Surf| s.map(&Map::scale([k; 3], [0.0; 3]));
        let faces: Vec<Face> = faces.into_iter().map(|f| Face { surf: big(f.surf), patch: f.patch.map(|p| Arc::new(p.mapped(&Map::scale([k; 3], [0.0; 3])))), ..f }).collect();
        for g in [1e-7, 1e-5, 1e-4] {
            let (v, t, o) = weld(size * g);
            let outward: f64 = t.iter().map(|t| { let p = t.map(|i| v[i as usize]); dot(p[0], cross(p[1], p[2])) }).sum();
            let raw = open.then(|| (v.clone(), t.clone(), o.clone()));
            let t: Vec<[u32; 3]> = if outward < 0.0 { t.iter().map(|t| [t[0], t[2], t[1]]).collect() } else { t };
            if let Ok(s) = Solid::from_parts(v, t, o, faces.clone()).and_then(|s| s.tidy()) {
                if !s.is_empty() {
                    return Ok((s, bad));
                }
            }
            // Eine offene Fläche darf Ränder haben, aber keine Kante mit mehr als zwei Seiten.
            if let Some((v, t, o)) = raw {
                let mut seen = std::collections::HashSet::new();
                if t.iter().all(|t| (0..3).all(|k| seen.insert((t[k], t[(k + 1) % 3])))) {
                    if let Ok(s) = Solid::sheet(v, t, o, faces.clone()) {
                        return Ok((s, bad));
                    }
                }
            }
        }
        // Nicht dicht: als Netz weiterverarbeiten und Lücken schließen.
        let (v, t, _) = weld(size * 1e-5);
        let (v, t) = crate::io::mend(v, t);
        Solid::from_soup(v, t, feat).map(|s| (s, true))
    }
}
/// Mittlere Ebene eines Rands.
fn level(l: &[Dot]) -> Frame {
    let n = (0..l.len()).fold([0.0; 3], |s, i| add(s, cross(l[i].1, l[(i + 1) % l.len()].1)));
    let c = mul(l.iter().fold([0.0; 3], |s, p| add(s, p.1)), 1.0 / l.len().max(1) as f64);
    Frame::on(c, if len(n) > 0.0 { n } else { [0.0, 0.0, 1.0] })
}
fn place(f: &Frame) -> Map {
    Map { c: [f.x, f.y, f.n()], t: f.o }
}
/// Abbildung, die den Rahmen `a` auf `b` legt.
fn onto(a: &Frame, b: &Frame) -> Map {
    let back = Map { c: [0, 1, 2].map(|i| [a.x[i], a.y[i], a.n()[i]]), t: [0.0; 3] };
    let back = Map { t: mul(back.dir(a.o), -1.0), ..back };
    back.then(&place(b))
}

/// Alle Körper einer Datei in Millimetern.
pub fn read(data: &[u8], feat: u32) -> Result<Vec<Piece>, Error> {
    let f = File { e: parse(data).ok_or(Error::Damaged)?, ..File::default() };
    const REPS: [&str; 6] = ["SHAPE_REPRESENTATION", "ADVANCED_BREP_SHAPE_REPRESENTATION", "FACETED_BREP_SHAPE_REPRESENTATION", "MANIFOLD_SURFACE_SHAPE_REPRESENTATION", "GEOMETRICALLY_BOUNDED_SURFACE_SHAPE_REPRESENTATION", "SHAPE_REPRESENTATION_WITH_PARAMETERS"];
    let mut reps: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    let mut ctx: HashMap<u32, u32> = HashMap::new();
    for n in REPS {
        for (i, a) in f.all(n) {
            let a = if a.is_empty() { f.part(i, "REPRESENTATION").unwrap_or(a) } else { a };
            reps.insert(i, a.get(1).map(Val::ids).unwrap_or_default());
            ctx.extend(a.get(2).and_then(Val::id).map(|c| (i, c)));
        }
    }
    // Namen der Produkte.
    let product = |pd: u32| -> Option<String> {
        let form = f.first(pd)?.1.get(2)?.id()?;
        let p = f.first(form)?.1.get(2)?.id()?;
        let a = f.first(p)?.1;
        Some([a.get(1)?.text(), a.first()?.text()].into_iter().find(|s| !s.trim().is_empty())?.trim().to_string())
    };
    let mut names: HashMap<u32, String> = HashMap::new();
    let mut owner: HashMap<u32, u32> = HashMap::new();
    for (_, a) in f.all("SHAPE_DEFINITION_REPRESENTATION") {
        let (Some(d), Some(r)) = (a.first().and_then(Val::id), a.get(1).and_then(Val::id)) else { continue };
        if let Some(pd) = f.part(d, "PRODUCT_DEFINITION_SHAPE").and_then(|a| a.get(2)?.id()).filter(|p| f.first(*p).is_some_and(|p| p.0.starts_with("PRODUCT_DEFINITION"))) {
            owner.insert(r, pd);
            names.extend(product(pd).map(|n| (r, n)));
        }
    }
    // Verknüpfungen: gleiche Darstellungen und Einbauten mit Lage.
    let mut same: HashMap<u32, Vec<u32>> = HashMap::new();
    let mut kids: HashMap<u32, Vec<(u32, Map)>> = HashMap::new();
    let mut placed: HashSet<u32> = HashSet::new();
    let swap: HashMap<u32, (u32, u32)> = f
        .all("CONTEXT_DEPENDENT_SHAPE_REPRESENTATION")
        .filter_map(|(_, a)| {
            let use_ = f.part(a.get(1)?.id()?, "PRODUCT_DEFINITION_SHAPE")?.get(2)?.id()?;
            let u = f.part(use_, "NEXT_ASSEMBLY_USAGE_OCCURRENCE")?;
            Some((a.first()?.id()?, (u.get(3)?.id()?, u.get(4)?.id()?)))
        })
        .collect();
    for n in ["REPRESENTATION_RELATIONSHIP", "SHAPE_REPRESENTATION_RELATIONSHIP"] {
        for (i, a) in f.all(n) {
            let a = if a.is_empty() { f.part(i, "REPRESENTATION_RELATIONSHIP").unwrap_or(a) } else { a };
            let (Some(x), Some(y)) = (a.get(2).and_then(Val::id), a.get(3).and_then(Val::id)) else { continue };
            match f.part(i, "REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION").and_then(|t| t.first()?.id()) {
                Some(t) => {
                    if n == "SHAPE_REPRESENTATION_RELATIONSHIP" {
                        continue;
                    }
                    let Some(t) = f.first(t) else { continue };
                    let (Some(p), Some(q)) = (t.1.get(2).and_then(Val::id).and_then(|i| f.frame(i)), t.1.get(3).and_then(Val::id).and_then(|i| f.frame(i))) else { continue };
                    let turned = swap.get(&i).is_some_and(|(up, down)| owner.get(&x) == Some(up) && owner.get(&y) == Some(down) && up != down);
                    let (kid, home, m) = if turned { (y, x, onto(&q, &p)) } else { (x, y, onto(&p, &q)) };
                    kids.entry(home).or_default().push((kid, m));
                    placed.insert(kid);
                }
                None => {
                    if !same.get(&x).is_some_and(|l| l.contains(&y)) {
                        same.entry(x).or_default().push(y);
                        same.entry(y).or_default().push(x);
                    }
                }
            }
        }
    }
    // Gleichgesetzte Darstellungen als eine Gruppe behandeln.
    let mut group: HashMap<u32, usize> = HashMap::new();
    let mut groups: Vec<Vec<u32>> = vec![];
    for i in reps.keys() {
        if group.contains_key(i) {
            continue;
        }
        let mut l = vec![*i];
        let mut k = 0;
        group.insert(*i, groups.len());
        while k < l.len() {
            for j in same.get(&l[k]).into_iter().flatten() {
                if reps.contains_key(j) && group.insert(*j, groups.len()).is_none() {
                    l.push(*j);
                }
            }
            k += 1;
        }
        groups.push(l);
    }
    const BODIES: [&str; 5] = ["MANIFOLD_SOLID_BREP", "BREP_WITH_VOIDS", "FACETED_BREP", "SHELL_BASED_SURFACE_MODEL", "FACE_BASED_SURFACE_MODEL"];
    // Körper mit Lage und Darstellung einsammeln.
    let mut found: Vec<(u32, u32, Map, Option<String>)> = vec![];
    struct Walk<'a> {
        f: &'a File,
        reps: &'a BTreeMap<u32, Vec<u32>>,
        groups: &'a [Vec<u32>],
        group: &'a HashMap<u32, usize>,
        kids: &'a HashMap<u32, Vec<(u32, Map)>>,
        names: &'a HashMap<u32, String>,
        scale: &'a dyn Fn(u32) -> f64,
    }
    impl Walk<'_> {
        fn go(&self, g: usize, m: &Map, deep: usize, out: &mut Vec<(u32, u32, Map, Option<String>)>) {
            if deep > 30 || out.len() > MOST {
                return;
            }
            let name = self.groups[g].iter().find_map(|r| self.names.get(r)).cloned();
            for r in &self.groups[g] {
                for i in &self.reps[r] {
                    match self.f.first(*i) {
                        Some((n, _)) if BODIES.contains(&n) => out.push((*i, *r, *m, name.clone())),
                        Some(("MAPPED_ITEM", a)) => {
                            let Some((_, s)) = a.get(1).and_then(Val::id).and_then(|s| self.f.first(s)) else { continue };
                            let (Some(o), Some(to), Some(rep)) = (s.first().and_then(Val::id).and_then(|i| self.f.frame(i)), a.get(2).and_then(Val::id).and_then(|i| self.f.frame(i)), s.get(1).and_then(Val::id)) else { continue };
                            if let Some(h) = self.group.get(&rep) {
                                self.go(*h, &self.shift(&onto(&o, &to), *r).then(m), deep + 1, out);
                            }
                        }
                        _ => {}
                    }
                }
                for (k, t) in self.kids.get(r).into_iter().flatten() {
                    if let Some(h) = self.group.get(k) {
                        self.go(*h, &self.shift(t, *r).then(m), deep + 1, out);
                    }
                }
            }
        }
        /// Verschiebungen stehen in der Einheit der Baugruppe.
        fn shift(&self, m: &Map, rep: u32) -> Map {
            Map { t: mul(m.t, (self.scale)(rep)), ..*m }
        }
    }
    let scale = |r: u32| ctx.get(&r).map_or(1.0, |c| f.units(*c).0);
    let walk = Walk { f: &f, reps: &reps, groups: &groups, group: &group, kids: &kids, names: &names, scale: &scale };
    for (g, l) in groups.iter().enumerate() {
        if !l.iter().any(|r| placed.contains(r)) {
            walk.go(g, &Map::ONE, 0, &mut found);
        }
    }
    if found.is_empty() {
        // Ohne Aufbau der Datei wenigstens alle Körper zeigen.
        for n in BODIES {
            found.extend(f.all(n).map(|(i, _)| (i, 0, Map::ONE, None)));
        }
    }
    let mut colors: HashMap<u32, [u8; 3]> = HashMap::new();
    for n in ["STYLED_ITEM", "OVER_RIDING_STYLED_ITEM"] {
        for (_, a) in f.all(n) {
            if let (Some(i), Some(c)) = (a.get(2).and_then(Val::id), a.get(1).and_then(|s| color(&f, s, 0))) {
                colors.insert(i, c);
            }
        }
    }
    let mut made: HashMap<u32, Option<(Solid, bool)>> = HashMap::new();
    let mut out = vec![];
    for (i, r, m, name) in found {
        let made = made.entry(i).or_insert_with(|| {
            let (k, angle) = ctx.get(&r).or_else(|| ctx.values().next()).map_or((1.0, 1.0), |c| f.units(*c));
            let mut x = Mesher::new(&f, feat, angle, 0.01 / k);
            let (n, a) = f.first(i)?;
            let open = n.ends_with("SURFACE_MODEL") && a.get(1)?.ids().iter().any(|s| f.first(*s).is_some_and(|e| e.0 != "CLOSED_SHELL"));
            match n {
                "SHELL_BASED_SURFACE_MODEL" | "FACE_BASED_SURFACE_MODEL" => a.get(1)?.ids().into_iter().for_each(|s| x.shell(s, false)),
                _ => {
                    x.closed(a.get(1)?.id()?, false);
                    a.get(2).map(Val::ids).unwrap_or_default().into_iter().for_each(|s| x.closed(s, true));
                }
            }
            x.done(k, open).ok()
        });
        if let Some((s, bad)) = made {
            let named = f.first(i).and_then(|e| e.1.first()).map(|v| v.text().trim().to_string()).filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("none"));
            let paint = colors.get(&i).copied().or_else(|| {
                // Farbe an den Flächen: die der ersten gilt für alles.
                let shell = f.first(i)?.1.get(1)?.id()?;
                f.first(shell)?.1.get(1)?.ids().iter().find_map(|x| colors.get(x)).copied()
            });
            let solid = if m == Map::ONE { s.clone() } else { s.mapped(&m, |n| n) };
            out.push(Piece { name: name.or(named).unwrap_or_default(), solid, color: paint, mended: *bad });
        }
    }
    if out.is_empty() { Err(Error::Empty) } else { Ok(out) }
}
/// Folgt einem Stil bis zu seiner Farbe.
fn color(f: &File, v: &Val, deep: usize) -> Option<[u8; 3]> {
    if deep > 10 {
        return None;
    }
    match v {
        Val::List(l) => l.iter().find_map(|v| color(f, v, deep + 1)),
        Val::Typed(v) => color(f, v, deep + 1),
        Val::Ref(i) => {
            let (n, a) = f.first(*i)?;
            match n {
                "COLOUR_RGB" => {
                    let c = |k: usize| Some((a.get(k)?.num()?.clamp(0.0, 1.0) * 255.0).round() as u8);
                    Some([c(1)?, c(2)?, c(3)?])
                }
                "DRAUGHTING_PRE_DEFINED_COLOUR" | "PRE_DEFINED_COLOUR" => Some(match a.first()?.text() {
                    "red" => [255, 0, 0],
                    "green" => [0, 255, 0],
                    "blue" => [0, 0, 255],
                    "yellow" => [255, 255, 0],
                    "magenta" => [255, 0, 255],
                    "cyan" => [0, 255, 255],
                    "black" => [0, 0, 0],
                    "white" => [255, 255, 255],
                    _ => return None,
                }),
                n if n.contains("CURVE") => None,
                _ => a.iter().find_map(|v| color(f, v, deep + 1)),
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blend::{Cut, blend};
    use crate::io::Part;
    use crate::make::{self, Prim, primitive};
    use crate::solid::{Op, boolean};

    fn near(a: f64, b: f64, tol: f64) {
        assert!((a - b).abs() <= tol * b.abs().max(1e-9), "{a} statt {b}");
    }
    fn kinds(s: &Solid) -> [usize; 6] {
        s.faces.iter().fold([0; 6], |mut k, f| {
            k[match f.surf {
                Surf::Plane { .. } => 0,
                Surf::Cylinder { .. } => 1,
                Surf::Cone { .. } => 2,
                Surf::Sphere { .. } => 3,
                Surf::Torus { .. } => 4,
                Surf::Free => 5,
            }] += 1;
            k
        })
    }
    /// Schreibt, liest und vergleicht Rauminhalt und Flächen.
    fn round(name: &str, s: Solid, tol: f64) -> Solid {
        let v = s.mass().volume;
        let k = kinds(&s);
        let d = super::super::write(&[Part { name: "Teil Ä 'x'".into(), solid: Arc::new(s), color: [255, 128, 0], finish: Default::default() }]).unwrap();
        if let Ok(p) = std::env::var("PIXELFLOP_STEP") {
            std::fs::write(format!("{p}/{name}.step"), &d).unwrap();
        }
        let p = read(&d, 5).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(p.len(), 1, "{name}");
        assert!(!p[0].mended, "{name}: {:?} statt {k:?}", kinds(&p[0].solid));
        assert_eq!((p[0].name.as_str(), p[0].color), ("Teil Ä 'x'", Some([255, 128, 0])));
        assert!((p[0].solid.mass().volume - v).abs() <= tol * v, "{name}: {} statt {v}", p[0].solid.mass().volume);
        if k[5] == 0 {
            assert_eq!(kinds(&p[0].solid), k, "{name}");
        }
        p[0].solid.clone()
    }

    #[test]
    fn basic_shapes_round_trip() {
        for p in Prim::ALL {
            let size = match p {
                Prim::Cylinder => [20.0, 30.0, 0.0],
                Prim::Cone => [30.0, 10.0, 25.0],
                Prim::Sphere => [30.0, 0.0, 0.0],
                Prim::Torus => [40.0, 8.0, 0.0],
                Prim::Prism => [6.0, 20.0, 10.0],
                Prim::Tube => [30.0, 24.0, 40.0],
                _ => [40.0, 30.0, 20.0],
            };
            round(&format!("{p:?}"), primitive(p, size, &Frame::on([5.0, 3.0, 1.0], [0.2, 0.3, 0.9]), 1).unwrap(), 3e-3);
        }
        round("Spitze", primitive(Prim::Cone, [30.0, 0.0, 25.0], &Frame::XY, 1).unwrap(), 3e-3);
    }
    #[test]
    fn mixed_parts_round_trip() {
        let b = primitive(Prim::Box, [40.0, 30.0, 20.0], &Frame::XY, 1).unwrap();
        let all: Vec<usize> = (0..12).collect();
        let r = blend(&b, &all, Cut::Round(3.0), 2).unwrap();
        round("Verrundet", r.clone(), 1e-3);
        let h = primitive(Prim::Cylinder, [10.0, 60.0, 0.0], &Frame::XY.shifted(-10.0), 3).unwrap();
        let h2 = primitive(Prim::Cylinder, [8.0, 80.0, 0.0], &Frame { o: [-40.0, 0.0, 10.0], ..Frame::on([0.0; 3], [1.0, 0.0, 0.0]) }, 4).unwrap();
        let s = boolean(&boolean(&r, &h, Op::Cut).unwrap(), &h2, Op::Cut).unwrap();
        round("Bohrungen", s, 1e-3);
        let ball = primitive(Prim::Sphere, [16.0, 0.0, 0.0], &Frame::XY.shifted(20.0), 5).unwrap();
        round("Mulde", boolean(&b, &ball, Op::Cut).unwrap(), 1e-3);
        round("Dose", crate::offset::shell(&b, &[], 2.0, 6).unwrap(), 1e-9);
        let rod = make::thread_rod(&Frame::XY, 8.0, 1.25, false, [0.0, 10.0], 7).unwrap();
        round("Gewinde", rod, 1e-3);
        let sphere = primitive(Prim::Sphere, [16.0, 0.0, 0.0], &Frame::XY, 5).unwrap();
        round("Halbkugel", boolean(&sphere, &make::slab(&Frame::XY, 50.0, [0.0, 50.0], Name::default()), Op::Intersect).unwrap(), 3e-3);
        let ring = primitive(Prim::Torus, [40.0, 8.0, 0.0], &Frame::XY, 1).unwrap();
        round("Viertelring", boolean(&boolean(&ring, &make::slab(&Frame::XZ, 90.0, [0.0, 90.0], Name::default()), Op::Intersect).unwrap(), &make::slab(&Frame::YZ, 90.0, [0.0, 90.0], Name::default()), Op::Intersect).unwrap(), 3e-3);
    }
    /// Freie Formen bleiben Flächen: gleich viele wie vorher und alle mit genauer Form.
    #[test]
    fn open_surfaces_stay_open() {
        use crate::cage::{Cage, Start};
        let pipe = make::prism(&make::Region::line(make::Loop::circle([0.0; 2], 10.0, 0), true), &Frame::XY, [0.0, 8.0], 0.0, 1).unwrap();
        let mut c = Cage::start(Start::Sheet, [40.0, 30.0, 0.0], [2, 2, 1]);
        c.verts[4][2] = 15.0;
        let soft = c.solid(3, 1).unwrap();
        for (name, s, n) in [("Rohrwand", pipe, 1), ("Tuch", soft, 4)] {
            let (a, k) = (s.mass().area, s.faces.len());
            assert!(s.is_open() && k == n);
            let d = super::super::write(&[Part { name: name.into(), solid: Arc::new(s), color: [9; 3], finish: Default::default() }]).unwrap();
            if let Ok(p) = std::env::var("PIXELFLOP_STEP") {
                std::fs::write(format!("{p}/{name}.step"), &d).unwrap();
            }
            let r = read(&d, 1).unwrap().remove(0);
            assert!(r.solid.is_open() && !r.mended, "{name}");
            assert_eq!(r.solid.faces.len(), n);
            near(r.solid.mass().area, a, 3e-3);
        }
    }
    #[test]
    fn free_shapes_stay_exact() {
        use crate::make::{Loop, Region, Trace};
        let wavy = |k: f64| {
            let n = 72;
            let pts: Vec<V2> = (0..n).map(|i| { let a = TAU * f64::from(i) / f64::from(n); polar([0.0; 2], k * (10.0 + 1.5 * (3.0 * a).sin()), a) }).collect();
            Region::new(Loop { src: vec![(0, Trace::Free); pts.len()], pts }, vec![])
        };
        let square = |a: f64| Region::new(Loop::polygon(vec![[-a, -a], [a, -a], [a, a], [-a, a]]), vec![]);
        let up = |h: f64| Frame::XY.shifted(h);
        let exact = |s: &Solid| s.faces.iter().filter(|f| f.surf == Surf::Free && f.patch.is_some()).count();
        let pull = make::prism(&wavy(1.0), &Frame::XY, [0.0, 12.0], 0.0, 1).unwrap();
        let soft = make::loft(&[(wavy(1.0), up(0.0)), (wavy(1.3), up(10.0)), (wavy(0.7), up(25.0))], true, false, 1).unwrap();
        let turn = make::stack(&square(8.0), &Frame::XY, &(0..=24).map(|i| (f64::from(i), f64::from(i) * 0.04)).collect::<Vec<_>>(), true, 1).unwrap();
        let hole = primitive(Prim::Cylinder, [5.0, 60.0, 0.0], &Frame { o: [-30.0, 0.0, 12.0], ..Frame::on([0.0; 3], [1.0, 0.0, 0.0]) }, 9).unwrap();
        let bored = boolean(&turn, &hole, Op::Cut).unwrap();
        let hollow = crate::offset::shell(&soft, &[], 1.0, 3).unwrap();
        for (name, s, n) in [("Welle", pull, 1), ("Vase", soft, 1), ("Verdreht", turn, 4), ("VerdrehtBohrung", bored, 4), ("Hohlvase", hollow, 2)] {
            assert_eq!(exact(&s), n, "{name}");
            // Verdrehte Seiten bestehen vorher nur aus groben Dreiecken.
            let r = round(name, s.clone(), if name.starts_with("Verdreht") { 2.5e-2 } else { 2e-3 });
            assert_eq!((r.faces.len(), exact(&r)), (s.faces.len(), n), "{name} {:?}", kinds(&r));
        }
    }
    /// Punkte knapp neben der Naht finden ihre Stelle auch dann, wenn die Suche auf der falschen Seite beginnt.
    #[test]
    fn the_seam_is_no_wall() {
        let n = 24;
        let g: Vec<V3> = (0..=n).flat_map(|i| (0..5).map(move |j| { let q = polar([0.0; 2], 10.0, TAU * f64::from(i % n) / f64::from(n)); [q[0], q[1], f64::from(j) * 3.0] })).collect();
        let s = crate::patch::Patch::through(&g, [n as usize + 1, 5], 1e-3).unwrap();
        assert!(s.shut(0) || s.shut(1));
        for i in -200..=200 {
            let q = polar([0.0; 2], 10.0, f64::from(i) * 1e-3);
            let d = s.dist([q[0], q[1], 5.0]).0;
            assert!(d.abs() < 2e-3, "{i}: {d}");
        }
    }
    /// Von Hand geschrieben: Zoll, Grad, Baugruppe mit zwei Exemplaren und eine Fläche aus Kontrollpunkten.
    #[test]
    fn assemblies_units_and_splines() {
        let part = super::super::write(&[Part { name: "Klotz".into(), solid: Arc::new(primitive(Prim::Box, [1.0, 1.0, 1.0], &Frame::XY, 1).unwrap()), color: [0; 3], finish: Default::default() }]).unwrap();
        let t = String::from_utf8(part).unwrap();
        let mm = t.lines().find(|l| l.contains("LENGTH_UNIT() NAMED")).unwrap();
        let id = mm.split('=').next().unwrap();
        let inch = format!("#9001=(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.));\n#9002=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(25.4),#9001);\n{id}=(CONVERSION_BASED_UNIT('INCH',#9002) LENGTH_UNIT() NAMED_UNIT(#9003));");
        let rep = t.lines().find(|l| l.contains("=ADVANCED_BREP_SHAPE_REPRESENTATION")).unwrap();
        let (rid, ctx) = (rep.split('=').next().unwrap(), rep.rsplit(',').next().unwrap().trim_end_matches(");"));
        let more = format!(
            "#9100=CARTESIAN_POINT('',(0.,0.,0.));\n#9101=CARTESIAN_POINT('',(3.,0.,0.));\n#9102=AXIS2_PLACEMENT_3D('',#9100,$,$);\n#9103=AXIS2_PLACEMENT_3D('',#9101,$,$);\n#9110=SHAPE_REPRESENTATION('',(#9102,#9103),{ctx});\n\
             #9111=ITEM_DEFINED_TRANSFORMATION('','',#9102,#9102);\n#9112=ITEM_DEFINED_TRANSFORMATION('','',#9102,#9103);\n\
             #9113=(REPRESENTATION_RELATIONSHIP('','',{rid},#9110) REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#9111) SHAPE_REPRESENTATION_RELATIONSHIP());\n\
             #9114=(REPRESENTATION_RELATIONSHIP('','',{rid},#9110) REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#9112) SHAPE_REPRESENTATION_RELATIONSHIP());\nENDSEC;\nEND-ISO"
        );
        let t = t.replace(mm, &inch).replace("ENDSEC;\nEND-ISO", &more);
        let p = read(t.as_bytes(), 1).unwrap();
        assert_eq!(p.len(), 2);
        near(p[1].solid.mass().volume, 25.4f64.powi(3), 1e-9);
        near(p[1].solid.bounds().center()[0], 76.2, 1e-9);
        assert!(read(b"ISO-10303-21;DATA;#1=X(;ENDSEC;", 1).is_err());
        // Kissen: Deckel als gewölbte Fläche zwischen vier Bézierkurven, Seiten darunter eben.
        let mut o = String::from("ISO-10303-21;\nDATA;\n");
        let mut n = 0;
        let mut put = |s: String| {
            n += 1;
            o.push_str(&format!("#{n}={s};\n"));
            n
        };
        let g = |i: usize, j: usize| [i as f64 * 10.0, j as f64 * 10.0, 10.0 + if (i == 1 || i == 2) && (j == 1 || j == 2) { 9.0 } else { 0.0 }];
        let pt = |put: &mut dyn FnMut(String) -> i32, p: V3| put(format!("CARTESIAN_POINT('',({:?},{:?},{:?}))", p[0], p[1], p[2]));
        let net: Vec<Vec<i32>> = (0..4).map(|i| (0..4).map(|j| pt(&mut put, g(i, j))).collect()).collect();
        let row = |r: &[i32]| format!("({})", r.iter().map(|i| format!("#{i}")).collect::<Vec<_>>().join(","));
        let lid = put(format!("B_SPLINE_SURFACE_WITH_KNOTS('',3,3,({}),.UNSPECIFIED.,.F.,.F.,.F.,(4,4),(4,4),(0.,1.),(0.,1.),.UNSPECIFIED.)", net.iter().map(|r| row(r)).collect::<Vec<_>>().join(",")));
        let c = [[0.0, 0.0], [30.0, 0.0], [30.0, 30.0], [0.0, 30.0]];
        let mut v = vec![];
        for z in [0.0, 10.0] {
            for q in c {
                let p = pt(&mut put, [q[0], q[1], z]);
                v.push(put(format!("VERTEX_POINT('',#{p})")));
            }
        }
        // Kanten ohne lesbare Kurve gelten als gerade.
        let mut e = HashMap::new();
        for (a, b) in [(0, 1), (1, 2), (2, 3), (3, 0), (4, 5), (5, 6), (6, 7), (7, 4), (0, 4), (1, 5), (2, 6), (3, 7)] {
            let q = |i: usize| [c[i % 4][0], c[i % 4][1], if i < 4 { 0.0 } else { 10.0 }];
            let (p, d) = (pt(&mut put, q(a)), sub(q(b), q(a)));
            let d = put(format!("DIRECTION('',({:?},{:?},{:?}))", d[0], d[1], d[2]));
            let d = put(format!("VECTOR('',#{d},1.)"));
            let l = put(format!("LINE('',#{p},#{d})"));
            e.insert((a, b), put(format!("EDGE_CURVE('',#{},#{},#{l},.T.)", v[a], v[b])));
        }
        let mut f = vec![];
        for (l, n) in [([0, 3, 2, 1], [0.0, 0.0, -1.0]), ([0, 1, 5, 4], [0.0, -1.0, 0.0]), ([1, 2, 6, 5], [1.0, 0.0, 0.0]), ([2, 3, 7, 6], [0.0, 1.0, 0.0]), ([3, 0, 4, 7], [-1.0, 0.0, 0.0]), ([4, 5, 6, 7], [0.0; 3])] {
            let mut o = vec![];
            for k in 0..4 {
                let (a, b) = (l[k], l[(k + 1) % 4]);
                let (x, way) = e.get(&(a, b)).map_or_else(|| (e[&(b, a)], 'F'), |x| (*x, 'T'));
                o.push(put(format!("ORIENTED_EDGE('',*,*,#{x},.{way}.)")));
            }
            let b = put(format!("EDGE_LOOP('',{})", row(&o)));
            let b = put(format!("FACE_OUTER_BOUND('',#{b},.T.)"));
            let s = if n == [0.0; 3] {
                lid
            } else {
                let i = l[0];
                let (p, d) = (pt(&mut put, [c[i % 4][0], c[i % 4][1], if i < 4 { 0.0 } else { 10.0 }]), put(format!("DIRECTION('',({:?},{:?},{:?}))", n[0], n[1], n[2])));
                let a = put(format!("AXIS2_PLACEMENT_3D('',#{p},#{d},$)"));
                put(format!("PLANE('',#{a})"))
            };
            f.push(put(format!("ADVANCED_FACE('',(#{b}),#{s},.T.)")));
        }
        let s = put(format!("CLOSED_SHELL('',{})", row(&f)));
        put(format!("MANIFOLD_SOLID_BREP('Kissen',#{s})"));
        o.push_str("ENDSEC;\nEND-ISO-10303-21;\n");
        let p = read(o.as_bytes(), 1).unwrap();
        assert!(!p[0].mended && p[0].name == "Kissen");
        // Kubische Fläche mit vier angehobenen Punkten: Mittel 4/16 von 9 mm.
        near(p[0].solid.mass().volume, 9000.0 + 900.0 * 9.0 / 4.0, 2e-3);
        assert_eq!(kinds(&p[0].solid), [5, 0, 0, 0, 0, 1]);
    }
}
