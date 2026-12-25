//! Verweise auf Flächen, Kanten, Ebenen und Achsen, die Änderungen an früheren Schritten überstehen.

use crate::Error;
use crate::math::*;
use crate::solid::{Edge, Name, Solid};
use serde::{Deserialize, Serialize};

/// Schritt, der den Körper erzeugt hat, und seine Nummer darin.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, PartialOrd, Ord, Serialize, Deserialize)]
pub struct BodyId(pub u32, pub u32);

/// Fläche: ihr Name, dazu ein Punkt für den Fall, dass es den Namen mehrfach oder nicht mehr gibt.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct FaceRef {
    #[serde(default)]
    pub body: BodyId,
    #[serde(default)]
    pub name: Option<Name>,
    pub at: V3,
}
/// Kante zwischen zwei Flächen.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct EdgeRef {
    #[serde(default)]
    pub body: BodyId,
    #[serde(default)]
    pub names: Option<[Name; 2]>,
    pub at: V3,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaneRef {
    #[default]
    Xy,
    Xz,
    Yz,
    /// Konstruktionsebene eines Schritts.
    Made(u32),
    Face(FaceRef),
    Free(Frame),
}
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AxisRef {
    X,
    Y,
    #[default]
    Z,
    Made(u32),
    /// Achse einer runden Fläche oder Normale einer ebenen.
    Face(FaceRef),
    Edge(EdgeRef),
    /// Gerade in einer Skizze.
    Line(u32, u32),
    Free(V3, V3),
    /// Durch zwei Punkte.
    Points(PointRef, PointRef),
    /// Schnittlinie zweier Ebenen.
    Planes(PlaneRef, PlaneRef),
}
/// Ein Punkt im Raum.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointRef {
    #[default]
    Origin,
    /// Konstruktionspunkt eines Schritts.
    Made(u32),
    /// Ecke eines Körpers, an der sich diese Flächen treffen.
    Corner { #[serde(default)] body: BodyId, #[serde(default)] names: Vec<Name>, at: V3 },
    /// Mitte einer geraden Kante oder Mittelpunkt einer runden.
    Edge(EdgeRef),
    /// Mitte einer Kugel oder eines Rings, sonst ein Punkt der Fläche.
    Face(FaceRef),
    /// Punkt einer Skizze.
    Sketch(u32, u32),
    Free(V3),
}

/// So weit darf ein Punkt abweichen, wenn der Name nichts mehr trifft, gemessen an der Größe des Körpers.
const REACH: f64 = 0.05;

impl FaceRef {
    pub fn to(body: BodyId, s: &Solid, f: u32) -> Option<FaceRef> {
        Some(FaceRef { body, name: Some(s.faces.get(f as usize)?.name), at: s.face_point(f)?.0 })
    }
    pub fn find(&self, s: &Solid) -> Result<u32, Error> {
        let all = 0..s.faces.len() as u32;
        let near = |it: &mut dyn Iterator<Item = u32>| it.map(|f| (s.face_dist(f, self.at), f)).min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some(n) = self.name {
            if let Some(hit) = near(&mut all.clone().filter(|f| s.faces[*f as usize].name == n)) {
                return Ok(hit.1);
            }
        }
        near(&mut all.clone()).filter(|x| x.0 <= REACH * len(s.bounds().size())).map(|x| x.1).ok_or(Error::NoFace)
    }
}
/// Ecken eines Körpers, an denen Kanten enden.
pub fn corners(s: &Solid) -> Vec<u32> {
    let mut v: Vec<u32> = s.edges().iter().filter(|e| !e.closed).flat_map(|e| [e.pts[0], e.pts[e.pts.len() - 1]]).collect();
    v.sort_unstable();
    v.dedup();
    v
}
impl PointRef {
    pub fn corner(body: BodyId, s: &Solid, v: u32) -> PointRef {
        PointRef::Corner { body, names: Self::around(s, v), at: s.verts[v as usize] }
    }
    fn around(s: &Solid, v: u32) -> Vec<Name> {
        let mut n: Vec<Name> = (0..s.tris.len()).filter(|i| s.tris[*i].contains(&v)).map(|i| s.faces[s.of[i] as usize].name).collect();
        n.sort_unstable();
        n.dedup();
        n
    }
    /// Sucht eine Ecke wieder: erst über die Namen ihrer Flächen, sonst die nächste.
    pub fn find(s: &Solid, names: &[Name], at: V3) -> Result<u32, Error> {
        let all = corners(s);
        let near = |l: &mut dyn Iterator<Item = u32>| l.map(|v| (dist(s.verts[v as usize], at), v)).min_by(|a, b| a.0.total_cmp(&b.0));
        if !names.is_empty() {
            let mut on: std::collections::HashMap<u32, Vec<Name>> = std::collections::HashMap::new();
            for (t, f) in s.tris.iter().zip(&s.of) {
                let n = s.faces[*f as usize].name;
                if names.contains(&n) {
                    t.iter().for_each(|v| on.entry(*v).or_default().push(n));
                }
            }
            if let Some(hit) = near(&mut all.iter().copied().filter(|v| on.get(v).is_some_and(|l| names.iter().all(|n| l.contains(n))))) {
                return Ok(hit.1);
            }
        }
        near(&mut all.iter().copied()).filter(|x| x.0 <= REACH * len(s.bounds().size())).map(|x| x.1).ok_or(Error::NoPoint)
    }
}
impl EdgeRef {
    pub fn to(body: BodyId, s: &Solid, e: &Edge) -> EdgeRef {
        let p = s.edge_pts(e);
        let k = (p.len() - 1) / 2;
        let n = e.faces.map(|f| s.faces[f as usize].name);
        EdgeRef { body, names: Some([n[0].min(n[1]), n[0].max(n[1])]), at: lerp(p[k], p[k + 1], 0.5) }
    }
    pub fn find(&self, s: &Solid) -> Result<usize, Error> {
        let near = |it: &mut dyn Iterator<Item = (usize, &Edge)>| it.map(|(i, e)| (s.edge_dist(e, self.at), i)).min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some([a, b]) = self.names {
            let is = |e: &Edge| {
                let [x, y] = e.faces.map(|f| s.faces[f as usize].name);
                (x, y) == (a, b) || (y, x) == (a, b)
            };
            if let Some(hit) = near(&mut s.edges().iter().enumerate().filter(|e| is(e.1))) {
                return Ok(hit.1);
            }
        }
        near(&mut s.edges().iter().enumerate()).filter(|x| x.0 <= REACH * len(s.bounds().size())).map(|x| x.1).ok_or(Error::NoEdge)
    }
}
