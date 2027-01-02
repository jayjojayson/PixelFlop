//! Beschriftung am Modell: Hinweise, Maße und Nummern, die an einer Stelle eines Körpers hängen.

use crate::math::*;
use crate::refs::BodyId;
use crate::solid::{Edge, Solid};
use serde::{Deserialize, Serialize};

/// Woran eine Stelle haftet, wenn sich der Körper ändert.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Snap {
    #[default]
    Free,
    Corner,
    /// Mitte eines Kreises.
    Center,
}
/// Stelle an einem Körper, gemessen an seinen Grenzen. So wandert sie mit, wenn er größer wird.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Anchor {
    pub body: BodyId,
    pub at: V3,
    #[serde(default, skip_serializing_if = "free")]
    pub snap: Snap,
}
fn free(s: &Snap) -> bool {
    *s == Snap::Free
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    Text,
    /// Abstand zweier Stellen.
    Size,
    Number,
}
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Note {
    pub id: u32,
    pub sort: Sort,
    /// Ein Maß ohne Text zeigt die gemessene Länge; `{}` im Text steht für sie.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    pub a: Anchor,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub b: Option<Anchor>,
    /// Weg von der Stelle zum Schild, beim Maß zur Maßlinie.
    pub off: V3,
    #[serde(default = "blue")]
    pub color: [u8; 3],
    /// Größe der Schrift, 1 ist üblich.
    #[serde(default = "one")]
    pub size: f32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
}
fn blue() -> [u8; 3] {
    Note::BLUE
}
fn one() -> f32 {
    1.0
}
impl Note {
    pub const BLUE: [u8; 3] = [46, 98, 226];
    pub fn new(sort: Sort, a: Anchor, off: V3) -> Note {
        Note { id: 0, sort, text: String::new(), a, b: None, off, color: Note::BLUE, size: 1.0, hidden: false }
    }
}
/// Mitte einer geschlossenen Kante, wenn sie ein Kreis ist.
pub fn center(s: &Solid, e: &Edge) -> Option<V3> {
    let p = s.edge_pts(e);
    if !e.closed || p.len() < 8 {
        return None;
    }
    let p = if dist(p[0], p[p.len() - 1]) < 1e-9 { &p[1..] } else { &p[..] };
    // Punkte liegen nicht immer gleichmäßig, darum zählt jeder mit der Länge ringsum.
    let (mut c, mut w) = ([0.0; 3], 0.0);
    for i in 0..p.len() {
        let (a, b) = (p[i], p[(i + 1) % p.len()]);
        let l = dist(a, b);
        c = mad(c, lerp(a, b, 0.5), l);
        w += l;
    }
    let c = mul(c, 1.0 / w.max(1e-12));
    let r = dist(p[0], c);
    p.iter().all(|q| (dist(*q, c) - r).abs() < r * 0.02).then_some(c)
}
/// Ecken, an denen mindestens eine scharfe Kante endet.
fn corners(s: &Solid) -> impl Iterator<Item = V3> + '_ {
    s.edges().iter().filter(|e| !e.closed && !e.smooth).flat_map(|e| [e.pts[0], e.pts[e.pts.len() - 1]]).map(|i| s.verts[i as usize])
}
impl Anchor {
    pub fn new(body: BodyId, s: &Solid, p: V3, snap: Snap) -> Anchor {
        let b = s.bounds();
        let z = b.size();
        Anchor { body, at: std::array::from_fn(|i| if z[i] > 1e-9 { (p[i] - b.min[i]) / z[i] } else { 0.0 }), snap }
    }
    /// Die Stelle am heutigen Körper.
    pub fn on(&self, s: &Solid) -> V3 {
        let b = s.bounds();
        let z = b.size();
        let p: V3 = std::array::from_fn(|i| b.min[i] + self.at[i] * z[i]);
        let near = |l: &mut dyn Iterator<Item = V3>| l.min_by(|a, b| dist(*a, p).total_cmp(&dist(*b, p))).filter(|q| dist(*q, p) < len(z) * 0.25);
        match self.snap {
            Snap::Free => p,
            Snap::Corner => near(&mut corners(s)).unwrap_or(p),
            Snap::Center => near(&mut s.edges().iter().filter_map(|e| center(s, e))).unwrap_or(p),
        }
    }
}
/// Nächste Ecke oder Kreismitte zu einem Punkt, wenn sie nicht weiter als `reach` weg ist.
pub fn snap(s: &Solid, p: V3, reach: f64) -> (V3, Snap) {
    let c = corners(s).map(|q| (q, Snap::Corner)).chain(s.edges().iter().filter_map(|e| center(s, e)).map(|q| (q, Snap::Center)));
    c.map(|q| (dist(q.0, p), q)).filter(|q| q.0 <= reach).min_by(|a, b| a.0.total_cmp(&b.0)).map_or((p, Snap::Free), |q| q.1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::make::{Prim, primitive};

    #[test]
    fn a_spot_follows_the_body_as_it_grows() {
        let cube = |x: f64| primitive(Prim::Box, [x, 20.0, 10.0], &Frame::XY, 1).unwrap();
        let (small, big) = (cube(40.0), cube(90.0));
        let top = small.bounds().max;
        let (p, k) = snap(&small, add(top, [0.4, 0.0, 0.0]), 1.0);
        assert_eq!((p, k), (top, Snap::Corner));
        assert!(dist(Anchor::new(BodyId(1, 0), &small, p, k).on(&big), big.bounds().max) < 1e-9);
        // Mitte eines Zylinderdeckels
        let rod = |r: f64| primitive(Prim::Cylinder, [r, 30.0, 0.0], &Frame::XY, 1).unwrap();
        let (a, b) = (rod(16.0), rod(24.0));
        let (p, k) = snap(&a, [0.1, 0.1, a.bounds().max[2]], 1.0);
        assert!(k == Snap::Center && len([p[0], p[1], 0.0]) < 1e-6);
        assert!(dist(Anchor::new(BodyId(1, 0), &a, p, k).on(&b), [0.0, 0.0, b.bounds().max[2]]) < 1e-6);
        assert_eq!(snap(&small, [3.0, 0.0, 10.0], 1.0).1, Snap::Free);
    }
}
