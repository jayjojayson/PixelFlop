//! Baugruppen: Bauteile aus mehreren Körpern, Kopien davon, Gelenke, Kontakte, Bewegungsstudie, Explosion und Stückliste.
//!
//! Die Schritte des Modells rechnen immer in der Lage, in der gezeichnet wurde. Bauteile legen sich als eigene Schicht
//! darüber: Jedes bekommt eine starre Abbildung, die Körper wandern erst für die Ansicht mit. Ein Gelenk zu bewegen
//! rechnet deshalb keinen einzigen Schritt neu.

use crate::Error;
use crate::expr::{Num, Vars};
use crate::inspect::overlap;
use crate::math::*;
use crate::model::{Body, Model, State, circle_of};
use crate::refs::{BodyId, EdgeRef, FaceRef, PointRef};
use crate::solid::{Solid, Surf};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// Kennzeichen in der Nummer von Körpern, die zu einer Kopie gehören; der Rest ist die Nummer des Bauteils.
pub const COPY: u32 = 1 << 31;

/// Stelle an einem Bauteil, an der ein Gelenk sitzt. Die z-Achse ist die Dreh- oder Schubachse.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Spot {
    Face(FaceRef),
    Edge(EdgeRef),
    Point(PointRef),
    Free(Frame),
}
impl Default for Spot {
    fn default() -> Self {
        Spot::Free(Frame::XY)
    }
}
impl Spot {
    pub fn frame(&self, st: &State) -> Result<Frame, Error> {
        Ok(match self {
            Spot::Free(f) => *f,
            Spot::Point(p) => Frame::on(st.point(p)?, [0.0, 0.0, 1.0]),
            Spot::Face(f) => {
                let (b, f) = st.face(f)?;
                let s = &st.bodies[b].solid;
                match s.faces[f as usize].surf {
                    Surf::Sphere { c, .. } => Frame::on(c, [0.0, 0.0, 1.0]),
                    x => match x.axis() {
                        // Auf der Achse, mittig zur Fläche.
                        Some((o, a)) => {
                            let h = s.tris.iter().zip(&s.of).filter(|t| *t.1 == f).flat_map(|t| t.0).map(|v| dot(sub(s.verts[*v as usize], o), a)).fold([f64::INFINITY, f64::NEG_INFINITY], |r, h| [r[0].min(h), r[1].max(h)]);
                            Frame::on(mad(o, a, (h[0] + h[1]) / 2.0), a)
                        }
                        None => {
                            let (p, n) = s.face_point(f).ok_or(Error::NoFace)?;
                            // Bei gelochten Flächen zählt der Schwerpunkt, nicht der nächste Punkt darauf.
                            let c = flat_center(s, f).filter(|_| matches!(x, Surf::Plane { .. })).unwrap_or(p);
                            Frame::on(c, n)
                        }
                    },
                }
            }
            Spot::Edge(e) => {
                let (b, e) = st.edge(e)?;
                let s = &st.bodies[b].solid;
                let e = &s.edges()[e];
                let p = s.edge_pts(e);
                match circle_of(&p, e.closed) {
                    Some((c, n, _)) => Frame::on(c, n),
                    None => Frame::on(lerp(p[0], p[p.len() - 1], 0.5), sub(p[p.len() - 1], p[0])),
                }
            }
        })
    }
    /// Zeigt die Achse von einer ebenen Fläche weg nach außen?
    pub fn flat(&self, st: &State) -> bool {
        matches!(self, Spot::Face(f) if st.face(f).is_ok_and(|(b, f)| matches!(st.bodies[b].solid.faces[f as usize].surf, Surf::Plane { .. })))
    }
    /// Körper, an dem die Stelle liegt.
    pub fn body(&self) -> Option<BodyId> {
        match self {
            Spot::Face(f) => Some(f.body),
            Spot::Edge(e) => Some(e.body),
            Spot::Point(PointRef::Corner { body, .. }) => Some(*body),
            _ => None,
        }
    }
}
fn flat_center(s: &Solid, f: u32) -> Option<V3> {
    let (mut c, mut a) = ([0.0; 3], 0.0);
    for i in (0..s.tris.len()).filter(|i| s.of[*i] == f) {
        let [p, q, r] = s.tri(i);
        let w = len(cross(sub(q, p), sub(r, p)));
        c = mad(c, add(add(p, q), r), w / 3.0);
        a += w;
    }
    (a > 0.0).then(|| mul(c, 1.0 / a))
}

fn zero3() -> [Num; 3] {
    [0.0.into(), 0.0.into(), 0.0.into()]
}
fn zero() -> Num {
    0.0.into()
}
fn is_zero3(v: &[Num; 3]) -> bool {
    *v == zero3()
}
fn no(b: &bool) -> bool {
    !b
}

/// Bauteil: Körper, die sich zusammen bewegen.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Comp {
    pub id: u32,
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bodies: Vec<BodyId>,
    /// Kopie dieses Bauteils; sie folgt jeder Änderung daran.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub of: Option<u32>,
    /// Steht fest, alles andere bewegt sich dagegen.
    #[serde(default, skip_serializing_if = "no")]
    pub fixed: bool,
    #[serde(default, skip_serializing_if = "no")]
    pub hidden: bool,
    /// Eigener Ursprung in der Lage, in der gezeichnet wurde.
    #[serde(default)]
    pub origin: Spot,
    /// Verschiebung und Drehung (Grad um x, y, z) um den eigenen Ursprung.
    #[serde(default = "zero3", skip_serializing_if = "is_zero3")]
    pub shift: [Num; 3],
    #[serde(default = "zero3", skip_serializing_if = "is_zero3")]
    pub turn: [Num; 3],
}
impl Comp {
    pub fn new(id: u32, name: String, bodies: Vec<BodyId>) -> Comp {
        Comp { id, name, bodies, of: None, fixed: false, hidden: false, origin: Spot::default(), shift: zero3(), turn: zero3() }
    }
    fn place(&self, st: &State, v: &Vars) -> Result<Map, Error> {
        let f = self.origin.frame(st)?;
        let get = |n: &[Num; 3]| -> Result<V3, Error> { Ok([n[0].get(v)?, n[1].get(v)?, n[2].get(v)?]) };
        let (s, t) = (get(&self.shift)?, get(&self.turn)?);
        let mut m = Map::ONE;
        for (k, a) in t.iter().enumerate().filter(|t| *t.1 != 0.0) {
            m = m.then(&Map::turn(f.o, std::array::from_fn(|i| f64::from(u8::from(i == k))), a.to_radians()));
        }
        Ok(m.then(&Map::shift(s)))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Way {
    Rigid,
    #[default]
    Turn,
    Slide,
    Cylinder,
    Ball,
}
impl Way {
    pub const ALL: [Way; 5] = [Way::Rigid, Way::Turn, Way::Slide, Way::Cylinder, Way::Ball];
    pub fn name(self, de: bool) -> &'static str {
        let (d, e) = match self {
            Way::Rigid => ("Starr", "Rigid"),
            Way::Turn => ("Drehgelenk", "Revolute"),
            Way::Slide => ("Schubgelenk", "Slider"),
            Way::Cylinder => ("Zylindergelenk", "Cylindrical"),
            Way::Ball => ("Kugelgelenk", "Ball"),
        };
        if de { d } else { e }
    }
    /// Für jede freie Bewegung: Ist es ein Winkel?
    pub fn free(self) -> &'static [bool] {
        match self {
            Way::Rigid => &[],
            Way::Turn => &[true],
            Way::Slide => &[false],
            Way::Cylinder => &[true, false],
            Way::Ball => &[true, true, true],
        }
    }
    fn motion(self, v: &[f64; 3]) -> Map {
        let z = |a: f64| Map::turn([0.0; 3], [0.0, 0.0, 1.0], a.to_radians());
        let up = |h: f64| Map::shift([0.0, 0.0, h]);
        match self {
            Way::Rigid => Map::ONE,
            Way::Turn => z(v[0]),
            Way::Slide => up(v[0]),
            Way::Cylinder => z(v[0]).then(&up(v[1])),
            Way::Ball => Map::turn([0.0; 3], [1.0, 0.0, 0.0], v[2].to_radians()).then(&Map::turn([0.0; 3], [0.0, 1.0, 0.0], v[1].to_radians())).then(&z(v[0])),
        }
    }
    /// Umkehrung von `motion`: Stellung zu einer gegebenen Lage.
    fn read(self, m: &Map) -> [f64; 3] {
        let a = m.c[0][1].atan2(m.c[0][0]).to_degrees();
        match self {
            Way::Rigid => [0.0; 3],
            Way::Turn => [a, 0.0, 0.0],
            Way::Slide => [m.t[2], 0.0, 0.0],
            Way::Cylinder => [a, m.t[2], 0.0],
            Way::Ball => [a, (-m.c[0][2]).clamp(-1.0, 1.0).asin().to_degrees(), m.c[1][2].atan2(m.c[2][2]).to_degrees()],
        }
    }
    /// Abweichung einer Lage von dem, was das Gelenk zulässt. `l` rechnet Winkel in Strecken um.
    fn miss(self, m: &Map, l: f64, out: &mut Vec<f64>) {
        let t = m.t;
        let tilt = [m.c[2][0] * l, m.c[2][1] * l];
        let spin = [(m.c[1][2] - m.c[2][1]) / 2.0 * l, (m.c[2][0] - m.c[0][2]) / 2.0 * l, (m.c[0][1] - m.c[1][0]) / 2.0 * l];
        match self {
            Way::Rigid => out.extend(t.iter().chain(&spin)),
            Way::Turn => out.extend(t.iter().chain(&tilt)),
            Way::Slide => out.extend(t[..2].iter().chain(&spin)),
            Way::Cylinder => out.extend(t[..2].iter().chain(&tilt)),
            Way::Ball => out.extend(t),
        }
    }
}

/// Folgt einem anderen Gelenk, etwa bei Zahnrädern: Grad oder Millimeter je Grad oder Millimeter dort.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Follow {
    pub joint: u32,
    pub ratio: Num,
}
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Joint {
    pub id: u32,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub way: Way,
    /// Die beiden Bauteile und ihre Stellen.
    pub a: u32,
    pub b: u32,
    #[serde(default)]
    pub at: Spot,
    #[serde(default)]
    pub to: Spot,
    /// Achse des zweiten Bauteils umdrehen.
    #[serde(default, skip_serializing_if = "no")]
    pub flip: bool,
    /// Feste Drehung und Abstand in der Nullstellung.
    #[serde(default = "zero")]
    pub turn: Num,
    #[serde(default = "zero")]
    pub gap: Num,
    /// Stellung; eine Formel mit Parametern treibt das Gelenk an.
    #[serde(default = "zero3")]
    pub value: [Num; 3],
    #[serde(default)]
    pub min: [Option<Num>; 3],
    #[serde(default)]
    pub max: [Option<Num>; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow: Option<Follow>,
    #[serde(default, skip_serializing_if = "no")]
    pub off: bool,
}
impl Joint {
    pub fn new(id: u32, way: Way, a: u32, b: u32, at: Spot, to: Spot) -> Joint {
        Joint { id, name: String::new(), way, a, b, at, to, flip: false, turn: zero(), gap: zero(), value: zero3(), min: Default::default(), max: Default::default(), follow: None, off: false }
    }
    /// Richtet die Achsen so aus, wie es am wenigsten überrascht: Flächen aufeinander, sonst ohne unnötiges Umdrehen.
    pub fn settle(&mut self, st: &State) -> Result<(), Error> {
        let (f, g) = (self.at.frame(st)?, self.to.frame(st)?);
        self.flip = if self.at.flat(st) && self.to.flat(st) { true } else { dot(f.n(), g.n()) < 0.0 };
        Ok(())
    }
    fn limit(&self, i: usize, x: f64, v: &Vars) -> Result<f64, Error> {
        let get = |n: &Option<Num>| n.as_ref().map(|n| n.get(v)).transpose();
        let (lo, hi) = (get(&self.min[i])?, get(&self.max[i])?);
        Ok(x.min(hi.unwrap_or(f64::INFINITY)).max(lo.unwrap_or(f64::NEG_INFINITY)))
    }
    /// Grenzen einer Bewegung, soweit es welche gibt.
    pub fn range(&self, i: usize, v: &Vars) -> [Option<f64>; 2] {
        [&self.min[i], &self.max[i]].map(|n| n.as_ref().and_then(|n| n.get(v).ok()))
    }
    /// Lässt sich die Stellung von Hand ändern?
    pub fn free(&self) -> bool {
        !self.off && self.follow.is_none() && !self.way.free().is_empty() && self.value[..self.way.free().len()].iter().all(|n| n.plain().is_some())
    }
}

/// Stellung eines Gelenks zu einer Zeit.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Key {
    pub joint: u32,
    pub t: f64,
    pub v: [f64; 3],
}
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Study {
    /// Dauer in Sekunden.
    pub len: f64,
    pub keys: Vec<Key>,
    /// Weich anfahren und abbremsen.
    pub soft: bool,
    /// Hin und zurück.
    pub swing: bool,
    /// An Kontakten anhalten.
    pub stop: bool,
}
impl Default for Study {
    fn default() -> Self {
        Study { len: 4.0, keys: vec![], soft: true, swing: false, stop: false }
    }
}
impl Study {
    /// Gesamte Dauer einer Runde.
    pub fn round(&self) -> f64 {
        self.len.max(0.1) * if self.swing { 2.0 } else { 1.0 }
    }
    /// Stellungen zu einer Zeit; Gelenke ohne Marken fehlen.
    pub fn at(&self, t: f64) -> Values {
        let l = self.len.max(0.1);
        let t = if self.swing && t > l { (2.0 * l - t).max(0.0) } else { t.min(l) };
        let mut by: BTreeMap<u32, Vec<&Key>> = BTreeMap::new();
        self.keys.iter().for_each(|k| by.entry(k.joint).or_default().push(k));
        by.into_iter()
            .map(|(j, mut k)| {
                k.sort_by(|a, b| a.t.total_cmp(&b.t));
                let i = k.partition_point(|k| k.t <= t);
                let v = match (i.checked_sub(1).map(|i| k[i]), k.get(i)) {
                    (Some(a), Some(b)) => {
                        let mut u = (t - a.t) / (b.t - a.t).max(1e-9);
                        if self.soft {
                            u = u * u * (3.0 - 2.0 * u);
                        }
                        std::array::from_fn(|i| a.v[i] + (b.v[i] - a.v[i]) * u)
                    }
                    (Some(a), None) => a.v,
                    (None, Some(b)) => b.v,
                    _ => [0.0; 3],
                };
                (j, v)
            })
            .collect()
    }
    /// Setzt oder ersetzt eine Marke.
    pub fn set(&mut self, joint: u32, t: f64, v: [f64; 3]) {
        self.keys.retain(|k| k.joint != joint || (k.t - t).abs() > 1e-3);
        self.keys.push(Key { joint, t, v });
        self.keys.sort_by(|a, b| (a.joint, a.t).partial_cmp(&(b.joint, b.t)).unwrap_or(std::cmp::Ordering::Equal));
    }
}

/// Richtung der Explosionsansicht: von der Mitte weg oder entlang einer Achse.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Apart {
    #[default]
    Center,
    X,
    Y,
    Z,
}
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Asm {
    pub comps: Vec<Comp>,
    pub joints: Vec<Joint>,
    /// Paare, die sich nicht durchdringen dürfen; leer sind es alle.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub contacts: Vec<[u32; 2]>,
    pub study: Study,
    pub apart: Apart,
}
impl Asm {
    pub fn comp(&self, id: u32) -> Option<&Comp> {
        self.comps.iter().find(|c| c.id == id)
    }
    pub fn comp_mut(&mut self, id: u32) -> Option<&mut Comp> {
        self.comps.iter_mut().find(|c| c.id == id)
    }
    pub fn joint(&self, id: u32) -> Option<&Joint> {
        self.joints.iter().find(|j| j.id == id)
    }
    pub fn joint_mut(&mut self, id: u32) -> Option<&mut Joint> {
        self.joints.iter_mut().find(|j| j.id == id)
    }
    /// Das Bauteil, von dem eine Kopie ihre Körper hat.
    pub fn root(&self, id: u32) -> Option<&Comp> {
        let mut c = self.comp(id)?;
        for _ in 0..self.comps.len() {
            match c.of {
                Some(o) => c = self.comp(o)?,
                None => return Some(c),
            }
        }
        None
    }
    /// Körper eines Bauteils, so wie sie in der Ansicht heißen.
    pub fn members(&self, id: u32) -> Vec<BodyId> {
        let (Some(c), Some(r)) = (self.comp(id), self.root(id)) else { return vec![] };
        if c.of.is_none() { r.bodies.clone() } else { (0..r.bodies.len() as u32).map(|i| BodyId(COPY | id, i)).collect() }
    }
    /// Bauteil, zu dem ein Körper gehört.
    pub fn owner(&self, b: BodyId) -> Option<u32> {
        if b.0 & COPY != 0 {
            return self.comp(b.0 & !COPY).map(|c| c.id);
        }
        self.comps.iter().find(|c| c.of.is_none() && c.bodies.contains(&b)).map(|c| c.id)
    }
    /// Der Körper aus den Schritten, der hinter einem Körper der Ansicht steht.
    pub fn source(&self, b: BodyId) -> BodyId {
        if b.0 & COPY == 0 {
            return b;
        }
        self.root(b.0 & !COPY).and_then(|r| r.bodies.get(b.1 as usize)).copied().unwrap_or(b)
    }
    /// Entfernt ein Bauteil mit seinen Kopien und Gelenken; die Körper bleiben.
    pub fn remove(&mut self, id: u32) {
        let mut gone = vec![id];
        while let Some(c) = self.comps.iter().find(|c| !gone.contains(&c.id) && c.of.is_some_and(|o| gone.contains(&o))) {
            gone.push(c.id);
        }
        self.comps.retain(|c| !gone.contains(&c.id));
        self.contacts.retain(|c| !gone.contains(&c[0]) && !gone.contains(&c[1]));
        let j: Vec<u32> = self.joints.iter().filter(|j| gone.contains(&j.a) || gone.contains(&j.b)).map(|j| j.id).collect();
        j.into_iter().for_each(|j| self.remove_joint(j));
    }
    pub fn remove_joint(&mut self, id: u32) {
        self.joints.retain(|j| j.id != id);
        self.study.keys.retain(|k| k.joint != id);
        self.joints.iter_mut().filter(|j| j.follow.as_ref().is_some_and(|f| f.joint == id)).for_each(|j| j.follow = None);
    }
}

/// Stellungen nach Gelenk.
pub type Values = BTreeMap<u32, [f64; 3]>;
/// Lage aller Bauteile.
#[derive(Clone, Default, Debug)]
pub struct Pose {
    pub maps: BTreeMap<u32, Map>,
    pub values: Values,
    /// Gelenke und Bauteile, die sich nicht erfüllen ließen.
    pub errors: BTreeMap<u32, Error>,
}

struct Arm<'a> {
    j: &'a Joint,
    a: Map,
    b: Map,
    base: Map,
}
impl Arm<'_> {
    fn to_b(&self, v: &[f64; 3], pa: &Map) -> Map {
        self.b.back().then(&self.j.way.motion(v)).then(&self.base).then(&self.a).then(pa)
    }
    fn to_a(&self, v: &[f64; 3], pb: &Map) -> Map {
        self.a.back().then(&self.base.back()).then(&self.j.way.motion(v).back()).then(&self.b).then(pb)
    }
    /// Lage des zweiten Bauteils, gemessen im Gelenk.
    fn seen(&self, pa: &Map, pb: &Map) -> Map {
        self.b.then(pb).then(&pa.back()).then(&self.a.back()).then(&self.base.back())
    }
}
fn map_of(f: &Frame) -> Map {
    Map { c: [f.x, f.y, f.n()], t: f.o }
}
/// Dreht die Achsen von `f` auf kürzestem Weg, bis z in Richtung `n` zeigt.
fn swung(f: &Frame, n: V3) -> (V3, V3) {
    let z = f.n();
    let axis = cross(z, n);
    if len(axis) < 1e-9 {
        return if dot(z, n) > 0.0 { (f.x, f.y) } else { (f.x, mul(f.y, -1.0)) };
    }
    let a = len(axis).atan2(dot(z, n));
    (spin(f.x, unit(axis), a), spin(f.y, unit(axis), a))
}

/// Baum der Bauteile: Gelenke mit ihren Lagen in der Nullstellung.
#[derive(Default)]
pub struct Chain {
    /// Bauteile, an denen alles andere hängt, mit ihrer Lage.
    pub roots: Vec<(u32, Map)>,
    pub links: Vec<Hinge>,
    /// Gelenke, die eine Schleife schließen.
    pub loops: Vec<u32>,
}
pub struct Hinge {
    pub joint: u32,
    pub parent: u32,
    pub child: u32,
    /// Vom Gelenk zum oberen Bauteil und vom unteren Bauteil zum Gelenk.
    pub at: Map,
    pub own: Map,
    /// Das Gelenk zählt vom unteren Bauteil aus, die Achse zeigt also umgekehrt.
    pub back: bool,
}
pub fn chain(m: &Model, st: &State, vars: &Vars) -> Chain {
    work(m, st, vars, &Values::new(), None).1
}
/// Legt alle Bauteile nach ihren Gelenken. `set` übersteuert Stellungen, `lead` ist das Gelenk, das in einer Schleife führt.
pub fn solve(m: &Model, st: &State, vars: &Vars, set: &Values, lead: Option<u32>) -> Pose {
    work(m, st, vars, set, lead).0
}
fn work(m: &Model, st: &State, vars: &Vars, set: &Values, lead: Option<u32>) -> (Pose, Chain) {
    let asm = &m.asm;
    let mut out = Pose::default();
    let mut arms: Vec<Arm> = vec![];
    for j in asm.joints.iter().filter(|j| !j.off && j.a != j.b && asm.root(j.a).is_some() && asm.root(j.b).is_some()) {
        let make = || -> Result<Arm, Error> {
            let (f, mut g) = (j.at.frame(st)?, j.to.frame(st)?);
            if !matches!(j.to, Spot::Free(_)) {
                // In der Nullstellung verdreht sich das zweite Bauteil so wenig wie möglich.
                let (x, y) = swung(&f, mul(g.n(), if j.flip { -1.0 } else { 1.0 }));
                g = Frame { o: g.o, x, y };
            }
            let base = Map::turn([0.0; 3], [0.0, 0.0, 1.0], j.turn.get(vars)?.to_radians()).then(&Map::shift([0.0, 0.0, j.gap.get(vars)?]));
            Ok(Arm { j, a: map_of(&f), b: map_of(&g), base })
        };
        match make() {
            Ok(a) => arms.push(a),
            Err(e) => _ = out.errors.insert(j.id, e),
        }
    }
    // Stellungen: erst die eigenen, dann was anderen folgt.
    let mut vals = Values::new();
    for a in &arms {
        let mut v = [0.0; 3];
        for (i, x) in v.iter_mut().enumerate().take(a.j.way.free().len()) {
            match a.j.value[i].get(vars) {
                Ok(n) => *x = n,
                Err(e) => _ = out.errors.insert(a.j.id, e),
            }
        }
        vals.insert(a.j.id, set.get(&a.j.id).copied().filter(|_| a.j.follow.is_none()).unwrap_or(v));
    }
    let own = vals.clone();
    let fit = |vals: &mut Values| {
        for _ in 0..arms.len().min(8) {
            for a in &arms {
                let mut v = vals[&a.j.id];
                if let Some(f) = &a.j.follow {
                    v[0] = own[&a.j.id][0] + f.ratio.get(vars).unwrap_or(1.0) * vals.get(&f.joint).map_or(0.0, |v| v[0]);
                }
                for (i, x) in v.iter_mut().enumerate().take(a.j.way.free().len()) {
                    *x = a.j.limit(i, *x, vars).unwrap_or(*x);
                }
                vals.insert(a.j.id, v);
            }
            if arms.iter().all(|a| a.j.follow.is_none()) {
                break;
            }
        }
    };
    fit(&mut vals);
    let mut rest: BTreeMap<u32, Map> = BTreeMap::new();
    for c in &asm.comps {
        let p = c.place(st, vars).unwrap_or_else(|e| {
            out.errors.insert(c.id, e);
            Map::ONE
        });
        rest.insert(c.id, p);
    }
    // Reihenfolge vom festen Bauteil aus; was dabei übrig bleibt, schließt eine Schleife.
    let mut seen: BTreeMap<u32, ()> = BTreeMap::new();
    let mut tree: Vec<(usize, bool)> = vec![];
    let mut used = vec![false; arms.len()];
    let roots: Vec<u32> = asm.comps.iter().filter(|c| c.fixed).chain(asm.comps.iter().filter(|c| !c.fixed)).map(|c| c.id).collect();
    let mut start = vec![];
    let grow = |seen: &mut BTreeMap<u32, ()>, used: &mut Vec<bool>, tree: &mut Vec<(usize, bool)>| {
        while let Some((i, fwd)) = arms.iter().enumerate().filter(|(i, _)| !used[*i]).find_map(|(i, a)| match (seen.contains_key(&a.j.a), seen.contains_key(&a.j.b)) {
            (true, false) => Some((i, true)),
            (false, true) => Some((i, false)),
            _ => None,
        }) {
            used[i] = true;
            seen.insert(if fwd { arms[i].j.b } else { arms[i].j.a }, ());
            tree.push((i, fwd));
        }
    };
    // Feste Bauteile zuerst alle, damit keines davon an einem Gelenk hängt.
    for c in asm.comps.iter().filter(|c| c.fixed) {
        seen.insert(c.id, ());
        start.push(c.id);
    }
    grow(&mut seen, &mut used, &mut tree);
    for r in roots {
        if seen.insert(r, ()).is_none() {
            start.push(r);
            grow(&mut seen, &mut used, &mut tree);
        }
    }
    let loops: Vec<usize> = (0..arms.len()).filter(|i| !used[*i]).collect();
    let forward = |vals: &Values| {
        let mut maps: BTreeMap<u32, Map> = start.iter().map(|c| (*c, rest[c])).collect();
        for (i, fwd) in &tree {
            let a = &arms[*i];
            let v = &vals[&a.j.id];
            if *fwd {
                let p = a.to_b(v, &maps[&a.j.a]);
                maps.insert(a.j.b, p);
            } else {
                let p = a.to_a(v, &maps[&a.j.b]);
                maps.insert(a.j.a, p);
            }
        }
        maps
    };
    if !loops.is_empty() {
        close(&arms, &tree, &loops, lead, len(st.bounds().size()).max(1.0) / 4.0, &mut vals, &fit, &forward, &mut out.errors);
    }
    out.maps = forward(&vals);
    // Gelenke, die eine Schleife schließen, zeigen die Stellung, die sich ergibt.
    for i in &loops {
        let a = &arms[*i];
        vals.insert(a.j.id, a.j.way.read(&a.seen(&out.maps[&a.j.a], &out.maps[&a.j.b])));
    }
    out.values = vals;
    let links = tree
        .iter()
        .map(|(i, fwd)| {
            let a = &arms[*i];
            let near = a.base.then(&a.a);
            let (joint, back) = (a.j.id, !fwd);
            if *fwd { Hinge { joint, parent: a.j.a, child: a.j.b, at: near, own: a.b.back(), back } } else { Hinge { joint, parent: a.j.b, child: a.j.a, at: a.b, own: near.back(), back } }
        })
        .collect();
    let chain = Chain { roots: start.iter().map(|c| (*c, rest[c])).collect(), links, loops: loops.iter().map(|i| arms[*i].j.id).collect() };
    (out, chain)
}
/// Stellt freie Gelenke so nach, dass sich Schleifen schließen: gedämpfte kleinste Quadrate.
#[allow(clippy::too_many_arguments)]
fn close(arms: &[Arm], tree: &[(usize, bool)], loops: &[usize], lead: Option<u32>, l: f64, vals: &mut Values, fit: &dyn Fn(&mut Values), forward: &dyn Fn(&Values) -> BTreeMap<u32, Map>, errors: &mut BTreeMap<u32, Error>) {
    let vary: Vec<(u32, usize, f64)> = tree
        .iter()
        .map(|t| arms[t.0].j)
        .filter(|j| Some(j.id) != lead && j.free())
        .flat_map(|j| j.way.free().iter().enumerate().map(move |(i, turn)| (j.id, i, if *turn { 57.295_779_513 / l } else { 1.0 })))
        .collect();
    let want = vals.clone();
    let miss = |vals: &Values| {
        let maps = forward(vals);
        let mut r = vec![];
        for i in loops {
            let a = &arms[*i];
            let s = a.seen(&maps[&a.j.a], &maps[&a.j.b]);
            a.j.way.miss(&s, l, &mut r);
            // Ein führendes oder angetriebenes Gelenk behält auch in der Schleife seine Stellung.
            if Some(a.j.id) == lead || !a.j.free() {
                let v = a.j.way.read(&s);
                for (k, turn) in a.j.way.free().iter().enumerate() {
                    let d = want[&a.j.id][k] - v[k];
                    r.push(if *turn { ((d + 180.0).rem_euclid(360.0) - 180.0).to_radians() * l } else { d });
                }
            }
        }
        r
    };
    let sum = |r: &[f64]| r.iter().map(|x| x * x).sum::<f64>();
    let mut r = miss(vals);
    let mut damp = 1e-4;
    let n = vary.len();
    for _ in 0..80 {
        if sum(&r) < 1e-14 || n == 0 {
            break;
        }
        let cols: Vec<Vec<f64>> = vary
            .iter()
            .map(|(j, i, k)| {
                let h = 1e-5 * l.max(1.0);
                let mut v = vals.clone();
                v.entry(*j).and_modify(|v| v[*i] += h * k);
                fit(&mut v);
                miss(&v).iter().zip(&r).map(|(a, b)| (a - b) / h).collect()
            })
            .collect();
        let mut better = false;
        for _ in 0..8 {
            let mut a: Vec<Vec<f64>> = (0..n).map(|i| (0..n).map(|j| cols[i].iter().zip(&cols[j]).map(|(x, y)| x * y).sum::<f64>() + if i == j { damp } else { 0.0 }).chain([-cols[i].iter().zip(&r).map(|(x, y)| x * y).sum::<f64>()]).collect()).collect();
            let Some(d) = gauss(&mut a) else {
                damp *= 10.0;
                continue;
            };
            let mut v = vals.clone();
            for ((j, i, k), d) in vary.iter().zip(&d) {
                v.entry(*j).and_modify(|v| v[*i] += (d * k).clamp(-40.0, 40.0));
            }
            fit(&mut v);
            let q = miss(&v);
            if sum(&q) < sum(&r) {
                (*vals, r, better) = (v, q, true);
                damp = (damp * 0.1).max(1e-10);
                break;
            }
            damp *= 10.0;
        }
        if !better {
            break;
        }
    }
    if sum(&r).sqrt() > 1e-3 * l.max(1.0) {
        loops.iter().for_each(|i| _ = errors.insert(arms[*i].j.id, Error::OpenLoop));
    }
}
fn gauss(a: &mut [Vec<f64>]) -> Option<Vec<f64>> {
    let n = a.len();
    for i in 0..n {
        let p = (i..n).max_by(|x, y| a[*x][i].abs().total_cmp(&a[*y][i].abs()))?;
        a.swap(i, p);
        if a[i][i].abs() < 1e-14 {
            return None;
        }
        for j in i + 1..n {
            let k = a[j][i] / a[i][i];
            for c in i..=n {
                let v = a[i][c];
                a[j][c] -= k * v;
            }
        }
    }
    let mut x = vec![0.0; n];
    for i in (0..n).rev() {
        x[i] = (a[i][n] - (i + 1..n).map(|j| a[i][j] * x[j]).sum::<f64>()) / a[i][i];
    }
    Some(x)
}

/// Herkunft, Lage und bewegter Körper.
type Kept = (Arc<Solid>, Map, Arc<Solid>);
/// Stellt Körper an ihren Platz und merkt sich, was sich seit dem letzten Mal nicht bewegt hat.
#[derive(Default)]
pub struct Stage(HashMap<BodyId, Kept>);
impl Stage {
    pub fn place(&mut self, m: &Model, st: &Arc<State>, maps: &BTreeMap<u32, Map>) -> Arc<State> {
        if m.asm.comps.is_empty() {
            return st.clone();
        }
        let mut list: Vec<(BodyId, &Arc<Solid>, Map)> = st.bodies.iter().map(|b| (b.id, &b.solid, m.asm.owner(b.id).and_then(|c| maps.get(&c)).copied().unwrap_or(Map::ONE))).collect();
        for c in m.asm.comps.iter().filter(|c| c.of.is_some()) {
            let Some(r) = m.asm.root(c.id) else { continue };
            let map = maps.get(&c.id).copied().unwrap_or(Map::ONE);
            list.extend(r.bodies.iter().enumerate().filter_map(|(i, b)| Some((BodyId(COPY | c.id, i as u32), &st.body(*b).ok()?.solid, map))));
        }
        self.arrange(st, list)
    }
    /// Verschiebt einzelne Körper, etwa für die Explosionsansicht.
    pub fn shift(&mut self, st: &Arc<State>, by: &BTreeMap<BodyId, V3>) -> Arc<State> {
        let list = st.bodies.iter().map(|b| (b.id, &b.solid, Map::shift(by.get(&b.id).copied().unwrap_or_default()))).collect();
        self.arrange(st, list)
    }
    fn arrange(&mut self, st: &State, list: Vec<(BodyId, &Arc<Solid>, Map)>) -> Arc<State> {
        let mut out = st.clone();
        out.bodies = list
            .into_iter()
            .map(|(id, s, map)| {
                let solid = if map == Map::ONE {
                    s.clone()
                } else {
                    match self.0.get(&id) {
                        Some((a, m, b)) if Arc::ptr_eq(a, s) && *m == map => b.clone(),
                        _ => {
                            let b = Arc::new(s.moved(&map));
                            self.0.insert(id, (s.clone(), map, b.clone()));
                            b
                        }
                    }
                };
                Body { id, solid }
            })
            .collect();
        Arc::new(out)
    }
}

/// Gemeinsames Volumen je Paar von Bauteilen, die sich nicht durchdringen dürfen.
pub fn clashes(m: &Model, placed: &State) -> Vec<([u32; 2], f64)> {
    let ids: Vec<u32> = m.asm.comps.iter().filter(|c| !c.hidden).map(|c| c.id).collect();
    let pairs: Vec<[u32; 2]> = if m.asm.contacts.is_empty() { (0..ids.len()).flat_map(|i| ids[i + 1..].iter().map(|j| [ids[i], *j]).collect::<Vec<_>>()).collect() } else { m.asm.contacts.clone() };
    pairs
        .into_iter()
        .filter_map(|p| {
            let [a, b] = p.map(|c| m.asm.members(c));
            let v: f64 = a.iter().flat_map(|x| b.iter().map(move |y| (x, y))).filter_map(|(x, y)| Some(overlap(&placed.body(*x).ok()?.solid, &placed.body(*y).ok()?.solid))).sum();
            (v > 1e-6).then_some((p, v))
        })
        .collect()
}

/// Durchgerechnete Bewegungsstudie.
#[derive(Clone, Default, Debug)]
pub struct Run {
    pub fps: f64,
    pub frames: Vec<Values>,
    /// Wann sich welche Bauteile zum ersten Mal berühren.
    pub hits: Vec<(f64, [u32; 2])>,
}
impl Run {
    pub fn at(&self, t: f64) -> Option<&Values> {
        self.frames.get(((t * self.fps).round() as usize).min(self.frames.len().saturating_sub(1)))
    }
}
/// Rechnet die Studie Bild für Bild. Mit Kontakten bleibt ein Gelenk stehen, sobald sein Bauteil anstößt.
pub fn run(m: &Model, st: &Arc<State>, vars: &Vars, fps: f64, go: &dyn Fn(f32) -> bool) -> Run {
    let study = &m.asm.study;
    let n = (study.round() * fps).round().max(1.0) as usize;
    let mut out = Run { fps, ..Default::default() };
    let mut stage = Stage::default();
    let mut tight = |v: &Values| clashes(m, &stage.place(m, st, &solve(m, st, vars, v, None).maps));
    let watch = study.stop;
    let mut cur = study.at(0.0);
    // Was schon zu Beginn ineinander steckt, etwa ein Stift in seiner Bohrung, zählt nicht.
    let base: BTreeMap<[u32; 2], f64> = if watch { tight(&cur).into_iter().collect() } else { BTreeMap::new() };
    let least = st.bodies.iter().map(|b| b.solid.mass().volume).fold(f64::INFINITY, f64::min);
    let slack = 0.01 + if least.is_finite() { least * 2e-4 } else { 0.0 };
    let mut bad = |v: &Values| -> Option<[u32; 2]> { tight(v).into_iter().find(|(p, x)| *x > base.get(p).copied().unwrap_or(0.0) + slack).map(|x| x.0) };
    let mut touching: Option<[u32; 2]> = None;
    for i in 0..=n {
        if !go(i as f32 / n as f32) {
            break;
        }
        let t = i as f64 / fps;
        let want = study.at(t);
        if watch && i > 0 {
            // Wer angestoßen ist, darf nicht auf die andere Seite springen, sobald dort wieder Platz ist.
            let before = study.at(t - 1.0 / fps);
            let hit = bad(&want);
            match hit.or(touching) {
                None => cur = want,
                Some(pair) => {
                    if hit.is_none() {
                        touching = None;
                    }
                    if hit.is_some() && touching != Some(pair) {
                        out.hits.push((t, pair));
                        touching = Some(pair);
                    }
                    for (j, w) in &want {
                        let from = cur[j];
                        let mut next = cur.clone();
                        let far = |a: &[f64; 3], b: &[f64; 3]| (0..3).map(|i| (a[i] - b[i]).abs()).fold(0.0, f64::max);
                        let parts = (far(&from, w) / far(&before[j], w).max(1e-6)).ceil().clamp(1.0, 200.0);
                        let stop = (1..=parts as usize).map(|k| k as f64 / parts).find(|k| {
                            next.insert(*j, std::array::from_fn(|i| from[i] + (w[i] - from[i]) * k));
                            bad(&next).is_some()
                        });
                        if let Some(k) = stop {
                            touching = Some(pair);
                            let (mut lo, mut hi) = (k - 1.0 / parts, k);
                            for _ in 0..5 {
                                let k = (lo + hi) / 2.0;
                                next.insert(*j, std::array::from_fn(|i| from[i] + (w[i] - from[i]) * k));
                                if bad(&next).is_some() { hi = k } else { lo = k }
                            }
                            next.insert(*j, std::array::from_fn(|i| from[i] + (w[i] - from[i]) * lo));
                        }
                        cur = next;
                    }
                }
            }
        } else {
            cur = want;
        }
        out.frames.push(cur.clone());
    }
    out
}

/// Verschiebung jedes Körpers für die Explosionsansicht; Bauteile bleiben zusammen.
pub fn explode(m: &Model, placed: &State, amount: f64, skip: &dyn Fn(BodyId) -> bool) -> BTreeMap<BodyId, V3> {
    let mut units: Vec<(Vec<BodyId>, Bounds)> = vec![];
    let mut place: BTreeMap<u32, usize> = BTreeMap::new();
    for b in placed.bodies.iter().filter(|b| !skip(b.id)) {
        let i = match m.asm.owner(b.id) {
            Some(c) => *place.entry(c).or_insert_with(|| {
                units.push(Default::default());
                units.len() - 1
            }),
            None => {
                units.push(Default::default());
                units.len() - 1
            }
        };
        units[i].0.push(b.id);
        units[i].1.join(&b.solid.bounds());
    }
    let mut all = Bounds::default();
    units.iter().for_each(|u| all.join(&u.1));
    let mid = all.center();
    let axis = match m.asm.apart {
        Apart::Center => None,
        Apart::X => Some(0),
        Apart::Y => Some(1),
        Apart::Z => Some(2),
    };
    let mut out = BTreeMap::new();
    match axis {
        None => {
            for (ids, b) in &units {
                let d = mul(sub(b.center(), mid), amount * 1.5);
                ids.iter().for_each(|i| _ = out.insert(*i, d));
            }
        }
        Some(k) => {
            // Der Reihe nach auseinander, bis zwischen allen Teilen Luft ist.
            units.sort_by(|a, b| a.1.center()[k].total_cmp(&b.1.center()[k]).then(a.1.min[k].total_cmp(&b.1.min[k])));
            let air = units.iter().map(|u| u.1.size()[k]).sum::<f64>() / units.len().max(1) as f64 * 0.6;
            let mut top = f64::NEG_INFINITY;
            let mut shift = vec![];
            for (_, b) in &units {
                let d = if top.is_finite() { (top + air - b.min[k]).max(0.0) } else { 0.0 };
                top = b.max[k] + d;
                shift.push(d);
            }
            // Das mittlere Teil bleibt, wo es ist.
            let still = shift.get(shift.len() / 2).copied().unwrap_or(0.0);
            for ((ids, _), d) in units.iter().zip(shift) {
                let mut v = [0.0; 3];
                v[k] = (d - still) * amount;
                ids.iter().for_each(|i| _ = out.insert(*i, v));
            }
        }
    }
    out
}

/// Zeile der Stückliste.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// Bauteil, sonst ein einzelner Körper.
    pub comp: Option<u32>,
    pub bodies: Vec<BodyId>,
    pub count: usize,
    /// Volumen je Stück in mm³ und Werkstoff je Körper.
    pub volume: Vec<f64>,
    pub size: V3,
}
/// Stückliste: Kopien und gleiche Körper zählen zusammen.
pub fn list(m: &Model, st: &State, skip: &dyn Fn(BodyId) -> bool) -> Vec<Row> {
    let mut out: Vec<Row> = vec![];
    let solids = |ids: &[BodyId]| ids.iter().filter_map(|b| st.body(*b).ok()).collect::<Vec<_>>();
    let row = |comp, ids: &[BodyId], count| {
        let s = solids(ids);
        let mut b = Bounds::default();
        s.iter().for_each(|s| b.join(&s.solid.bounds()));
        Row { comp, bodies: ids.to_vec(), count, volume: s.iter().map(|s| s.solid.mass().volume).collect(), size: b.size() }
    };
    for c in m.asm.comps.iter().filter(|c| c.of.is_none() && !solids(&c.bodies).is_empty()) {
        let n = m.asm.comps.iter().filter(|x| !x.hidden && m.asm.root(x.id).is_some_and(|r| r.id == c.id)).count();
        if n > 0 {
            out.push(row(Some(c.id), &c.bodies, n));
        }
    }
    let kind = |b: BodyId| m.look(b).map_or(0, |l| l.material);
    let from = out.len();
    for b in st.bodies.iter().filter(|b| m.asm.owner(b.id).is_none() && !skip(b.id)) {
        let r = row(None, &[b.id], 1);
        // Gleiches Volumen, gleiche Oberfläche und gleicher Werkstoff: dasselbe Teil, auch gedreht.
        let same = |x: &Row| {
            let (p, q) = (st.body(x.bodies[0]).map(|b| b.solid.mass()).unwrap_or_default(), b.solid.mass());
            (p.volume - q.volume).abs() < 1e-5 * q.volume.abs().max(1.0) && (p.area - q.area).abs() < 1e-5 * q.area.max(1.0) && kind(x.bodies[0]) == kind(b.id)
        };
        match out[from..].iter_mut().find(|x| same(x)) {
            Some(x) => {
                x.count += 1;
                x.bodies.push(b.id);
            }
            None => out.push(r),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::make::Prim;
    use crate::model::{Design, Kind};
    use crate::refs::{AxisRef, PlaneRef};

    fn bar(d: &mut Design, at: [f64; 3], size: [f64; 3]) -> BodyId {
        let id = d.add("", Kind::Primitive { shape: Prim::Box, on: PlaneRef::Xy, at: at.map(Into::into), size: size.map(Into::into), turn: 0.0.into(), op: Default::default(), targets: vec![] }).unwrap();
        BodyId(id, 0)
    }
    fn comp(d: &mut Design, b: &[BodyId]) -> u32 {
        let id = d.model.id();
        d.model.asm.comps.push(Comp::new(id, String::new(), b.to_vec()));
        id
    }
    fn free(o: V3, n: V3) -> Spot {
        Spot::Free(Frame::on(o, n))
    }
    fn at(d: &Design, p: &Pose, c: u32) -> V3 {
        let placed = Stage::default().place(&d.model, &d.state(), &p.maps);
        placed.body(d.model.asm.members(c)[0]).unwrap().solid.bounds().center()
    }

    #[test]
    fn joints_move_parts() {
        let mut d = Design::default();
        let (a, b) = (bar(&mut d, [0.0; 3], [40.0, 10.0, 10.0]), bar(&mut d, [0.0, 50.0, 0.0], [40.0, 10.0, 10.0]));
        let (a, b) = (comp(&mut d, &[a]), comp(&mut d, &[b]));
        d.model.asm.comps[0].fixed = true;
        let st = d.state();
        let top = |b: BodyId, up: f64| {
            let s = &st.body(b).unwrap().solid;
            let f = (0..s.faces.len() as u32).find(|f| matches!(s.faces[*f as usize].surf, Surf::Plane { n, .. } if n[2] * up > 0.9)).unwrap();
            Spot::Face(FaceRef::to(b, s, f).unwrap())
        };
        // Unterseite des zweiten auf die Oberseite des ersten: Flächen liegen aufeinander, nichts verdreht sich.
        let mut j = Joint::new(90, Way::Turn, a, b, top(d.model.asm.comps[0].bodies[0], 1.0), top(d.model.asm.comps[1].bodies[0], -1.0));
        j.settle(&st).unwrap();
        assert!(j.flip);
        d.model.asm.joints.push(j);
        let p = solve(&d.model, &st, &d.vars, &Values::new(), None);
        assert!(dist(at(&d, &p, b), [0.0, 0.0, 15.0]) < 1e-6, "{:?}", at(&d, &p, b));
        assert!(p.errors.is_empty());
        // Drehen, mit Grenze.
        d.model.asm.joints[0].max[0] = Some(90.0.into());
        let p = solve(&d.model, &st, &d.vars, &[(90, [200.0, 0.0, 0.0])].into(), None);
        assert_eq!(p.values[&90][0], 90.0);
        let s = Stage::default().place(&d.model, &st, &p.maps);
        let q = s.body(d.model.asm.comps[1].bodies[0]).unwrap().solid.bounds().size();
        assert!((q[0] - 10.0).abs() < 1e-6 && (q[1] - 40.0).abs() < 1e-6);
        // Eine Kopie folgt dem Original und hängt an einem eigenen Gelenk.
        let c = d.model.id();
        d.model.asm.comps.push(Comp { of: Some(b), shift: [0.0.into(), 0.0.into(), 30.0.into()], ..Comp::new(c, String::new(), vec![]) });
        let p = solve(&d.model, &st, &d.vars, &Values::new(), None);
        assert!(dist(at(&d, &p, c), [0.0, 50.0, 35.0]) < 1e-6);
        assert_eq!(d.model.asm.source(BodyId(COPY | c, 0)), d.model.asm.comps[1].bodies[0]);
        assert_eq!(list(&d.model, &st, &|_| false).iter().map(|r| r.count).collect::<Vec<_>>(), [1, 2]);
        d.model.asm.remove(b);
        assert!(d.model.asm.comps.len() == 1 && d.model.asm.joints.is_empty());
    }

    #[test]
    fn every_way_reads_back_its_motion() {
        for w in Way::ALL {
            let v = [31.0, if w == Way::Cylinder { 7.0 } else { -20.0 }, 12.0];
            let v = std::array::from_fn(|i| if i < w.free().len() { v[i] } else { 0.0 });
            let r = w.read(&w.motion(&v));
            assert!((0..3).all(|i| (r[i] - v[i]).abs() < 1e-9), "{w:?} {r:?}");
            let mut miss = vec![];
            w.miss(&w.motion(&v), 1.0, &mut miss);
            assert!(miss.iter().all(|m| m.abs() < 1e-9), "{w:?}");
        }
    }

    /// Viergelenk: Kurbel 20, Koppel 60, Schwinge 40, Gestell 60.
    #[test]
    fn a_closed_chain_follows_its_crank() {
        let mut d = Design::default();
        let ids: Vec<u32> = (0..4).map(|i| { let b = bar(&mut d, [0.0, 0.0, 10.0 * i as f64], [5.0, 5.0, 2.0]); comp(&mut d, &[b]) }).collect();
        d.model.asm.comps[0].fixed = true;
        let z = [0.0, 0.0, 1.0];
        let mut add = |id, a: usize, b: usize, p: V3, q: V3| d.model.asm.joints.push(Joint::new(id, Way::Turn, ids[a], ids[b], free(p, z), free(q, z)));
        add(91, 0, 1, [0.0; 3], [0.0; 3]);
        add(92, 1, 2, [20.0, 0.0, 0.0], [0.0; 3]);
        add(93, 2, 3, [60.0, 0.0, 0.0], [40.0, 0.0, 0.0]);
        add(94, 0, 3, [60.0, 0.0, 0.0], [0.0; 3]);
        d.model.asm.joints[1].value[0] = 40.0.into();
        d.model.asm.joints[2].value[0] = 60.0.into();
        let st = d.state();
        let mut set = Values::new();
        for a in (0..=360).step_by(15) {
            set.insert(91, [a as f64, 0.0, 0.0]);
            let p = solve(&d.model, &st, &d.vars, &set, Some(91));
            assert!(p.errors.is_empty(), "{a}: {:?}", p.values);
            assert!((p.values[&91][0] - a as f64).abs() < 1e-9);
            let (x, y) = (p.maps[&ids[2]].at([60.0, 0.0, 0.0]), p.maps[&ids[3]].at([40.0, 0.0, 0.0]));
            assert!(dist(x, y) < 1e-3, "{a}: {x:?} {y:?}");
            set = p.values;
        }
    }

    #[test]
    fn a_study_stops_at_contacts_and_gears_follow() {
        let mut d = Design::default();
        let (a, b) = (bar(&mut d, [0.0; 3], [10.0; 3]), bar(&mut d, [40.0, 0.0, 0.0], [10.0; 3]));
        let (a, b) = (comp(&mut d, &[a]), comp(&mut d, &[b]));
        d.model.asm.comps[0].fixed = true;
        let x = [1.0, 0.0, 0.0];
        d.model.asm.joints.push(Joint::new(95, Way::Slide, a, b, free([0.0; 3], x), free([0.0; 3], x)));
        d.model.asm.study = Study { len: 2.0, soft: false, stop: true, ..Default::default() };
        d.model.asm.study.set(95, 0.0, [0.0; 3]);
        d.model.asm.study.set(95, 2.0, [-60.0, 0.0, 0.0]);
        let r = run(&d.model, &d.state(), &d.vars, 10.0, &|_| true);
        let end = r.frames.last().unwrap()[&95][0];
        assert!((end + 30.0).abs() < 0.3, "{end}");
        assert!(r.hits.len() == 1 && r.hits[0].1 == [a, b] && (r.hits[0].0 - 1.0).abs() < 0.21, "{:?}", r.hits);
        // Ohne Kontakte fährt es durch.
        d.model.asm.study.stop = false;
        assert_eq!(run(&d.model, &d.state(), &d.vars, 10.0, &|_| true).frames.last().unwrap()[&95][0], -60.0);
        let c = bar(&mut d, [0.0, 60.0, 0.0], [10.0; 3]);
        let c = comp(&mut d, &[c]);
        let mut j = Joint::new(96, Way::Turn, a, c, free([0.0, 60.0, 0.0], [0.0, 0.0, 1.0]), free([0.0, 60.0, 0.0], [0.0, 0.0, 1.0]));
        j.follow = Some(Follow { joint: 95, ratio: "-2".into() });
        d.model.asm.joints.push(j);
        assert_eq!(solve(&d.model, &d.state(), &d.vars, &[(95, [5.0, 0.0, 0.0])].into(), None).values[&96][0], -10.0);
    }

    #[test]
    fn parts_spread_out() {
        let mut d = Design::default();
        for h in [0.0, 10.0, 20.0] {
            bar(&mut d, [0.0, 0.0, h], [10.0; 3]);
        }
        d.model.asm.apart = Apart::Z;
        let st = d.state();
        let by = explode(&d.model, &st, 1.0, &|_| false);
        let v: Vec<f64> = st.bodies.iter().map(|b| by[&b.id][2]).collect();
        assert_eq!(v, [-6.0, 0.0, 6.0]);
        assert_eq!(list(&d.model, &st, &|_| false)[0].count, 3);
        _ = AxisRef::Z;
    }
}
