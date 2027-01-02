//! Volumenkörper als geschlossenes Dreiecksnetz, dessen Dreiecke wissen, zu welcher Fläche sie gehören.
//!
//! Flächen behalten ihren Namen über Vereinigen und Abziehen hinweg. So finden spätere Schritte
//! „die Oberseite“ wieder, auch wenn sich Maße geändert haben.

use crate::Error;
use crate::math::*;
use crate::patch::Patch;
use manifold_rust::linalg::Vec3;
use manifold_rust::manifold::Manifold;
use manifold_rust::types::{MeshGL64, OpType};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

/// Herkunft einer Fläche: Schritt, Stelle darin und Kopie.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Name {
    pub feat: u32,
    pub part: u32,
    #[serde(default)]
    pub copy: u32,
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Surf {
    /// `n · p = d`
    Plane { n: V3, d: f64 },
    Cylinder { o: V3, a: V3, r: f64 },
    /// Spitze, Achse und Radius je Länge.
    Cone { o: V3, a: V3, k: f64 },
    Sphere { c: V3, r: f64 },
    Torus { c: V3, a: V3, big: f64, small: f64 },
    Free,
}
impl Surf {
    pub fn plane(p: V3, n: V3) -> Surf {
        let n = unit(n);
        Surf::Plane { n, d: dot(n, p) }
    }
    /// Abstand mit Vorzeichen und Richtung, in der er wächst.
    pub fn dist(&self, p: V3) -> Option<(f64, V3)> {
        Some(match *self {
            Surf::Plane { n, d } => (dot(n, p) - d, n),
            Surf::Cylinder { o, a, r } => {
                let v = sub(p, o);
                let q = sub(v, mul(a, dot(v, a)));
                (len(q) - r, unit(q))
            }
            Surf::Cone { o, a, k } => {
                let v = sub(p, o);
                let h = dot(v, a);
                let q = sub(v, mul(a, h));
                let c = 1.0 / (1.0 + k * k).sqrt();
                ((len(q) - h.abs() * k) * c, unit(mad(unit(q), a, -k * h.signum())))
            }
            Surf::Sphere { c, r } => {
                let v = sub(p, c);
                (len(v) - r, unit(v))
            }
            Surf::Torus { c, a, big, small } => {
                let v = sub(p, c);
                let q = sub(v, mul(a, dot(v, a)));
                let w = sub(v, mul(unit(q), big));
                (len(w) - small, unit(w))
            }
            Surf::Free => return None,
        })
    }
    pub fn map(&self, m: &Map) -> Surf {
        if let Surf::Plane { n, d } = *self {
            return Surf::plane(m.at(mul(n, d)), m.normal(n));
        }
        let Some(k) = m.uniform() else { return Surf::Free };
        match *self {
            Surf::Cylinder { o, a, r } => Surf::Cylinder { o: m.at(o), a: unit(m.dir(a)), r: r * k },
            Surf::Cone { o, a, k } => Surf::Cone { o: m.at(o), a: unit(m.dir(a)), k },
            Surf::Sphere { c, r } => Surf::Sphere { c: m.at(c), r: r * k },
            Surf::Torus { c, a, big, small } => Surf::Torus { c: m.at(c), a: unit(m.dir(a)), big: big * k, small: small * k },
            s => s,
        }
    }
    /// Beschreiben beide dieselbe Fläche, auch wenn die Bezugspunkte verschieden sind?
    fn same(&self, b: &Surf) -> bool {
        let par = |a: V3, b: V3| len(cross(a, b)) < 1e-6;
        let near = |a: f64, b: f64| (a - b).abs() < 1e-5;
        match (*self, *b) {
            (Surf::Plane { n, d }, Surf::Plane { n: m, d: e }) => dist(n, m) < 1e-6 && near(d, e),
            (Surf::Cylinder { o, a, r }, Surf::Cylinder { o: p, a: b, r: s }) => par(a, b) && near(r, s) && len(cross(sub(o, p), a)) < 1e-5,
            (Surf::Sphere { c, r }, Surf::Sphere { c: d, r: s }) => dist(c, d) < 1e-5 && near(r, s),
            (Surf::Cone { o, a, k }, Surf::Cone { o: p, a: b, k: l }) => par(a, b) && near(k, l) && dist(o, p) < 1e-5,
            (Surf::Torus { c, a, big, small }, Surf::Torus { c: d, a: b, big: e, small: f }) => par(a, b) && dist(c, d) < 1e-5 && near(big, e) && near(small, f),
            _ => false,
        }
    }
    /// Achse runder Flächen.
    pub fn axis(&self) -> Option<(V3, V3)> {
        match *self {
            Surf::Cylinder { o, a, .. } | Surf::Cone { o, a, .. } | Surf::Torus { c: o, a, .. } => Some((o, a)),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Face {
    pub name: Name,
    pub surf: Surf,
    /// Geteilte Flächen tragen verschiedene Zahlen und wachsen deshalb nicht wieder zusammen.
    #[serde(default, skip_serializing_if = "none")]
    pub tag: u32,
    /// Genaue Form einer freien Fläche.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub patch: Option<Arc<Patch>>,
}
impl Face {
    pub fn new(name: Name, surf: Surf) -> Face {
        Face { name, surf, tag: 0, patch: None }
    }
    /// Abstand mit Vorzeichen und Richtung, auch für freie Flächen mit bekannter Form.
    pub fn dist(&self, p: V3) -> Option<(f64, V3)> {
        self.surf.dist(p).or_else(|| self.patch.as_ref().filter(|_| self.surf == Surf::Free).map(|s| s.dist(p)))
    }
}
fn none(t: &u32) -> bool {
    *t == 0
}

/// Kante zwischen zwei Flächen als Folge von Ecken.
#[derive(Clone, Debug)]
pub struct Edge {
    pub faces: [u32; 2],
    pub pts: Vec<u32>,
    pub closed: bool,
    /// Zeigt die Kante nach außen?
    pub convex: bool,
    /// Gehen die Flächen ohne Knick ineinander über?
    pub smooth: bool,
}

#[derive(Default)]
pub struct Solid {
    pub verts: Vec<V3>,
    pub tris: Vec<[u32; 3]>,
    /// Fläche jedes Dreiecks.
    pub of: Vec<u32>,
    pub faces: Vec<Face>,
    open: OnceLock<bool>,
    edges: OnceLock<Vec<Edge>>,
    normals: OnceLock<Vec<[V3; 3]>>,
}
impl Edge {
    /// Freier Rand einer offenen Fläche?
    pub fn is_rim(&self) -> bool {
        self.faces[0] == self.faces[1]
    }
}
impl Clone for Solid {
    fn clone(&self) -> Self {
        Self { verts: self.verts.clone(), tris: self.tris.clone(), of: self.of.clone(), faces: self.faces.clone(), ..Default::default() }
    }
}
impl std::fmt::Debug for Solid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Solid({} Dreiecke, {} Flächen)", self.tris.len(), self.faces.len())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    #[default]
    New,
    Join,
    Cut,
    Intersect,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mass {
    pub volume: f64,
    pub area: f64,
    pub center: V3,
}

/// Sammelt Dreiecke mit ihren Flächen.
#[derive(Default)]
pub struct Builder {
    pub verts: Vec<V3>,
    pub tris: Vec<[u32; 3]>,
    pub of: Vec<u32>,
    pub faces: Vec<Face>,
    names: HashMap<Name, u32>,
}
impl Builder {
    /// Ungeprüft, nur zum Zeigen.
    pub fn raw(self) -> Solid {
        Solid { verts: self.verts, tris: self.tris, of: self.of, faces: self.faces, ..Default::default() }
    }
    pub fn vert(&mut self, p: V3) -> u32 {
        self.verts.push(p);
        self.verts.len() as u32 - 1
    }
    pub fn face(&mut self, name: Name, surf: Surf) -> u32 {
        *self.names.entry(name).or_insert_with(|| {
            self.faces.push(Face::new(name, surf));
            self.faces.len() as u32 - 1
        })
    }
    pub fn tri(&mut self, f: u32, a: u32, b: u32, c: u32) {
        if a != b && b != c && a != c {
            self.tris.push([a, b, c]);
            self.of.push(f);
        }
    }
    pub fn quad(&mut self, f: u32, a: u32, b: u32, c: u32, d: u32) {
        // Die kürzere Diagonale gibt ruhigere Netze.
        let q = |i: u32| self.verts[i as usize];
        if dist(q(a), q(c)) <= dist(q(b), q(d)) + 1e-9 {
            self.tri(f, a, b, c);
            self.tri(f, a, c, d);
        } else {
            self.tri(f, a, b, d);
            self.tri(f, b, c, d);
        }
    }
    /// Prüft das Netz, dreht es bei Bedarf nach außen und ordnet die Flächen.
    pub fn done(mut self) -> Result<Solid, Error> {
        if volume(&self.verts, &self.tris) < 0.0 {
            self.tris.iter_mut().for_each(|t| t.swap(1, 2));
        }
        let s = Solid { verts: self.verts, tris: self.tris, of: self.of, faces: self.faces, ..Default::default() };
        Solid::back(&s.manifold()?, &s.faces, &[])
    }
}
fn volume(v: &[V3], t: &[[u32; 3]]) -> f64 {
    t.iter().map(|t| dot(v[t[0] as usize], cross(v[t[1] as usize], v[t[2] as usize]))).sum::<f64>() / 6.0
}

impl Solid {
    pub fn tri(&self, i: usize) -> [V3; 3] {
        self.tris[i].map(|v| self.verts[v as usize])
    }
    pub fn tri_normal(&self, i: usize) -> V3 {
        let [a, b, c] = self.tri(i);
        unit(cross(sub(b, a), sub(c, a)))
    }
    pub fn is_empty(&self) -> bool {
        self.tris.is_empty()
    }
    /// Flächenkörper mit Rand statt geschlossener Hülle?
    pub fn is_open(&self) -> bool {
        *self.open.get_or_init(|| {
            let mut half: std::collections::HashSet<(u32, u32)> = std::collections::HashSet::with_capacity(self.tris.len() * 2);
            for t in &self.tris {
                for k in 0..3 {
                    let (a, b) = (t[k], t[(k + 1) % 3]);
                    if !half.remove(&(b, a)) {
                        half.insert((a, b));
                    }
                }
            }
            !half.is_empty()
        })
    }
    /// Offene Flächen übernehmen: Reihenfolge und Namen ordnen, ohne ein geschlossenes Netz zu verlangen.
    pub fn sheet(verts: Vec<V3>, tris: Vec<[u32; 3]>, of: Vec<u32>, faces: Vec<Face>) -> Result<Solid, Error> {
        let mut s = Solid { verts: verts.into_iter().map(|p| p.map(tick)).collect(), tris, of, faces, ..Default::default() };
        if s.tris.is_empty() {
            return Err(Error::Empty);
        }
        if s.verts.iter().flatten().any(|v| !v.is_finite()) {
            return Err(Error::Failed);
        }
        s.sort_faces();
        Ok(s)
    }
    pub fn bounds(&self) -> Bounds {
        Bounds::of(self.verts.iter().copied())
    }
    pub fn mass(&self) -> Mass {
        let (mut vol, mut area, mut c) = (0.0, 0.0, [0.0; 3]);
        // Bezugspunkt nahe am Körper hält Rundungsfehler klein.
        let o = self.verts.first().copied().unwrap_or_default();
        for i in 0..self.tris.len() {
            let [p, q, r] = self.tri(i).map(|p| sub(p, o));
            let n = cross(sub(q, p), sub(r, p));
            area += len(n) / 2.0;
            let v = dot(p, cross(q, r)) / 6.0;
            vol += v;
            c = mad(c, add(add(p, q), r), v / 4.0);
        }
        if self.is_open() {
            // Flächen haben keinen Rauminhalt; ihr Schwerpunkt folgt der Fläche.
            let c = (0..self.tris.len()).map(|i| self.tri(i)).fold([0.0; 3], |s, [p, q, r]| mad(s, add(add(p, q), r), len(cross(sub(q, p), sub(r, p))) / 6.0));
            return Mass { volume: 0.0, area, center: mul(c, 1.0 / area.max(1e-300)) };
        }
        Mass { volume: vol, area, center: if vol.abs() > 1e-12 { add(o, mul(c, 1.0 / vol)) } else { o } }
    }
    pub fn face_area(&self, f: u32) -> f64 {
        self.of.iter().enumerate().filter(|x| *x.1 == f).map(|(i, _)| self.tri(i)).map(|[a, b, c]| len(cross(sub(b, a), sub(c, a))) / 2.0).sum()
    }
    /// Punkt in der Mitte einer Fläche, sicher auf ihr, mit Normale.
    pub fn face_point(&self, f: u32) -> Option<(V3, V3)> {
        let list = || (0..self.tris.len()).filter(|i| self.of[*i] == f);
        let area = |i: usize| {
            let [a, b, c] = self.tri(i);
            len(cross(sub(b, a), sub(c, a)))
        };
        let mid = |i: usize| {
            let [a, b, c] = self.tri(i);
            mul(add(add(a, b), c), 1.0 / 3.0)
        };
        let sum: f64 = list().map(area).sum();
        let c = list().fold([0.0; 3], |s, i| mad(s, mid(i), area(i) / sum.max(1e-300)));
        // Liegt der Schwerpunkt in einem Loch, zählt das nächstgelegene Dreieck.
        let i = list().min_by(|a, b| dist(near_tri(self.tri(*a), c), c).total_cmp(&dist(near_tri(self.tri(*b), c), c)))?;
        Some((near_tri(self.tri(i), c), self.tri_normal(i)))
    }
    /// Kürzester Abstand eines Punkts zu einer Fläche.
    pub fn face_dist(&self, f: u32, p: V3) -> f64 {
        (0..self.tris.len()).filter(|i| self.of[*i] == f).map(|i| dist(near_tri(self.tri(i), p), p)).fold(f64::INFINITY, f64::min)
    }
    pub fn edge_pts(&self, e: &Edge) -> Vec<V3> {
        let mut v: Vec<V3> = e.pts.iter().map(|i| self.verts[*i as usize]).collect();
        if e.closed {
            v.extend(v.first().copied());
        }
        v
    }
    pub fn edge_dist(&self, e: &Edge, p: V3) -> f64 {
        self.edge_pts(e).windows(2).map(|w| dist(near_seg(w[0], w[1], p), p)).fold(f64::INFINITY, f64::min)
    }

    /// Normale der Fläche eines Dreiecks an einem Punkt, nach außen.
    pub fn normal_at(&self, tri: usize, p: V3) -> V3 {
        let n = self.tri_normal(tri);
        match self.faces[self.of[tri] as usize].surf.dist(p) {
            Some((_, g)) if len(g) > 0.5 => mul(g, if dot(g, n) < 0.0 { -1.0 } else { 1.0 }),
            _ => n,
        }
    }

    fn manifold(&self) -> Result<Manifold, Error> {
        self.manifold_from(0)
    }
    /// Übergabe an die Mengenoperationen; `first` verschiebt die Flächennummern.
    fn manifold_from(&self, first: u64) -> Result<Manifold, Error> {
        let m = MeshGL64 {
            num_prop: 3,
            vert_properties: self.verts.iter().flatten().copied().collect(),
            tri_verts: self.tris.iter().flatten().map(|v| *v as u64).collect(),
            face_id: self.of.iter().map(|f| *f as u64 + first).collect(),
            ..Default::default()
        };
        let m = Manifold::from_mesh_gl64(&m);
        if m.status() != manifold_rust::types::Error::NoError {
            return Err(if self.is_open() { Error::OpenSheet } else { Error::NotClosed });
        }
        Ok(m)
    }
    /// Körper aus allen Punkten, an denen `f` größer als null ist, in Schritten von `edge`.
    pub fn level(f: impl Fn(V3) -> f64 + Sync, b: &Bounds, edge: f64, name: Name) -> Result<Solid, Error> {
        let v = |p: V3| Vec3::new(p[0], p[1], p[2]);
        let m = Manifold::level_set(|p| f([p.x, p.y, p.z]), manifold_rust::types::Box::from_points(v(b.min), v(b.max)), edge);
        if m.is_empty() {
            return Err(Error::AllGone);
        }
        let mut g = m.get_mesh_gl64(-1);
        g.face_id = vec![0; g.tri_verts.len() / 3];
        Solid::from_mesh(&g, vec![Face::new(name, Surf::Free)])
    }
    fn back(m: &Manifold, a: &[Face], b: &[Face]) -> Result<Solid, Error> {
        if m.status() != manifold_rust::types::Error::NoError {
            return Err(Error::Failed);
        }
        Solid::from_mesh(&m.get_mesh_gl64(-1), a.iter().chain(b).cloned().collect())
    }
    fn from_mesh(g: &MeshGL64, faces: Vec<Face>) -> Result<Solid, Error> {
        let n = g.num_prop as usize;
        let mut to: Vec<u32> = (0..g.vert_properties.len() as u32 / n.max(1) as u32).collect();
        for (f, t) in g.merge_from_vert.iter().zip(&g.merge_to_vert) {
            to[*f as usize] = to[*t as usize];
        }
        let mut s = Solid {
            verts: g.vert_properties.chunks_exact(n.max(1)).map(|c| [tick(c[0]), tick(c[1]), tick(c[2])]).collect(),
            tris: g.tri_verts.chunks_exact(3).map(|c| [0, 1, 2].map(|i| to[c[i] as usize])).collect(),
            of: g.face_id.iter().map(|f| *f as u32).collect(),
            faces,
            ..Default::default()
        };
        s.sort_faces();
        Ok(s)
    }

    /// Jede zusammenhängende Fläche bekommt eine eigene Nummer; Teile derselben Fläche, die sich berühren, werden eine.
    fn sort_faces(&mut self) {
        let n = self.tris.len();
        let mut up: Vec<u32> = (0..n as u32).collect();
        fn root(up: &mut [u32], mut i: u32) -> u32 {
            while up[i as usize] != i {
                up[i as usize] = up[up[i as usize] as usize];
                i = up[i as usize];
            }
            i
        }
        let mut half: HashMap<(u32, u32), u32> = HashMap::with_capacity(n * 3);
        let mut same: HashMap<(u32, u32), bool> = HashMap::new();
        for (i, t) in self.tris.iter().enumerate() {
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                if let Some(&j) = half.get(&(b, a)) {
                    let (f, g) = (self.of[i].min(self.of[j as usize]), self.of[i].max(self.of[j as usize]));
                    if f == g || *same.entry((f, g)).or_insert_with(|| self.faces[f as usize].tag == self.faces[g as usize].tag && self.faces[f as usize].surf.same(&self.faces[g as usize].surf)) {
                        let (p, q) = (root(&mut up, i as u32), root(&mut up, j));
                        up[p.max(q) as usize] = p.min(q);
                    }
                } else {
                    half.insert((a, b), i as u32);
                }
            }
        }
        // Namen von der ältesten beteiligten Fläche übernehmen.
        let mut best: HashMap<u32, u32> = HashMap::new();
        for i in 0..n {
            let r = root(&mut up, i as u32);
            let f = self.of[i];
            best.entry(r).and_modify(|b| *b = (*b).min(f)).or_insert(f);
        }
        let (mut faces, mut number) = (vec![], HashMap::new());
        for i in 0..n {
            let r = root(&mut up, i as u32);
            self.of[i] = *number.entry(r).or_insert_with(|| {
                faces.push(self.faces[best[&r] as usize].clone());
                faces.len() as u32 - 1
            });
        }
        self.faces = faces;
        // Unbenutzte Ecken entfernen.
        let mut keep = vec![u32::MAX; self.verts.len()];
        let mut verts = vec![];
        for t in &mut self.tris {
            for v in t {
                let k = &mut keep[*v as usize];
                if *k == u32::MAX {
                    *k = verts.len() as u32;
                    verts.push(self.verts[*v as usize]);
                }
                *v = *k;
            }
        }
        self.verts = verts;
    }

    /// Kanten zwischen verschiedenen Flächen.
    pub fn edges(&self) -> &[Edge] {
        self.edges.get_or_init(|| self.find_edges())
    }
    fn find_edges(&self) -> Vec<Edge> {
        let mut half: HashMap<(u32, u32), u32> = HashMap::with_capacity(self.tris.len() * 3);
        for (i, t) in self.tris.iter().enumerate() {
            for k in 0..3 {
                half.insert((t[k], t[(k + 1) % 3]), i as u32);
            }
        }
        let mut segs = vec![];
        let mut count: HashMap<u32, u32> = HashMap::new();
        for (i, t) in self.tris.iter().enumerate() {
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                let j = half.get(&(b, a)).copied();
                // Freie Ränder grenzen auf beiden Seiten an dieselbe Fläche.
                let j = j.unwrap_or(i as u32);
                if self.of[i] < self.of[j as usize] || j == i as u32 {
                    segs.push((a, b, i, j as usize));
                    *count.entry(a).or_default() += 1;
                    *count.entry(b).or_default() += 1;
                }
            }
        }
        // An scharfen Ecken eines freien Rands beginnt eine neue Kante.
        let mut from: HashMap<u32, V3> = HashMap::new();
        let way = |a: u32, b: u32| unit(sub(self.verts[b as usize], self.verts[a as usize]));
        segs.iter().filter(|s| s.2 == s.3).for_each(|s| _ = from.insert(s.0, way(s.0, s.1)));
        for s in segs.iter().filter(|s| s.2 == s.3) {
            if from.get(&s.1).is_some_and(|d| dot(*d, way(s.0, s.1)) < 0.9) {
                *count.entry(s.1).or_default() += 1;
            }
        }
        let mut next: HashMap<(u32, u32, u32), usize> = HashMap::new();
        let mut into: HashMap<(u32, u32, u32), usize> = HashMap::new();
        for (s, x) in segs.iter().enumerate() {
            let f = (self.of[x.2], self.of[x.3]);
            next.insert((f.0, f.1, x.0), s);
            into.insert((f.0, f.1, x.1), s);
        }
        let mut used = vec![false; segs.len()];
        let mut out = vec![];
        for s in 0..segs.len() {
            if used[s] {
                continue;
            }
            let f = [self.of[segs[s].2], self.of[segs[s].3]];
            // Zum Anfang zurückgehen, dann vorwärts sammeln. An Kreuzungen endet die Kante.
            let mut a = s;
            while count[&segs[a].0] == 2 {
                match into.get(&(f[0], f[1], segs[a].0)) {
                    Some(&p) if p != s && !used[p] => a = p,
                    _ => break,
                }
            }
            let (mut pts, mut at) = (vec![segs[a].0], a);
            loop {
                used[at] = true;
                pts.push(segs[at].1);
                if count[&segs[at].1] != 2 {
                    break;
                }
                match next.get(&(f[0], f[1], segs[at].1)) {
                    Some(&n) if !used[n] => at = n,
                    _ => break,
                }
            }
            let closed = pts.len() > 2 && pts.first() == pts.last();
            if closed {
                pts.pop();
            }
            let (va, vb, ti, tj) = segs[a];
            let m = lerp(self.verts[va as usize], self.verts[vb as usize], 0.5);
            let (na, nb) = (self.normal_at(ti, self.verts[va as usize]), self.normal_at(tj, self.verts[va as usize]));
            let free = |t: usize| self.faces[self.of[t] as usize].surf == Surf::Free;
            // Liegt die Nachbarfläche hinter der eigenen Tangentialebene, ist die Kante erhaben.
            let far = self.tris[tj].iter().find(|v| **v != va && **v != vb).map_or(m, |v| self.verts[*v as usize]);
            let convex = dot(sub(far, m), self.tri_normal(ti)) < 0.0;
            let limit = if free(ti) || free(tj) { 0.94 } else { 0.99985 };
            let rim = f[0] == f[1];
            out.push(Edge { faces: f, pts, closed, convex: convex || rim, smooth: !rim && dot(na, nb) > limit });
        }
        out
    }

    /// Normalen je Dreiecksecke für eine glatte Darstellung runder Flächen.
    pub fn normals(&self) -> &[[V3; 3]] {
        self.normals.get_or_init(|| {
            // Freie Flächen: über Nachbardreiecke derselben Fläche mitteln, aber nicht über Knicke.
            let mut round: HashMap<(u32, u32), Vec<V3>> = HashMap::new();
            for (i, t) in self.tris.iter().enumerate() {
                if self.faces[self.of[i] as usize].surf == Surf::Free {
                    let [a, b, c] = self.tri(i);
                    let n = cross(sub(b, a), sub(c, a));
                    t.iter().for_each(|v| round.entry((*v, self.of[i])).or_default().push(n));
                }
            }
            (0..self.tris.len())
                .map(|i| {
                    let n = self.tri_normal(i);
                    if self.faces[self.of[i] as usize].surf != Surf::Free {
                        return self.tri(i).map(|p| self.normal_at(i, p));
                    }
                    self.tris[i].map(|v| {
                        let s = round[&(v, self.of[i])].iter().filter(|m| dot(unit(**m), n) > 0.8).fold([0.0; 3], |s, m| add(s, *m));
                        if len(s) > 0.0 { unit(s) } else { n }
                    })
                })
                .collect()
        })
    }

    pub fn mapped(&self, m: &Map, copy: impl Fn(Name) -> Name) -> Solid {
        let mut s = self.clone();
        s.verts.iter_mut().for_each(|p| *p = m.at(*p));
        if m.det() < 0.0 {
            s.tris.iter_mut().for_each(|t| t.swap(1, 2));
        }
        for f in &mut s.faces {
            f.patch = f.patch.take().map(|p| Arc::new(p.mapped(m)));
            f.surf = f.surf.map(m);
            f.name = copy(f.name);
        }
        s
    }
    /// Jede Ecke einzeln versetzt, die Kanten bleiben dieselben. Nur zum Zeichnen, die Flächen stimmen danach nicht mehr.
    pub fn bent(&self, f: impl Fn(V3) -> V3) -> Solid {
        let mut s = self.clone();
        s.verts.iter_mut().for_each(|p| *p = f(*p));
        _ = s.edges.set(self.edges().to_vec());
        s
    }
    /// Starr bewegt. Kanten und Normalen wandern mit, statt neu gesucht zu werden.
    pub fn moved(&self, m: &Map) -> Solid {
        let s = self.mapped(m, |n| n);
        _ = s.edges.set(self.edges().to_vec());
        _ = s.normals.set(self.normals().iter().map(|n| n.map(|n| m.dir(n))).collect());
        s
    }
    /// Zusammenhängende Teile.
    pub fn parts(&self) -> usize {
        self.split_parts().map_or(0, |p| p.len())
    }
    /// Fasst Körper zusammen, die sich nicht berühren.
    pub fn gather<'a>(list: impl IntoIterator<Item = &'a Solid>) -> Solid {
        let mut r = Solid::default();
        for s in list {
            let (v, f) = (r.verts.len() as u32, r.faces.len() as u32);
            r.verts.extend(&s.verts);
            r.tris.extend(s.tris.iter().map(|t| t.map(|i| i + v)));
            r.of.extend(s.of.iter().map(|i| i + f));
            r.faces.extend(s.faces.iter().cloned());
        }
        r
    }
    /// Entfernt überflüssige Ecken auf geraden Kanten und in ebenen Flächen.
    pub fn tidy(&self) -> Result<Solid, Error> {
        self.simplified(1e-7)
    }
    /// Weniger Dreiecke bei höchstens `tol` Abweichung.
    pub fn simplified(&self, tol: f64) -> Result<Solid, Error> {
        Solid::back(&self.manifold()?.simplify(tol), &self.faces, &[])
    }
    /// Zusammenhängende Teile offener Flächen.
    fn pieces(&self) -> Vec<Solid> {
        let mut up: Vec<u32> = (0..self.verts.len() as u32).collect();
        fn root(up: &mut [u32], mut i: u32) -> u32 {
            while up[i as usize] != i {
                up[i as usize] = up[up[i as usize] as usize];
                i = up[i as usize];
            }
            i
        }
        for t in &self.tris {
            for k in 1..3 {
                let (a, b) = (root(&mut up, t[0]), root(&mut up, t[k]));
                up[a.max(b) as usize] = a.min(b);
            }
        }
        let mut by: std::collections::BTreeMap<u32, (Vec<[u32; 3]>, Vec<u32>)> = std::collections::BTreeMap::new();
        for (t, f) in self.tris.iter().zip(&self.of) {
            let l = by.entry(root(&mut up, t[0])).or_default();
            l.0.push(*t);
            l.1.push(*f);
        }
        by.into_values().filter_map(|(t, o)| Solid::sheet(self.verts.clone(), t, o, self.faces.clone()).ok()).collect()
    }
    pub fn split_parts(&self) -> Result<Vec<Solid>, Error> {
        if self.is_open() {
            return Ok(self.pieces());
        }
        let list = self.manifold()?.decompose().iter().map(|m| Solid::back(m, &self.faces, &[])).collect::<Result<Vec<_>, _>>()?;
        if list.len() < 2 {
            return Ok(list);
        }
        // Geschlossene Hohlräume kommen als umgestülpte Teile heraus und gehören zum kleinsten Körper, der sie umgibt.
        let (mut out, holes): (Vec<Solid>, Vec<Solid>) = list.into_iter().partition(|p| p.mass().volume >= 0.0);
        let mut size: Vec<f64> = out.iter().map(|p| p.mass().volume).collect();
        for h in holes {
            let p = h.verts[0];
            let v = -h.mass().volume;
            let around = |s: &Solid| (0..s.tris.len()).filter(|i| ray_tri(p, [0.577_1, 0.211_3, 0.788_9], s.tri(*i)).is_some()).count() % 2 == 1;
            if let Some(i) = (0..out.len()).filter(|i| size[*i] > v && around(&out[*i])).min_by(|a, b| size[*a].total_cmp(&size[*b])) {
                out[i] = Solid::gather([&out[i], &h]);
                size[i] -= v;
            }
        }
        Ok(out)
    }
    /// Trennt an einer Ebene; zuerst der Teil auf der Seite der Normalen.
    pub fn cut_plane(&self, f: &Frame, name: Name) -> Result<[Solid; 2], Error> {
        let b = self.bounds();
        let r = len(b.size()) + dist(b.center(), f.o) + 1.0;
        let half = |up: bool| crate::make::slab(f, r, if up { [0.0, r] } else { [-r, 0.0] }, name);
        Ok([boolean(self, &half(true), Op::Intersect)?, boolean(self, &half(false), Op::Intersect)?])
    }
    /// Ist das Netz geschlossen und frei von umgestülpten Stellen?
    pub fn check(&self) -> Result<(), Error> {
        self.manifold().map(|_| ())
    }
    /// Fertiges Netz übernehmen, sofern es geschlossen ist.
    pub fn from_parts(verts: Vec<V3>, tris: Vec<[u32; 3]>, of: Vec<u32>, faces: Vec<Face>) -> Result<Solid, Error> {
        let s = Solid { verts, tris, of, faces, ..Default::default() };
        s.check().map(|_| s)
    }
    /// Baut aus losen Dreiecken einen Körper; gleiche Ecken werden verbunden, Flächen an Knicken getrennt.
    pub fn from_soup(verts: Vec<V3>, tris: Vec<[u32; 3]>, feat: u32) -> Result<Solid, Error> {
        let size = len(Bounds::of(verts.iter().copied()).size()).max(1e-9);
        let grid = (size * 1e-7).max(1e-9);
        let mut seen: HashMap<[i64; 3], u32> = HashMap::new();
        let mut keep: Vec<V3> = vec![];
        let to: Vec<u32> = verts
            .iter()
            .map(|p| {
                *seen.entry(p.map(|v| (v / grid).round() as i64)).or_insert_with(|| {
                    keep.push(*p);
                    keep.len() as u32 - 1
                })
            })
            .collect();
        let tris: Vec<[u32; 3]> = tris.iter().map(|t| t.map(|v| to[v as usize])).filter(|t| t[0] != t[1] && t[1] != t[2] && t[0] != t[2]).collect();
        if tris.is_empty() {
            return Err(Error::Empty);
        }
        let mut s = Solid { verts: keep, tris, ..Default::default() };
        if volume(&s.verts, &s.tris) < 0.0 {
            s.tris.iter_mut().for_each(|t| t.swap(1, 2));
        }
        s.paint(feat);
        let faces = s.faces.clone();
        Solid::back(&s.manifold()?, &faces, &[])
    }
    /// Teilt ein Netz ohne Flächen an Knicken auf; ebene Bereiche werden als Ebenen erkannt.
    fn paint(&mut self, feat: u32) {
        let n = self.tris.len();
        let ns: Vec<V3> = (0..n).map(|i| self.tri_normal(i)).collect();
        let mut half: HashMap<(u32, u32), u32> = HashMap::with_capacity(n * 3);
        for (i, t) in self.tris.iter().enumerate() {
            (0..3).for_each(|k| _ = half.insert((t[k], t[(k + 1) % 3]), i as u32));
        }
        let next = |t: [u32; 3], e: usize| half.get(&(t[(e + 1) % 3], t[e])).map(|j| *j as usize);
        // Zusammenhängende Bereiche, in denen `ok` für Anfang, letztes und nächstes Dreieck gilt.
        let spread = |of: &mut Vec<u32>, s: usize, id: u32, ok: &dyn Fn(usize, usize) -> bool| {
            let (mut list, mut k) = (vec![s], 0);
            of[s] = id;
            while k < list.len() {
                for e in 0..3 {
                    if let Some(j) = next(self.tris[list[k]], e) {
                        if of[j] == u32::MAX && ok(list[k], j) {
                            of[j] = id;
                            list.push(j);
                        }
                    }
                }
                k += 1;
            }
            list
        };
        let mut patch = vec![u32::MAX; n];
        let mut groups: Vec<(Vec<usize>, f64)> = vec![];
        for s in 0..n {
            if patch[s] == u32::MAX {
                let l = spread(&mut patch, s, groups.len() as u32, &|_, j| dot(ns[s], ns[j]) > 0.999_999);
                let a = l.iter().map(|i| { let t = self.tri(*i); len(cross(sub(t[1], t[0]), sub(t[2], t[0]))) }).sum();
                groups.push((l, a));
            }
        }
        let (mut of, mut faces) = (vec![u32::MAX; n], vec![]);
        for (g, (list, area)) in groups.iter().enumerate() {
            // Ein Streifen zwischen zwei ähnlich großen, kaum geneigten Nachbarn gehört zu einer runden Fläche.
            let mut soft: Vec<u32> = vec![];
            for i in list {
                for j in (0..3).filter_map(|e| next(self.tris[*i], e)) {
                    let o = patch[j];
                    if o as usize != g && dot(ns[*i], ns[j]) > 0.85 && groups[o as usize].1 * 4.0 > *area && !soft.contains(&o) {
                        soft.push(o);
                    }
                }
            }
            if soft.len() < 2 && (list.len() > 1 || n <= 12 || soft.is_empty()) {
                list.iter().for_each(|i| of[*i] = faces.len() as u32);
                faces.push(Surf::plane(self.tri(list[0])[0], ns[list[0]]));
            }
        }
        for s in 0..n {
            if of[s] == u32::MAX {
                spread(&mut of, s, faces.len() as u32, &|i, j| dot(ns[i], ns[j]) > 0.85);
                faces.push(Surf::Free);
            }
        }
        self.of = of;
        self.faces = faces.into_iter().enumerate().map(|(i, surf)| Face::new(Name { feat, part: i as u32, copy: 0 }, surf)).collect();
    }
}

/// Rundet auf ein feines Raster, damit Flächen, die aufeinanderliegen sollen, das nach mehreren Schritten auch genau tun.
fn tick(v: f64) -> f64 {
    (v * 1e9).round() / 1e9
}
/// Verknüpft zwei Körper. `Op::New` gibt den ersten zurück.
pub fn boolean(a: &Solid, b: &Solid, op: Op) -> Result<Solid, Error> {
    let op = match op {
        Op::New => return Ok(a.clone()),
        Op::Join => OpType::Add,
        Op::Cut => OpType::Subtract,
        Op::Intersect => OpType::Intersect,
    };
    if a.is_empty() || b.is_empty() {
        return Ok(match op {
            OpType::Add if a.is_empty() => b.clone(),
            OpType::Intersect => Solid::default(),
            _ => a.clone(),
        });
    }
    let m = match a.manifold() {
        // Offene Flächen lassen sich beschneiden, aber nicht vereinigen.
        Err(Error::OpenSheet) if op != OpType::Add && !b.is_open() => return crate::surface::clip(a, b, if op == OpType::Subtract { Op::Cut } else { Op::Intersect }),
        m => m?,
    };
    let r = m.boolean(&b.manifold_from(a.faces.len() as u64)?, op);
    Solid::back(&r, &a.faces, &b.faces)
}
/// Vereinigt sehr viele kleine Körper: erst Nachbarn, dann immer größere Gruppen. Nacheinander würde jeder neue
/// Körper mit dem ganzen Rest verrechnet.
pub fn unite_many(list: &[Arc<Solid>]) -> Result<Solid, Error> {
    fn join(l: &mut [(V3, Option<Manifold>)]) -> Manifold {
        if let [one] = l {
            return one.1.take().unwrap_or_else(Manifold::empty);
        }
        let b = Bounds::of(l.iter().map(|p| p.0)).size();
        let k = (0..3).max_by(|a, c| b[*a].total_cmp(&b[*c])).unwrap_or(0);
        l.sort_by(|p, q| p.0[k].total_cmp(&q.0[k]));
        let n = l.len();
        let (a, c) = l.split_at_mut(n / 2);
        let (a, c) = if n > 16 { rayon::join(|| join(a), || join(c)) } else { (join(a), join(c)) };
        a.boolean(&c, OpType::Add)
    }
    let (mut faces, mut l) = (vec![], vec![]);
    for s in list {
        let b = s.bounds();
        l.push((lerp(b.min, b.max, 0.5), Some(s.manifold_from(faces.len() as u64)?)));
        faces.extend(s.faces.iter().cloned());
    }
    if l.is_empty() {
        return Ok(Solid::default());
    }
    Solid::back(&join(&mut l), &faces, &[])
}
/// Vereinigt viele Körper in einem Zug.
pub fn unite(list: &[Arc<Solid>]) -> Result<Solid, Error> {
    let mut faces = vec![];
    let mut ms = vec![];
    for s in list {
        ms.push(s.manifold_from(faces.len() as u64)?);
        faces.extend(s.faces.iter().cloned());
    }
    match ms.len() {
        0 => Ok(Solid::default()),
        _ => Solid::back(&Manifold::batch_boolean(&ms, OpType::Add), &faces, &[]),
    }
}
/// Konvexe Hülle, als Werkzeug für Rundungen an Ecken.
pub fn hull(p: &[V3]) -> Vec<V3> {
    let m = Manifold::hull(&p.iter().map(|p| Vec3::new(p[0], p[1], p[2])).collect::<Vec<_>>());
    m.get_mesh_gl64(-1).vert_properties.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect()
}

/// Seiten der konvexen Hülle: Normale und Fläche je Dreieck.
/// Konvexe Hülle als Netz.
pub fn hull_mesh(p: &[V3]) -> (Vec<V3>, Vec<[u32; 3]>) {
    let m = Manifold::hull(&p.iter().map(|p| Vec3::new(p[0], p[1], p[2])).collect::<Vec<_>>()).get_mesh_gl64(-1);
    (m.vert_properties.chunks_exact(m.num_prop as usize).map(|c| [c[0], c[1], c[2]]).collect(), m.tri_verts.chunks_exact(3).map(|t| [t[0] as u32, t[1] as u32, t[2] as u32]).collect())
}
pub fn hull_sides(p: &[V3]) -> Vec<(V3, f64)> {
    let m = Manifold::hull(&p.iter().map(|p| Vec3::new(p[0], p[1], p[2])).collect::<Vec<_>>()).get_mesh_gl64(-1);
    let k = m.num_prop as usize;
    let at = |i: u64| {
        let i = i as usize * k;
        [m.vert_properties[i], m.vert_properties[i + 1], m.vert_properties[i + 2]]
    };
    m.tri_verts
        .chunks_exact(3)
        .map(|t| {
            let [a, b, c] = [at(t[0]), at(t[1]), at(t[2])];
            let n = cross(sub(b, a), sub(c, a));
            (unit(n), len(n) / 2.0)
        })
        .filter(|s| s.1 > 1e-9)
        .collect()
}

pub fn near_seg(a: V3, b: V3, p: V3) -> V3 {
    let d = sub(b, a);
    let l = dot(d, d);
    mad(a, d, if l > 0.0 { (dot(sub(p, a), d) / l).clamp(0.0, 1.0) } else { 0.0 })
}
/// Nächster Punkt eines Dreiecks.
pub fn near_tri([a, b, c]: [V3; 3], p: V3) -> V3 {
    let n = cross(sub(b, a), sub(c, a));
    let l = dot(n, n);
    if l > 1e-300 {
        let q = mad(p, n, -dot(sub(p, a), n) / l);
        if [(a, b), (b, c), (c, a)].iter().all(|(u, v)| dot(cross(sub(*v, *u), sub(q, *u)), n) >= 0.0) {
            return q;
        }
    }
    [near_seg(a, b, p), near_seg(b, c, p), near_seg(c, a, p)].into_iter().min_by(|x, y| dist(*x, p).total_cmp(&dist(*y, p))).unwrap_or(a)
}
/// Schnitt eines Strahls mit einem Dreieck: Strecke auf dem Strahl.
pub fn ray_tri(o: V3, d: V3, [a, b, c]: [V3; 3]) -> Option<f64> {
    let (e, f) = (sub(b, a), sub(c, a));
    let h = cross(d, f);
    let det = dot(e, h);
    if det.abs() < 1e-14 {
        return None;
    }
    let s = sub(o, a);
    let u = dot(s, h) / det;
    let q = cross(s, e);
    let v = dot(d, q) / det;
    let t = dot(f, q) / det;
    (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && t > 1e-9).then_some(t)
}
