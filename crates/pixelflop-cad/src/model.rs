//! Das Modell: Parameter und eine Folge von Schritten, aus denen die Körper jederzeit neu entstehen.

use crate::Error;
use crate::blend::{Cut, blend};
use crate::faces;
use crate::frame::{self, Member, Profile};
use crate::house::{self, Sign};
use crate::gears::{self, Belt, Gear, GearKind};
use crate::joints::{self, Boss, Cell, Snap, Wrap};
use crate::scan;
use crate::expr::{self, Num, Param, Vars};
use crate::make::{self, Loop, Prim, Region, Wire};
use crate::math::*;
use crate::metal;
use crate::route;
use crate::offset::{Shift, pull, shell, shift_faces};
use crate::roof;
use crate::parts::{self, Item, PinKind, Stock};
use crate::refs::{AxisRef, BodyId, EdgeRef, FaceRef, PlaneRef, PointRef};
use crate::region::{RegionRef, merge};
use crate::sketch::{Curve, Id, Shape, Sketch};
use crate::solid::{Name, Op, Solid, Surf, boolean, unite};
use crate::surface;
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
    /// Durch drei gewählte Punkte.
    Through(PointRef, PointRef, PointRef),
    /// Berührt eine runde Fläche, um ihre Achse gedreht.
    Tangent(FaceRef, Num),
    /// Quer zu einem Weg nach so viel Prozent seiner Länge.
    Path { sketch: u32, #[serde(default)] curves: Vec<Id>, at: Num },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointDef {
    At([Num; 3]),
    On(PointRef),
    /// Wo eine Achse eine Ebene trifft.
    Meet(AxisRef, PlaneRef),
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
fn none3(v: &[Num; 3]) -> bool {
    *v == zero3()
}
/// Drehung aus Winkeln in Grad, nacheinander um die festen Achsen X, Y und Z.
pub fn spun(w: V3) -> Map {
    (0..3).fold(Map::ONE, |m, i| {
        let mut k = [0.0; 3];
        k[i] = 1.0;
        m.then(&Map::turn([0.0; 3], k, w[i].to_radians()))
    })
}
/// Winkel in Grad zu einer Drehung, Umkehrung von `spun`.
pub fn spun_by(m: &Map) -> V3 {
    crate::robot::rpy(m).map(f64::to_degrees)
}
fn ten() -> Num {
    "10".into()
}
fn twenty() -> Num {
    "20".into()
}
fn tight() -> Num {
    "0.01".into()
}
fn three() -> u8 {
    3
}
fn one() -> Num {
    "1".into()
}
fn two() -> Num {
    "2".into()
}
fn hundred() -> Num {
    "100".into()
}
fn right() -> Num {
    "90".into()
}
/// Lage der ungedehnten Faser in üblichem Stahlblech.
fn neutral() -> Num {
    "0.44".into()
}
fn zero2() -> [Num; 2] {
    [zero(), zero()]
}
fn zero4() -> [Num; 4] {
    [zero(), zero(), zero(), zero()]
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
        /// Weitere runde Flächen, die dasselbe Gewinde bekommen.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        more: Vec<FaceRef>,
        pitch: Num,
        #[serde(default)]
        left: bool,
        #[serde(default = "zero")]
        play: Num,
    },
    /// `r2` ist der Radius am anderen Ende eines Kantenzugs.
    Fillet { edges: Vec<EdgeRef>, r: Num, #[serde(default, skip_serializing_if = "Option::is_none")] r2: Option<Num> },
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
        /// Drehung um die eigene Mitte in Grad, nacheinander um X, Y und Z.
        #[serde(default = "zero3", skip_serializing_if = "none3")]
        spin: [Num; 3],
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
    /// Biegt, verdreht, verjüngt oder streckt Körper entlang einer Achse.
    Warp {
        #[serde(default)]
        bodies: Vec<BodyId>,
        #[serde(default)]
        how: crate::warp::Warp,
        /// Nur die Richtung zählt, die Mittellinie läuft durch die Mitte der Körper.
        #[serde(default)]
        axis: AxisRef,
        v: Num,
        /// Seite, zu der gebogen wird, in Grad um die Achse.
        #[serde(default = "zero")]
        turn: Num,
        /// Bereich entlang der Achse in Prozent.
        #[serde(default = "zero")]
        from: Num,
        #[serde(default = "hundred")]
        to: Num,
        #[serde(default)]
        slim: bool,
    },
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
        /// Abstand zur Fläche, etwa für eine Scheibe darunter.
        #[serde(default = "zero")]
        lift: Num,
        #[serde(default)]
        targets: Vec<BodyId>,
    },
    /// Entfernt Flächen; die Nachbarn schließen die Lücke.
    DeleteFace { faces: Vec<FaceRef> },
    /// Teilt Flächen an einer Ebene oder an den Linien einer Skizze.
    SplitFace {
        faces: Vec<FaceRef>,
        #[serde(default)]
        by: PlaneRef,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sketch: Option<u32>,
    },
    /// Verlegt Flächen auf eine Ebene.
    ReplaceFace { faces: Vec<FaceRef>, by: PlaneRef },
    Dome { faces: Vec<FaceRef>, h: Num },
    /// Hebt Profile auf einer Fläche an oder senkt sie mit negativer Höhe ein.
    Emboss { sketch: u32, #[serde(default)] profiles: Vec<RegionRef>, face: FaceRef, h: Num },
    /// Schneidet Ecken im Abstand `a` ab.
    Corner { at: Vec<PointRef>, a: Num },
    /// Räume zwischen Körpern als neue Körper; ohne Punkte alle.
    Cells {
        #[serde(default)]
        bodies: Vec<BodyId>,
        #[serde(default)]
        at: Vec<V3>,
        #[serde(default)]
        join: bool,
        #[serde(default)]
        keep: bool,
    },
    Hull {
        #[serde(default)]
        bodies: Vec<BodyId>,
        #[serde(default)]
        shape: Wrap,
        #[serde(default = "zero")]
        gap: Num,
        #[serde(default)]
        keep: bool,
    },
    Fingers { a: BodyId, b: BodyId, n: Num, #[serde(default = "zero")] play: Num },
    /// Zapfen an einer Stirnfläche und Schlitze im Gegenstück; Länge 0 reicht hindurch.
    Tabs { face: FaceRef, into: BodyId, n: Num, w: Num, #[serde(default = "zero")] len: Num, #[serde(default = "zero")] play: Num },
    /// Freistiche für runde Fräser.
    Dogbone { edges: Vec<EdgeRef>, d: Num, #[serde(default)] side: bool },
    Boss {
        spots: Spots,
        d: Num,
        h: Num,
        hole: Num,
        /// 0 geht bis zum Boden.
        #[serde(default = "zero")]
        deep: Num,
        #[serde(default = "zero")]
        draft: Num,
        #[serde(default = "zero")]
        ribs: Num,
        #[serde(default = "zero")]
        reach: Num,
        #[serde(default)]
        flip: bool,
        #[serde(default)]
        targets: Vec<BodyId>,
    },
    /// Steg oder Nut entlang eines umlaufenden Rands.
    Lip { faces: Vec<FaceRef>, w: Num, h: Num, #[serde(default = "zero")] play: Num, #[serde(default)] groove: bool, #[serde(default)] outside: bool },
    Snap {
        spots: Spots,
        #[serde(default = "zero")]
        turn: Num,
        w: Num,
        t: Num,
        len: Num,
        hook: Num,
        angle: Num,
        #[serde(default)]
        flip: bool,
        /// Körper, die eine passende Aussparung bekommen.
        #[serde(default)]
        into: Vec<BodyId>,
        #[serde(default = "zero")]
        play: Num,
        #[serde(default)]
        targets: Vec<BodyId>,
    },
    Gear {
        #[serde(default)]
        on: PlaneRef,
        #[serde(default = "zero3")]
        at: [Num; 3],
        #[serde(default = "zero")]
        turn: Num,
        #[serde(default)]
        kind: GearKind,
        m: Num,
        z: Num,
        width: Num,
        #[serde(default = "twenty")]
        angle: Num,
        #[serde(default = "zero")]
        helix: Num,
        #[serde(default)]
        double: bool,
        #[serde(default = "zero")]
        bore: Num,
        #[serde(default = "zero")]
        play: Num,
        #[serde(default)]
        op: Op,
        #[serde(default)]
        targets: Vec<BodyId>,
    },
    Pulley {
        #[serde(default)]
        on: PlaneRef,
        #[serde(default = "zero3")]
        at: [Num; 3],
        #[serde(default = "zero")]
        turn: Num,
        #[serde(default)]
        belt: Belt,
        z: Num,
        width: Num,
        #[serde(default = "zero")]
        flange: Num,
        #[serde(default = "zero")]
        bore: Num,
        #[serde(default = "zero")]
        play: Num,
        #[serde(default)]
        op: Op,
        #[serde(default)]
        targets: Vec<BodyId>,
    },
    /// Baustein aus einem Skript. Das Skript liegt im Modell, damit die Datei überall gleich aussieht.
    Brick {
        code: String,
        /// Funktion im Skript.
        part: String,
        #[serde(default)]
        on: PlaneRef,
        #[serde(default = "zero3")]
        at: [Num; 3],
        #[serde(default = "zero")]
        turn: Num,
        #[serde(default)]
        values: BTreeMap<String, Num>,
        #[serde(default)]
        op: Op,
        #[serde(default)]
        targets: Vec<BodyId>,
    },
    /// Welle mit Keilen, beim Ausschneiden eine Nabe mit Spiel.
    Splined {
        #[serde(default)]
        on: PlaneRef,
        #[serde(default = "zero3")]
        at: [Num; 3],
        #[serde(default = "zero")]
        turn: Num,
        n: Num,
        inner: Num,
        outer: Num,
        b: Num,
        len: Num,
        #[serde(default = "zero")]
        play: Num,
        #[serde(default)]
        op: Op,
        #[serde(default)]
        targets: Vec<BodyId>,
    },
    /// Decke auf Wänden oder Bodenplatte darunter. Ohne Angabe gelten die obersten Wände.
    Slab {
        #[serde(default)]
        walls: Vec<BodyId>,
        t: Num,
        #[serde(default = "zero")]
        over: Num,
        #[serde(default)]
        below: bool,
    },
    /// Dach über Wänden.
    Roof {
        #[serde(default)]
        walls: Vec<BodyId>,
        #[serde(default)]
        shape: crate::roof::Shape,
        pitch: Num,
        #[serde(default = "zero")]
        over: Num,
        t: Num,
        #[serde(default)]
        turn: u8,
        /// Wände bis unter das Dach ziehen.
        #[serde(default = "yes")]
        ends: bool,
    },
    Stairs {
        #[serde(default)]
        on: PlaneRef,
        #[serde(default = "zero3")]
        at: [Num; 3],
        #[serde(default = "zero")]
        turn: Num,
        #[serde(default)]
        plan: crate::stairs::Plan,
        rise: Num,
        width: Num,
        going: Num,
        /// Zahl der Steigungen; 0 wählt sie nach der Höhe.
        #[serde(default = "zero")]
        n: Num,
        #[serde(default)]
        solid: bool,
        #[serde(default)]
        right: bool,
        #[serde(default)]
        rail: crate::stairs::Rail,
        /// Decken darüber öffnen.
        #[serde(default = "yes")]
        cut: bool,
    },
    /// Möbel oder Sanitärteil.
    Furnish {
        piece: crate::furnish::Piece,
        #[serde(default)]
        on: PlaneRef,
        #[serde(default = "zero3")]
        at: [Num; 3],
        #[serde(default = "zero")]
        turn: Num,
        size: [Num; 3],
    },
    /// Macht aus jeder Kante eines Körpers einen runden Stab.
    Struts {
        #[serde(default)]
        bodies: Vec<BodyId>,
        #[serde(default = "two")]
        d: Num,
        /// Alle Kanten des Netzes statt nur der sichtbaren.
        #[serde(default)]
        mesh: bool,
        #[serde(default)]
        keep: bool,
    },
    /// Netz aufräumen: Krümel, Dreieckszahl, glatte Flächen. 0 lässt den jeweiligen Schritt aus.
    MeshFix {
        #[serde(default)]
        bodies: Vec<BodyId>,
        #[serde(default = "zero")]
        crumbs: Num,
        #[serde(default = "zero")]
        tol: Num,
        #[serde(default = "zero")]
        smooth: Num,
    },
    PatternPath {
        items: Items,
        path: u32,
        #[serde(default)]
        curves: Vec<Id>,
        n: Num,
        /// Fester Abstand statt gleichmäßiger Verteilung.
        #[serde(default)]
        gap: Option<Num>,
        /// Kopien drehen sich mit dem Weg.
        #[serde(default)]
        align: bool,
    },
    PatternPoints { items: Items, sketch: u32 },
    /// Grundblech: geschlossene Kontur als Platte oder offener Linienzug als gebogenes Profil.
    Sheet {
        sketch: u32,
        #[serde(default)]
        profiles: Vec<RegionRef>,
        /// Offener Linienzug.
        #[serde(default)]
        curves: Vec<Id>,
        #[serde(default = "twenty")]
        width: Num,
        t: Num,
        #[serde(default = "one")]
        r: Num,
        /// Material auf der anderen Seite der Skizze.
        #[serde(default)]
        flip: bool,
        #[serde(default)]
        op: Op,
        #[serde(default)]
        targets: Vec<BodyId>,
    },
    /// Laschen an Blechkanten.
    Flange {
        edges: Vec<EdgeRef>,
        len: Num,
        #[serde(default = "right")]
        angle: Num,
        #[serde(default = "one")]
        r: Num,
        #[serde(default = "zero2")]
        gap: [Num; 2],
        #[serde(default)]
        seat: metal::Seat,
        #[serde(default = "zero")]
        relief: Num,
    },
    /// Biegt ein Blech an einer Linie.
    Fold {
        face: FaceRef,
        line: AxisRef,
        #[serde(default = "right")]
        angle: Num,
        #[serde(default = "one")]
        r: Num,
        #[serde(default = "neutral")]
        k: Num,
        /// Die andere Seite der Linie bewegt sich.
        #[serde(default)]
        flip: bool,
    },
    /// Blech flach auslegen.
    Unfold {
        face: FaceRef,
        #[serde(default = "neutral")]
        k: Num,
        /// Das gebogene Teil bleibt, die Abwicklung liegt daneben.
        #[serde(default)]
        keep: bool,
    },
    /// Profile entlang von Skizzenlinien und Körperkanten.
    Frame {
        #[serde(default)]
        sketch: Option<u32>,
        #[serde(default)]
        curves: Vec<Id>,
        #[serde(default)]
        edges: Vec<EdgeRef>,
        #[serde(default)]
        profile: Profile,
        #[serde(default = "zero4")]
        size: [Num; 4],
        /// Eigener Querschnitt aus dieser Skizze.
        #[serde(default)]
        own: Option<u32>,
        #[serde(default = "zero")]
        turn: Num,
        #[serde(default)]
        corner: frame::Corner,
        /// Der Körper, dessen Kanten den Rahmen vorgeben, verschwindet.
        #[serde(default)]
        drop: bool,
    },
    /// Rohr oder Kabel durch Punkte oder entlang einer Skizze.
    Route {
        #[serde(default)]
        sketch: Option<u32>,
        #[serde(default)]
        curves: Vec<Id>,
        #[serde(default)]
        points: Vec<PointRef>,
        d: Num,
        #[serde(default = "zero")]
        wall: Num,
        /// Biegeradius der Mittellinie.
        #[serde(default = "ten")]
        r: Num,
        /// Weicher Verlauf statt gerader Stücke.
        #[serde(default)]
        soft: bool,
        #[serde(default = "zero")]
        sag: Num,
    },
    /// Schweißnaht an Kanten.
    Weld {
        edges: Vec<EdgeRef>,
        a: Num,
        /// Länge und Lücke einer unterbrochenen Naht.
        #[serde(default)]
        dash: Option<[Num; 2]>,
    },
    /// Waben und andere Öffnungen in einer Fläche.
    Grid {
        sketch: u32,
        #[serde(default)]
        profiles: Vec<RegionRef>,
        #[serde(default)]
        cell: Cell,
        size: Num,
        wall: Num,
        #[serde(default = "zero")]
        border: Num,
        /// Nur ganze Öffnungen.
        #[serde(default)]
        whole: bool,
        #[serde(default)]
        depth: Option<Num>,
        #[serde(default)]
        flip: bool,
        #[serde(default)]
        targets: Vec<BodyId>,
    },
    Point { def: PointDef },
    /// Fläche aus Linien, quer zur Skizze gezogen; `b` ist die Strecke zur anderen Seite.
    SkinPull {
        sketch: u32,
        #[serde(default)]
        curves: Vec<Id>,
        a: Num,
        #[serde(default = "zero")]
        b: Num,
        #[serde(default = "zero")]
        taper: Num,
    },
    SkinTurn {
        sketch: u32,
        #[serde(default)]
        curves: Vec<Id>,
        #[serde(default)]
        axis: AxisRef,
        angle: Num,
    },
    SkinSweep {
        sketch: u32,
        #[serde(default)]
        curves: Vec<Id>,
        path: u32,
        #[serde(default)]
        way: Vec<Id>,
        #[serde(default = "zero")]
        twist: Num,
    },
    SkinLoft {
        /// Skizzen der Reihe nach, jede mit einem Linienzug.
        sections: Vec<(u32, Vec<Id>)>,
        #[serde(default)]
        smooth: bool,
    },
    /// Füllt einen geschlossenen Rand aus Linien oder Kanten.
    SkinFill {
        #[serde(default)]
        sketch: Option<u32>,
        #[serde(default)]
        curves: Vec<Id>,
        #[serde(default)]
        edges: Vec<EdgeRef>,
        /// Höhe der Wölbung in der Mitte.
        #[serde(default = "zero")]
        rise: Num,
    },
    SkinCopy { faces: Vec<FaceRef>, #[serde(default = "zero")] d: Num },
    /// Verbindet Flächen an ihren Rändern; ein geschlossenes Ergebnis wird ein Körper.
    Stitch { #[serde(default)] bodies: Vec<BodyId>, #[serde(default = "tight")] tol: Num },
    Extend { edges: Vec<EdgeRef>, d: Num },
    Thicken {
        #[serde(default)]
        bodies: Vec<BodyId>,
        /// Dicke auf der Vorder- und auf der Rückseite.
        a: Num,
        #[serde(default = "zero")]
        b: Num,
        #[serde(default)]
        op: Op,
        #[serde(default)]
        targets: Vec<BodyId>,
    },
    /// Schneidet Flächen oder Körper an einer Ebene, einer Fläche oder einem Körper ab.
    Trim {
        bodies: Vec<BodyId>,
        #[serde(default)]
        by: PlaneRef,
        /// Fläche oder Körper als Schere statt der Ebene.
        #[serde(default)]
        tool: Option<BodyId>,
        #[serde(default)]
        keep: Keep,
        /// Die Schere verschwindet danach.
        #[serde(default)]
        drop: bool,
    },
    /// Weiche Form aus einem groben Netz.
    Cage {
        cage: crate::cage::Cage,
        #[serde(default = "three")]
        fine: u8,
        #[serde(default)]
        op: Op,
        #[serde(default)]
        targets: Vec<BodyId>,
    },
    /// Pinselstriche auf einem Körper.
    Clay {
        #[serde(default)]
        body: BodyId,
        #[serde(default)]
        strokes: Vec<crate::clay::Stroke>,
        /// Kantenlänge der Dreiecke unter dem Pinsel; 0 richtet sich nach der Größe.
        #[serde(default = "zero")]
        fine: Num,
    },
    /// Körper aus einer Punktwolke.
    Cloud {
        blob: u32,
        /// Maßstab, etwa 1000 für Wolken in Metern.
        #[serde(default = "one")]
        k: Num,
        /// Feinheit in mm.
        edge: Num,
        /// Größte Abweichung beim Verringern der Dreiecke.
        #[serde(default = "zero")]
        tol: Num,
        /// Größte Abweichung, bis zu der Flächen als eben oder rund gelten.
        #[serde(default = "zero")]
        smooth: Num,
    },
    /// Wände entlang der Linien einer Skizze.
    Wall {
        sketch: u32,
        #[serde(default)]
        curves: Vec<Id>,
        t: Num,
        h: Num,
        /// -1 links der Linie, 0 mittig, 1 rechts.
        #[serde(default)]
        side: i8,
    },
    /// Tür, Fenster oder Durchbruch in einer Wand.
    Opening {
        spots: Spots,
        #[serde(default)]
        fit: crate::house::Fit,
        w: Num,
        h: Num,
        /// Höhe der Unterkante über dem Fuß der Wand.
        #[serde(default = "zero")]
        sill: Num,
        #[serde(default = "one")]
        panes: Num,
        #[serde(default)]
        left: bool,
        #[serde(default)]
        away: bool,
        #[serde(default = "zero")]
        open: Num,
    },
    /// Körper aus einer anderen Datei; der letzte Inhalt liegt im Modell.
    Link {
        file: String,
        #[serde(default)]
        stamp: u64,
        blobs: Vec<u32>,
    },
}
/// Welche Seite beim Stutzen bleibt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Keep {
    /// Auf der Seite, in die das Werkzeug zeigt, bei einem Körper außen.
    #[default]
    Front,
    Back,
    Both,
}
impl Kind {
    /// Kennung, deutscher und englischer Name.
    pub const NAMES: [(&'static str, &'static str, &'static str); 82] = [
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
        ("delete_face", "Fläche gelöscht", "Face deleted"),
        ("split_face", "Fläche geteilt", "Face split"),
        ("replace_face", "Fläche ersetzt", "Face replaced"),
        ("dome", "Kuppel", "Dome"),
        ("emboss", "Prägung", "Emboss"),
        ("corner", "Ecke abgeschnitten", "Corner cut"),
        ("cells", "Zellen", "Cells"),
        ("hull", "Hüllkörper", "Hull"),
        ("fingers", "Fingerzinken", "Finger joint"),
        ("tabs", "Zapfen und Schlitze", "Tabs and slots"),
        ("dogbone", "Fräsecken", "Dogbone corners"),
        ("boss", "Schraubdom", "Screw boss"),
        ("lip", "Falz", "Lip or groove"),
        ("snap", "Schnapphaken", "Snap hook"),
        ("gear", "Zahnrad", "Gear"),
        ("pulley", "Riemenscheibe", "Pulley"),
        ("splined", "Keilwelle", "Splined shaft"),
        ("mesh_fix", "Netz verbessert", "Mesh improved"),
        ("pattern_path", "Muster am Weg", "Pattern on path"),
        ("pattern_points", "Muster auf Punkten", "Pattern on points"),
        ("grid", "Gitter", "Grid"),
        ("point", "Punkt", "Point"),
        ("link", "Verknüpfte Datei", "Linked file"),
        ("brick", "Eigener Baustein", "Custom part"),
        ("sheet", "Grundblech", "Base sheet"),
        ("flange", "Lasche", "Flange"),
        ("fold", "An Linie biegen", "Bend at line"),
        ("unfold", "Abwicklung", "Flat pattern"),
        ("frame", "Rahmen", "Frame"),
        ("route", "Rohr oder Kabel", "Pipe or cable"),
        ("weld", "Schweißnaht", "Weld"),
        ("skin_pull", "Gezogene Fläche", "Pulled surface"),
        ("skin_turn", "Gedrehte Fläche", "Revolved surface"),
        ("skin_sweep", "Geführte Fläche", "Swept surface"),
        ("skin_loft", "Übergangsfläche", "Lofted surface"),
        ("skin_fill", "Gefüllte Fläche", "Filled surface"),
        ("skin_copy", "Kopierte Fläche", "Copied surface"),
        ("stitch", "Flächen vernäht", "Stitched surfaces"),
        ("extend", "Fläche verlängert", "Extended surface"),
        ("thicken", "Fläche verdickt", "Thickened surface"),
        ("trim", "Gestutzt", "Trimmed"),
        ("cage", "Freie Form", "Free form"),
        ("clay", "Mit Ton modelliert", "Sculpted"),
        ("cloud", "Punktwolke", "Point cloud"),
        ("wall", "Wände", "Walls"),
        ("opening", "Wandöffnung", "Wall opening"),
        ("warp", "Verformung", "Deformation"),
        ("struts", "Gerüst", "Strut frame"),
        ("slab", "Decke", "Floor slab"),
        ("roof", "Dach", "Roof"),
        ("stairs", "Treppe", "Stairs"),
        ("furnish", "Einrichtung", "Furnishing"),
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
            Kind::DeleteFace { .. } => 30,
            Kind::SplitFace { .. } => 31,
            Kind::ReplaceFace { .. } => 32,
            Kind::Dome { .. } => 33,
            Kind::Emboss { .. } => 34,
            Kind::Corner { .. } => 35,
            Kind::Cells { .. } => 36,
            Kind::Hull { .. } => 37,
            Kind::Fingers { .. } => 38,
            Kind::Tabs { .. } => 39,
            Kind::Dogbone { .. } => 40,
            Kind::Boss { .. } => 41,
            Kind::Lip { .. } => 42,
            Kind::Snap { .. } => 43,
            Kind::Gear { .. } => 44,
            Kind::Pulley { .. } => 45,
            Kind::Splined { .. } => 46,
            Kind::MeshFix { .. } => 47,
            Kind::PatternPath { .. } => 48,
            Kind::PatternPoints { .. } => 49,
            Kind::Grid { .. } => 50,
            Kind::Point { .. } => 51,
            Kind::Link { .. } => 52,
            Kind::Brick { .. } => 53,
            Kind::Sheet { .. } => 54,
            Kind::Flange { .. } => 55,
            Kind::Fold { .. } => 56,
            Kind::Unfold { .. } => 57,
            Kind::Frame { .. } => 58,
            Kind::Route { .. } => 59,
            Kind::Weld { .. } => 60,
            Kind::SkinPull { .. } => 61,
            Kind::SkinTurn { .. } => 62,
            Kind::SkinSweep { .. } => 63,
            Kind::SkinLoft { .. } => 64,
            Kind::SkinFill { .. } => 65,
            Kind::SkinCopy { .. } => 66,
            Kind::Stitch { .. } => 67,
            Kind::Extend { .. } => 68,
            Kind::Thicken { .. } => 69,
            Kind::Trim { .. } => 70,
            Kind::Cage { .. } => 71,
            Kind::Clay { .. } => 72,
            Kind::Cloud { .. } => 73,
            Kind::Wall { .. } => 74,
            Kind::Opening { .. } => 75,
            Kind::Warp { .. } => 76,
            Kind::Struts { .. } => 77,
            Kind::Slab { .. } => 78,
            Kind::Roof { .. } => 79,
            Kind::Stairs { .. } => 80,
            Kind::Furnish { .. } => 81,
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
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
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
    /// Glanz, Metall und Durchsicht; ohne Angabe entscheidet der Werkstoff.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gloss: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metal: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clear: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skin: Option<crate::skin::Skin>,
    /// In der Ansicht nicht anzuklicken und vor dem Löschen geschützt.
    #[serde(default, skip_serializing_if = "plain")]
    pub locked: bool,
    /// Ohne Kantenlinien zeigen.
    #[serde(default, skip_serializing_if = "plain")]
    pub bare: bool,
    /// Kennfarbe im Browser; am Körper selbst ändert sie nichts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<[u8; 3]>,
    /// Vereinfachte Form für Simulationen.
    #[serde(default, skip_serializing_if = "plain")]
    pub crash: crate::robot::Crash,
}
impl Look {
    /// Gibt dem Körper einen Werkstoff samt dessen Aussehen. Eine gewählte Farbe bleibt, wo es den Werkstoff in jeder Farbe gibt.
    pub fn dress(&mut self, material: usize) {
        let had = self.wears().is_some();
        self.material = material;
        (self.gloss, self.metal, self.clear) = (None, None, None);
        if self.wears().is_some() || had {
            (self.color, self.skin) = (None, None);
        }
        if MATERIALS.get(material).is_some_and(|m| m.0 == "Holz") {
            self.skin = Some(crate::skin::Skin { grain: crate::skin::Grain::Wood, size: 60.0 });
        }
        if MATERIALS.get(material).is_some_and(|m| m.0 == "Beton") {
            self.skin = Some(crate::skin::Skin { grain: crate::skin::Grain::Concrete, size: 200.0 });
        }
    }
    /// Eigene Farbe des Werkstoffs, falls er eine hat.
    pub fn wears(&self) -> Option<[u8; 3]> {
        Some(match self.material {
            5 => [232, 229, 218],
            6 => [214, 232, 246],
            7 => [240, 196, 120],
            8 => [203, 207, 212],
            9 => [142, 148, 156],
            10 => [218, 180, 92],
            11 => [212, 126, 86],
            12 => [170, 163, 156],
            13 => [190, 142, 92],
            14 => [206, 228, 226],
            15 => [224, 214, 200],
            16 => [172, 172, 168],
            17 => [38, 112, 72],
            _ => return None,
        })
    }
}
/// Werkstoffe mit Dichte in g/cm³ (deutsch, englisch).
pub const MATERIALS: [(&str, &str, f64); 18] = [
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
    ("Glas", "Glass", 2.5),
    ("Mauerwerk", "Masonry", 1.6),
    ("Beton", "Concrete", 2.4),
    ("Leiterplatte", "Circuit board", 1.85),
];

/// Größere Daten, die ein Schritt braucht.
#[derive(Clone, Debug)]
pub enum Blob {
    Mesh(Arc<Solid>),
    /// Breite, Höhe, RGBA.
    Image(usize, usize, Arc<Vec<u8>>),
    Cloud(Arc<crate::cloud::Cloud>),
}
impl PartialEq for Blob {
    fn eq(&self, o: &Self) -> bool {
        match (self, o) {
            (Blob::Mesh(a), Blob::Mesh(b)) => Arc::ptr_eq(a, b),
            (Blob::Image(_, _, a), Blob::Image(_, _, b)) => Arc::ptr_eq(a, b),
            (Blob::Cloud(a), Blob::Cloud(b)) => Arc::ptr_eq(a, b),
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
    /// Bauteile, Gelenke und Bewegung.
    #[serde(default, skip_serializing_if = "plain")]
    pub asm: crate::asm::Asm,
    /// Einzeln eingefärbte Flächen.
    #[serde(default, skip_serializing_if = "plain")]
    pub paints: Vec<crate::skin::Paint>,
    #[serde(default, skip_serializing_if = "plain")]
    pub variants: Vec<crate::extra::Variant>,
    #[serde(default, skip_serializing_if = "plain")]
    pub sets: Vec<crate::extra::Set>,
    #[serde(default, skip_serializing_if = "plain")]
    pub views: Vec<crate::extra::Saved>,
    /// Licht und Kamera des zuletzt gerenderten Bildes.
    #[serde(default, skip_serializing_if = "plain")]
    pub shot: Option<Box<crate::trace::Shot>>,
    /// Technische Zeichnungen.
    #[serde(default, skip_serializing_if = "plain")]
    pub sheets: Vec<crate::sheet::Sheet>,
    /// Beschriftung am Modell.
    #[serde(default, skip_serializing_if = "plain")]
    pub notes: Vec<crate::notes::Note>,
    /// Geschosse über dem Erdgeschoss und Namen der Räume.
    #[serde(default, skip_serializing_if = "plain")]
    pub storeys: Vec<crate::house::Storey>,
    #[serde(default, skip_serializing_if = "plain")]
    pub rooms: Vec<crate::house::Label>,
    /// Fräsen und Berechnen.
    #[serde(default, skip_serializing_if = "plain")]
    pub works: crate::works::Works,
    #[serde(skip)]
    pub blobs: BTreeMap<u32, Blob>,
}
fn plain<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}
impl Model {
    pub fn id(&mut self) -> u32 {
        self.next += 1;
        self.next
    }
    /// Netze und Bilder, die noch gebraucht werden.
    pub fn used_blobs(&self) -> Vec<u32> {
        let mut v: Vec<u32> = self
            .steps
            .iter()
            .flat_map(|s| match &s.kind {
                Kind::Mesh { blob } | Kind::Cloud { blob, .. } | Kind::Relief { blob, .. } | Kind::Canvas { blob, .. } => vec![*blob],
                Kind::Link { blobs, .. } => blobs.clone(),
                _ => vec![],
            })
            .collect();
        v.extend(self.looks.iter().filter_map(|l| if let Some(crate::skin::Skin { grain: crate::skin::Grain::Image(b), .. }) = l.skin { Some(b) } else { None }));
        v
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
        self.looks.iter().find(|l| l.body == b).or_else(|| self.usual(b))
    }
    /// Aussehen, das ein Körper von sich aus mitbringt.
    fn usual(&self, b: BodyId) -> Option<&'static Look> {
        use crate::house::{FIRST, Fit, PER};
        static ALL: std::sync::OnceLock<[Look; 12]> = std::sync::OnceLock::new();
        let i = match self.step(b.0)?.kind {
            Kind::Wall { .. } => 0,
            Kind::Opening { fit, .. } if b.1 >= FIRST => match (fit, (b.1 - FIRST) % PER) {
                (_, 0) => 1,
                (Fit::Door, _) => 2,
                _ => 3,
            },
            Kind::Slab { .. } => 4,
            Kind::Roof { .. } => if b.1 == FIRST { 5 } else { 0 },
            Kind::Stairs { solid, .. } => match b.1.wrapping_sub(FIRST) {
                2 => 9,
                _ if solid => 4,
                _ => 6,
            },
            Kind::Furnish { .. } => 6 + b.1.wrapping_sub(FIRST).min(5) as usize,
            _ => return None,
        };
        let made = |material: usize, color: Option<[u8; 3]>| {
            let mut l = Look::default();
            l.dress(material);
            l.color = color;
            l
        };
        Some(&ALL.get_or_init(|| {
            let mut tiles = made(15, Some([158, 74, 56]));
            tiles.skin = Some(crate::skin::Skin { grain: crate::skin::Grain::Shingles, size: 1200.0 });
            let mut cloth = made(0, Some([118, 130, 146]));
            cloth.gloss = Some(0.05);
            let white = made(0, Some([240, 240, 238]));
            let dark = made(0, Some([46, 48, 52]));
            [made(15, None), made(13, Some([236, 234, 228])), made(13, None), made(14, None), made(16, None), tiles, made(13, None), white, cloth, made(8, None), dark, made(14, None)]
        })[i])
    }
    pub fn look_mut(&mut self, b: BodyId) -> &mut Look {
        let i = self.looks.iter().position(|l| l.body == b).unwrap_or_else(|| {
            let l = self.usual(b).cloned().unwrap_or_default();
            self.looks.push(Look { body: b, ..l });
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
    pub points: BTreeMap<u32, V3>,
    tools: BTreeMap<u32, (Op, Arc<Solid>)>,
    /// Bearbeitete Kanten je Schritt, damit Muster sie wiederholen können.
    trims: BTreeMap<u32, (Vec<V3>, Cut)>,
    /// Stäbe, Rohre und Kabel für die Zuschnittliste.
    pub members: BTreeMap<BodyId, Member>,
    /// Nahtmaß, Länge und Zahl der Nähte je Schritt.
    pub welds: BTreeMap<u32, (f64, f64, usize)>,
    /// Türen und Räume für den Grundriss.
    pub signs: Vec<crate::house::Sign>,
}

impl State {
    /// Zuschnittliste der noch vorhandenen Stäbe, Rohre und Kabel.
    pub fn cut_list(&self) -> Vec<frame::Row> {
        frame::cut_list(&self.members.iter().filter(|m| self.body(*m.0).is_ok()).map(|(i, m)| (*i, m.clone())).collect())
    }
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
    pub fn point(&self, p: &PointRef) -> Result<V3, Error> {
        Ok(match p {
            PointRef::Origin => [0.0; 3],
            PointRef::Free(p) => *p,
            PointRef::Made(i) => *self.points.get(i).ok_or(Error::NoPoint)?,
            PointRef::Corner { body, names, at } => {
                let s = &self.bodies[self.host(*body, *at)?].solid;
                s.verts[PointRef::find(s, names, *at)? as usize]
            }
            PointRef::Sketch(s, p) => {
                let s = self.sketches.get(s).ok_or(Error::NoSketch)?;
                s.frame.at(*s.sketch.points.get(p).ok_or(Error::NoPoint)?)
            }
            PointRef::Edge(e) => {
                let (b, e) = self.edge(e)?;
                let s = &self.bodies[b].solid;
                let e = &s.edges()[e];
                let p = s.edge_pts(e);
                circle_of(&p, e.closed).map_or_else(|| along(&p, false, p.windows(2).map(|w| dist(w[0], w[1])).sum::<f64>() / 2.0).0, |c| c.0)
            }
            PointRef::Face(r) => {
                let (b, f) = self.face(r)?;
                let s = &self.bodies[b].solid;
                match s.faces[f as usize].surf {
                    Surf::Sphere { c, .. } | Surf::Torus { c, .. } => c,
                    Surf::Cone { o, .. } => o,
                    _ => s.face_point(f).ok_or(Error::NoFace)?.0,
                }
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
            AxisRef::Points(p, q) => {
                let (p, q) = (self.point(p)?, self.point(q)?);
                if dist(p, q) < 1e-9 {
                    return Err(Error::NoAxis);
                }
                (p, unit(sub(q, p)))
            }
            AxisRef::Planes(p, q) => {
                let (f, g) = (self.plane(p)?, self.plane(q)?);
                let d = cross(f.n(), g.n());
                if len(d) < 1e-6 {
                    return Err(Error::NoAxis);
                }
                (meet(&[(f.n(), dot(f.n(), f.o)), (g.n(), dot(g.n(), g.o))]), unit(d))
            }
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
        let size = |s: &Solid| if s.is_open() { s.mass().area } else { s.mass().volume };
        parts.retain(|p| size(p) > 1e-7);
        parts.sort_by(|a, b| size(b).total_cmp(&size(a)));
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
        // Offene Flächen betrifft ein Werkzeug nur, wenn sie ausdrücklich gewählt sind.
        let list: Vec<usize> = if targets.is_empty() { (0..self.bodies.len()).filter(|i| !self.bodies[*i].solid.is_open()).collect() } else { self.pick(targets)? };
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
                    let gone = if s.is_open() { r.mass().area - s.mass().area } else { r.mass().volume - s.mass().volume };
                    if gone.abs() > 1e-7 {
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
/// Gewählte Wände oder die obersten, dazu der Schritt, aus dem sie stammen.
fn bearing(m: &Model, st: &State, walls: &[BodyId]) -> Result<(Vec<Arc<Solid>>, Option<u32>), Error> {
    let wall = |b: &&Body| b.id.1 == 0 && matches!(m.step(b.id.0), Some(Step { kind: Kind::Wall { .. }, .. }));
    let list: Vec<&Body> = if walls.is_empty() {
        let all: Vec<&Body> = st.bodies.iter().filter(wall).collect();
        let top = all.iter().map(|b| b.solid.bounds().max[2]).fold(f64::NEG_INFINITY, f64::max);
        all.into_iter().filter(|b| b.solid.bounds().max[2] > top - 1.0).collect()
    } else {
        walls.iter().map(|b| st.body(*b)).collect::<Result<_, _>>()?
    };
    if list.is_empty() {
        return Err(Error::NoWalls);
    }
    Ok((list.iter().map(|b| b.solid.clone()).collect(), list.iter().find(|b| wall(b)).map(|b| b.id.0)))
}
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
    if needs_solid(st, &step.kind) {
        return Err(Error::OpenSheet);
    }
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
            let (pts, closed) = way(&w, curves)?;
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
        Kind::Thread { face, more, pitch, left, play } => {
            let (p, play) = (pitch.get(v)?, play.get(v)?);
            let mut cuts: BTreeMap<usize, Vec<Solid>> = BTreeMap::new();
            for face in std::iter::once(face).chain(more) {
                let (b, f) = st.face(face)?;
                let s = st.bodies[b].solid.clone();
                let Surf::Cylinder { o, a, r } = s.faces[f as usize].surf else { return Err(Error::NotRound) };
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
                cuts.entry(b).or_default().push(t);
            }
            let cuts: Vec<(BodyId, Vec<Solid>)> = cuts.into_iter().map(|(b, l)| (st.bodies[b].id, l)).collect();
            for (host, l) in cuts {
                tool(st, l, Op::Cut, &[host])?;
            }
            Ok(())
        }
        Kind::Fillet { edges, r, r2 } => {
            let r = r.get(v)?;
            on_edges(st, edges, match r2 { Some(q) => Cut::Vary(r, q.get(v)?), None => Cut::Round(r) }, id)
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
            for (b, l) in by_body(st, faces)? {
                let s = st.bodies[b].solid.clone();
                let flat = |f: u32| matches!(s.faces[f as usize].surf, Surf::Plane { .. });
                let pieces = s.edges().iter().any(|e| e.faces.iter().any(|f| l.contains(f)) && e.smooth && e.faces.iter().all(|f| flat(*f)));
                let shift = || shift_faces(&s, &|f| if l.contains(&f) { Shift::By(d) } else { Shift::Stay });
                // Überholt eine ebene Fläche ihre Nachbarn, wächst sie als eigener Klotz weiter.
                let r = if !l.iter().all(|f| flat(*f)) { shift() } else if pieces { pull(&s, &l, d, id) } else { shift().or_else(|e| pull(&s, &l, d, id).map_err(|_| e)) };
                st.bodies[b].solid = Arc::new(r?);
            }
            Ok(())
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
        Kind::SkinPull { sketch: s, curves, a, b, taper } => {
            let s = sketch(st, *s)?;
            let (a, b, taper) = (a.get(v)?, b.get(v)?, taper.get(v)?);
            if taper.abs() >= 89.0 {
                return Err(Error::Angle);
            }
            let r = make::prism(&track(&s, curves)?, &s.frame, [-b, a], taper, id)?;
            st.put(None, r, id, &mut count)
        }
        Kind::SkinTurn { sketch: s, curves, axis, angle } => {
            let s = sketch(st, *s)?;
            let (o, d) = st.axis(axis)?;
            if dot(d, s.frame.n()).abs() > 1e-5 || s.frame.height(o).abs() > 1e-4 {
                return Err(Error::NoAxis);
            }
            let a = angle.get(v)?;
            if a.abs() > 360.001 {
                return Err(Error::Angle);
            }
            let o2 = s.frame.to2(o);
            let r = make::revolve(&track(&s, curves)?, &s.frame, o2, sub2(s.frame.to2(add(o, d)), o2), 0.0, a, id)?;
            st.put(None, r, id, &mut count)
        }
        Kind::SkinSweep { sketch: s, curves, path, way: w, twist } => {
            let (s, p) = (sketch(st, *s)?, sketch(st, *path)?);
            let (pts, closed) = way(&p, w)?;
            let r = make::sweep_along(&track(&s, curves)?, &s.frame, &pts, closed, twist.get(v)?, id)?;
            st.put(None, r, id, &mut count)
        }
        Kind::SkinLoft { sections, smooth } => {
            if sections.len() < 2 {
                return Err(Error::Sections);
            }
            let list = sections.iter().map(|(s, c)| { let s = sketch(st, *s)?; Ok((track(&s, c)?, s.frame)) }).collect::<Result<Vec<_>, Error>>()?;
            let r = make::loft(&list, *smooth, false, id)?;
            st.put(None, r, id, &mut count)
        }
        Kind::SkinFill { sketch: s, curves, edges, rise } => {
            let rise = rise.get(v)?;
            let mut lines = vec![];
            if let Some(s) = s {
                let (p, closed) = way(&*sketch(st, *s)?, curves)?;
                let mut p: Vec<V3> = p.into_iter().map(|p| p.0).collect();
                if closed {
                    p.push(p[0]);
                }
                lines.push(p);
            }
            for e in edges {
                let (b, e) = st.edge(e)?;
                let s = &st.bodies[b].solid;
                let e = &s.edges()[e];
                let mut p = s.edge_pts(e);
                if e.closed && dist(p[0], p[p.len() - 1]) > 1e-9 {
                    p.push(p[0]);
                }
                lines.push(p);
            }
            for l in surface::loops(&lines)? {
                let r = surface::fill(&l, rise, id)?;
                st.put(None, r, id, &mut count)?;
            }
            Ok(())
        }
        Kind::SkinCopy { faces, d } => {
            let d = d.get(v)?;
            for (b, l) in by_body(st, faces)? {
                let r = surface::lift(&st.bodies[b].solid.clone(), &l, d, id)?;
                st.put(None, r, id, &mut count)?;
            }
            Ok(())
        }
        Kind::Stitch { bodies, tol } => {
            let tol = tol.get(v)?;
            if tol <= 0.0 {
                return Err(Error::Size);
            }
            let list: Vec<usize> = if bodies.is_empty() { (0..st.bodies.len()).filter(|i| st.bodies[*i].solid.is_open()).collect() } else { st.pick(bodies)? };
            if list.is_empty() || list.iter().any(|i| !st.bodies[*i].solid.is_open()) {
                return Err(Error::NotOpen);
            }
            let solids: Vec<Arc<Solid>> = list.iter().map(|i| st.bodies[*i].solid.clone()).collect();
            let r = surface::stitch(&solids.iter().map(|s| &**s).collect::<Vec<_>>(), tol)?;
            // Der erste Körper behält seine Nummer.
            st.bodies[list[0]].solid = Arc::default();
            list[1..].iter().for_each(|i| st.bodies[*i].solid = Arc::default());
            st.put(Some(list[0]), r, id, &mut count)?;
            st.bodies.retain(|b| !b.solid.is_empty());
            Ok(())
        }
        Kind::Extend { edges, d } => {
            let d = d.get(v)?;
            for (b, l) in edges_of(st, edges)? {
                st.bodies[b].solid = Arc::new(surface::extend(&st.bodies[b].solid.clone(), &l, d, id)?);
            }
            Ok(())
        }
        Kind::Thicken { bodies, a, b, op, targets } => {
            let (a, b) = (a.get(v)?, b.get(v)?);
            let list: Vec<usize> = if bodies.is_empty() { (0..st.bodies.len()).filter(|i| st.bodies[*i].solid.is_open()).collect() } else { st.pick(bodies)? };
            if list.is_empty() {
                return Err(Error::NotOpen);
            }
            // Negative Werte zählen zur jeweils anderen Seite.
            let (up, down) = if a < 0.0 && b == 0.0 { (0.0, -a) } else { (a, b) };
            let made = list.iter().map(|i| surface::thicken(&st.bodies[*i].solid, up, down, id)).collect::<Result<Vec<_>, _>>()?;
            if *op == Op::New {
                // Die Fläche wird selbst zum Körper und behält Name und Farbe.
                for (i, s) in list.into_iter().zip(made) {
                    st.tools.insert(id, (*op, Arc::new(s.clone())));
                    st.bodies[i].solid = Arc::new(s);
                }
                return Ok(());
            }
            let gone: Vec<BodyId> = list.iter().map(|i| st.bodies[*i].id).collect();
            st.bodies.retain(|b| !gone.contains(&b.id));
            tool(st, made, *op, targets)
        }
        Kind::Trim { bodies, by, tool: knife, keep, drop } => {
            if bodies.is_empty() || knife.is_some_and(|k| bodies.contains(&k)) {
                return Err(Error::Pick);
            }
            let k = knife.map(|k| st.body(k).map(|b| b.solid.clone())).transpose()?;
            let f = if k.is_none() { Some(st.plane(by)?) } else { None };
            for i in st.pick(bodies)? {
                let s = st.bodies[i].solid.clone();
                let own;
                let k = match (&k, &f) {
                    (Some(k), _) => &**k,
                    (_, Some(f)) => { own = surface::blade(f, &s)?; &own }
                    _ => return Err(Error::NoPlane),
                };
                let [a, b] = surface::divide(&s, k)?;
                let list = match keep { Keep::Front => a, Keep::Back => b, Keep::Both => a.into_iter().chain(b).collect() };
                let mut it = list.into_iter();
                st.bodies[i].solid = Arc::new(it.next().ok_or(Error::NoCut)?);
                for s in it {
                    st.put(None, s, id, &mut count)?;
                }
            }
            if let (Some(k), true) = (knife, *drop) {
                st.bodies.retain(|b| b.id != *k);
            }
            Ok(())
        }
        Kind::Cage { cage, fine, op, targets } => {
            let s = cage.solid(*fine, id)?;
            if s.is_open() {
                return if *op == Op::New { st.put(None, s, id, &mut count) } else { Err(Error::OpenSheet) };
            }
            tool(st, vec![s], *op, targets)
        }
        Kind::Clay { body, strokes, fine } => {
            let i = match st.bodies.iter().position(|b| b.id == *body) {
                Some(i) => i,
                None if st.bodies.len() == 1 => 0,
                None => return Err(Error::NoBody),
            };
            let s = st.bodies[i].solid.clone();
            let fine = fine.get(v)?;
            let fine = if fine == 0.0 { crate::clay::default_fine(&s) } else { fine };
            st.bodies[i].solid = Arc::new(crate::clay::sculpt(&s, strokes, fine, id)?);
            Ok(())
        }
        Kind::Split { bodies, by, pins } => {
            let f = st.plane(by)?;
            let mut hit = false;
            let mut loose = vec![];
            for i in st.pick(bodies)? {
                let s = st.bodies[i].solid.clone();
                let cut = Name { feat: id, part: 1, copy: 0 };
                if s.is_open() {
                    let [a, b] = match surface::divide(&s, &surface::blade(&f, &s)?) {
                        Err(Error::NoCut) => continue,
                        r => r?,
                    };
                    let mut it = a.into_iter().chain(b);
                    st.bodies[i].solid = Arc::new(it.next().ok_or(Error::Nothing)?);
                    for s in it {
                        st.put(None, s, id, &mut count)?;
                    }
                    hit = true;
                    continue;
                }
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
        Kind::Move { bodies, shift, axis, angle, spin, copy } => {
            let (d, a, w) = (get3(shift)?, angle.get(v)?, get3(spin)?);
            let (o, k) = st.axis(axis)?;
            let mut m = Map::turn(o, k, a.to_radians()).then(&Map::shift(d));
            let list = st.pick(bodies)?;
            if w != [0.0; 3] {
                let mut b = Bounds::default();
                list.iter().for_each(|i| b.join(&st.bodies[*i].solid.bounds()));
                let c = b.center();
                m = Map::shift(mul(c, -1.0)).then(&spun(w)).then(&Map::shift(c)).then(&m);
            }
            for i in list {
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
        Kind::Warp { bodies, how, axis, v: amount, turn, from, to, slim } => {
            let list = st.pick(bodies)?;
            let a = st.axis(axis)?.1;
            let z = zone(list.iter().map(|i| &*st.bodies[*i].solid), a, [amount.get(v)?, turn.get(v)?, from.get(v)?, to.get(v)?], *slim)?;
            for i in list {
                st.bodies[i].solid = Arc::new(crate::warp::warp(&st.bodies[i].solid, *how, &z)?);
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
                PlaneDef::Through(a, b, c) => {
                    let (a, b, c) = (st.point(a)?, st.point(b)?, st.point(c)?);
                    let n = cross(sub(b, a), sub(c, a));
                    if len(n) < 1e-9 {
                        return Err(Error::NoPlane);
                    }
                    Frame::on(a, n)
                }
                PlaneDef::Tangent(r, w) => {
                    let (b, f) = st.face(r)?;
                    let s = st.bodies[b].solid.faces[f as usize].surf;
                    let (d, n) = s.dist(r.at).filter(|x| len(x.1) > 0.5).ok_or(Error::NotRound)?;
                    let p = mad(r.at, n, -d);
                    let g = Frame::on(p, n);
                    match s.axis() {
                        Some((o, a)) => {
                            let m = Map::turn(o, a, w.get(v)?.to_radians());
                            Frame { o: m.at(g.o), x: m.dir(g.x), y: m.dir(g.y) }
                        }
                        None => g,
                    }
                }
                PlaneDef::Path { sketch: s, curves, at } => {
                    let (pts, closed) = way(&*sketch(st, *s)?, curves)?;
                    let p: Vec<V3> = pts.iter().map(|p| p.0).collect();
                    let total: f64 = p.windows(2).map(|w| dist(w[0], w[1])).sum::<f64>() + if closed { dist(p[p.len() - 1], p[0]) } else { 0.0 };
                    let t = at.get(v)?;
                    if !(0.0..=100.0).contains(&t) {
                        return Err(Error::Size);
                    }
                    let (o, d) = along(&p, closed, total * t / 100.0);
                    Frame::on(o, d)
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
        Kind::Cloud { blob, k, edge, tol, smooth } => {
            let Some(Blob::Cloud(c)) = m.blobs.get(blob) else { return Err(Error::Damaged) };
            let s = c.build(k.get(v)?, edge.get(v)?, tol.get(v)?, smooth.get(v)?, id)?;
            st.bodies.push(Body { id: BodyId(id, 0), solid: Arc::new(s) });
            Ok(())
        }
        Kind::Wall { sketch: s, curves, t, h, side } => {
            let s = sketch(st, *s)?;
            let h = h.get(v)?;
            let bands = s.sketch.bands(&lines(&s.sketch, curves), t.get(v)?, f64::from(side.signum()))?;
            let list = bands.iter().enumerate().map(|(i, r)| {
                let mut p = make::prism(r, &s.frame, [0.0, h], 0.0, id)?;
                p.faces.iter_mut().for_each(|f| f.name.copy = i as u32);
                Ok(Arc::new(p))
            }).collect::<Result<Vec<_>, Error>>()?;
            let all = if list.len() == 1 { list[0].clone() } else { Arc::new(unite(&list)?) };
            let own = BodyId(id, 0);
            st.signs.extend(house::rooms(&all, &s.frame, h).into_iter().map(|room| Sign::Room { wall: own, room, name: String::new() }));
            // Wände, die sich nicht berühren, bleiben zusammen ein Körper.
            st.bodies.push(Body { id: own, solid: all });
            Ok(())
        }
        Kind::Slab { walls, t, over, below } => {
            let (l, _) = bearing(m, st, walls)?;
            let s = roof::slab(&l, t.get(v)?, over.get(v)?, *below, id)?;
            st.bodies.push(Body { id: BodyId(id, house::FIRST), solid: Arc::new(s) });
            Ok(())
        }
        Kind::Roof { walls, shape, pitch, over, t, turn, ends } => {
            let (l, step) = bearing(m, st, walls)?;
            let wall = match step.and_then(|s| m.step(s)).map(|s| &s.kind) {
                Some(Kind::Wall { t, .. }) if *ends => Some(t.get(v)?),
                _ => None,
            };
            let (skin, ends) = roof::Roof { shape: *shape, pitch: pitch.get(v)?, over: over.get(v)?, t: t.get(v)?, turn: *turn }.build(&l, wall, id)?;
            st.bodies.extend(std::iter::once(skin).chain(ends).enumerate().map(|(i, s)| Body { id: BodyId(id, house::FIRST + i as u32), solid: Arc::new(s) }));
            Ok(())
        }
        Kind::Stairs { on, at, turn, plan, rise, width, going, n, solid, right, rail, cut } => {
            let f = seat(&st.plane(on)?, get3(at)?, turn.get(v)?);
            let s = crate::stairs::Stairs { plan: *plan, rise: rise.get(v)?, width: width.get(v)?, going: going.get(v)?, n: n.get(v)?.round().clamp(0.0, 999.0) as usize, solid: *solid, right: *right, rail: *rail };
            let made = s.build(&f, id)?;
            if *cut && f.n()[2] > 0.999 {
                for b in st.bodies.iter_mut().filter(|b| matches!(m.step(b.id.0), Some(Step { kind: Kind::Slab { .. }, .. }))) {
                    let q = b.solid.bounds();
                    if q.min[2] < f.o[2] + 1.0 || q.min[2] > f.o[2] + s.rise + 1.0 {
                        continue;
                    }
                    if let Some(h) = made.hole([q.min[2], q.max[2]], id)? {
                        let left = boolean(&b.solid, &h, Op::Cut)?;
                        if !left.is_empty() {
                            b.solid = Arc::new(left);
                        }
                    }
                }
            }
            st.bodies.extend(made.parts.into_iter().enumerate().filter_map(|(i, s)| Some(Body { id: BodyId(id, house::FIRST + i as u32), solid: Arc::new(s?) })));
            Ok(())
        }
        Kind::Furnish { piece, on, at, turn, size } => {
            let f = seat(&st.plane(on)?, get3(at)?, turn.get(v)?);
            let parts = piece.build(get3(size)?, &f, id)?;
            st.bodies.extend(parts.into_iter().map(|(k, s)| Body { id: BodyId(id, house::FIRST + k as u32), solid: Arc::new(s) }));
            Ok(())
        }
        Kind::Opening { spots, fit, w, h, sill, panes, left, away, open } => {
            let (frame, at) = places(st, spots, v)?;
            let n = frame.n();
            if n[2].abs() > 0.02 {
                return Err(Error::NoWall);
            }
            let sill = if *fit == house::Fit::Door { 0.0 } else { sill.get(v)? };
            let o = house::Opening { fit: *fit, w: w.get(v)?, h: h.get(v)?, panes: panes.get(v)?.round().clamp(0.0, 99.0) as usize, left: *left, away: *away, open: open.get(v)? };
            for (i, p) in at.iter().enumerate() {
                let p = frame.at(*p);
                let near = |s: &Solid| (0..s.faces.len() as u32).map(|f| s.face_dist(f, p)).fold(f64::INFINITY, f64::min) < 0.01;
                let wall = (0..st.bodies.len()).filter(|b| near(&st.bodies[*b].solid)).find_map(|b| Some((b, house::depth(&st.bodies[b].solid, p, n)?)));
                let Some((b, t)) = wall else { return Err(Error::NoWall) };
                let foot = st.bodies[b].solid.bounds().min[2];
                let f = Frame::on([p[0], p[1], foot + sill], n);
                let made = o.build(&f, t, id)?;
                let cut = boolean(&st.bodies[b].solid, &made.cut, Op::Cut)?;
                if cut.is_empty() {
                    return Err(Error::AllGone);
                }
                st.bodies[b].solid = Arc::new(cut);
                let own = |k: usize| BodyId(id, house::FIRST + i as u32 * house::PER + k as u32);
                st.signs.extend(made.doors.into_iter().map(|(k, hinge, along, out, w)| Sign::Door { body: own(k), hinge, along, out, w }));
                st.bodies.extend(made.parts.into_iter().enumerate().map(|(k, s)| Body { id: own(k), solid: Arc::new(s) }));
            }
            Ok(())
        }
        Kind::Link { blobs, .. } => {
            for (i, b) in blobs.iter().enumerate() {
                let Some(Blob::Mesh(s)) = m.blobs.get(b) else { return Err(Error::Damaged) };
                st.bodies.push(Body { id: BodyId(id, i as u32), solid: s.clone() });
            }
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
        Kind::Part { spots, kind, size, len, sunk, thread, bore, show, play, flip, lift, targets } => {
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
                let up = -lift.get(v)?;
                for (i, f) in seats.iter().enumerate() {
                    let mut s = item.solid(&f.shifted(up), id)?;
                    s.faces.iter_mut().for_each(|f| f.name.part += 1 << 20);
                    st.bodies.push(Body { id: BodyId(id, 1000 + i as u32), solid: Arc::new(s) });
                }
            }
            Ok(())
        }
        Kind::DeleteFace { faces } => {
            for (b, l) in by_body(st, faces)? {
                st.bodies[b].solid = Arc::new(faces::delete(&st.bodies[b].solid, &l)?);
            }
            Ok(())
        }
        Kind::SplitFace { faces, by, sketch: s } => {
            for (b, l) in by_body(st, faces)? {
                let solid = st.bodies[b].solid.clone();
                let r = len(solid.bounds().size()) + 1.0;
                let tool = match s {
                    None => {
                        let f = st.plane(by)?;
                        let r = r + dist(f.o, solid.bounds().center());
                        make::slab(&f, r, [0.0, r], Name { feat: id, part: 1, copy: 0 })
                    }
                    Some(s) => {
                        let s = sketch(st, *s)?;
                        let r = r + dist(s.frame.o, solid.bounds().center());
                        let list = if s.regions.is_empty() { vec![halfplane(&s.sketch, r)?] } else { s.sketch.solid_regions() };
                        let list = list.iter().map(|x| make::prism(x, &s.frame, [-r, r], 0.0, id).map(Arc::new)).collect::<Result<Vec<_>, _>>()?;
                        unite(&list)?
                    }
                };
                st.bodies[b].solid = Arc::new(faces::split(&solid, &l, &tool, id)?);
            }
            Ok(())
        }
        Kind::ReplaceFace { faces, by } => {
            let f = st.plane(by)?;
            for (b, l) in by_body(st, faces)? {
                let s = st.bodies[b].solid.clone();
                let shift = |i: u32| {
                    if !l.contains(&i) {
                        return Shift::Stay;
                    }
                    // Die neue Fläche schaut in dieselbe Richtung wie die alte.
                    let out = s.face_point(i).map_or(1.0, |p| dot(p.1, f.n()));
                    let n = mul(f.n(), if out < 0.0 { -1.0 } else { 1.0 });
                    Shift::Onto { n, d: dot(n, f.o) }
                };
                let r = shift_faces(&s, &shift).or_else(|e| {
                    let mut r = (*s).clone();
                    for i in &l {
                        let (p, n) = s.face_point(*i).ok_or(Error::NoFace)?;
                        if dot(n, f.n()).abs() < 0.999_999 {
                            return Err(e);
                        }
                        let k = FaceRef::to(BodyId::default(), &s, *i).ok_or(Error::NoFace)?.find(&r)?;
                        r = pull(&r, &[k], -f.height(p) * dot(n, f.n()).signum(), id)?;
                    }
                    Ok(r)
                })?;
                st.bodies[b].solid = Arc::new(r);
            }
            Ok(())
        }
        Kind::Dome { faces, h } => {
            let h = h.get(v)?;
            for f in faces {
                let (b, f) = st.face(f)?;
                st.bodies[b].solid = Arc::new(faces::dome(&st.bodies[b].solid, f, h, id)?);
            }
            if faces.is_empty() { Err(Error::Pick) } else { Ok(()) }
        }
        Kind::Emboss { sketch: s, profiles: p, face, h } => {
            let s = sketch(st, *s)?;
            let (b, f) = st.face(face)?;
            st.bodies[b].solid = Arc::new(faces::emboss(&st.bodies[b].solid, f, &profiles(&s, p)?, &s.frame, h.get(v)?, id)?);
            Ok(())
        }
        Kind::Corner { at, a } => {
            let a = a.get(v)?;
            for p in at {
                let PointRef::Corner { body, names, at } = p else { return Err(Error::Pick) };
                let i = st.host(*body, *at)?;
                let s = st.bodies[i].solid.clone();
                let v = PointRef::find(&s, names, *at)?;
                st.bodies[i].solid = Arc::new(faces::corner(&s, s.verts[v as usize], a, id)?);
            }
            if at.is_empty() { Err(Error::Pick) } else { Ok(()) }
        }
        Kind::Cells { bodies, at, join, keep } => {
            let list = st.pick(bodies)?;
            let solids: Vec<Arc<Solid>> = list.iter().map(|i| st.bodies[*i].solid.clone()).collect();
            let mut all: Vec<Arc<Solid>> = joints::cells(&solids)?.into_iter().map(Arc::new).collect();
            if !at.is_empty() {
                all.retain(|c| at.iter().any(|p| parts::holds(c, *p)));
            }
            if all.is_empty() {
                return Err(Error::Nothing);
            }
            if !keep {
                let mut i = 0;
                st.bodies.retain(|_| {
                    i += 1;
                    !list.contains(&(i - 1))
                });
            }
            if *join {
                all = vec![Arc::new(unite(&all)?)];
            }
            for s in all {
                st.put(None, (*s).clone(), id, &mut count)?;
            }
            Ok(())
        }
        Kind::Struts { bodies, d, mesh, keep } => {
            let d = d.get(v)?;
            for i in st.pick(bodies)? {
                let s = crate::struts::struts(&st.bodies[i].solid, d, *mesh, id)?;
                if *keep {
                    st.put(None, s, id, &mut count)?;
                } else {
                    st.bodies[i].solid = Arc::new(s);
                }
            }
            Ok(())
        }
        Kind::Hull { bodies, shape, gap, keep } => {
            let list = st.pick(bodies)?;
            let solids: Vec<Arc<Solid>> = list.iter().map(|i| st.bodies[*i].solid.clone()).collect();
            let s = joints::wrap(&solids, *shape, gap.get(v)?, id)?;
            if !keep {
                let ids: Vec<BodyId> = list.iter().map(|i| st.bodies[*i].id).collect();
                st.bodies.retain(|b| !ids.contains(&b.id));
            }
            st.put(None, s, id, &mut count)
        }
        Kind::Fingers { a, b, n, play } => {
            if a == b {
                return Err(Error::Pick);
            }
            let l = st.pick(&[*a, *b])?;
            let [x, y] = joints::fingers(&st.bodies[l[0]].solid, &st.bodies[l[1]].solid, n.get(v)?.round().max(0.0) as usize, play.get(v)?, id)?;
            st.put(Some(l[0]), x, id, &mut count)?;
            st.put(Some(l[1]), y, id, &mut count)
        }
        Kind::Tabs { face, into, n, w, len, play } => {
            let (i, f) = st.face(face)?;
            let j = st.pick(&[*into])?[0];
            if i == j {
                return Err(Error::Pick);
            }
            let [x, y] = joints::tabs(&st.bodies[i].solid, f, &st.bodies[j].solid, n.get(v)?.round().max(0.0) as usize, [w.get(v)?, len.get(v)?], play.get(v)?, id)?;
            st.bodies[i].solid = Arc::new(x);
            st.put(Some(j), y, id, &mut count)
        }
        Kind::Dogbone { edges, d, side } => {
            let d = d.get(v)?;
            for (b, l) in edges_of(st, edges)? {
                st.bodies[b].solid = Arc::new(joints::reliefs(&st.bodies[b].solid, &l, d, *side, id)?);
            }
            Ok(())
        }
        Kind::Boss { spots, d, h, hole, deep, draft, ribs, reach, flip, targets } => {
            let (frame, at) = places(st, spots, v)?;
            let b = Boss { d: d.get(v)?, h: h.get(v)?, hole: hole.get(v)?, deep: deep.get(v)?, draft: draft.get(v)?, ribs: ribs.get(v)?.round().max(0.0) as usize, reach: reach.get(v)? };
            let list = at.iter().map(|p| b.solid(&upright(&frame, *p, 0.0, *flip), id)).collect::<Result<_, _>>()?;
            tool(st, list, Op::Join, targets)
        }
        Kind::Lip { faces, w, h, play, groove, outside } => {
            let (w, h, play) = (w.get(v)?, h.get(v)?, play.get(v)?);
            for f in faces {
                let (b, f) = st.face(f)?;
                st.bodies[b].solid = Arc::new(joints::lip(&st.bodies[b].solid, f, w, h, play, *groove, *outside, id)?);
            }
            if faces.is_empty() { Err(Error::Pick) } else { Ok(()) }
        }
        Kind::Snap { spots, turn, w, t, len, hook, angle, flip, into, play, targets } => {
            let (frame, at) = places(st, spots, v)?;
            let (turn, play) = (turn.get(v)?, play.get(v)?);
            let h = Snap { w: w.get(v)?, t: t.get(v)?, len: len.get(v)?, hook: hook.get(v)?, angle: angle.get(v)? };
            let seats: Vec<Frame> = at.iter().map(|p| upright(&frame, *p, turn, *flip)).collect();
            let list = seats.iter().map(|f| h.solid(f, id)).collect::<Result<_, _>>()?;
            if !into.is_empty() {
                let holes = seats.iter().map(|f| h.pocket(f, play, id).map(Arc::new)).collect::<Result<Vec<_>, _>>()?;
                let holes = unite(&holes)?;
                for i in st.pick(into)? {
                    st.bodies[i].solid = Arc::new(boolean(&st.bodies[i].solid.clone(), &holes, Op::Cut)?);
                }
            }
            // Ohne Angabe nicht mit dem Gegenstück verbinden.
            let home: Vec<BodyId> = if targets.is_empty() && !into.is_empty() { st.bodies.iter().map(|b| b.id).filter(|b| !into.contains(b)).collect() } else { targets.clone() };
            tool(st, list, Op::Join, &home)
        }
        Kind::Gear { on, at, turn, kind, m, z, width, angle, helix, double, bore, play, op, targets } => {
            let f = seat(&st.plane(on)?, get3(at)?, turn.get(v)?);
            let g = Gear { kind: *kind, m: m.get(v)?, z: whole(z.get(v)?), width: width.get(v)?, angle: angle.get(v)?, helix: helix.get(v)?, double: *double, bore: bore.get(v)?, play: play.get(v)? };
            tool(st, vec![g.solid(&f, id)?], *op, targets)
        }
        Kind::Pulley { on, at, turn, belt, z, width, flange, bore, play, op, targets } => {
            let f = seat(&st.plane(on)?, get3(at)?, turn.get(v)?);
            let s = gears::pulley(&f, *belt, whole(z.get(v)?), width.get(v)?, flange.get(v)?, bore.get(v)?, play.get(v)?, id)?;
            tool(st, vec![s], *op, targets)
        }
        Kind::Splined { on, at, turn, n, inner, outer, b, len, play, op, targets } => {
            let f = seat(&st.plane(on)?, get3(at)?, turn.get(v)?);
            let l = len.get(v)?;
            let grow = if *op == Op::Cut { play.get(v)? / 2.0 } else { 0.0 };
            // Beim Ausschneiden etwas über die Enden hinaus, damit keine Haut stehen bleibt.
            let e = if *op == Op::Cut { 0.01 } else { 0.0 };
            let s = gears::splined(&f, whole(n.get(v)?), inner.get(v)?, outer.get(v)?, b.get(v)?, [l.min(0.0) - e, l.max(0.0) + e], grow, id)?;
            tool(st, vec![s], *op, targets)
        }
        Kind::Brick { code, part, on, at, turn, values, op, targets } => {
            let f = seat(&st.plane(on)?, get3(at)?, turn.get(v)?);
            let s = crate::brick::build(code, part, values, v, id)?;
            tool(st, vec![s.mapped(&Map { c: [f.x, f.y, f.n()], t: f.o }, |n| n)], *op, targets)
        }
        Kind::MeshFix { bodies, crumbs, tol, smooth } => {
            let (c, t, w) = (crumbs.get(v)?, tol.get(v)?, smooth.get(v)?);
            for i in st.pick(bodies)? {
                let mut s = (*st.bodies[i].solid).clone();
                if c > 0.0 {
                    s = scan::crumbs(&s, c)?;
                }
                if t > 0.0 {
                    s = scan::decimate(&s, t)?;
                }
                if w > 0.0 {
                    s = scan::recognize(&s, w, id)?;
                }
                st.bodies[i].solid = Arc::new(s);
            }
            if c > 0.0 || t > 0.0 || w > 0.0 { Ok(()) } else { Err(Error::Nothing) }
        }
        Kind::PatternPath { items, path, curves, n, gap, align } => {
            let w = sketch(st, *path)?;
            let (pts, closed) = way(&w, curves)?;
            let n = n.get(v)?.round();
            if !(2.0..=1000.0).contains(&n) {
                return Err(Error::Count);
            }
            let p: Vec<V3> = pts.iter().map(|p| p.0).collect();
            let total: f64 = p.windows(2).map(|w| dist(w[0], w[1])).sum::<f64>() + if closed { dist(p[p.len() - 1], p[0]) } else { 0.0 };
            let step = match gap {
                Some(g) => g.get(v)?,
                None => total / if closed { n } else { n - 1.0 },
            };
            if step <= 1e-6 || step * (n - 1.0) > total + 1e-6 {
                return Err(Error::Count);
            }
            let (o, d) = along(&p, closed, 0.0);
            let up = w.frame.n();
            let maps: Vec<Map> = (1..n as i32)
                .map(|i| {
                    let (q, e) = along(&p, closed, step * f64::from(i));
                    let a = if *align { dot(cross(d, e), up).atan2(dot(d, e)) } else { 0.0 };
                    Map::turn(o, up, a).then(&Map::shift(sub(q, o)))
                })
                .collect();
            copies(st, items, &maps, false, id, &mut count)
        }
        Kind::PatternPoints { items, sketch: s } => {
            let s = sketch(st, *s)?;
            let p: Vec<V3> = hole_spots(&s.sketch).into_iter().map(|p| s.frame.at(p)).collect();
            // Der Punkt, der dem Original am nächsten liegt, gehört ihm.
            let mut b = Bounds::default();
            items.steps.iter().filter_map(|i| st.tools.get(i)).for_each(|t| b.join(&t.1.bounds()));
            items.bodies.iter().filter_map(|i| st.body(*i).ok()).for_each(|x| b.join(&x.solid.bounds()));
            let c = s.frame.at(s.frame.to2(b.center()));
            let k = (0..p.len()).min_by(|a, b| dist(p[*a], c).total_cmp(&dist(p[*b], c))).ok_or(Error::Empty)?;
            let maps: Vec<Map> = (0..p.len()).filter(|i| *i != k).map(|i| Map::shift(sub(p[i], p[k]))).collect();
            if maps.is_empty() || maps.len() > 2000 {
                return Err(Error::Count);
            }
            copies(st, items, &maps, false, id, &mut count)
        }
        Kind::Grid { sketch: s, profiles: p, cell, size, wall, border, whole, depth, flip, targets } => {
            let s = sketch(st, *s)?;
            let n = mul(s.frame.n(), if *flip { 1.0 } else { -1.0 });
            let sign = if *flip { 1.0 } else { -1.0 };
            let h = match depth {
                Some(d) => d.get(v)?,
                None => st.reach(s.frame.o, n)[1] + 1.0,
            };
            if h <= 0.0 {
                return Err(Error::ZeroHeight);
            }
            let (a, b) = (-0.02 * sign, h * sign);
            let list = profiles(&s, p)?.iter().map(|r| joints::grid(r, &s.frame, [a.min(b), a.max(b)], *cell, size.get(v)?, wall.get(v)?, border.get(v)?, *whole, id)).collect::<Result<_, _>>()?;
            tool(st, list, Op::Cut, targets)
        }
        Kind::Point { def } => {
            let p = match def {
                PointDef::At(p) => get3(p)?,
                PointDef::On(p) => st.point(p)?,
                PointDef::Meet(a, p) => {
                    let ((o, d), f) = (st.axis(a)?, st.plane(p)?);
                    let k = dot(d, f.n());
                    if k.abs() < 1e-9 {
                        return Err(Error::NoPoint);
                    }
                    mad(o, d, -f.height(o) / k)
                }
            };
            st.points.insert(id, p);
            Ok(())
        }
        Kind::Sheet { sketch: s, profiles: p, curves, width, t, r, flip, op, targets } => {
            let s = sketch(st, *s)?;
            let (t, r) = (t.get(v)?, r.get(v)?);
            if t <= 0.0 {
                return Err(Error::Size);
            }
            let list = if curves.is_empty() && !s.regions.is_empty() {
                let h = if *flip { [-t, 0.0] } else { [0.0, t] };
                profiles(&s, p)?.iter().map(|r| make::prism(r, &s.frame, h, 0.0, id)).collect::<Result<_, _>>()?
            } else {
                let (chain, _) = s.sketch.path(&lines(&s.sketch, curves))?;
                let pieces: Vec<metal::Piece> = chain
                    .iter()
                    .map(|(i, back)| {
                        let mut pts = s.sketch.trace(*i);
                        if *back {
                            pts.reverse();
                        }
                        metal::Piece { pts, arc: s.sketch.round(*i) }
                    })
                    .collect();
                let w = width.get(v)?;
                if w == 0.0 {
                    return Err(Error::ZeroHeight);
                }
                vec![make::prism(&metal::strip(&pieces, t, r, if *flip { -1.0 } else { 1.0 })?, &s.frame, [w.min(0.0), w.max(0.0)], 0.0, id)?]
            };
            tool(st, list, *op, targets)
        }
        Kind::Flange { edges, len, angle, r, gap, seat, relief } => {
            let w = metal::Flange { len: len.get(v)?, angle: angle.get(v)?, r: r.get(v)?, gap: [gap[0].get(v)?, gap[1].get(v)?], seat: *seat, relief: relief.get(v)? };
            for (b, l) in edges_of(st, edges)? {
                st.bodies[b].solid = Arc::new(metal::flange(&st.bodies[b].solid, &l, &w, id)?);
            }
            Ok(())
        }
        Kind::Fold { face, line, angle, r, k, flip } => {
            let (b, f) = st.face(face)?;
            let (o, d) = st.axis(line)?;
            let d = if *flip { mul(d, -1.0) } else { d };
            st.bodies[b].solid = Arc::new(metal::fold(&st.bodies[b].solid, f, o, d, angle.get(v)?, r.get(v)?, k.get(v)?, id)?);
            Ok(())
        }
        Kind::Unfold { face, k, keep } => {
            let (b, f) = st.face(face)?;
            let flat = metal::unfold(&st.bodies[b].solid, f, k.get(v)?)?;
            let s = flat.solid(id)?;
            if *keep {
                // Neben das gebogene Teil, in der Ebene der gewählten Fläche.
                let x = flat.frame.unwrap_or(Frame::XY).x;
                let far = |s: &Solid, k: f64| s.verts.iter().map(|p| k * dot(*p, x)).fold(f64::NEG_INFINITY, f64::max) * k;
                let old = &st.bodies[b].solid;
                let gap = (far(old, 1.0) - far(old, -1.0)).abs() * 0.1 + 5.0;
                let s = s.moved(&Map::shift(mul(x, far(old, 1.0) - far(&s, -1.0) + gap)));
                return tool(st, vec![s], Op::New, &[]);
            }
            st.bodies[b].solid = Arc::new(s);
            Ok(())
        }
        Kind::Frame { sketch: s, curves, edges, profile, size, own, turn, corner, drop } => {
            let mut rails = vec![];
            if let Some(s) = s {
                let s = sketch(st, *s)?;
                for i in lines(&s.sketch, curves) {
                    let mut pts: Vec<V3> = s.sketch.trace(i).iter().map(|p| s.frame.at(*p)).collect();
                    if s.sketch.closed(i) {
                        pts.push(pts[0]);
                    }
                    if pts.len() > 1 {
                        rails.push(frame::Rail { pts, up: s.frame.n() });
                    }
                }
            }
            let mut hosts = vec![];
            if !edges.is_empty() {
                for (b, l) in edges_of(st, edges)? {
                    hosts.push(st.bodies[b].id);
                    let s = &st.bodies[b].solid;
                    for e in l {
                        let e = &s.edges()[e];
                        let mut pts = s.edge_pts(e);
                        if straight(&pts) {
                            pts = vec![pts[0], pts[pts.len() - 1]];
                        }
                        rails.push(frame::Rail { pts, up: [0.0, 0.0, 1.0] });
                    }
                }
            }
            let size = [size[0].get(v)?, size[1].get(v)?, size[2].get(v)?, size[3].get(v)?];
            let (region, stuff) = match own {
                Some(o) => (profiles(&*sketch(st, *o)?, &[])?.swap_remove(0), frame::Stuff::Own),
                None => (frame::section(*profile, size)?, frame::Stuff::Profile(*profile, size)),
            };
            for (s, m) in frame::build(&rails, &region, turn.get(v)?, *corner, id)? {
                st.members.insert(BodyId(id, count), Member { stuff, ..m });
                st.put(None, s, id, &mut count)?;
            }
            if *drop {
                st.bodies.retain(|b| !hosts.contains(&b.id));
            }
            Ok(())
        }
        Kind::Route { sketch: s, curves, points, d, wall, r, soft, sag } => {
            let (d, wall, r) = (d.get(v)?, wall.get(v)?, r.get(v)?);
            let mut closed = false;
            let legs = match s {
                Some(s) => {
                    let s = sketch(st, *s)?;
                    let (chain, ring) = s.sketch.path(&lines(&s.sketch, curves))?;
                    closed = ring;
                    // Gerade Stücke bekommen runde Ecken, Bögen und Kurven bleiben, wie sie sind.
                    let mut legs = vec![];
                    let mut run: Vec<V3> = vec![];
                    for (i, back) in chain {
                        let mut p = s.sketch.trace(i);
                        if back {
                            p.reverse();
                        }
                        if s.sketch.line(i).is_some() {
                            run.extend(p.iter().map(|p| s.frame.at(*p)));
                            continue;
                        }
                        if run.len() > 1 {
                            legs.extend(route::bend(&run, r)?);
                        }
                        run.clear();
                        legs.push(match s.sketch.round(i) {
                            Some((c, _)) => {
                                let (a, m, b) = (sub2(p[0], c), sub2(p[1], c), sub2(p[p.len() - 1], c));
                                let ccw = cross2(a, m) > 0.0;
                                let w = if s.sketch.closed(i) { TAU } else if ccw { sweep(angle2(a), angle2(b)) } else { sweep(angle2(b), angle2(a)) };
                                route::Leg::Arc { c: s.frame.at(c), a: mul(s.frame.n(), if ccw { 1.0 } else { -1.0 }), from: s.frame.at(p[0]), w }
                            }
                            None => {
                                if s.sketch.closed(i) {
                                    p.push(p[0]);
                                }
                                route::Leg::Free(p.iter().map(|p| s.frame.at(*p)).collect())
                            }
                        });
                    }
                    if run.len() > 1 {
                        // Ein ringsum gerader Weg beginnt in der Mitte einer Strecke, damit auch die erste Ecke rund wird.
                        if closed && legs.is_empty() {
                            let m = lerp(run[0], run[1], 0.5);
                            run[0] = m;
                            run.push(m);
                        }
                        legs.extend(route::bend(&run, r)?);
                    }
                    legs
                }
                None => {
                    let p = points.iter().map(|p| st.point(p)).collect::<Result<Vec<_>, _>>()?;
                    if p.len() < 2 {
                        return Err(Error::Pick);
                    }
                    if *soft { route::hang(&p, sag.get(v)?)? } else { route::bend(&p, r)? }
                }
            };
            let s = route::pipe(&legs, d, wall, closed, id)?;
            st.members.insert(BodyId(id, 0), route::table(&legs, frame::Stuff::Pipe(d, wall)));
            tool(st, vec![s], Op::New, &[])
        }
        Kind::Weld { edges, a, dash } => {
            let mut list = vec![];
            for (b, l) in edges_of(st, edges)? {
                let others: Vec<&Solid> = st.bodies.iter().enumerate().filter(|o| o.0 != b).map(|o| &*o.1.solid).collect();
                for e in l {
                    list.extend(route::seams(&st.bodies[b].solid, e, &others)?);
                }
            }
            let dash = match dash {
                Some([a, b]) => Some([a.get(v)?, b.get(v)?]),
                None => None,
            };
            let a = a.get(v)?;
            let (s, len) = route::weld(&list, a, dash, id)?;
            st.welds.insert(id, (a, len, s.len()));
            for s in s {
                st.put(None, s, id, &mut count)?;
            }
            Ok(())
        }
    }
}
/// Zählwert aus einem Feld.
fn whole(n: f64) -> usize {
    n.round().clamp(0.0, 1e6) as usize
}
/// Aufrecht auf der Ebene stehend, um die Normale gedreht.
fn upright(f: &Frame, p: V2, turn: f64, flip: bool) -> Frame {
    let g = Frame { o: f.at(p), ..*f };
    let g = if flip { Frame { y: mul(g.y, -1.0), ..g } } else { g };
    seat(&g, [0.0; 3], turn)
}
/// Linienzug einer Skizze, aus dem eine Fläche entsteht.
fn track(w: &Placed, curves: &[Id]) -> Result<make::Region, Error> {
    let s = &w.sketch;
    let (chain, closed) = s.path(&lines(s, curves))?;
    let (mut pts, mut src): (Vec<V2>, Vec<(Id, make::Trace)>) = (vec![], vec![]);
    for (i, back) in &chain {
        let mut t = s.trace(*i);
        if *back {
            t.reverse();
        }
        if pts.last().is_some_and(|l| dist2(*l, t[0]) < 1e-6) {
            pts.pop();
            src.pop();
        }
        let kind = match &s.curves[i].shape {
            Shape::Line { .. } => make::Trace::Line,
            Shape::Fixed { arc: Some((c, r)), .. } => make::Trace::Arc { c: *c, r: *r },
            Shape::Fixed { p, .. } if p.len() == 2 => make::Trace::Line,
            _ => s.round(*i).map_or(make::Trace::Free, |(c, r)| make::Trace::Arc { c, r }),
        };
        src.extend(vec![(*i, kind); t.len()]);
        pts.extend(t);
    }
    if closed && pts.len() > 2 && dist2(pts[0], pts[pts.len() - 1]) < 1e-6 {
        pts.pop();
        src.pop();
    }
    if pts.len() < 2 {
        return Err(Error::Empty);
    }
    let mut l = Loop { pts, src };
    if closed && l.area() < 0.0 {
        l.flip();
    }
    Ok(Region::line(l, closed))
}
/// Steht ein Schritt für Volumen an einer offenen Fläche?
fn needs_solid(st: &State, k: &Kind) -> bool {
    let faces: Vec<&FaceRef> = match k {
        Kind::Shell { open, .. } => open.iter().collect(),
        Kind::Draft { faces, .. } | Kind::PushPull { faces, .. } | Kind::DeleteFace { faces } | Kind::SplitFace { faces, .. } | Kind::ReplaceFace { faces, .. } | Kind::Dome { faces, .. } | Kind::Lip { faces, .. } => faces.iter().collect(),
        Kind::Thread { face, more, .. } => std::iter::once(face).chain(more).collect(),
        Kind::Emboss { face, .. } | Kind::Tabs { face, .. } | Kind::Fold { face, .. } | Kind::Unfold { face, .. } => vec![face],
        _ => vec![],
    };
    let edges: &[EdgeRef] = match k {
        Kind::Fillet { edges, .. } | Kind::Chamfer { edges, .. } | Kind::Dogbone { edges, .. } | Kind::Flange { edges, .. } => edges,
        _ => &[],
    };
    let open = |b: usize| st.bodies[b].solid.is_open();
    faces.into_iter().any(|f| st.face(f).is_ok_and(|f| open(f.0))) || edges.iter().any(|e| st.edge(e).is_ok_and(|e| open(e.0))) || matches!(k, Kind::Shell { body, .. } if st.body(*body).is_ok_and(|b| b.solid.is_open()))
}
/// Punkte eines Wegs aus einer Skizze mit der Kurve, aus der sie stammen, und ob er geschlossen ist.
fn way(w: &Placed, curves: &[Id]) -> Result<(Vec<(V3, u32)>, bool), Error> {
    let (chain, closed) = w.sketch.path(&lines(&w.sketch, curves))?;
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
    if closed && pts.len() > 2 && dist(pts[0].0, pts[pts.len() - 1].0) < 1e-6 {
        pts.pop();
    }
    Ok((pts, closed))
}
/// Stelle und Richtung nach `s` Millimetern auf einem Linienzug.
fn along(p: &[V3], closed: bool, s: f64) -> (V3, V3) {
    let n = p.len();
    let count = if closed { n } else { n - 1 };
    let mut left = s;
    for i in 0..count {
        let (a, b) = (p[i], p[(i + 1) % n]);
        let l = dist(a, b);
        if left <= l + 1e-9 || i + 1 == count {
            // Richtung zwischen den Nachbarn weich überblendet, damit Bögen nicht springen.
            let d = |k: isize| {
                let k = if closed { k.rem_euclid(n as isize) } else { k.clamp(0, count as isize - 1) } as usize;
                unit(sub(p[(k + 1) % n], p[k]))
            };
            let (i, t) = (i as isize, (left / l.max(1e-12)).clamp(0.0, 1.0));
            let soft = |x: V3, y: V3| if dot(x, y) > 0.9 { unit(add(x, y)) } else { d(i) };
            return (lerp(a, b, t), unit(lerp(soft(d(i - 1), d(i)), soft(d(i), d(i + 1)), t)));
        }
        left -= l;
    }
    (p[0], [0.0; 3])
}
/// Alles links eines offenen Linienzugs, der an beiden Enden gerade verlängert ist.
fn halfplane(s: &Sketch, far: f64) -> Result<Region, Error> {
    let (chain, closed) = s.path(&lines(s, &[]))?;
    if closed {
        return Err(Error::NoProfile);
    }
    let mut p: Vec<V2> = vec![];
    for (i, back) in chain {
        let mut t = s.trace(i);
        if back {
            t.reverse();
        }
        if p.last().is_some_and(|l| dist2(*l, t[0]) < 1e-6) {
            p.pop();
        }
        p.extend(t);
    }
    let n = p.len();
    if n < 2 {
        return Err(Error::Empty);
    }
    let (a, b) = (unit2(sub2(p[0], p[1])), unit2(sub2(p[n - 1], p[n - 2])));
    p[0] = add2(p[0], mul2(a, far));
    p[n - 1] = add2(p[n - 1], mul2(b, far));
    let side = perp(unit2(sub2(p[n - 1], p[0])));
    let (e, f) = (add2(p[n - 1], mul2(side, far)), add2(p[0], mul2(side, far)));
    p.extend([e, f]);
    Ok(Region::new(Loop::polygon(p), vec![]))
}
/// Gewählte Flächen je Körper.
fn by_body(st: &State, faces: &[FaceRef]) -> Result<BTreeMap<usize, Vec<u32>>, Error> {
    let mut by: BTreeMap<usize, Vec<u32>> = BTreeMap::new();
    for f in faces {
        let (b, f) = st.face(f)?;
        let l = by.entry(b).or_default();
        if !l.contains(&f) {
            l.push(f);
        }
    }
    if by.is_empty() { Err(Error::Pick) } else { Ok(by) }
}
/// Gewählte Kanten je Körper.
fn edges_of(st: &State, edges: &[EdgeRef]) -> Result<BTreeMap<usize, Vec<usize>>, Error> {
    let mut by: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for e in edges {
        let (b, e) = st.edge(e)?;
        let l = by.entry(b).or_default();
        if !l.contains(&e) {
            l.push(e);
        }
    }
    if by.is_empty() { Err(Error::Pick) } else { Ok(by) }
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
    let by = edges_of(st, edges)?;
    let mid = |b: usize, e: usize| {
        let s = &st.bodies[b].solid;
        EdgeRef::to(BodyId::default(), s, &s.edges()[e]).at
    };
    let at = by.iter().flat_map(|(b, l)| l.iter().map(|e| mid(*b, *e))).collect();
    st.trims.insert(id, (at, cut));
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
    // Verrundungen erst, wenn alle Kopien stehen.
    let (trims, steps): (Vec<u32>, Vec<u32>) = items.steps.iter().partition(|s| st.trims.contains_key(s));
    for s in &steps {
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
    for s in trims {
        let (at, cut) = st.trims[&s].clone();
        let mut by: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        let wanted: Vec<V3> = maps.iter().flat_map(|m| at.iter().map(|p| m.at(*p)).collect::<Vec<_>>()).collect();
        for p in wanted {
            let near = |(b, x): (usize, &Body)| x.solid.edges().iter().enumerate().map(|(i, e)| (x.solid.edge_dist(e, p), b, i)).min_by(|a, b| a.0.total_cmp(&b.0));
            // Kopien neben dem Körper haben dort keine Kante.
            if let Some((_, b, e)) = st.bodies.iter().enumerate().filter_map(near).min_by(|a, b| a.0.total_cmp(&b.0)).filter(|x| x.0 < 0.05) {
                let l = by.entry(b).or_default();
                if !l.contains(&e) {
                    l.push(e);
                }
            }
        }
        if by.is_empty() {
            return Err(Error::NoEdge);
        }
        for (b, l) in by {
            st.bodies[b].solid = Arc::new(blend(&st.bodies[b].solid, &l, cut, id)?);
        }
    }
    if items.bodies.is_empty() {
        return Ok(());
    }
    for i in st.pick(&items.bodies)? {
        let s = st.bodies[i].solid.clone();
        for (k, m) in maps.iter().enumerate() {
            let c = s.mapped(m, copied(k as u32 + 1));
            if join && !s.is_open() {
                let j = boolean(&st.bodies[i].solid.clone(), &c, Op::Join)?;
                if j.parts() < s.parts() * 2 {
                    st.bodies[i].solid = Arc::new(j);
                    continue;
                }
            }
            if let Some(m) = st.members.get(&st.bodies[i].id).cloned() {
                st.members.insert(BodyId(id, *count), m);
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
/// Bereich einer Verformung: Mittellinie durch die gemeinsame Mitte, Anfang und Ende in Prozent der Länge.
pub fn zone<'a>(l: impl Iterator<Item = &'a Solid>, a: V3, [v, turn, from, to]: [f64; 4], slim: bool) -> Result<crate::warp::Zone, Error> {
    let (mut b, mut lo, mut hi) = (Bounds::default(), f64::INFINITY, f64::NEG_INFINITY);
    for s in l {
        b.join(&s.bounds());
        s.verts.iter().map(|p| dot(*p, a)).for_each(|h| (lo, hi) = (lo.min(h), hi.max(h)));
    }
    if b.is_empty() {
        return Err(Error::NoBody);
    }
    if !(0.0..=100.0).contains(&from) || !(0.0..=100.0).contains(&to) || to - from < 0.1 {
        return Err(Error::Size);
    }
    let c = b.center();
    let h = |p: f64| lo + (hi - lo) * p / 100.0 - dot(c, a);
    Ok(crate::warp::Zone { o: c, a, d: crate::warp::side(a, turn), from: h(from), to: h(to), v, slim })
}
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
    /// Stand nach dem Schritt an dieser Stelle.
    pub fn after(&self, i: usize) -> Arc<State> {
        self.states.get(i).cloned().unwrap_or_default()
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
        m.rename_column(&from, to);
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
            AxisRef::Points(p, q) => [p, q].into_iter().for_each(|p| point(p, v)),
            AxisRef::Planes(p, q) => [p, q].into_iter().for_each(|p| plane(p, v)),
            _ => {}
        }
    }
    fn point(p: &PointRef, v: &mut Vec<u32>) {
        match p {
            PointRef::Made(i) | PointRef::Sketch(i, _) => v.push(*i),
            PointRef::Corner { body, .. } => v.push(body.0),
            PointRef::Edge(e) => v.push(e.body.0),
            PointRef::Face(f) => v.push(f.body.0),
            PointRef::Origin | PointRef::Free(_) => {}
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
        Kind::Primitive { on, targets, .. } | Kind::Coil { on, targets, .. } | Kind::Gear { on, targets, .. } | Kind::Pulley { on, targets, .. } | Kind::Splined { on, targets, .. } | Kind::Brick { on, targets, .. } => {
            plane(on, &mut v);
            ids(targets, &mut v);
        }
        Kind::Slab { walls, .. } | Kind::Roof { walls, .. } => ids(walls, &mut v),
        Kind::Stairs { on, .. } | Kind::Furnish { on, .. } => plane(on, &mut v),
        Kind::Hole { spots, targets, .. } | Kind::Part { spots, targets, .. } | Kind::Boss { spots, targets, .. } | Kind::Snap { spots, targets, .. } => {
            if let Kind::Snap { into, .. } = k {
                ids(into, &mut v);
            }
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
        Kind::Thread { face, more, .. } => v.extend(std::iter::once(face).chain(more).map(|f| f.body.0)),
        Kind::LayFlat { face, .. } => v.push(face.body.0),
        Kind::Fillet { edges, .. } | Kind::Chamfer { edges, .. } | Kind::Dogbone { edges, .. } => v.extend(edges.iter().map(|e| e.body.0)),
        Kind::Shell { body, open, .. } => {
            v.push(body.0);
            v.extend(open.iter().map(|f| f.body.0));
        }
        Kind::Draft { faces, plane: p, .. } => {
            v.extend(faces.iter().map(|f| f.body.0));
            plane(p, &mut v);
        }
        Kind::PushPull { faces, .. } | Kind::DeleteFace { faces } | Kind::Dome { faces, .. } | Kind::Lip { faces, .. } => v.extend(faces.iter().map(|f| f.body.0)),
        Kind::SplitFace { faces, by, sketch } => {
            v.extend(faces.iter().map(|f| f.body.0));
            match sketch {
                Some(s) => v.push(*s),
                None => plane(by, &mut v),
            }
        }
        Kind::ReplaceFace { faces, by } => {
            v.extend(faces.iter().map(|f| f.body.0));
            plane(by, &mut v);
        }
        Kind::Emboss { sketch, face, .. } => v.extend([*sketch, face.body.0]),
        Kind::Corner { at, .. } => at.iter().for_each(|p| point(p, &mut v)),
        Kind::Cells { bodies, .. } | Kind::Hull { bodies, .. } | Kind::Struts { bodies, .. } | Kind::MeshFix { bodies, .. } => ids(bodies, &mut v),
        Kind::Fingers { a, b, .. } => ids(&[*a, *b], &mut v),
        Kind::Tabs { face, into, .. } => v.extend([face.body.0, into.0]),
        Kind::PatternPath { items, path: s, .. } | Kind::PatternPoints { items, sketch: s } => {
            ids(&items.bodies, &mut v);
            v.extend(&items.steps);
            v.push(*s);
        }
        Kind::Grid { sketch, targets, .. } => {
            v.push(*sketch);
            ids(targets, &mut v);
        }
        Kind::Sheet { sketch, targets, .. } => {
            v.push(*sketch);
            ids(targets, &mut v);
        }
        Kind::Flange { edges, .. } | Kind::Weld { edges, .. } => v.extend(edges.iter().map(|e| e.body.0)),
        Kind::Fold { face, line, .. } => {
            v.push(face.body.0);
            axis(line, &mut v);
        }
        Kind::Unfold { face, .. } => v.push(face.body.0),
        Kind::Frame { sketch, edges, own, .. } => {
            v.extend(sketch.iter().chain(own));
            v.extend(edges.iter().map(|e| e.body.0));
        }
        Kind::Route { sketch, points, .. } => {
            v.extend(sketch);
            points.iter().for_each(|p| point(p, &mut v));
        }
        Kind::SkinPull { sketch, .. } => v.push(*sketch),
        Kind::SkinTurn { sketch, axis: a, .. } => {
            v.push(*sketch);
            axis(a, &mut v);
        }
        Kind::SkinSweep { sketch, path, .. } => v.extend([*sketch, *path]),
        Kind::SkinLoft { sections, .. } => v.extend(sections.iter().map(|s| s.0)),
        Kind::SkinFill { sketch, edges, .. } => {
            v.extend(sketch);
            v.extend(edges.iter().map(|e| e.body.0));
        }
        Kind::SkinCopy { faces, .. } => v.extend(faces.iter().map(|f| f.body.0)),
        Kind::Stitch { bodies, .. } => ids(bodies, &mut v),
        Kind::Extend { edges, .. } => v.extend(edges.iter().map(|e| e.body.0)),
        Kind::Thicken { bodies, targets, .. } => {
            ids(bodies, &mut v);
            ids(targets, &mut v);
        }
        Kind::Trim { bodies, by, tool, .. } => {
            ids(bodies, &mut v);
            match tool {
                Some(t) => v.push(t.0),
                None => plane(by, &mut v),
            }
        }
        Kind::Cage { targets, .. } => ids(targets, &mut v),
        Kind::Clay { body, .. } => v.push(body.0),
        Kind::Point { def } => match def {
            PointDef::At(_) => {}
            PointDef::On(p) => point(p, &mut v),
            PointDef::Meet(a, p) => {
                axis(a, &mut v);
                plane(p, &mut v);
            }
        },
        Kind::Combine { target, tools, .. } => {
            v.push(target.0);
            ids(tools, &mut v);
        }
        Kind::Split { bodies, by, .. } => {
            ids(bodies, &mut v);
            plane(by, &mut v);
        }
        Kind::Move { bodies, axis: a, .. } | Kind::Warp { bodies, axis: a, .. } => {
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
            PlaneDef::Through(a, b, c) => [a, b, c].into_iter().for_each(|p| point(p, &mut v)),
            PlaneDef::Tangent(f, _) => v.push(f.body.0),
            PlaneDef::Path { sketch, .. } => v.push(*sketch),
        },
        Kind::Axis { def } => axis(def, &mut v),
        Kind::Relief { on, .. } | Kind::Canvas { on, .. } => plane(on, &mut v),
        Kind::Mesh { .. } | Kind::Cloud { .. } | Kind::Link { .. } => {}
        Kind::Wall { sketch, .. } => v.push(*sketch),
        Kind::Opening { spots, .. } => match spots {
            Spots::Sketch { sketch, .. } => v.push(*sketch),
            Spots::On { plane: p, .. } => plane(p, &mut v),
        },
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
        d.add("", Kind::Fillet { edges, r: "3".into(), r2: None }).unwrap();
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
    fn one_thread_step_serves_several_rods() {
        let mut d = Design::default();
        for x in [0, 30] {
            json(&mut d, &format!(r#"{{"type":"primitive","shape":"cylinder","at":["{x}","0","0"],"size":["10","20","0"],"op":"new"}}"#));
        }
        let before = vol(&d);
        json(&mut d, r#"{"type":"thread","face":{"at":[5,0,10]},"pitch":"1.5"}"#);
        let one = before - vol(&d);
        assert!(one > 10.0 && d.undo());
        json(&mut d, r#"{"type":"thread","face":{"at":[5,0,10]},"more":[{"at":[35,0,10]}],"pitch":"1.5"}"#);
        near(before - vol(&d), one * 2.0, 1e-6);
        assert_eq!(d.state().bodies.len(), 2);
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
    fn ok(d: &Design) {
        assert!(d.errors.iter().all(Option::is_none), "{:?}", d.errors);
        for b in &d.state().bodies {
            b.solid.check().unwrap();
        }
    }
    #[test]
    fn patterns_repeat_roundings_and_follow_paths() {
        let mut d = Design::default();
        json(&mut d, r#"{"type":"primitive","shape":"box","size":[100,60,5]}"#);
        let p = json(&mut d, r#"{"type":"primitive","shape":"cylinder","on":{"face":{"at":[0,0,5]}},"at":[-40,0,0],"size":[10,8,0],"op":"join"}"#);
        let f = json(&mut d, r#"{"type":"fillet","edges":[{"at":[-35,0,13]}],"r":1}"#);
        let one = vol(&d) - 30000.0;
        json(&mut d, &format!(r#"{{"type":"pattern_rect","items":{{"steps":[{p},{f}]}},"a":"x","n":4,"gap":20}}"#));
        near(vol(&d) - 30000.0, one * 4.0, 1e-6);
        ok(&d);
        let path = json(&mut d, r#"{"type":"sketch","sketch":{"on":"xy","points":{"10":[-40,-25],"11":[40,-25],"12":[40,0]},"curves":{"13":{"line":{"a":10,"b":11},"aux":false},"14":{"line":{"a":11,"b":12},"aux":false}},"next":20}}"#);
        let b = json(&mut d, r#"{"type":"primitive","shape":"box","at":[-40,-25,20],"size":[4,2,2]}"#);
        json(&mut d, &format!(r#"{{"type":"pattern_path","items":{{"bodies":[[{b},0]]}},"path":{path},"n":8,"align":true}}"#));
        let st = d.state();
        assert_eq!(st.bodies.len(), 9);
        let last = st.bodies[8].solid.bounds();
        assert!(dist(last.center(), [40.0, 0.0, 21.0]) < 1e-6 && (last.size()[1] - 4.0).abs() < 1e-6, "{last:?}");
        let dots = json(&mut d, r#"{"type":"sketch","sketch":{"on":"xy","points":{"10":[-40,-25],"11":[0,40],"12":[20,40]},"curves":{},"next":20}}"#);
        json(&mut d, &format!(r#"{{"type":"pattern_points","items":{{"bodies":[[{b},0]]}},"sketch":{dots}}}"#));
        assert_eq!(d.state().bodies.len(), 11);
        assert!(dist(d.state().bodies[10].solid.bounds().center(), [20.0, 40.0, 21.0]) < 1e-6);
        ok(&d);
    }
    #[test]
    fn single_faces() {
        let mut d = Design::default();
        json(&mut d, r#"{"type":"primitive","shape":"box","size":[40,30,10]}"#);
        json(&mut d, r#"{"type":"hole","spots":{"on":{"plane":{"face":{"at":[0,0,10]}},"at":[[10,0]]}},"d":6}"#);
        json(&mut d, r#"{"type":"delete_face","faces":[{"at":[13,0,5]}]}"#);
        near(vol(&d), 12000.0, 1e-9);
        // Eine offene Linie teilt die Deckfläche, danach lässt sich eine Hälfte allein ziehen.
        let s = json(&mut d, r#"{"type":"sketch","sketch":{"on":"xy","points":{"10":[-5,-3],"11":[-5,8]},"curves":{"13":{"line":{"a":10,"b":11},"aux":false}},"next":20}}"#);
        json(&mut d, &format!(r#"{{"type":"split_face","faces":[{{"at":[0,0,10]}}],"sketch":{s}}}"#));
        json(&mut d, r#"{"type":"push_pull","faces":[{"at":[-12,0,10]}],"d":5}"#);
        near(vol(&d), 12000.0 + 15.0 * 30.0 * 5.0, 1e-9);
        let pl = json(&mut d, r#"{"type":"plane","def":{"offset":["xy",20]}}"#);
        json(&mut d, &format!(r#"{{"type":"replace_face","faces":[{{"at":[10,0,10]}}],"by":{{"made":{pl}}}}}"#));
        near(vol(&d), 450.0 * 15.0 + 750.0 * 20.0, 1e-9);
        json(&mut d, r#"{"type":"corner","at":[{"corner":{"at":[20,15,20]}}],"a":3}"#);
        near(vol(&d), 450.0 * 15.0 + 750.0 * 20.0 - 4.5, 1e-9);
        json(&mut d, r#"{"type":"dome","faces":[{"at":[-12,0,15]}],"h":3}"#);
        ok(&d);
    }
    #[test]
    fn sheet_frame_route_and_weld_steps() {
        let mut e = Design::default();
        // Offener Linienzug wird zum gebogenen Blech.
        let mut s = Sketch::new(PlaneRef::Xz);
        let p = [[0.0, 0.0], [60.0, 0.0], [60.0, 30.0]].map(|p| s.point(p));
        for i in 0..2 {
            s.add(Shape::Line { a: p[i], b: p[i + 1] });
        }
        let line = e.add("Skizze", Kind::Sketch { sketch: s }).unwrap();
        let kind = |json: &str| serde_json::from_str::<Kind>(json).unwrap();
        let base = e.add("Blech", kind(&format!(r#"{{"type":"sheet","sketch":{line},"width":"80","t":"2","r":"3"}}"#))).unwrap();
        let st = e.state();
        assert_eq!(st.bodies.len(), 1);
        let body = BodyId(base, 0);
        let top = FaceRef { body, name: None, at: [20.0, -20.0, 2.0] };
        // Lasche an der freien Kante, dann flach daneben.
        let edge = EdgeRef { body, names: None, at: [0.0, -40.0, 2.0] };
        e.add("Lasche", Kind::Flange { edges: vec![edge], len: "20".into(), angle: right(), r: "3".into(), gap: zero2(), seat: metal::Seat::Inside, relief: zero() }).unwrap();
        e.add("Abwicklung", Kind::Unfold { face: top, k: neutral(), keep: true }).unwrap();
        let st = e.state();
        assert_eq!(st.bodies.len(), 2);
        assert!(st.bodies[1].solid.bounds().min[0] > st.bodies[0].solid.bounds().max[0]);
        let flat = metal::unfold(&st.bodies[0].solid, top.find(&st.bodies[0].solid).unwrap(), 0.44).unwrap();
        assert_eq!(flat.bends.len(), 2);

        // Gestell aus den Kanten eines Quaders, der danach verschwindet
        let mut e = Design::default();
        let cube = e.add("Quader", kind(r#"{"type":"primitive","shape":"box","size":["600","400","800"]}"#)).unwrap();
        let edges: Vec<EdgeRef> = { let b = &e.state().bodies[0]; b.solid.edges().iter().map(|x| EdgeRef::to(b.id, &b.solid, x)).collect() };
        assert_eq!(edges.len(), 12);
        let f = Kind::Frame { sketch: None, curves: vec![], edges, profile: Profile::Box, size: ["40", "40", "3", "0"].map(Into::into), own: None, turn: zero(), corner: frame::Corner::Miter, drop: true };
        let frame = e.add("Rahmen", f).unwrap();
        let st = e.state();
        assert_eq!(st.bodies.len(), 12);
        let l = st.cut_list();
        assert_eq!(l.iter().map(|r| r.bodies.len()).collect::<Vec<_>>(), [4, 4, 4]);
        assert_eq!(l[0].member.stuff.size(), "40 × 40 × 3");
        // Kopien zählen in der Liste mit.
        e.add("Kopie", kind(&format!(r#"{{"type":"mirror","items":{{"bodies":[[{frame},0]]}},"plane":{{"free":{{"o":[0,0,2000],"x":[1,0,0],"y":[0,1,0]}}}}}}"#))).unwrap();
        assert_eq!(e.state().cut_list().iter().map(|r| r.bodies.len()).sum::<usize>(), 13);
        assert!(e.users(cube).contains(&frame));

        // Rohr durch Punkte und eine Naht an einem Pfosten
        let mut e = Design::default();
        let pts = [[0.0, 0.0, 0.0], [100.0, 0.0, 0.0], [100.0, 0.0, 100.0]].map(PointRef::Free).to_vec();
        e.add("Rohr", Kind::Route { sketch: None, curves: vec![], points: pts, d: "12".into(), wall: one(), r: "20".into(), soft: false, sag: zero() }).unwrap();
        assert_eq!(e.state().cut_list()[0].member.bends.len(), 1);
        e.add("Platte", kind(r#"{"type":"primitive","shape":"box","size":["200","200","10"],"at":["0","300","0"]}"#)).unwrap();
        let post = e.add("Pfosten", kind(r#"{"type":"primitive","shape":"box","size":["40","40","100"],"at":["0","300","10"]}"#)).unwrap();
        let foot = EdgeRef { body: BodyId(post, 0), names: None, at: [20.0, 300.0, 10.0] };
        let w = e.add("Naht", Kind::Weld { edges: vec![foot], a: "4".into(), dash: None }).unwrap();
        assert!((e.state().welds[&w].1 - 40.0).abs() < 1e-6);
        // Geschlossener Weg aus geraden Strecken wird ein Ring mit vier Bögen.
        let mut s = Sketch::new(PlaneRef::Xy);
        let p = [[0.0, 0.0], [90.0, 0.0], [90.0, 60.0], [0.0, 60.0]].map(|p| s.point(p));
        for i in 0..4 {
            s.add(Shape::Line { a: p[i], b: p[(i + 1) % 4] });
        }
        let mut e = Design::default();
        let s = e.add("Skizze", Kind::Sketch { sketch: s }).unwrap();
        e.add("Ring", kind(&format!(r#"{{"type":"route","sketch":{s},"d":"10","wall":"1","r":"15"}}"#))).unwrap();
        let st = e.state();
        assert_eq!(st.cut_list()[0].member.bends.len(), 4);
        assert!((st.cut_list()[0].member.len - (300.0 - 120.0 + TAU * 15.0)).abs() < 1e-6);
        assert!((st.bodies[0].solid.mass().volume / (PI * 9.0 * st.cut_list()[0].member.len) - 1.0).abs() < 0.01);
    }
    #[test]
    fn points_axes_and_planes() {
        let mut d = Design::default();
        json(&mut d, r#"{"type":"primitive","shape":"box","size":[40,30,10]}"#);
        let p = json(&mut d, r#"{"type":"point","def":{"at":[0,0,30]}}"#);
        let a = json(&mut d, &format!(r#"{{"type":"axis","def":{{"points":["origin",{{"made":{p}}}]}}}}"#));
        assert_eq!(d.state().axes[&a], ([0.0; 3], [0.0, 0.0, 1.0]));
        let x = json(&mut d, r#"{"type":"axis","def":{"planes":["xy","xz"]}}"#);
        near(d.state().axes[&x].1[0].abs(), 1.0, 1e-12);
        let m = json(&mut d, &format!(r#"{{"type":"point","def":{{"meet":[{{"made":{a}}},{{"face":{{"at":[0,0,10]}}}}]}}}}"#));
        assert_eq!(d.state().points[&m], [0.0, 0.0, 10.0]);
        let t = json(&mut d, r#"{"type":"plane","def":{"through":[{"corner":{"at":[20,15,10]}},{"corner":{"at":[-20,15,10]}},{"edge":{"at":[0,-15,0]}}]}}"#);
        let f = d.state().planes[&t];
        near(f.height([0.0, -15.0, 0.0]), 0.0, 1e-9);
        json(&mut d, r#"{"type":"primitive","shape":"cylinder","at":[60,0,0],"size":[20,10,0]}"#);
        let t = json(&mut d, r#"{"type":"plane","def":{"tangent":[{"at":[70,0,5]},90]}}"#);
        let f = d.state().planes[&t];
        assert!(dist(f.o, [60.0, 10.0, 5.0]) < 1e-9 && dist(f.n(), [0.0, 1.0, 0.0]) < 1e-9, "{f:?}");
        let s = json(&mut d, r#"{"type":"sketch","sketch":{"on":"xy","points":{"10":[0,0],"11":[40,0]},"curves":{"13":{"line":{"a":10,"b":11},"aux":false}},"next":20}}"#);
        let t = json(&mut d, &format!(r#"{{"type":"plane","def":{{"path":{{"sketch":{s},"at":25}}}}}}"#));
        assert!(dist(d.state().planes[&t].o, [10.0, 0.0, 0.0]) < 1e-9);
        ok(&d);
        assert_eq!(uses(&d.model.step(a).unwrap().kind), vec![p]);
    }
    #[test]
    fn joints_machine_parts_and_grids() {
        let mut d = Design::default();
        json(&mut d, r#"{"type":"primitive","shape":"box","size":[100,60,5]}"#);
        json(&mut d, r#"{"type":"primitive","shape":"box","at":[47.5,0,0],"size":[5,60,50]}"#);
        json(&mut d, r#"{"type":"fingers","a":[1,0],"b":[2,0],"n":5,"play":0.1}"#);
        json(&mut d, r#"{"type":"primitive","shape":"box","at":[0,0,5],"size":[60,5,30]}"#);
        json(&mut d, r#"{"type":"tabs","face":{"body":[4,0],"at":[0,0,5]},"into":[1,0],"n":2,"w":8,"play":0.2}"#);
        assert_eq!(d.state().bodies.len(), 3);
        near(d.state().body(BodyId(4, 0)).unwrap().solid.bounds().min[2], 0.0, 1e-9);
        let s = json(&mut d, r#"{"type":"sketch","sketch":{"on":{"face":{"body":[4,0],"at":[-25,-2.5,20]}},"points":{},"curves":{},"next":3}}"#);
        d.edit("", |m| if let Kind::Sketch { sketch } = &mut m.step_mut(s).unwrap().kind { sketch.add_rect([-25.0, 10.0], [25.0, 30.0]); });
        let v = vol(&d);
        json(&mut d, &format!(r#"{{"type":"grid","sketch":{s},"size":6,"wall":1.2,"border":1,"depth":5,"targets":[[4,0]]}}"#));
        assert!(vol(&d) < v - 1000.0);
        json(&mut d, r#"{"type":"boss","spots":{"on":{"plane":{"face":{"body":[1,0],"at":[-40,20,5]}},"at":[[-30,20],[-30,-20]]}},"d":7,"h":8,"hole":2.5,"ribs":4,"reach":3}"#);
        json(&mut d, r#"{"type":"snap","spots":{"on":{"plane":{"face":{"body":[1,0],"at":[-40,0,5]}},"at":[[-45,0]]}},"w":6,"t":1.5,"len":10,"hook":1,"angle":30}"#);
        json(&mut d, r#"{"type":"gear","at":[0,0,60],"m":1,"z":20,"width":5,"bore":5,"helix":15}"#);
        json(&mut d, r#"{"type":"pulley","at":[40,0,60],"z":20,"width":7,"flange":1,"bore":5}"#);
        json(&mut d, r#"{"type":"splined","at":[80,0,60],"n":6,"inner":11,"outer":14,"b":3,"len":20}"#);
        json(&mut d, r#"{"type":"hull","bodies":[[1,0]],"shape":"box","gap":2,"keep":true}"#);
        json(&mut d, r#"{"type":"mesh_fix","bodies":[[1,0]],"tol":0.01}"#);
        ok(&d);
        let mut d = Design::default();
        json(&mut d, r#"{"type":"primitive","shape":"box","size":[20,20,20]}"#);
        json(&mut d, r#"{"type":"primitive","shape":"box","at":[10,0,0],"size":[20,20,20]}"#);
        json(&mut d, r#"{"type":"cells","at":[[5,0,10],[15,0,10]],"join":true}"#);
        near(vol(&d), 8000.0, 1e-9);
        assert_eq!(d.state().bodies.len(), 1);
        for s in &d.model.steps {
            assert_eq!(serde_json::to_value(&s.kind).unwrap()["type"], Kind::NAMES[s.kind.index()].0);
        }
    }
    #[test]
    fn surfaces_step_by_step() {
        let mut d = Design::default();
        let mut s = Sketch::new(PlaneRef::Xy);
        s.add_line([0.0, 0.0], [20.0, 0.0]);
        let s = d.add("", Kind::Sketch { sketch: s }).unwrap();
        let wall = json(&mut d, &format!(r#"{{"type":"skin_pull","sketch":{s},"a":"10"}}"#));
        let id = d.state().bodies[0].id;
        assert!(d.state().bodies[0].solid.is_open());
        // Ein Werkzeug ohne Ziel lässt offene Flächen in Ruhe, Verrunden geht nicht.
        assert!(d.add("", Kind::Fillet { edges: vec![EdgeRef { body: id, at: [10.0, 0.0, 10.0], ..EdgeRef::to(id, &d.state().bodies[0].solid.clone(), &d.state().bodies[0].solid.edges()[0]) }], r: "1".into(), r2: None }).is_err());
        json(&mut d, &format!(r#"{{"type":"extend","edges":[{{"body":[{},0],"at":[10,0,10]}}],"d":"5"}}"#, id.0));
        near(d.state().bodies[0].solid.mass().area, 300.0, 1e-9);
        json(&mut d, r#"{"type":"primitive","shape":"box","at":["10","0","5"],"size":["10","10","5"]}"#);
        // Ein Körper trennt die Fläche: außen bleibt der Rest, innen ein Rechteck.
        let bx = d.state().bodies[1].id;
        let t = json(&mut d, &format!(r#"{{"type":"trim","bodies":[[{},0]],"tool":[{},{}],"keep":"back","drop":true}}"#, id.0, bx.0, bx.1));
        near(d.state().bodies[0].solid.mass().area, 50.0, 1e-6);
        assert_eq!(d.state().bodies.len(), 1);
        json(&mut d, r#"{"type":"thicken","a":"2"}"#);
        near(vol(&d), 100.0, 1e-6);
        assert!(d.state().bodies[0].id == id && t > wall);
        // Würfel aus sechs einzeln kopierten Flächen.
        let mut d = Design::default();
        json(&mut d, r#"{"type":"primitive","shape":"box","size":["10","10","10"]}"#);
        for at in ["[5,0,5]", "[-5,0,5]", "[0,5,5]", "[0,-5,5]", "[0,0,0]", "[0,0,10]"] {
            json(&mut d, &format!(r#"{{"type":"skin_copy","faces":[{{"body":[1,0],"at":{at}}}]}}"#));
        }
        json(&mut d, r#"{"type":"stitch"}"#);
        assert_eq!(d.state().bodies.len(), 2);
        near(d.state().bodies[1].solid.mass().volume, 1000.0, 1e-9);
        // Deckel mit Kuppel auf ein Rohr.
        let mut d = Design::default();
        let mut s = Sketch::new(PlaneRef::Xy);
        s.add_circle([0.0, 0.0], 10.0);
        let s = d.add("", Kind::Sketch { sketch: s }).unwrap();
        json(&mut d, &format!(r#"{{"type":"skin_pull","sketch":{s},"a":"10"}}"#));
        json(&mut d, r#"{"type":"skin_fill","edges":[{"at":[10,0,10]}],"rise":"4"}"#);
        json(&mut d, &format!(r#"{{"type":"skin_fill","sketch":{s}}}"#));
        json(&mut d, r#"{"type":"stitch"}"#);
        assert!(d.state().bodies.len() == 1 && vol(&d) > PI * 1000.0 + 400.0, "{} {}", d.state().bodies.len(), vol(&d));
        // Freie Form und Ton darauf, durch JSON und zurück.
        let mut d = Design::default();
        let c = crate::cage::Cage::start(crate::cage::Start::Box, [20.0; 3], [1; 3]);
        d.add("", Kind::Cage { cage: c, fine: 3, op: Op::New, targets: vec![] }).unwrap();
        let v = vol(&d);
        json(&mut d, r#"{"type":"clay","strokes":[{"tool":"pull","r":5,"k":1,"p":[[0,0,7],[1,0,7]]}]}"#);
        assert!(vol(&d) > v + 5.0);
        let m: Model = serde_json::from_str(&serde_json::to_string(&d.model).unwrap()).unwrap();
        assert_eq!(m, d.model);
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
