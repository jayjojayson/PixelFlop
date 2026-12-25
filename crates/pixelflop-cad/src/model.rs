//! Das Modell: Parameter und eine Folge von Schritten, aus denen die Körper jederzeit neu entstehen.

use crate::Error;
use crate::blend::{Cut, blend};
use crate::expr::{self, Num, Param, Vars};
use crate::make::{self, Loop, Prim, Region, Wire};
use crate::math::*;
use crate::offset::{Shift, shell, shift_faces};
use crate::parts::{self, Item, PinKind, Stock};
use crate::refs::{AxisRef, BodyId, EdgeRef, FaceRef, PlaneRef};
use crate::region::{RegionRef, merge};
use crate::sketch::{Curve, Id, Shape, Sketch};
use crate::solid::{Name, Op, Solid, Surf, boolean, unite};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Wie weit ein Profil gezogen wird.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Extent {
    Dist(Num),
    /// Nach vorn und nach hinten.
    Both(Num, Num),
    /// Gesamtlänge, zur Hälfte in jede Richtung.
    Symmetric(Num),
    Through,
    ThroughBoth,
    ToFace(FaceRef),
}
impl Default for Extent {
    fn default() -> Self {
        Extent::Dist("10".into())
    }
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HoleKind {
    #[default]
    Simple,
    /// Zylindersenkung: Durchmesser und Tiefe.
    Bore { d: Num, depth: Num },
    /// Kegelsenkung: Durchmesser und Winkel.
    Sink { d: Num, angle: Num },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Spots {
    /// Punkte einer Skizze; ohne Angabe alle freien Punkte und Kreismitten.
    Sketch { sketch: u32, #[serde(default)] points: Vec<Id> },
    On { plane: PlaneRef, at: Vec<[Num; 2]> },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaneDef {
    Offset(PlaneRef, Num),
    /// Um eine Achse gedreht.
    Angle(PlaneRef, AxisRef, Num),
    Middle(PlaneRef, PlaneRef),
    Points(V3, V3, V3),
}
/// Dünne Wand entlang der Linien statt der gefüllten Fläche.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Thin {
    pub t: Num,
    /// -1 links der Linie, 0 mittig, 1 rechts.
    #[serde(default)]
    pub side: i8,
    /// Ohne Angabe alle Kurven der Skizze, die keine Hilfslinien sind.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub curves: Vec<Id>,
}
/// Verbinder an einer Trennstelle.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pins {
    #[serde(default)]
    pub kind: PinKind,
    pub n: Num,
    pub d: Num,
    /// Tiefe je Seite.
    pub depth: Num,
    /// Spiel im Durchmesser.
    #[serde(default = "zero")]
    pub play: Num,
}
impl Default for Pins {
    fn default() -> Self {
        Pins { kind: PinKind::Loose, n: "2".into(), d: "5".into(), depth: "6".into(), play: "0.3".into() }
    }
}
/// Was gemustert oder gespiegelt wird: Körper oder die Werkzeuge früherer Schritte.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Items {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bodies: Vec<BodyId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<u32>,
}

fn zero() -> Num {
    "0".into()
}
fn zero3() -> [Num; 3] {
    [zero(), zero(), zero()]
}
fn ten() -> Num {
    "10".into()
}
fn yes() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Kind {
    Sketch { sketch: Sketch },
    Extrude {
        sketch: u32,
        #[serde(default)]
        profiles: Vec<RegionRef>,
        #[serde(default)]
        extent: Extent,
        /// Abstand der Anfangsfläche von der Skizze.
        #[serde(default = "zero")]
        start: Num,
        #[serde(default)]
        flip: bool,
        #[serde(default = "zero")]
        taper: Num,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thin: Option<Thin>,
        #[serde(default)]
        op: Op,
        #[serde(default)]
        targets: Vec<BodyId>,
    },
    Revolve {
        sketch: u32,
        #[serde(default)]
        profiles: Vec<RegionRef>,
        #[serde(default)]
        axis: AxisRef,
        angle: Num,
        /// Zur Hälfte in jede Richtung.
        #[serde(default)]
        middle: bool,
        #[serde(default)]
        op: Op,
        #[serde(default)]
        targets: Vec<BodyId>,
    },
    Sweep {
        sketch: u32,
        #[serde(default)]
        profiles: Vec<RegionRef>,
        /// Skizze mit dem Weg; ohne Kurven zählen alle, die keine Hilfslinien sind.
        path: u32,
        #[serde(default)]
        curves: Vec<Id>,
        #[serde(default = "zero")]
        twist: Num,
        #[serde(default)]
        op: Op,
        #[serde(default)]
        targets: Vec<BodyId>,
    },
    Loft {
        sections: Vec<(u32, Option<RegionRef>)>,
        #[serde(default)]
        smooth: bool,
        #[serde(default)]
        closed: bool,
        #[serde(default)]
        op: Op,
        #[serde(default)]
        targets: Vec<BodyId>,
    },
    Primitive {
        shape: Prim,
        #[serde(default)]
        on: PlaneRef,
        /// Lage auf der Ebene und Höhe darüber.
        #[serde(default = "zero3")]
        at: [Num; 3],
        #[serde(default = "zero")]
        turn: Num,
        size: [Num; 3],
        #[serde(default)]
        op: Op,
        #[serde(default)]
        targets: Vec<BodyId>,
    },
    Coil {
        #[serde(default)]
        on: PlaneRef,
        #[serde(default = "zero3")]
        at: [Num; 3],
        d: Num,
        pitch: Num,
        turns: Num,
        size: Num,
        #[serde(default)]
        wire: Wire,
        #[serde(default)]
        op: Op,
        #[serde(default)]
        targets: Vec<BodyId>,
    },
    Hole {
        spots: Spots,
        d: Num,
        /// Ohne Tiefe geht die Bohrung durch alles.
        #[serde(default)]
        depth: Option<Num>,
        #[serde(default)]
        flat: bool,
        #[serde(default)]
        kind: HoleKind,
        /// Steigung eines Innengewindes; `d` ist dann das Nennmaß.
        #[serde(default)]
        thread: Option<Num>,
        /// Zugabe zum Durchmesser für den Druck.
        #[serde(default = "zero")]
        play: Num,
        #[serde(default)]
        flip: bool,
        #[serde(default)]
        targets: Vec<BodyId>,
    },
    Thread {
        face: FaceRef,
        pitch: Num,
        #[serde(default)]
        left: bool,
        #[serde(default = "zero")]
        play: Num,
    },
    Fillet { edges: Vec<EdgeRef>, r: Num },
    Chamfer { edges: Vec<EdgeRef>, a: Num, #[serde(default)] b: Option<Num> },
    Shell { #[serde(default)] body: BodyId, #[serde(default)] open: Vec<FaceRef>, t: Num },
    Draft { faces: Vec<FaceRef>, plane: PlaneRef, angle: Num },
    PushPull { faces: Vec<FaceRef>, d: Num },
    Combine { target: BodyId, tools: Vec<BodyId>, op: Op, #[serde(default)] keep: bool },
    Split {
        #[serde(default)]
        bodies: Vec<BodyId>,
        by: PlaneRef,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pins: Option<Pins>,
    },
    Move {
        #[serde(default)]
        bodies: Vec<BodyId>,
        #[serde(default = "zero3")]
        shift: [Num; 3],
        #[serde(default)]
        axis: AxisRef,
        #[serde(default = "zero")]
        angle: Num,
        #[serde(default)]
        copy: bool,
    },
    /// Legt eine Fläche auf das Druckbett.
    LayFlat {
        face: FaceRef,
        /// Richtung im Körper, die nach unten soll, statt einer Fläche.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        down: Option<V3>,
    },
    Scale { #[serde(default)] bodies: Vec<BodyId>, k: [Num; 3] },
    Mirror { items: Items, plane: PlaneRef, #[serde(default = "yes")] join: bool },
    PatternRect {
        items: Items,
        a: AxisRef,
        n: Num,
        gap: Num,
        #[serde(default)]
        b: Option<(AxisRef, Num, Num)>,
    },
    PatternCirc { items: Items, axis: AxisRef, n: Num, angle: Num },
    Remove { bodies: Vec<BodyId> },
    Plane { def: PlaneDef },
    Axis { def: AxisRef },
    /// Eingelesenes Netz.
    Mesh { blob: u32 },
    /// Relief aus einem Bild.
    Relief { blob: u32, #[serde(default)] on: PlaneRef, width: Num, base: Num, height: Num, #[serde(default)] invert: bool },
    /// Bild als Vorlage auf einer Ebene, ohne Einfluss auf Körper.
    Canvas { blob: u32, #[serde(default)] on: PlaneRef, at: [Num; 2], width: Num, #[serde(default)] opacity: u8 },
    /// Rippe in der Skizzenebene oder Steg quer dazu.
    Rib {
        sketch: u32,
        #[serde(default)]
        curves: Vec<Id>,
        t: Num,
        #[serde(default)]
        side: i8,
        #[serde(default)]
        flip: bool,
        #[serde(default)]
        web: bool,
        #[serde(default)]
        targets: Vec<BodyId>,
    },
    /// Normteil mit passender Bohrung.
    Part {
        spots: Spots,
        #[serde(default)]
        kind: Stock,
        size: String,
        #[serde(default = "ten")]
        len: Num,
        #[serde(default = "yes")]
        sunk: bool,
        #[serde(default)]
        thread: bool,
        #[serde(default = "yes")]
        bore: bool,
        /// Das Teil als eigenen Körper zeigen.
        #[serde(default = "yes")]
        show: bool,
        #[serde(default = "zero")]
        play: Num,
        #[serde(default)]
        flip: bool,
        #[serde(default)]
        targets: Vec<BodyId>,
    },
}
impl Kind {
    /// Kennung, deutscher und englischer Name.
    pub const NAMES: [(&'static str, &'static str, &'static str); 30] = [
        ("sketch", "Skizze", "Sketch"),
        ("extrude", "Extrusion", "Extrusion"),
        ("revolve", "Drehkörper", "Revolved body"),
        ("sweep", "Führung", "Sweep"),
        ("loft", "Übergang", "Loft"),
        ("primitive", "Grundkörper", "Basic shape"),
        ("coil", "Spirale", "Coil"),
        ("hole", "Bohrung", "Hole"),
        ("thread", "Gewinde", "Thread"),
        ("fillet", "Verrundung", "Fillet"),
        ("chamfer", "Fase", "Chamfer"),
        ("shell", "Aushöhlung", "Shell"),
        ("draft", "Formschräge", "Draft angle"),
        ("push_pull", "Fläche versetzt", "Face offset"),
        ("combine", "Verknüpfung", "Combination"),
        ("split", "Trennung", "Split"),
        ("move", "Verschiebung", "Move body"),
        ("lay_flat", "Auf Druckbett gelegt", "Laid on print bed"),
        ("scale", "Skalierung", "Scaling"),
        ("mirror", "Spiegelung", "Mirroring"),
        ("pattern_rect", "Rechteckmuster", "Rectangular pattern"),
        ("pattern_circ", "Kreismuster", "Circular pattern"),
        ("remove", "Körper entfernt", "Body removed"),
        ("plane", "Ebene", "Plane"),
        ("axis", "Achse", "Axis"),
        ("mesh", "Eingelesenes Netz", "Imported mesh"),
        ("relief", "Relief", "Relief"),
        ("canvas", "Bildvorlage", "Reference image"),
        ("rib", "Rippe", "Rib"),
        ("part", "Normteil", "Standard part"),
    ];
    pub fn index(&self) -> usize {
        match self {
            Kind::Sketch { .. } => 0,
            Kind::Extrude { .. } => 1,
            Kind::Revolve { .. } => 2,
            Kind::Sweep { .. } => 3,
            Kind::Loft { .. } => 4,
            Kind::Primitive { .. } => 5,
            Kind::Coil { .. } => 6,
            Kind::Hole { .. } => 7,
            Kind::Thread { .. } => 8,
            Kind::Fillet { .. } => 9,
            Kind::Chamfer { .. } => 10,
            Kind::Shell { .. } => 11,
            Kind::Draft { .. } => 12,
            Kind::PushPull { .. } => 13,
            Kind::Combine { .. } => 14,
            Kind::Split { .. } => 15,
            Kind::Move { .. } => 16,
            Kind::LayFlat { .. } => 17,
            Kind::Scale { .. } => 18,
            Kind::Mirror { .. } => 19,
            Kind::PatternRect { .. } => 20,
            Kind::PatternCirc { .. } => 21,
            Kind::Remove { .. } => 22,
            Kind::Plane { .. } => 23,
            Kind::Axis { .. } => 24,
            Kind::Mesh { .. } => 25,
            Kind::Relief { .. } => 26,
            Kind::Canvas { .. } => 27,
            Kind::Rib { .. } => 28,
            Kind::Part { .. } => 29,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub id: u32,
    /// Eigener Name, sonst leer.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub off: bool,
    /// Skizzen und Ebenen lassen sich ausblenden.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    #[serde(flatten)]
    pub kind: Kind,
}

/// Aussehen und Werkstoff eines Körpers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Look {
    pub body: BodyId,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub color: Option<[u8; 3]>,
    #[serde(default)]
    pub material: usize,
    #[serde(default)]
    pub hidden: bool,
}
/// Werkstoffe mit Dichte in g/cm³ (deutsch, englisch).
pub const MATERIALS: [(&str, &str, f64); 14] = [
    ("PLA", "PLA", 1.24),
    ("PETG", "PETG", 1.27),
    ("ABS", "ABS", 1.04),
    ("ASA", "ASA", 1.07),
    ("TPU", "TPU", 1.21),
    ("Nylon", "Nylon", 1.14),
    ("Polycarbonat", "Polycarbonate", 1.2),
    ("Kunstharz", "Resin", 1.15),
    ("Aluminium", "Aluminium", 2.7),
    ("Stahl", "Steel", 7.85),
    ("Messing", "Brass", 8.5),
    ("Kupfer", "Copper", 8.96),
    ("Titan", "Titanium", 4.43),
    ("Holz", "Wood", 0.7),
];

/// Größere Daten, die ein Schritt braucht.
#[derive(Clone, Debug)]
pub enum Blob {
    Mesh(Arc<Solid>),
    /// Breite, Höhe, RGBA.
    Image(usize, usize, Arc<Vec<u8>>),
}
impl PartialEq for Blob {
    fn eq(&self, o: &Self) -> bool {
        match (self, o) {
            (Blob::Mesh(a), Blob::Mesh(b)) => Arc::ptr_eq(a, b),
            (Blob::Image(_, _, a), Blob::Image(_, _, b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Model {
    #[serde(default)]
    pub params: Vec<Param>,
    #[serde(default)]
    pub steps: Vec<Step>,
    #[serde(default)]
    pub looks: Vec<Look>,
    /// Nur so viele Schritte ausführen.
    #[serde(default)]
    pub upto: Option<usize>,
    pub next: u32,
    #[serde(skip)]
    pub blobs: BTreeMap<u32, Blob>,
}
impl Model {
    pub fn id(&mut self) -> u32 {
        self.next += 1;
        self.next
    }
    pub fn step(&self, id: u32) -> Option<&Step> {
        self.steps.iter().find(|s| s.id == id)
    }
    pub fn step_mut(&mut self, id: u32) -> Option<&mut Step> {
        self.steps.iter_mut().find(|s| s.id == id)
    }
    /// Fügt an der Stelle der Zeitmarke ein.
    pub fn push(&mut self, kind: Kind) -> u32 {
        let id = self.id();
        let at = self.upto.unwrap_or(self.steps.len()).min(self.steps.len());
        self.steps.insert(at, Step { id, name: String::new(), off: false, hidden: false, kind });
        if let Some(u) = &mut self.upto {
            *u = at + 1;
        }
        id
    }
    pub fn look(&self, b: BodyId) -> Option<&Look> {
        self.looks.iter().find(|l| l.body == b)
    }
    pub fn look_mut(&mut self, b: BodyId) -> &mut Look {
        let i = self.looks.iter().position(|l| l.body == b).unwrap_or_else(|| {
            self.looks.push(Look { body: b, name: String::new(), color: None, material: 0, hidden: false });
            self.looks.len() - 1
        });
        &mut self.looks[i]
    }
}

#[derive(Clone, Debug)]
pub struct Body {
    pub id: BodyId,
    pub solid: Arc<Solid>,
}
/// Gelöste Skizze mit ihrer Lage im Raum.
#[derive(Clone, Debug)]
pub struct Placed {
    pub sketch: Sketch,
    pub frame: Frame,
    pub regions: Vec<Region>,
}
/// Alles, was nach einem Schritt vorhanden ist.
#[derive(Clone, Debug, Default)]
pub struct State {
    pub bodies: Vec<Body>,
    pub sketches: BTreeMap<u32, Arc<Placed>>,
    pub planes: BTreeMap<u32, Frame>,
    pub axes: BTreeMap<u32, (V3, V3)>,
    tools: BTreeMap<u32, (Op, Arc<Solid>)>,
}

impl State {
    pub fn body(&self, id: BodyId) -> Result<&Body, Error> {
        self.bodies.iter().find(|b| b.id == id).ok_or(Error::NoBody)
    }
    pub fn bounds(&self) -> Bounds {
        let mut b = Bounds::default();
        self.bodies.iter().for_each(|x| b.join(&x.solid.bounds()));
        b
    }
    /// Körper eines Verweises; ohne oder mit veralteter Nummer der nächstgelegene.
    fn host(&self, id: BodyId, at: V3) -> Result<usize, Error> {
        if let Some(i) = self.bodies.iter().position(|b| b.id == id) {
            return Ok(i);
        }
        let near = |b: &Body| (0..b.solid.faces.len() as u32).map(|f| b.solid.face_dist(f, at)).fold(f64::INFINITY, f64::min);
        (0..self.bodies.len()).min_by(|a, b| near(&self.bodies[*a]).total_cmp(&near(&self.bodies[*b]))).ok_or(Error::NoBody)
    }
    pub fn face(&self, f: &FaceRef) -> Result<(usize, u32), Error> {
        let i = self.host(f.body, f.at)?;
        Ok((i, f.find(&self.bodies[i].solid)?))
    }
    pub fn edge(&self, e: &EdgeRef) -> Result<(usize, usize), Error> {
        let i = self.host(e.body, e.at)?;
        Ok((i, e.find(&self.bodies[i].solid)?))
    }
    pub fn plane(&self, p: &PlaneRef) -> Result<Frame, Error> {
        Ok(match p {
            PlaneRef::Xy => Frame::XY,
            PlaneRef::Xz => Frame::XZ,
            PlaneRef::Yz => Frame::YZ,
            PlaneRef::Free(f) => *f,
            PlaneRef::Made(id) => self.planes.get(id).copied().or_else(|| self.sketches.get(id).map(|s| s.frame)).ok_or(Error::NoPlane)?,
            PlaneRef::Face(f) => {
                let (b, f) = self.face(f)?;
                let s = &self.bodies[b].solid;
                let Surf::Plane { .. } = s.faces[f as usize].surf else { return Err(Error::NotFlat) };
                let (p, n) = s.face_point(f).ok_or(Error::NoFace)?;
                // Ursprung unter dem Nullpunkt: So stimmen die Koordinaten der Skizze mit dem Raum überein.
                Frame::on(mul(n, dot(p, n)), n)
            }
        })
    }
    pub fn axis(&self, a: &AxisRef) -> Result<(V3, V3), Error> {
        Ok(match a {
            AxisRef::X => ([0.0; 3], [1.0, 0.0, 0.0]),
            AxisRef::Y => ([0.0; 3], [0.0, 1.0, 0.0]),
            AxisRef::Z => ([0.0; 3], [0.0, 0.0, 1.0]),
            AxisRef::Free(o, d) if len(*d) > 1e-9 => (*o, unit(*d)),
            AxisRef::Free(..) => return Err(Error::NoAxis),
            AxisRef::Made(id) => *self.axes.get(id).ok_or(Error::NoAxis)?,
            AxisRef::Line(s, c) => {
                let s = self.sketches.get(s).ok_or(Error::NoSketch)?;
                let (a, b) = s.sketch.line(*c).ok_or(Error::NoAxis)?;
                (s.frame.at(a), unit(sub(s.frame.at(b), s.frame.at(a))))
            }
            AxisRef::Face(f) => {
                let (b, f) = self.face(f)?;
                let s = &self.bodies[b].solid;
                match s.faces[f as usize].surf {
                    Surf::Plane { .. } => s.face_point(f).ok_or(Error::NoFace)?,
                    x => x.axis().ok_or(Error::NoAxis)?,
                }
            }
            AxisRef::Edge(e) => {
                let (b, e) = self.edge(e)?;
                let s = &self.bodies[b].solid;
                let e = &s.edges()[e];
                let p = s.edge_pts(e);
                match circle_of(&p, e.closed) {
                    Some((c, n, _)) => (c, n),
                    None if p.len() == 2 || straight(&p) => (p[0], unit(sub(p[p.len() - 1], p[0]))),
                    None => return Err(Error::NoAxis),
                }
            }
        })
    }
    /// Ausdehnung aller Körper entlang einer Richtung, gemessen ab `o`.
    fn reach(&self, o: V3, n: V3) -> [f64; 2] {
        self.bodies.iter().flat_map(|b| b.solid.verts.iter()).map(|p| dot(sub(*p, o), n)).fold([0.0, 0.0], |r, h| [r[0].min(h), r[1].max(h)])
    }
    fn pick(&self, ids: &[BodyId]) -> Result<Vec<usize>, Error> {
        if ids.is_empty() {
            return if self.bodies.is_empty() { Err(Error::NoBody) } else { Ok((0..self.bodies.len()).collect()) };
        }
        ids.iter().map(|i| self.bodies.iter().position(|b| b.id == *i).ok_or(Error::NoBody)).collect()
    }
    /// Legt Teile als Körper ab; der größte behält die Nummer.
    fn put(&mut self, at: Option<usize>, s: Solid, step: u32, count: &mut u32) -> Result<(), Error> {
        let mut parts = s.split_parts()?;
        parts.retain(|p| p.mass().volume > 1e-7);
        parts.sort_by(|a, b| b.mass().volume.total_cmp(&a.mass().volume));
        let mut it = parts.into_iter().map(Arc::new);
        if let Some(i) = at {
            match it.next() {
                Some(s) => self.bodies[i].solid = s,
                None => self.bodies[i].solid = Arc::default(),
            }
        }
        for s in it {
            self.bodies.push(Body { id: BodyId(step, *count), solid: s });
            *count += 1;
        }
        Ok(())
    }
    /// Verrechnet ein Werkzeug mit den Körpern.
    fn apply(&mut self, tool: &Arc<Solid>, op: Op, targets: &[BodyId], step: u32, count: &mut u32) -> Result<(), Error> {
        if tool.is_empty() {
            return Err(Error::Empty);
        }
        if op == Op::New {
            return self.put(None, (**tool).clone(), step, count);
        }
        let tb = tool.bounds();
        let list: Vec<usize> = if targets.is_empty() { (0..self.bodies.len()).collect() } else { self.pick(targets)? };
        let near: Vec<usize> = list.iter().copied().filter(|i| self.bodies[*i].solid.bounds().touches(&tb, 1e-6)).collect();
        let mut hit = false;
        match op {
            Op::Join => {
                let mut all = (**tool).clone();
                let mut home: Option<usize> = None;
                for i in near {
                    let s = self.bodies[i].solid.clone();
                    let j = boolean(&s, &all, Op::Join)?;
                    if j.parts() < s.parts() + all.parts() {
                        all = j;
                        match home {
                            None => home = Some(i),
                            Some(_) => self.bodies[i].solid = Arc::default(),
                        }
                    }
                }
                self.put(home, all, step, count)?;
                hit = true;
            }
            Op::Cut => {
                for i in near {
                    let s = self.bodies[i].solid.clone();
                    let r = boolean(&s, tool, Op::Cut)?;
                    if (r.mass().volume - s.mass().volume).abs() > 1e-7 {
                        self.put(Some(i), r, step, count)?;
                        hit = true;
                    }
                }
            }
            _ => {
                for i in list {
                    let r = boolean(&self.bodies[i].solid.clone(), tool, Op::Intersect)?;
                    hit |= !r.is_empty();
                    self.put(Some(i), r, step, count)?;
                }
            }
        }
        self.bodies.retain(|b| !b.solid.is_empty());
        if hit { Ok(()) } else { Err(Error::Nothing) }
    }
}

fn straight(p: &[V3]) -> bool {
    let d = unit(sub(p[p.len() - 1], p[0]));
    p.iter().all(|q| len(cross(sub(*q, p[0]), d)) < 1e-5)
}
/// Mitte, Achse und Radius eines Linienzugs, der auf einem Kreis liegt.
pub fn circle_of(p: &[V3], closed: bool) -> Option<(V3, V3, f64)> {
    let n = p.len();
    if n < 4 {
        return None;
    }
    let (a, b, c) = (p[0], p[n / 3], p[(2 * n / 3).min(n - 1)]);
    let (u, v) = (sub(b, a), sub(c, a));
    let w = cross(u, v);
    let l = dot(w, w);
    if l < 1e-16 {
        return None;
    }
    let o = add(a, mul(add(mul(cross(w, u), dot(v, v)), mul(cross(v, w), dot(u, u))), 0.5 / l));
    let (r, m) = (dist(o, a), unit(w));
    let ok = p.iter().all(|q| (dist(*q, o) - r).abs() < 1e-4 * r.max(1.0) && dot(sub(*q, o), m).abs() < 1e-4 * r.max(1.0));
    let _ = closed;
    ok.then_some((o, m, r))
}

/// Verschiebt auf die Ebene und dreht um ihre Normale.
fn seat(f: &Frame, at: [f64; 3], turn: f64) -> Frame {
    let n = f.n();
    let a = turn.to_radians();
    Frame { o: f.up([at[0], at[1]], at[2]), x: spin(f.x, n, a), y: spin(f.y, n, a) }
}
/// Profile einer Skizze, angrenzende zusammengefasst.
fn profiles(s: &Placed, picks: &[RegionRef]) -> Result<Vec<Region>, Error> {
    let list: Vec<Region> = if picks.is_empty() {
        s.sketch.solid_regions()
    } else {
        picks.iter().map(|p| p.find(&s.regions).map(|i| s.regions[i].clone()).ok_or(Error::NoProfile)).collect::<Result<_, _>>()?
    };
    if list.is_empty() {
        return Err(Error::Empty);
    }
    if list.len() == 1 {
        return Ok(list);
    }
    let m = merge(&list.iter().collect::<Vec<_>>());
    Ok(if m.is_empty() { list } else { m })
}
/// Werkzeug einer Bohrung: z zeigt in den Körper.
fn drill(f: &Frame, d: f64, depth: f64, flat: bool, kind: &[f64; 3], feat: u32) -> Result<Solid, Error> {
    let r = d / 2.0;
    if r <= 0.0 || depth <= 0.0 {
        return Err(Error::Size);
    }
    const UP: f64 = 0.02;
    let mut p = vec![[0.0, -UP]];
    let mut ids = vec![0u32];
    let [mode, big, extra] = *kind;
    if mode == 0.0 {
        p.push([r, -UP]);
        ids.push(1);
    } else {
        let b = big / 2.0;
        let deep = if mode == 1.0 { extra } else { (b - r) / (extra.to_radians() / 2.0).tan() };
        if b <= r || deep <= 0.0 || deep >= depth || (mode == 2.0 && !(10.0..=170.0).contains(&extra)) {
            return Err(Error::Size);
        }
        p.push([b, -UP]);
        ids.push(2);
        if mode == 1.0 {
            p.extend([[b, deep], [r, deep]]);
        } else {
            p.extend([[b, 0.0], [r, deep]]);
        }
        ids.extend([3, 1]);
    }
    p.push([r, depth]);
    ids.push(4);
    p.push([0.0, if flat { depth } else { depth + r / 59f64.to_radians().tan() }]);
    ids.push(5);
    let mut l = Loop::polygon(p);
    l.src.iter_mut().zip(ids).for_each(|(s, i)| s.0 = i);
    let lathe = Frame { o: f.o, x: f.x, y: f.n() };
    make::revolve(&Region::new(l, vec![]), &lathe, [0.0; 2], [0.0, 1.0], 0.0, 360.0, feat)
}
fn copied(k: u32) -> impl Fn(Name) -> Name {
    move |n| Name { copy: n.copy.wrapping_mul(256).wrapping_add(k), ..n }
}

/// Führt einen Schritt aus.
fn run(st: &mut State, step: &Step, m: &Model, v: &Vars) -> Result<(), Error> {
    let id = step.id;
    let mut count = 0;
    let get3 = |n: &[Num; 3]| -> Result<V3, Error> { Ok([n[0].get(v)?, n[1].get(v)?, n[2].get(v)?]) };
    let sketch = |st: &State, i: u32| st.sketches.get(&i).cloned().ok_or(Error::NoSketch);
    let mut tool = |st: &mut State, list: Vec<Solid>, op: Op, targets: &[BodyId]| -> Result<(), Error> {
        let list: Vec<Arc<Solid>> = list.into_iter().map(Arc::new).collect();
        let t = if list.len() == 1 { list[0].clone() } else { Arc::new(unite(&list)?) };
        st.tools.insert(id, (op, t.clone()));
        st.apply(&t, op, targets, id, &mut count)
    };
    match &step.kind {
        Kind::Sketch { sketch: s } => {
            let frame = st.plane(&s.on)?;
            let mut s = s.clone();
            for c in s.curves.values_mut() {
                if let Curve { shape: Shape::Fixed { p, closed, arc, link: Some(e) }, .. } = c {
                    if let Ok((b, e)) = st.edge(e) {
                        (*p, *closed, *arc) = project(&st.bodies[b].solid, e, &frame);
                    }
                }
            }
            let r = s.solve(v);
            let regions = s.regions();
            st.sketches.insert(id, Arc::new(Placed { sketch: s, frame, regions }));
            r
        }
        Kind::Extrude { sketch: s, profiles: p, extent, start, flip, taper, thin, op, targets } => {
            let s = sketch(st, *s)?;
            let regions = match thin {
                Some(w) => s.sketch.bands(&lines(&s.sketch, &w.curves), w.t.get(v)?, f64::from(w.side.signum()))?,
                None => profiles(&s, p)?,
            };
            let n = mul(s.frame.n(), if *flip { -1.0 } else { 1.0 });
            let (from, taper) = (start.get(v)?, taper.get(v)?);
            if taper.abs() >= 89.0 {
                return Err(Error::Angle);
            }
            let sign = if *flip { -1.0 } else { 1.0 };
            let mut trim = None;
            // Strecken in Zugrichtung.
            let [lo, hi] = match extent {
                Extent::Dist(d) => [0.0, d.get(v)?],
                Extent::Both(a, b) => [-b.get(v)?, a.get(v)?],
                Extent::Symmetric(d) => [-d.get(v)? / 2.0, d.get(v)? / 2.0],
                Extent::Through => [0.0, st.reach(s.frame.o, n)[1] - from + 1.0],
                Extent::ThroughBoth => {
                    let r = st.reach(s.frame.o, n);
                    [r[0] - from - 1.0, r[1] - from + 1.0]
                }
                Extent::ToFace(f) => {
                    let (b, f) = st.face(f)?;
                    let sol = &st.bodies[b].solid;
                    let Surf::Plane { n: m, d } = sol.faces[f as usize].surf else { return Err(Error::NotFlat) };
                    let k = dot(m, n);
                    if k.abs() < 1e-3 {
                        return Err(Error::Pick);
                    }
                    let hs: Vec<f64> = regions.iter().flat_map(|r| r.outer.pts.iter()).map(|p| (d - dot(m, mad(s.frame.at(*p), n, from))) / k).collect();
                    let (a, b) = hs.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), h| (a.min(*h), b.max(*h)));
                    if a * b < 0.0 {
                        return Err(Error::Pick);
                    }
                    if b - a > 1e-7 {
                        trim = Some((m, d, if a >= 0.0 { k.signum() } else { -k.signum() }));
                    }
                    [0.0, if a >= 0.0 { b + if trim.is_some() { 1.0 } else { 0.0 } } else { a - if trim.is_some() { 1.0 } else { 0.0 } }]
                }
            };
            let h = [(from + lo) * sign, (from + hi) * sign];
            let mut list = vec![];
            for r in &regions {
                // Zwei Richtungen mit Schräge verjüngen sich beide von der Skizze weg.
                if taper != 0.0 && lo != 0.0 {
                    list.push(make::prism(r, &s.frame, [from * sign, h[1]], taper, id)?);
                    let mut back = make::prism(r, &s.frame, [from * sign, h[0]], taper, id)?;
                    back.faces.iter_mut().for_each(|f| f.name.part += 1 << 20);
                    list.push(back);
                } else {
                    list.push(make::prism(r, &s.frame, h, taper, id)?);
                }
            }
            if let Some((m, d, side)) = trim {
                let b = list.iter().fold(Bounds::default(), |mut b, s| {
                    b.join(&s.bounds());
                    b
                });
                let r = len(b.size()) * 2.0 + dist(b.center(), mul(m, d)) + 1.0;
                let f = Frame::on(mul(m, d), mul(m, side));
                let cut = make::slab(&f, r, [0.0, r], Name { feat: id, part: make::END, copy: 0 });
                for s in &mut list {
                    *s = boolean(s, &cut, Op::Cut)?;
                }
            }
            tool(st, list, *op, targets)
        }
        Kind::Revolve { sketch: s, profiles: p, axis, angle, middle, op, targets } => {
            let s = sketch(st, *s)?;
            let regions = profiles(&s, p)?;
            let (o, d) = st.axis(axis)?;
            if dot(d, s.frame.n()).abs() > 1e-5 || s.frame.height(o).abs() > 1e-4 {
                return Err(Error::NoAxis);
            }
            let (o2, d2) = (s.frame.to2(o), sub2(s.frame.to2(add(o, d)), s.frame.to2(o)));
            let a = angle.get(v)?;
            if a.abs() > 360.001 {
                return Err(Error::Angle);
            }
            let from = if *middle { -a / 2.0 } else { 0.0 };
            let list = regions.iter().map(|r| make::revolve(r, &s.frame, o2, d2, from, a, id)).collect::<Result<_, _>>()?;
            tool(st, list, *op, targets)
        }
        Kind::Sweep { sketch: s, profiles: p, path, curves, twist, op, targets } => {
            let (s, w) = (sketch(st, *s)?, sketch(st, *path)?);
            let regions = profiles(&s, p)?;
            let ids: Vec<Id> = if curves.is_empty() { w.sketch.curves.iter().filter(|c| !c.1.aux).map(|c| *c.0).collect() } else { curves.clone() };
            let (chain, closed) = w.sketch.path(&ids)?;
            let mut pts: Vec<(V3, u32)> = vec![];
            for (i, back) in &chain {
                let mut t = w.sketch.trace(*i);
                if *back {
                    t.reverse();
                }
                // Der letzte Punkt eines Stücks ist der erste des nächsten.
                if pts.last().is_some_and(|l| dist(l.0, w.frame.at(t[0])) < 1e-6) {
                    pts.pop();
                }
                pts.extend(t.iter().map(|p| (w.frame.at(*p), *i)));
            }
            let twist = twist.get(v)?;
            let list = regions.iter().map(|r| make::sweep_along(r, &s.frame, &pts, closed, twist, id)).collect::<Result<_, _>>()?;
            tool(st, list, *op, targets)
        }
        Kind::Loft { sections, smooth, closed, op, targets } => {
            let mut list = vec![];
            for (s, p) in sections {
                let s = sketch(st, *s)?;
                let r = profiles(&s, p.as_slice())?;
                list.push((r[0].clone(), s.frame));
            }
            let s = make::loft(&list, *smooth, *closed, id)?;
            tool(st, vec![s], *op, targets)
        }
        Kind::Primitive { shape, on, at, turn, size, op, targets } => {
            let f = seat(&st.plane(on)?, get3(at)?, turn.get(v)?);
            let s = make::primitive(*shape, get3(size)?, &f, id)?;
            tool(st, vec![s], *op, targets)
        }
        Kind::Coil { on, at, d, pitch, turns, size, wire, op, targets } => {
            let f = seat(&st.plane(on)?, get3(at)?, 0.0);
            let s = make::coil(&f, d.get(v)?, pitch.get(v)?, turns.get(v)?, *wire, size.get(v)?, id)?;
            tool(st, vec![s], *op, targets)
        }
        Kind::Hole { spots, d, depth, flat, kind, thread, play, flip, targets } => {
            let (frame, at) = places(st, spots, v)?;
            let play = play.get(v)?;
            let (d, kind) = (
                d.get(v)? + play,
                match kind {
                    HoleKind::Simple => [0.0; 3],
                    HoleKind::Bore { d, depth } => [1.0, d.get(v)?, depth.get(v)?],
                    HoleKind::Sink { d, angle } => [2.0, d.get(v)?, angle.get(v)?],
                },
            );
            let n = mul(frame.n(), if *flip { 1.0 } else { -1.0 });
            let deep = match depth {
                Some(d) => d.get(v)?,
                None => st.reach(frame.o, n)[1] + 1.0,
            };
            let pitch = thread.as_ref().map(|p| p.get(v)).transpose()?;
            let mut list = vec![];
            for p in at {
                let f = Frame { o: frame.at(p), x: frame.x, y: cross(n, frame.x) };
                let core = pitch.map_or(d, |p| d - 1.0825 * p);
                list.push(drill(&f, core, deep, *flat || depth.is_none(), &kind, id)?);
                if let Some(p) = pitch {
                    let mut t = make::thread_rod(&f, d, p, false, [-0.02, deep], id)?;
                    t.faces.iter_mut().for_each(|f| f.name.part += 1 << 20);
                    list.push(t);
                }
            }
            tool(st, list, Op::Cut, targets)
        }
        Kind::Thread { face, pitch, left, play } => {
            let (b, f) = st.face(face)?;
            let s = st.bodies[b].solid.clone();
            let Surf::Cylinder { o, a, r } = s.faces[f as usize].surf else { return Err(Error::NotRound) };
            let (p, play) = (pitch.get(v)?, play.get(v)?);
            let ti: Vec<usize> = (0..s.tris.len()).filter(|i| s.of[*i] == f).collect();
            let q = s.tri(ti[0])[0];
            let outer = dot(sub(q, mad(o, a, dot(sub(q, o), a))), s.tri_normal(ti[0])) > 0.0;
            let h = ti.iter().flat_map(|i| s.tri(*i)).map(|p| dot(sub(p, o), a)).fold([f64::INFINITY, f64::NEG_INFINITY], |x, h| [x[0].min(h), x[1].max(h)]);
            let fr = Frame::on(o, a);
            let t = if outer {
                let rod = make::thread_rod(&fr, 2.0 * r - play, p, *left, [h[0] - 1.0, h[1] + 1.0], id)?;
                let ring = make::prism(&Region::new(Loop::circle([0.0; 2], r + 0.5, 0), vec![]), &fr, h, 0.0, id)?;
                boolean(&ring, &rod, Op::Cut)?
            } else {
                make::thread_rod(&fr, 2.0 * r + 1.0825 * p + play, p, *left, h, id)?
            };
            let host = st.bodies[b].id;
            tool(st, vec![t], Op::Cut, &[host])
        }
        Kind::Fillet { edges, r } => {
            let r = r.get(v)?;
            on_edges(st, edges, Cut::Round(r), id)
        }
        Kind::Chamfer { edges, a, b } => {
            let a = a.get(v)?;
            let b = b.as_ref().map_or(Ok(a), |b| b.get(v))?;
            on_edges(st, edges, Cut::Flat(a, b), id)
        }
        Kind::Shell { body, open, t } => {
            let t = t.get(v)?;
            let i = match (open.first(), st.bodies.iter().position(|b| b.id == *body)) {
                (Some(f), _) => st.face(f)?.0,
                (None, Some(i)) => i,
                (None, None) if st.bodies.len() == 1 => 0,
                _ => return Err(Error::NoBody),
            };
            let s = st.bodies[i].solid.clone();
            let faces = open.iter().map(|f| f.find(&s)).collect::<Result<Vec<_>, _>>()?;
            st.bodies[i].solid = Arc::new(shell(&s, &faces, t, id)?);
            Ok(())
        }
        Kind::Draft { faces, plane, angle } => {
            let f = st.plane(plane)?;
            let a = angle.get(v)?;
            if a.abs() > 60.0 {
                return Err(Error::Angle);
            }
            on_faces(st, faces, Shift::Tilt { o: f.o, a: f.n(), k: a.to_radians().tan() })
        }
        Kind::PushPull { faces, d } => {
            let d = d.get(v)?;
            // Ebene Einzelflächen wachsen als Extrusion; das klappt auch, wenn Nachbarn schräg oder rund sind.
            on_faces(st, faces, Shift::By(d))
        }
        Kind::Combine { target, tools, op, keep } => {
            let list = tools.iter().map(|t| st.body(*t).map(|b| b.solid.clone())).collect::<Result<Vec<_>, _>>()?;
            if list.is_empty() || tools.contains(target) || *op == Op::New {
                return Err(Error::Pick);
            }
            let i = st.pick(&[*target])?[0];
            let r = boolean(&st.bodies[i].solid.clone(), &unite(&list)?, *op)?;
            if r.is_empty() {
                return Err(Error::AllGone);
            }
            // Bewusst verbundene Körper bleiben einer, auch wenn sie sich nicht berühren.
            st.bodies[i].solid = Arc::new(r);
            if !keep {
                st.bodies.retain(|b| !tools.contains(&b.id));
            }
            Ok(())
        }
        Kind::Split { bodies, by, pins } => {
            let f = st.plane(by)?;
            let mut hit = false;
            let mut loose = vec![];
            for i in st.pick(bodies)? {
                let s = st.bodies[i].solid.clone();
                let cut = Name { feat: id, part: 1, copy: 0 };
                let [mut a, mut b] = s.cut_plane(&f, cut)?;
                if a.mass().volume > 1e-6 && b.mass().volume > 1e-6 {
                    if let Some(p) = pins {
                        let n = p.n.get(v)?.round().clamp(0.0, 1000.0) as usize;
                        let r = parts::pin(&a, &b, &f, cut, n, [p.d.get(v)?, p.depth.get(v)?, p.play.get(v)?], p.kind)?;
                        [a, b] = r.0;
                        loose.extend(r.1);
                    }
                    st.bodies[i].solid = Arc::new(a);
                    st.put(None, b, id, &mut count)?;
                    hit = true;
                }
            }
            for s in loose {
                st.put(None, s, id, &mut count)?;
            }
            if hit { Ok(()) } else { Err(Error::Nothing) }
        }
        Kind::Move { bodies, shift, axis, angle, copy } => {
            let (d, a) = (get3(shift)?, angle.get(v)?);
            let (o, k) = st.axis(axis)?;
            let m = Map::turn(o, k, a.to_radians()).then(&Map::shift(d));
            for i in st.pick(bodies)? {
                if *copy {
                    let s = Arc::new(st.bodies[i].solid.mapped(&m, copied(1)));
                    st.bodies.push(Body { id: BodyId(id, count), solid: s });
                    count += 1;
                } else {
                    st.bodies[i].solid = Arc::new(st.bodies[i].solid.mapped(&m, |n| n));
                }
            }
            Ok(())
        }
        Kind::LayFlat { face, down } => {
            let (b, p, n) = match down {
                Some(d) if len(*d) > 1e-9 => {
                    let b = st.pick(&[face.body])?[0];
                    (b, st.bodies[b].solid.bounds().center(), *d)
                }
                Some(_) => return Err(Error::Angle),
                None => {
                    let (b, f) = st.face(face)?;
                    let (p, n) = st.bodies[b].solid.face_point(f).ok_or(Error::NoFace)?;
                    (b, p, n)
                }
            };
            let t = st.bodies[b].solid.mapped(&parts::lay(n, p), |n| n);
            st.bodies[b].solid = Arc::new(t.mapped(&Map::shift([0.0, 0.0, -t.bounds().min[2]]), |n| n));
            Ok(())
        }
        Kind::Scale { bodies, k } => {
            let k = get3(k)?;
            if k.iter().any(|k| *k <= 0.0 || !k.is_finite()) {
                return Err(Error::Size);
            }
            for i in st.pick(bodies)? {
                let s = &st.bodies[i].solid;
                let b = s.bounds();
                let o = [b.center()[0], b.center()[1], b.min[2]];
                st.bodies[i].solid = Arc::new(s.mapped(&Map::scale(k, o), |n| n));
            }
            Ok(())
        }
        Kind::Mirror { items, plane, join } => {
            let f = st.plane(plane)?;
            copies(st, items, &[Map::mirror(f.o, f.n())], *join, id, &mut count)
        }
        Kind::PatternRect { items, a, n, gap, b } => {
            let count_of = |n: &Num| -> Result<i32, Error> {
                let n = n.get(v)?.round();
                if (1.0..=500.0).contains(&n) { Ok(n as i32) } else { Err(Error::Count) }
            };
            let (da, na, ga) = (st.axis(a)?.1, count_of(n)?, gap.get(v)?);
            let (db, nb, gb) = match b {
                Some((b, n, g)) => (st.axis(b)?.1, count_of(n)?, g.get(v)?),
                None => ([0.0; 3], 1, 0.0),
            };
            if na * nb > 2000 {
                return Err(Error::Count);
            }
            let maps: Vec<Map> = (0..nb).flat_map(|j| (0..na).map(move |i| (i, j))).skip(1).map(|(i, j)| Map::shift(add(mul(da, ga * i as f64), mul(db, gb * j as f64)))).collect();
            if maps.is_empty() {
                return Err(Error::Count);
            }
            copies(st, items, &maps, false, id, &mut count)
        }
        Kind::PatternCirc { items, axis, n, angle } => {
            let (o, d) = st.axis(axis)?;
            let (n, a) = (n.get(v)?.round(), angle.get(v)?);
            if !(2.0..=1000.0).contains(&n) {
                return Err(Error::Count);
            }
            // Eine volle Runde verteilt gleichmäßig, sonst liegt die letzte Kopie am Ende des Winkels.
            let step = if a.abs() > 359.999 { a / n } else { a / (n - 1.0) };
            let maps: Vec<Map> = (1..n as i32).map(|i| Map::turn(o, d, (step * i as f64).to_radians())).collect();
            copies(st, items, &maps, false, id, &mut count)
        }
        Kind::Remove { bodies } => {
            st.pick(bodies)?;
            st.bodies.retain(|b| !bodies.contains(&b.id));
            Ok(())
        }
        Kind::Plane { def } => {
            let f = match def {
                PlaneDef::Offset(p, d) => st.plane(p)?.shifted(d.get(v)?),
                PlaneDef::Angle(p, a, w) => {
                    let (f, (o, d)) = (st.plane(p)?, st.axis(a)?);
                    let m = Map::turn(o, d, w.get(v)?.to_radians());
                    let g = Frame { o: m.at(f.o), x: m.dir(f.x), y: m.dir(f.y) };
                    // Der Ursprung rückt auf die Achse.
                    Frame { o: if g.height(o).abs() < 1e-6 { o } else { g.o }, ..g }
                }
                PlaneDef::Middle(a, b) => {
                    let (f, g) = (st.plane(a)?, st.plane(b)?);
                    let k = dot(f.n(), g.n());
                    if k.abs() < 0.999_999 {
                        // Winkelhalbierende durch die Schnittlinie.
                        let n = unit(sub(f.n(), g.n()));
                        let p = meet(&[(f.n(), dot(f.n(), f.o)), (g.n(), dot(g.n(), g.o))]);
                        Frame::on(p, n)
                    } else {
                        f.shifted(f.height(g.o) / 2.0)
                    }
                }
                PlaneDef::Points(a, b, c) => {
                    let n = cross(sub(*b, *a), sub(*c, *a));
                    if len(n) < 1e-9 {
                        return Err(Error::NoPlane);
                    }
                    Frame::on(*a, n)
                }
            };
            st.planes.insert(id, f);
            Ok(())
        }
        Kind::Axis { def } => {
            let a = st.axis(def)?;
            st.axes.insert(id, a);
            Ok(())
        }
        Kind::Mesh { blob } => {
            let Some(Blob::Mesh(s)) = m.blobs.get(blob) else { return Err(Error::Damaged) };
            st.bodies.push(Body { id: BodyId(id, 0), solid: s.clone() });
            Ok(())
        }
        Kind::Relief { blob, on, width, base, height, invert } => {
            let Some(Blob::Image(w, h, px)) = m.blobs.get(blob) else { return Err(Error::Damaged) };
            let f = st.plane(on)?;
            let gray: Vec<u8> = px.chunks_exact(4).map(|p| ((p[0] as f32 * 0.2126 + p[1] as f32 * 0.7152 + p[2] as f32 * 0.0722) * p[3] as f32 / 255.0) as u8).collect();
            let s = make::relief(&f, *w, *h, &gray, width.get(v)?, base.get(v)?, height.get(v)?, *invert, id)?;
            st.bodies.push(Body { id: BodyId(id, 0), solid: Arc::new(s) });
            Ok(())
        }
        Kind::Canvas { blob, on, at, width, .. } => {
            let f = st.plane(on)?;
            if !m.blobs.contains_key(blob) || width.get(v)? <= 0.0 {
                return Err(Error::Damaged);
            }
            st.planes.insert(id, Frame { o: f.at([at[0].get(v)?, at[1].get(v)?]), ..f });
            Ok(())
        }
        Kind::Rib { sketch: s, curves, t, side, flip, web, targets } => {
            let s = sketch(st, *s)?;
            let list: Vec<Arc<Solid>> = st.pick(targets)?.into_iter().map(|i| st.bodies[i].solid.clone()).collect();
            let host = if list.len() == 1 { list[0].clone() } else { Arc::new(unite(&list)?) };
            let r = parts::rib(&host, &s.sketch, &s.frame, &lines(&s.sketch, curves), t.get(v)?, f64::from(side.signum()), *flip, *web, id)?;
            tool(st, vec![r], Op::Join, targets)
        }
        Kind::Part { spots, kind, size, len, sunk, thread, bore, show, play, flip, targets } => {
            let (frame, at) = places(st, spots, v)?;
            let item = Item { kind: *kind, size, len: len.get(v)?, sunk: *sunk, thread: *thread, play: play.get(v)? };
            let n = mul(frame.n(), if *flip { 1.0 } else { -1.0 });
            let through = st.reach(frame.o, n)[1] + 1.0;
            let seats: Vec<Frame> = at.iter().map(|p| Frame { o: frame.at(*p), x: frame.x, y: cross(n, frame.x) }).collect();
            if *bore && !st.bodies.is_empty() {
                let list = seats.iter().map(|f| item.bore(f, through, id)).collect::<Result<_, _>>()?;
                match tool(st, list, Op::Cut, targets) {
                    // Ein Teil darf auch neben dem Körper stehen.
                    Err(Error::Nothing) if *show => {}
                    r => r?,
                }
            } else if !show {
                return Err(Error::Nothing);
            }
            if *show {
                // Nummern jenseits der Reststücke, damit ein Teil seine auch behält, wenn sich die Bohrung ändert.
                for (i, f) in seats.iter().enumerate() {
                    let mut s = item.solid(f, id)?;
                    s.faces.iter_mut().for_each(|f| f.name.part += 1 << 20);
                    st.bodies.push(Body { id: BodyId(id, 1000 + i as u32), solid: Arc::new(s) });
                }
            }
            Ok(())
        }
    }
}
/// Gewählte Kurven, ohne Angabe alle außer Hilfslinien.
fn lines(s: &Sketch, ids: &[Id]) -> Vec<Id> {
    if ids.is_empty() { s.curves.iter().filter(|c| !c.1.aux).map(|c| *c.0).collect() } else { ids.to_vec() }
}
/// Ebene und Stellen für Bohrungen und Normteile.
fn places(st: &State, spots: &Spots, v: &Vars) -> Result<(Frame, Vec<V2>), Error> {
    let (f, at) = match spots {
        Spots::On { plane, at } => (st.plane(plane)?, at.iter().map(|p| Ok([p[0].get(v)?, p[1].get(v)?])).collect::<Result<Vec<_>, Error>>()?),
        Spots::Sketch { sketch, points } => {
            let s = st.sketches.get(sketch).ok_or(Error::NoSketch)?;
            (s.frame, if points.is_empty() { hole_spots(&s.sketch) } else { points.iter().map(|p| s.sketch.pt(*p)).collect() })
        }
    };
    if at.is_empty() { Err(Error::Empty) } else { Ok((f, at)) }
}
fn on_edges(st: &mut State, edges: &[EdgeRef], cut: Cut, id: u32) -> Result<(), Error> {
    let mut by: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for e in edges {
        let (b, e) = st.edge(e)?;
        let l = by.entry(b).or_default();
        if !l.contains(&e) {
            l.push(e);
        }
    }
    if by.is_empty() {
        return Err(Error::Pick);
    }
    for (b, l) in by {
        st.bodies[b].solid = Arc::new(blend(&st.bodies[b].solid, &l, cut, id)?);
    }
    Ok(())
}
fn on_faces(st: &mut State, faces: &[FaceRef], shift: Shift) -> Result<(), Error> {
    let mut by: BTreeMap<usize, Vec<u32>> = BTreeMap::new();
    for f in faces {
        let (b, f) = st.face(f)?;
        by.entry(b).or_default().push(f);
    }
    if by.is_empty() {
        return Err(Error::Pick);
    }
    for (b, l) in by {
        st.bodies[b].solid = Arc::new(shift_faces(&st.bodies[b].solid, &|f| if l.contains(&f) { shift } else { Shift::Stay })?);
    }
    Ok(())
}
/// Legt Kopien an. Schritte wiederholen ihr Werkzeug, Körper werden eigene Körper oder mit dem Original verbunden.
fn copies(st: &mut State, items: &Items, maps: &[Map], join: bool, id: u32, count: &mut u32) -> Result<(), Error> {
    if items.steps.is_empty() && items.bodies.is_empty() {
        return Err(Error::Pick);
    }
    for s in &items.steps {
        let (op, t) = st.tools.get(s).cloned().ok_or(Error::Pick)?;
        let list: Vec<Arc<Solid>> = maps.iter().enumerate().map(|(i, m)| Arc::new(t.mapped(m, copied(i as u32 + 1)))).collect();
        if op == Op::New {
            for t in &list {
                st.apply(t, op, &[], id, count)?;
            }
        } else {
            st.apply(&Arc::new(unite(&list)?), op, &[], id, count)?;
        }
    }
    if items.bodies.is_empty() {
        return Ok(());
    }
    for i in st.pick(&items.bodies)? {
        let s = st.bodies[i].solid.clone();
        for (k, m) in maps.iter().enumerate() {
            let c = s.mapped(m, copied(k as u32 + 1));
            if join {
                let j = boolean(&st.bodies[i].solid.clone(), &c, Op::Join)?;
                if j.parts() < s.parts() * 2 {
                    st.bodies[i].solid = Arc::new(j);
                    continue;
                }
            }
            st.bodies.push(Body { id: BodyId(id, *count), solid: Arc::new(c) });
            *count += 1;
        }
    }
    Ok(())
}
/// Freie Punkte und Kreismitten einer Skizze.
pub fn hole_spots(s: &Sketch) -> Vec<V2> {
    s.points
        .iter()
        .filter(|(i, _)| {
            let used: Vec<Id> = s.curves.keys().copied().filter(|c| s.curve_points(*c).contains(i)).collect();
            // Eine abgerundete Ecke bleibt für Maße erhalten, ist aber keine Bohrstelle.
            let corner = s.rules.values().filter(|r| matches!(r, crate::sketch::Rule::On(p, _) if p == *i)).count() > 1;
            (**i != crate::sketch::ORIGIN && used.is_empty() && !corner) || used.iter().any(|c| matches!(s.curves[c].shape, Shape::Circle { c, .. } if c == **i))
        })
        .map(|x| *x.1)
        .collect()
}
/// Kante eines Körpers in die Ebene einer Skizze übertragen.
pub fn project(s: &Solid, e: usize, f: &Frame) -> (Vec<V2>, bool, Option<(V2, f64)>) {
    let e = &s.edges()[e];
    let p3 = s.edge_pts(e);
    let mut p: Vec<V2> = p3.iter().map(|p| f.to2(*p)).collect();
    let arc = circle_of(&p3, e.closed).filter(|c| dot(c.1, f.n()).abs() > 0.999_999).map(|c| (f.to2(c.0), c.2));
    if e.closed {
        p.pop();
    } else if arc.is_none() && straight(&p3) {
        p = vec![p[0], p[p.len() - 1]];
    }
    p.dedup_by(|a, b| dist2(*a, *b) < 1e-7);
    (p, e.closed, arc)
}

/// Modell mit berechnetem Stand und Verlauf für Rückgängig.
#[derive(Clone, Default)]
pub struct Design {
    pub model: Model,
    /// Stand nach jedem Schritt.
    states: Vec<Arc<State>>,
    pub errors: Vec<Option<Error>>,
    pub param_errors: Vec<Option<Error>>,
    pub vars: Vars,
    computed: Model,
    undo: Vec<(String, Model)>,
    redo: Vec<(String, Model)>,
    /// Gehört der letzte Schritt im Verlauf zu einer Folge kleiner Änderungen?
    tweak: bool,
}
impl Design {
    pub fn new(model: Model) -> Self {
        let mut d = Self { model, ..Default::default() };
        d.update();
        d
    }
    /// Rechnet neu, was sich geändert hat.
    pub fn update(&mut self) {
        let (vars, bad) = Vars::of(&self.model.params);
        let end = self.model.upto.unwrap_or(usize::MAX).min(self.model.steps.len());
        let keep = if vars != self.vars {
            0
        } else {
            self.model.steps.iter().zip(&self.computed.steps).take(self.states.len()).take_while(|(a, b)| a.id == b.id && a.off == b.off && a.kind == b.kind).count()
        };
        self.vars = vars;
        self.param_errors = bad;
        self.states.truncate(keep.min(end));
        self.errors.truncate(self.states.len());
        for i in self.states.len()..end {
            let old = self.states.last().cloned().unwrap_or_default();
            let step = &self.model.steps[i];
            if step.off {
                self.states.push(old);
                self.errors.push(None);
                continue;
            }
            let mut st = (*old).clone();
            let r = run(&mut st, step, &self.model, &self.vars);
            // Eine Skizze mit Widerspruch bleibt sichtbar, andere Schritte wirken ganz oder gar nicht.
            let state = if r.is_ok() || matches!(step.kind, Kind::Sketch { .. }) { Arc::new(st) } else { old };
            self.states.push(state);
            self.errors.push(r.err());
        }
        self.computed = self.model.clone();
    }
    pub fn state(&self) -> Arc<State> {
        self.states.last().cloned().unwrap_or_default()
    }
    /// Stand vor einem Schritt, etwa um ihn zu bearbeiten.
    pub fn before(&self, step: u32) -> Arc<State> {
        match self.model.steps.iter().position(|s| s.id == step) {
            Some(i) if i > 0 => self.states.get(i - 1).cloned().unwrap_or_default(),
            _ => Arc::default(),
        }
    }
    pub fn error(&self, step: u32) -> Option<&Error> {
        self.errors.get(self.model.steps.iter().position(|s| s.id == step)?)?.as_ref()
    }
    /// Ändert das Modell als einen Schritt im Verlauf.
    pub fn edit<T>(&mut self, label: &str, f: impl FnOnce(&mut Model) -> T) -> T {
        let old = self.model.clone();
        let r = f(&mut self.model);
        self.record(label, old);
        self.update();
        r
    }
    /// Wie `edit`; gleiche Änderungen hintereinander, etwa beim Ziehen eines Reglers, zählen als eine.
    pub fn tweak(&mut self, label: &str, f: impl FnOnce(&mut Model)) {
        if self.tweak && self.redo.is_empty() && self.undo.last().is_some_and(|u| u.0 == label) {
            f(&mut self.model);
            self.update();
        } else {
            self.edit(label, f);
            self.tweak = true;
        }
    }
    /// Beendet eine Folge kleiner Änderungen.
    pub fn settle(&mut self) {
        self.tweak = false;
    }
    /// Benennt einen Parameter um, auch in allen Formeln.
    pub fn rename_param(&mut self, label: &str, i: usize, to: &str) -> bool {
        let Some(from) = self.model.params.get(i).map(|p| p.name.clone()) else { return false };
        if !expr::valid_name(to) || self.model.params.iter().any(|p| p.name == to) {
            return false;
        }
        let Some(mut m) = expr::renamed(&self.model, &from, to) else { return false };
        m.params[i].name = to.into();
        m.blobs = self.model.blobs.clone();
        self.edit(label, |x| *x = m);
        true
    }
    /// Merkt einen früheren Stand als rückgängig machbar, falls sich etwas geändert hat.
    pub fn record(&mut self, label: &str, old: Model) {
        if old != self.model {
            self.tweak = false;
            self.undo.push((label.into(), old));
            if self.undo.len() > 200 {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
    }
    /// Fügt einen Schritt an. Scheitert er, bleibt alles beim Alten.
    pub fn add(&mut self, label: &str, kind: Kind) -> Result<u32, Error> {
        let old = self.model.clone();
        let id = self.model.push(kind);
        self.update();
        if let Some(e) = self.error(id).cloned() {
            self.model = old;
            self.update();
            return Err(e);
        }
        self.record(label, old);
        Ok(id)
    }
    /// Ersetzt einen Schritt, wenn er danach noch gelingt.
    pub fn replace(&mut self, label: &str, id: u32, kind: Kind) -> Result<(), Error> {
        let old = self.model.clone();
        self.model.step_mut(id).ok_or(Error::Pick)?.kind = kind;
        self.update();
        if let Some(e) = self.error(id).cloned() {
            self.model = old;
            self.update();
            return Err(e);
        }
        self.record(label, old);
        Ok(())
    }
    pub fn can_undo(&self) -> Option<&str> {
        self.undo.last().map(|u| u.0.as_str())
    }
    pub fn can_redo(&self) -> Option<&str> {
        self.redo.last().map(|u| u.0.as_str())
    }
    pub fn undo(&mut self) -> bool {
        self.tweak = false;
        let Some((l, m)) = self.undo.pop() else { return false };
        self.redo.push((l, std::mem::replace(&mut self.model, m)));
        self.update();
        true
    }
    pub fn redo(&mut self) -> bool {
        let Some((l, m)) = self.redo.pop() else { return false };
        self.undo.push((l, std::mem::replace(&mut self.model, m)));
        self.update();
        true
    }
    pub fn changes(&self) -> usize {
        self.undo.len()
    }
    /// Schritte, die sich auf diesen beziehen.
    pub fn users(&self, id: u32) -> Vec<u32> {
        self.model.steps.iter().filter(|s| s.id != id && uses(&s.kind).contains(&id)).map(|s| s.id).collect()
    }
    /// Verschiebt einen Schritt; nie vor einen, den er braucht.
    pub fn reorder(&mut self, label: &str, id: u32, to: usize) -> bool {
        let Some(from) = self.model.steps.iter().position(|s| s.id == id) else { return false };
        let to = to.min(self.model.steps.len() - 1);
        let needs = uses(&self.model.steps[from].kind);
        let bad = self.model.steps[to.min(from)..=to.max(from)].iter().any(|s| s.id != id && if to < from { needs.contains(&s.id) } else { uses(&s.kind).contains(&id) });
        if bad || from == to {
            return false;
        }
        self.edit(label, |m| {
            let s = m.steps.remove(from);
            m.steps.insert(to, s);
        });
        true
    }
}
/// Schritte, auf die sich eine Angabe direkt bezieht.
pub fn uses(k: &Kind) -> Vec<u32> {
    let mut v = vec![];
    fn plane(p: &PlaneRef, v: &mut Vec<u32>) {
        match p {
            PlaneRef::Made(i) => v.push(*i),
            PlaneRef::Face(f) => v.push(f.body.0),
            _ => {}
        }
    }
    fn axis(a: &AxisRef, v: &mut Vec<u32>) {
        match a {
            AxisRef::Made(i) | AxisRef::Line(i, _) => v.push(*i),
            AxisRef::Face(f) => v.push(f.body.0),
            AxisRef::Edge(f) => v.push(f.body.0),
            _ => {}
        }
    }
    let ids = |b: &[BodyId], v: &mut Vec<u32>| v.extend(b.iter().map(|b| b.0));
    match k {
        Kind::Sketch { sketch } => {
            plane(&sketch.on, &mut v);
            v.extend(sketch.curves.values().filter_map(|c| if let Shape::Fixed { link: Some(e), .. } = &c.shape { Some(e.body.0) } else { None }));
        }
        Kind::Extrude { sketch, extent, targets, .. } => {
            v.push(*sketch);
            if let Extent::ToFace(f) = extent {
                v.push(f.body.0);
            }
            ids(targets, &mut v);
        }
        Kind::Revolve { sketch, axis: a, targets, .. } => {
            v.push(*sketch);
            axis(a, &mut v);
            ids(targets, &mut v);
        }
        Kind::Sweep { sketch, path, targets, .. } => {
            v.extend([*sketch, *path]);
            ids(targets, &mut v);
        }
        Kind::Loft { sections, targets, .. } => {
            v.extend(sections.iter().map(|s| s.0));
            ids(targets, &mut v);
        }
        Kind::Primitive { on, targets, .. } | Kind::Coil { on, targets, .. } => {
            plane(on, &mut v);
            ids(targets, &mut v);
        }
        Kind::Hole { spots, targets, .. } | Kind::Part { spots, targets, .. } => {
            match spots {
                Spots::Sketch { sketch, .. } => v.push(*sketch),
                Spots::On { plane: p, .. } => plane(p, &mut v),
            }
            ids(targets, &mut v);
        }
        Kind::Rib { sketch, targets, .. } => {
            v.push(*sketch);
            ids(targets, &mut v);
        }
        Kind::Thread { face, .. } | Kind::LayFlat { face, .. } => v.push(face.body.0),
        Kind::Fillet { edges, .. } | Kind::Chamfer { edges, .. } => v.extend(edges.iter().map(|e| e.body.0)),
        Kind::Shell { body, open, .. } => {
            v.push(body.0);
            v.extend(open.iter().map(|f| f.body.0));
        }
        Kind::Draft { faces, plane: p, .. } => {
            v.extend(faces.iter().map(|f| f.body.0));
            plane(p, &mut v);
        }
        Kind::PushPull { faces, .. } => v.extend(faces.iter().map(|f| f.body.0)),
        Kind::Combine { target, tools, .. } => {
            v.push(target.0);
            ids(tools, &mut v);
        }
        Kind::Split { bodies, by, .. } => {
            ids(bodies, &mut v);
            plane(by, &mut v);
        }
        Kind::Move { bodies, axis: a, .. } => {
            ids(bodies, &mut v);
            axis(a, &mut v);
        }
        Kind::Scale { bodies, .. } | Kind::Remove { bodies } => ids(bodies, &mut v),
        Kind::Mirror { items, plane: p, .. } => {
            ids(&items.bodies, &mut v);
            v.extend(&items.steps);
            plane(p, &mut v);
        }
        Kind::PatternRect { items, a, b, .. } => {
            ids(&items.bodies, &mut v);
            v.extend(&items.steps);
            axis(a, &mut v);
            if let Some(b) = b {
                axis(&b.0, &mut v);
            }
        }
        Kind::PatternCirc { items, axis: a, .. } => {
            ids(&items.bodies, &mut v);
            v.extend(&items.steps);
            axis(a, &mut v);
        }
        Kind::Plane { def } => match def {
            PlaneDef::Offset(p, _) => plane(p, &mut v),
            PlaneDef::Angle(p, a, _) => {
                plane(p, &mut v);
                axis(a, &mut v);
            }
            PlaneDef::Middle(p, q) => {
                plane(p, &mut v);
                plane(q, &mut v);
            }
            PlaneDef::Points(..) => {}
        },
        Kind::Axis { def } => axis(def, &mut v),
        Kind::Relief { on, .. } | Kind::Canvas { on, .. } => plane(on, &mut v),
        Kind::Mesh { .. } => {}
    }
    v.retain(|i| *i != 0);
    v.sort_unstable();
    v.dedup();
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sketch::Gauge;

    fn near(a: f64, b: f64, tol: f64) {
        assert!((a - b).abs() <= tol * b.abs().max(1.0), "{a} statt {b}");
    }
    fn vol(d: &Design) -> f64 {
        d.state().bodies.iter().map(|b| b.solid.mass().volume).sum()
    }
    fn json(d: &mut Design, s: &str) -> u32 {
        let k: Kind = serde_json::from_str(s).unwrap_or_else(|e| panic!("{e}: {s}"));
        d.add("", k).unwrap_or_else(|e| panic!("{e}: {s}"))
    }

    #[test]
    fn parametric_part() {
        let mut d = Design::default();
        d.edit("", |m| m.params = vec![Param { name: "breite".into(), expr: "40".into(), note: String::new() }, Param { name: "wand".into(), expr: "2".into(), note: String::new() }]);
        let mut s = Sketch::new(PlaneRef::Xy);
        let l = s.add_rect([0.0, 0.0], [30.0, 20.0]);
        let ([a, b], [_, c]) = (s.ends(l[0]).unwrap(), s.ends(l[1]).unwrap());
        s.weld(crate::sketch::ORIGIN, a);
        s.dim(Gauge::Dist(crate::sketch::ORIGIN, b), "breite");
        s.dim(Gauge::Dist(b, c), "breite / 2");
        let sk = d.add("", Kind::Sketch { sketch: s }).unwrap();
        let ex = json(&mut d, &format!(r#"{{"type":"extrude","sketch":{sk},"extent":{{"dist":"15"}}}}"#));
        near(vol(&d), 40.0 * 20.0 * 15.0, 1e-9);
        let st = d.state();
        let body = &st.bodies[0];
        let edges: Vec<EdgeRef> = body.solid.edges().iter().filter(|e| { let p = body.solid.edge_pts(e); (p[0][2] - p[1][2]).abs() > 1.0 }).map(|e| EdgeRef::to(body.id, &body.solid, e)).collect();
        d.add("", Kind::Fillet { edges, r: "3".into() }).unwrap();
        json(&mut d, r#"{"type":"shell","open":[{"at":[20,10,15]}],"t":"wand"}"#);
        json(&mut d, r#"{"type":"hole","spots":{"on":{"plane":{"face":{"at":[20,10,2]}},"at":[["breite/2","breite/4"]]}},"d":"5"}"#);
        let area = |a: f64, b: f64, r: f64| a * b - (4.0 - PI) * r * r;
        let want = |w: f64| area(w, w / 2.0, 3.0) * 15.0 - area(w - 4.0, w / 2.0 - 4.0, 1.0) * 13.0 - PI * 6.25 * 2.0;
        near(vol(&d), want(40.0), 3e-3);
        // Alles folgt dem Parameter.
        d.edit("", |m| m.params[0].expr = "70".into());
        assert_eq!(d.errors.iter().flatten().count(), 0, "{:?}", d.errors);
        near(vol(&d), want(70.0), 3e-3);
        assert!(d.undo());
        near(vol(&d), want(40.0), 3e-3);
        assert!(d.redo() && !d.redo());
        assert_eq!(d.users(sk), vec![ex]);
        assert!(!d.reorder("", ex, 0));
        // Zeitmarke und Unterdrücken.
        d.edit("", |m| m.upto = Some(2));
        near(vol(&d), 70.0 * 35.0 * 15.0, 1e-9);
        d.edit("", |m| m.upto = None);
        d.edit("", |m| m.steps[4].off = true);
        assert!(vol(&d) > want(70.0));
        // Speichern und Laden der Schritte.
        let text = serde_json::to_string(&d.model).unwrap();
        let back: Model = serde_json::from_str(&text).unwrap();
        assert_eq!(back, d.model);
        near(vol(&Design::new(back)), vol(&d), 1e-12);
    }
    #[test]
    fn operations_and_patterns() {
        let mut d = Design::default();
        json(&mut d, r#"{"type":"primitive","shape":"box","size":["60","60","5"]}"#);
        let h = json(&mut d, r#"{"type":"hole","spots":{"on":{"plane":{"face":{"at":[0,0,5]}},"at":[["20","0"]]}},"d":"4","kind":{"bore":{"d":"8","depth":"2"}}}"#);
        let one = 18000.0 - vol(&d);
        near(one, PI * (4.0 * 3.0 + 16.0 * 2.0), 3e-3);
        json(&mut d, &format!(r#"{{"type":"pattern_circ","items":{{"steps":[{h}]}},"axis":"z","n":"6","angle":"360"}}"#));
        near(18000.0 - vol(&d), one * 6.0, 1e-6);
        json(&mut d, r#"{"type":"primitive","shape":"cylinder","on":{"face":{"at":[0,0,5]}},"size":["10","20","0"],"op":"join"}"#);
        assert_eq!(d.state().bodies.len(), 1);
        json(&mut d, r#"{"type":"thread","face":{"at":[5,0,15]},"pitch":"1.5","play":"0.2"}"#);
        json(&mut d, r#"{"type":"primitive","shape":"box","at":["100","0","0"],"size":["10","10","10"],"op":"join"}"#);
        assert_eq!(d.state().bodies.len(), 2);
        let id = d.state().bodies[1].id;
        json(&mut d, &format!(r#"{{"type":"mirror","items":{{"bodies":[[{},{}]]}},"plane":"yz"}}"#, id.0, id.1));
        assert_eq!(d.state().bodies.len(), 3);
        json(&mut d, r#"{"type":"split","by":{"free":{"o":[0,0,7],"x":[1,0,0],"y":[0,1,0]}}}"#);
        assert_eq!(d.state().bodies.len(), 6);
        // Ein Schnitt ins Leere wird abgelehnt und ändert nichts.
        let n = d.model.steps.len();
        let miss: Kind = serde_json::from_str(r#"{"type":"primitive","shape":"sphere","at":["0","0","500"],"size":["5","0","0"],"op":"cut"}"#).unwrap();
        assert_eq!(d.add("", miss), Err(Error::Nothing));
        assert_eq!(d.model.steps.len(), n);
        assert!(d.state().bodies.iter().all(|b| b.solid.check().is_ok()));
    }
    #[test]
    fn walls_pins_and_stock_parts() {
        let mut d = Design::default();
        let s = json(&mut d, r#"{"type":"sketch","sketch":{"on":"xy","points":{"10":[0,0],"11":[40,0],"12":[40,30]},"curves":{"13":{"line":{"a":10,"b":11},"aux":false},"14":{"line":{"a":11,"b":12},"aux":false}},"next":20}}"#);
        json(&mut d, &format!(r#"{{"type":"extrude","sketch":{s},"extent":{{"dist":10}},"thin":{{"t":2}}}}"#));
        near(vol(&d), 70.0 * 2.0 * 10.0, 1e-6);
        let mut d = Design::default();
        json(&mut d, r#"{"type":"primitive","shape":"box","size":[100,30,20]}"#);
        json(&mut d, r#"{"type":"split","by":"yz","pins":{"n":2,"d":5,"depth":6,"play":0.3}}"#);
        assert_eq!(d.state().bodies.len(), 4);
        json(&mut d, r#"{"type":"lay_flat","face":{"body":[1,0],"at":[0,0,0]},"down":[1,0,0]}"#);
        near(d.state().bodies[0].solid.bounds().size()[2], 50.0, 1e-6);
        let mut d = Design::default();
        json(&mut d, r#"{"type":"primitive","shape":"box","size":[40,40,10]}"#);
        let p = json(&mut d, r#"{"type":"part","spots":{"on":{"plane":{"free":{"o":[0,0,10],"x":[1,0,0],"y":[0,1,0]}},"at":[[-10,0],[10,0]]}},"kind":"nut","size":"M3"}"#);
        let st = d.state();
        assert_eq!(st.bodies.iter().map(|b| b.id).collect::<Vec<_>>(), [BodyId(1, 0), BodyId(p, 1000), BodyId(p, 1001)]);
        assert!(d.errors.iter().all(Option::is_none));
    }
    #[test]
    fn sweeps_threads_planes() {
        let mut d = Design::default();
        let mut p = Sketch::new(PlaneRef::Xz);
        let a = p.add_line([0.0, 0.0], [0.0, 30.0]);
        let e = p.ends(a).unwrap()[1];
        p.add_line(crate::sketch::At::Old(e), [30.0, 50.0]);
        let path = d.add("", Kind::Sketch { sketch: p }).unwrap();
        let mut c = Sketch::new(PlaneRef::Xy);
        c.add_circle([0.0, 0.0], 3.0);
        c.add_circle([0.0, 0.0], 2.0);
        let c = d.add("", Kind::Sketch { sketch: c }).unwrap();
        json(&mut d, &format!(r#"{{"type":"sweep","sketch":{c},"path":{path}}}"#));
        near(vol(&d), PI * 5.0 * (30.0 + 1300f64.sqrt()), 5e-3);
        let pl = json(&mut d, r#"{"type":"plane","def":{"offset":["xy","100"]}}"#);
        json(&mut d, &format!(r#"{{"type":"primitive","shape":"prism","on":{{"made":{pl}}},"size":["6","10","6"]}}"#));
        let b = d.state().bodies[1].id;
        json(&mut d, r#"{"type":"hole","spots":{"on":{"plane":{"face":{"at":[0,0,106]}},"at":[["0","0"]]}},"d":"6","thread":"1"}"#);
        near(d.state().body(b).unwrap().solid.bounds().max[2], 106.0, 1e-9);
        json(&mut d, &format!(r#"{{"type":"lay_flat","face":{{"body":[{},{}],"at":[0,5,103]}}}}"#, b.0, b.1));
        near(d.state().body(b).unwrap().solid.bounds().min[2], 0.0, 1e-9);
        // Bis zu einer schrägen Fläche ziehen.
        let mut d = Design::default();
        json(&mut d, r#"{"type":"primitive","shape":"wedge","size":["20","20","10"]}"#);
        let mut s = Sketch::new(PlaneRef::Xy);
        s.add_rect([-8.0, 30.0], [8.0, 40.0]);
        let s = d.add("", Kind::Sketch { sketch: s }).unwrap();
        json(&mut d, &format!(r#"{{"type":"extrude","sketch":{s},"extent":{{"to_face":{{"at":[0,0,5]}}}}}}"#));
        near(d.state().bodies[1].solid.mass().volume, 16.0 * 10.0 * 5.0, 1e-6);
        let names = Kind::NAMES.map(|n| n.0);
        for s in &d.model.steps {
            assert_eq!(serde_json::to_value(&s.kind).unwrap()["type"], names[s.kind.index()]);
        }
    }
}

#[cfg(test)]
mod rename_tests {
    use super::*;
    #[test]
    fn parameters_are_renamed_everywhere() {
        let mut d = Design::default();
        d.edit("p", |m| m.params.push(Param { name: "w".into(), expr: 10.0.into(), note: "w".into() }));
        let id = d.add("b", Kind::Primitive { shape: Prim::Box, on: PlaneRef::Xy, at: [0.0.into(), 0.0.into(), 0.0.into()], turn: 0.0.into(), size: ["w * 2".into(), "w".into(), 5.0.into()], op: Op::New, targets: vec![] });
        let id = id.unwrap();
        d.edit("n", |m| m.step_mut(id).unwrap().name = "w".into());
        assert!(!d.rename_param("r", 0, "2x") && d.rename_param("r", 0, "breite"));
        let s = d.model.step(id).unwrap();
        assert!(matches!(&s.kind, Kind::Primitive { size, .. } if size[0].0 == "breite * 2") && s.name == "w" && d.model.params[0].note == "w");
        assert!((d.state().bodies[0].solid.mass().volume - 1000.0).abs() < 1e-6);
        for i in 0..3 {
            d.tweak("t", |m| m.params[0].expr = (f64::from(i) + 1.0).into());
        }
        d.undo();
        assert_eq!(d.vars.0["breite"], 10.0);
    }
}
