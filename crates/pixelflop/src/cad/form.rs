//! Arbeitsschritte einstellen: welche Auswahl ein Schritt braucht, seine Maße und die Pfeile zum Ziehen in der Ansicht.

use super::Pick;
use super::cmd::CadCmd;
use crate::app::App;
use crate::icons::Icon;
use crate::lang::{de, loc, t};
use crate::theme::{semibold, tk};
use crate::widgets::{choice, hint, icon_button, primary, section};
use eframe::egui::*;
use pixelflop_cad::expr::{Num, Vars, show};
use pixelflop_cad::furnish::Piece;
use pixelflop_cad::gears::{Belt, GearKind, SPLINES, THREADS};
use pixelflop_cad::house::Fit;
use pixelflop_cad::joints::{Cell, Wrap};
use pixelflop_cad::make::{Prim, Wire};
use pixelflop_cad::math::*;
use pixelflop_cad::model::{Blob, Extent, HoleKind, Items, Keep, Kind, Model, Pins, PlaneDef, PointDef, Spots, State, Thin};
use pixelflop_cad::parts::{METRIC, PinKind, Pose, Stock, metric};
use pixelflop_cad::warp::Warp;
use pixelflop_cad::refs::{AxisRef, BodyId, EdgeRef, FaceRef, PlaneRef, PointRef};
use pixelflop_cad::region::RegionRef;
use pixelflop_cad::solid::{Op, Surf};
use pixelflop_cad::roof::Shape;
use pixelflop_cad::{Error, frame, metal, stairs};

/// Was eine Auswahlzeile annimmt.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Want {
    Profile,
    Face,
    Flat,
    Round,
    Edge,
    Plane,
    Axis,
    Body,
    /// Körper oder ein Schritt aus der Zeitleiste.
    Item,
    Path,
    /// Stelle auf einer Fläche oder eine Skizze mit Punkten.
    Spot,
    /// Skizze mit Punkten.
    Dots,
    /// Ecke, Kantenmitte, Kugelmitte, Skizzenpunkt oder Konstruktionspunkt.
    Point,
    /// Ecke eines Körpers.
    Corner,
    /// Profile oder ein offener Linienzug.
    Sheet,
}
/// Auswahlzeile eines Schritts.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Main,
    To,
    Targets,
    /// Gegenstück.
    Into,
    Axis,
    Axis2,
    Plane,
    Plane2,
    Point,
    Point2,
    Point3,
}

pub struct Form {
    pub id: u32,
    /// Neu angelegt; beim Abbrechen verschwindet der Schritt wieder.
    pub fresh: bool,
    pub kind: Kind,
    pub part: Part,
    /// Verknüpfung folgt der Richtung, bis man selbst eine wählt.
    pub auto: bool,
    pub old: Model,
    pub stale: bool,
    pub focus: bool,
    /// Zuletzt angeklickte Stelle; dort steht das Maß noch einmal in der Ansicht.
    pub spot: Option<V3>,
    /// Griff, der gerade gezogen wird: Nummer, Wert am Anfang und Stelle auf seiner Achse.
    pub grab: Option<(usize, f64, f64)>,
    /// Ring, der gerade gezogen wird.
    pub turn: Option<super::rings::Turn>,
    /// Vorschläge für die Lage auf dem Druckbett.
    pub poses: Vec<Pose>,
    /// Gefundene Zellen: ein Punkt darin und das Volumen.
    pub cells: Vec<(V3, f64)>,
    /// Auswahl, Pinsel und Rückweg beim freien Formen.
    pub free: super::free::Edit,
}
impl Form {
    pub fn new(id: u32, fresh: bool, kind: Kind, part: Part, auto: bool, old: Model) -> Self {
        Self { id, fresh, kind, part, auto, old, stale: true, focus: true, spot: None, grab: None, turn: None, poses: vec![], cells: vec![], free: super::free::Edit::default() }
    }
}

/// Das Hauptmaß eines Schritts, der mehrere Stellen sammelt. Es steht auch neben der zuletzt gewählten Stelle.
pub(super) fn main_size(k: &mut Kind) -> Option<(&'static str, &mut Num, &'static str)> {
    let (off, width) = (t("Abstand", "Offset"), t("Breite", "Width"));
    Some(match k {
        Kind::Fillet { r, .. } => (t("Radius", "Radius"), r, "mm"),
        Kind::Chamfer { a, .. } => (width, a, "mm"),
        Kind::Corner { a, .. } => (off, a, "mm"),
        Kind::Shell { t: w, .. } => (t("Wandstärke", "Wall thickness"), w, "mm"),
        Kind::PushPull { d, .. } | Kind::SkinCopy { d, .. } => (off, d, "mm"),
        Kind::Draft { angle, .. } => (t("Winkel", "Angle"), angle, "°"),
        Kind::Dome { h, .. } => (t("Höhe", "Height"), h, "mm"),
        Kind::Hole { d, .. } | Kind::Boss { d, .. } => (t("Durchmesser", "Diameter"), d, "mm"),
        Kind::Thread { pitch, .. } => (t("Steigung", "Pitch"), pitch, "mm"),
        Kind::Flange { len, .. } | Kind::Extend { d: len, .. } | Kind::Extrude { extent: Extent::Dist(len), .. } => (t("Länge", "Length"), len, "mm"),
        _ => return None,
    })
}
/// Eingabefeld neben der zuletzt gewählten Kante, Fläche oder Stelle.
pub fn spot_ui(f: &mut Form, base: &State, eye: &super::view::Eye, vars: &Vars, ctx: &Context) {
    let Some(q) = f.spot.and_then(|s| eye.to(s)).filter(|q| eye.r.shrink(8.0).contains(*q)) else { return };
    let n = held(&f.kind, Part::Main, base).len();
    let Some((name, num, unit)) = main_size(&mut f.kind).filter(|_| n > 0) else { return };
    let k = tk();
    // Am rechten Rand liegt das Fenster des Schritts, dort weicht das Feld nach links aus.
    let at = if q.x > eye.r.max.x - 480.0 { q + vec2(-196.0, -52.0) } else { q + vec2(26.0, -52.0) }.clamp(eye.r.min + vec2(6.0, 6.0), eye.r.max - vec2(190.0, 40.0));
    let mut changed = false;
    Area::new(Id::unique("cad-spot")).order(Order::Middle).fixed_pos(at).show(ctx, |ui| {
        eframe::egui::Frame::new().fill(k.panel2).stroke(Stroke::new(1.0, k.accent)).corner_radius(k.rad(0.8)).inner_margin(Margin::symmetric(7, 4)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                // Mehrere Stellen teilen sich das Maß, das steht dabei.
                let title = if n > 1 { format!("{n} × {name}") } else { name.to_string() };
                ui.label(RichText::new(title).size(12.0).color(k.muted));
                let x = ui.add(TextEdit::singleline(&mut num.0).desired_width(52.0).margin(Margin::symmetric(5, 3)));
                x.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, t("Maß in der Ansicht", "Size in the view")));
                if x.gained_focus() {
                    mark_all(ui, &x, &num.0);
                }
                changed = x.changed() && num.get(vars).is_ok();
                ui.label(RichText::new(unit).size(12.0).color(k.muted));
            });
        });
    });
    if changed {
        f.stale = true;
    }
}

/// Ziehbarer Pfeil: Fußpunkt bei Wert 0, Richtung und Wert.
#[derive(Clone, Copy, Debug)]
pub struct Handle {
    pub o: V3,
    pub dir: V3,
    pub v: f64,
}

pub fn slots(k: &Kind) -> Vec<(Part, &'static str, Want)> {
    let bodies = t("Körper", "Bodies");
    let mut v = match k {
        Kind::Extrude { extent, thin, .. } => {
            let mut v = vec![if thin.is_some() { (Part::Main, t("Linien", "Lines"), Want::Path) } else { (Part::Main, t("Profile", "Profiles"), Want::Profile) }];
            if matches!(extent, Extent::ToFace(_)) {
                v.push((Part::To, t("Bis Fläche", "To face"), Want::Face));
            }
            v
        }
        Kind::Revolve { .. } => vec![(Part::Main, t("Profile", "Profiles"), Want::Profile), (Part::Axis, t("Achse", "Axis"), Want::Axis)],
        Kind::Sweep { .. } => vec![(Part::Main, t("Profile", "Profiles"), Want::Profile), (Part::Axis, t("Weg", "Path"), Want::Path)],
        Kind::Loft { .. } => vec![(Part::Main, t("Profile der Reihe nach", "Profiles in order"), Want::Profile)],
        Kind::Primitive { .. } | Kind::Coil { .. } | Kind::Relief { .. } | Kind::Canvas { .. } | Kind::Gear { .. } | Kind::Pulley { .. } | Kind::Splined { .. } | Kind::Brick { .. } | Kind::Stairs { .. } | Kind::Furnish { .. } => vec![(Part::Plane, t("Ebene oder Fläche", "Plane or face"), Want::Plane)],
        Kind::Hole { .. } => vec![(Part::Main, t("Stellen", "Positions"), Want::Spot)],
        Kind::Opening { .. } => vec![(Part::Main, t("Stellen an der Wand", "Positions on the wall"), Want::Spot)],
        Kind::Wall { .. } => vec![(Part::Main, t("Linien", "Lines"), Want::Path)],
        Kind::Slab { .. } | Kind::Roof { .. } => vec![(Part::Main, t("Wände", "Walls"), Want::Body)],
        Kind::Part { .. } | Kind::Boss { .. } => vec![(Part::Main, t("Stellen", "Positions"), Want::Spot), (Part::Targets, t("Betroffene Körper", "Affected bodies"), Want::Body)],
        Kind::Rib { .. } => vec![(Part::Main, t("Linien", "Lines"), Want::Path), (Part::Targets, t("Betroffene Körper", "Affected bodies"), Want::Body)],
        Kind::Thread { .. } => vec![(Part::Main, t("Runde Flächen", "Round faces"), Want::Round)],
        Kind::Snap { .. } => vec![(Part::Main, t("Stellen", "Positions"), Want::Spot), (Part::Into, t("Gegenstück", "Counterpart"), Want::Body), (Part::Targets, t("Betroffene Körper", "Affected bodies"), Want::Body)],
        Kind::Grid { .. } => vec![(Part::Main, t("Profile", "Profiles"), Want::Profile), (Part::Targets, t("Betroffene Körper", "Affected bodies"), Want::Body)],
        Kind::Emboss { .. } => vec![(Part::Main, t("Profile", "Profiles"), Want::Profile), (Part::To, t("Fläche", "Face"), Want::Face)],
        Kind::DeleteFace { .. } => vec![(Part::Main, t("Flächen", "Faces"), Want::Face)],
        Kind::SplitFace { sketch: None, .. } => vec![(Part::Main, t("Flächen", "Faces"), Want::Face), (Part::Plane, t("Trennebene", "Cutting plane"), Want::Plane)],
        Kind::SplitFace { .. } => vec![(Part::Main, t("Flächen", "Faces"), Want::Face), (Part::Axis, t("Skizze", "Sketch"), Want::Path)],
        Kind::ReplaceFace { .. } => vec![(Part::Main, t("Flächen", "Faces"), Want::Face), (Part::Plane, t("Neue Lage", "New position"), Want::Plane)],
        Kind::Dome { .. } => vec![(Part::Main, t("Flächen", "Faces"), Want::Flat)],
        Kind::Lip { .. } => vec![(Part::Main, t("Rand", "Rim"), Want::Flat)],
        Kind::Corner { .. } => vec![(Part::Main, t("Ecken", "Corners"), Want::Corner)],
        Kind::Fingers { .. } => vec![(Part::Main, t("Erste Platte", "First panel"), Want::Body), (Part::Into, t("Zweite Platte", "Second panel"), Want::Body)],
        Kind::Tabs { .. } => vec![(Part::Main, t("Stirnfläche", "End face"), Want::Flat), (Part::Into, t("Gegenstück", "Counterpart"), Want::Body)],
        Kind::Fillet { .. } | Kind::Chamfer { .. } | Kind::Dogbone { .. } => vec![(Part::Main, t("Kanten", "Edges"), Want::Edge)],
        Kind::Shell { .. } => vec![(Part::Main, t("Offene Flächen", "Open faces"), Want::Face)],
        Kind::Draft { .. } => vec![(Part::Main, t("Flächen", "Faces"), Want::Flat), (Part::Plane, t("Feste Ebene", "Fixed plane"), Want::Plane)],
        Kind::PushPull { .. } => vec![(Part::Main, t("Flächen", "Faces"), Want::Face)],
        Kind::Combine { .. } => vec![(Part::Main, t("Zielkörper", "Target body"), Want::Body), (Part::Targets, t("Werkzeugkörper", "Tool bodies"), Want::Body)],
        Kind::Split { .. } => vec![(Part::Main, bodies, Want::Body), (Part::Plane, t("Trennebene", "Cutting plane"), Want::Plane)],
        Kind::Warp { .. } => vec![(Part::Main, bodies, Want::Body), (Part::Axis, t("Richtung", "Direction"), Want::Axis)],
        Kind::Move { .. } => vec![(Part::Main, bodies, Want::Body), (Part::Axis, t("Drehachse", "Rotation axis"), Want::Axis)],
        Kind::LayFlat { .. } => vec![(Part::Main, t("Fläche nach unten", "Face to put down"), Want::Flat)],
        Kind::Scale { .. } | Kind::Remove { .. } | Kind::Cells { .. } | Kind::Hull { .. } | Kind::Struts { .. } | Kind::MeshFix { .. } => vec![(Part::Main, bodies, Want::Body)],
        Kind::Mirror { .. } => vec![(Part::Main, t("Körper oder Schritte", "Bodies or steps"), Want::Item), (Part::Plane, t("Spiegelebene", "Mirror plane"), Want::Plane)],
        Kind::PatternRect { b, .. } => {
            let mut v = vec![(Part::Main, t("Körper oder Schritte", "Bodies or steps"), Want::Item), (Part::Axis, t("Richtung", "Direction"), Want::Axis)];
            if b.is_some() {
                v.push((Part::Axis2, t("Zweite Richtung", "Second direction"), Want::Axis));
            }
            v
        }
        Kind::PatternCirc { .. } => vec![(Part::Main, t("Körper oder Schritte", "Bodies or steps"), Want::Item), (Part::Axis, t("Achse", "Axis"), Want::Axis)],
        Kind::PatternPath { .. } => vec![(Part::Main, t("Körper oder Schritte", "Bodies or steps"), Want::Item), (Part::Axis, t("Weg", "Path"), Want::Path)],
        Kind::PatternPoints { .. } => vec![(Part::Main, t("Körper oder Schritte", "Bodies or steps"), Want::Item), (Part::Axis, t("Skizze mit Punkten", "Sketch with points"), Want::Dots)],
        Kind::Plane { def } => match def {
            PlaneDef::Offset(..) => vec![(Part::Plane, t("Ebene oder Fläche", "Plane or face"), Want::Plane)],
            PlaneDef::Angle(..) => vec![(Part::Plane, t("Ebene oder Fläche", "Plane or face"), Want::Plane), (Part::Axis, t("Achse oder Kante", "Axis or edge"), Want::Axis)],
            PlaneDef::Middle(..) => vec![(Part::Plane, t("Erste Ebene", "First plane"), Want::Plane), (Part::Plane2, t("Zweite Ebene", "Second plane"), Want::Plane)],
            PlaneDef::Points(..) => vec![],
            PlaneDef::Through(..) => vec![(Part::Point, t("Erster Punkt", "First point"), Want::Point), (Part::Point2, t("Zweiter Punkt", "Second point"), Want::Point), (Part::Point3, t("Dritter Punkt", "Third point"), Want::Point)],
            PlaneDef::Tangent(..) => vec![(Part::Main, t("Runde Fläche", "Round face"), Want::Round)],
            PlaneDef::Path { .. } => vec![(Part::Axis, t("Weg", "Path"), Want::Path)],
        },
        Kind::Axis { def: AxisRef::Points(..) } => vec![(Part::Point, t("Erster Punkt", "First point"), Want::Point), (Part::Point2, t("Zweiter Punkt", "Second point"), Want::Point)],
        Kind::Axis { def: AxisRef::Planes(..) } => vec![(Part::Plane, t("Erste Ebene", "First plane"), Want::Plane), (Part::Plane2, t("Zweite Ebene", "Second plane"), Want::Plane)],
        Kind::Point { def } => match def {
            PointDef::At(_) => vec![],
            PointDef::On(_) => vec![(Part::Point, t("Punkt", "Point"), Want::Point)],
            PointDef::Meet(..) => vec![(Part::Axis, t("Achse oder Kante", "Axis or edge"), Want::Axis), (Part::Plane, t("Ebene oder Fläche", "Plane or face"), Want::Plane)],
        },
        Kind::Axis { .. } => vec![(Part::Axis, t("Kante oder runde Fläche", "Edge or round face"), Want::Axis)],
        Kind::Sheet { .. } => vec![(Part::Main, t("Profile oder Linienzug", "Profiles or a run of lines"), Want::Sheet)],
        Kind::Flange { .. } => vec![(Part::Main, t("Kanten", "Edges"), Want::Edge)],
        Kind::Fold { .. } => vec![(Part::Main, t("Seite, die liegen bleibt", "Side that stays put"), Want::Flat), (Part::Axis, t("Biegelinie", "Bend line"), Want::Axis)],
        Kind::Unfold { .. } => vec![(Part::Main, t("Fläche, die liegen bleibt", "Face that stays put"), Want::Flat)],
        Kind::Frame { own, .. } => {
            let mut v = vec![(Part::Main, t("Linien", "Lines"), Want::Path), (Part::Into, t("Kanten", "Edges"), Want::Edge)];
            if own.is_some() {
                v.push((Part::Axis, t("Skizze mit Querschnitt", "Sketch with the section"), Want::Path));
            }
            v
        }
        Kind::Route { sketch: Some(_), .. } => vec![(Part::Main, t("Linien", "Lines"), Want::Path)],
        Kind::Route { .. } => vec![(Part::Main, t("Punkte der Reihe nach", "Points in order"), Want::Point)],
        Kind::Weld { .. } => vec![(Part::Main, t("Kanten", "Edges"), Want::Edge)],
        Kind::SkinPull { .. } => vec![(Part::Main, t("Linien", "Lines"), Want::Path)],
        Kind::SkinTurn { .. } => vec![(Part::Main, t("Linien", "Lines"), Want::Path), (Part::Axis, t("Achse", "Axis"), Want::Axis)],
        Kind::SkinSweep { .. } => vec![(Part::Main, t("Linien", "Lines"), Want::Path), (Part::Axis, t("Weg", "Path"), Want::Path)],
        Kind::SkinLoft { .. } => vec![(Part::Main, t("Linienzüge der Reihe nach", "Runs of lines in order"), Want::Path)],
        Kind::SkinFill { .. } => vec![(Part::Main, t("Linien", "Lines"), Want::Path), (Part::Into, t("Kanten", "Edges"), Want::Edge)],
        Kind::SkinCopy { .. } => vec![(Part::Main, t("Flächen", "Faces"), Want::Face)],
        Kind::Extend { .. } => vec![(Part::Main, t("Ränder", "Rims"), Want::Edge)],
        Kind::Stitch { .. } | Kind::Thicken { .. } => vec![(Part::Main, t("Flächen", "Faces"), Want::Body)],
        Kind::Trim { tool, .. } => vec![(Part::Main, t("Flächen oder Körper", "Surfaces or bodies"), Want::Body), if tool.is_some() { (Part::Into, t("Schneidkörper", "Cutting body"), Want::Body) } else { (Part::Plane, t("Trennebene", "Cutting plane"), Want::Plane) }],
        Kind::Clay { .. } => vec![(Part::Main, t("Körper", "Bodies"), Want::Body)],
        Kind::Sketch { .. } | Kind::Mesh { .. } | Kind::Cloud { .. } | Kind::Link { .. } | Kind::Cage { .. } => vec![],
    };
    if op_of(k).is_some_and(|o| *o != Op::New) {
        v.push((Part::Targets, t("Betroffene Körper", "Affected bodies"), Want::Body));
    }
    v
}
/// Verknüpfung eines Schritts, der einen neuen Körper erzeugt.
pub fn op_of(k: &Kind) -> Option<&Op> {
    match k {
        Kind::Extrude { op, .. } | Kind::Revolve { op, .. } | Kind::Sweep { op, .. } | Kind::Loft { op, .. } | Kind::Primitive { op, .. } | Kind::Coil { op, .. } | Kind::Gear { op, .. } | Kind::Pulley { op, .. } | Kind::Sheet { op, .. } | Kind::Splined { op, .. } | Kind::Brick { op, .. } | Kind::Thicken { op, .. } | Kind::Cage { op, .. } => Some(op),
        _ => None,
    }
}
pub(super) fn op_mut(k: &mut Kind) -> Option<&mut Op> {
    match k {
        Kind::Extrude { op, .. } | Kind::Revolve { op, .. } | Kind::Sweep { op, .. } | Kind::Loft { op, .. } | Kind::Primitive { op, .. } | Kind::Coil { op, .. } | Kind::Gear { op, .. } | Kind::Pulley { op, .. } | Kind::Sheet { op, .. } | Kind::Splined { op, .. } | Kind::Brick { op, .. } | Kind::Thicken { op, .. } | Kind::Cage { op, .. } => Some(op),
        _ => None,
    }
}
/// Eine Stelle, an der genau ein Körper steht.
fn body_of(k: &mut Kind, p: Part) -> Option<&mut BodyId> {
    match (k, p) {
        (Kind::Combine { target: b, .. } | Kind::Fingers { a: b, .. } | Kind::Clay { body: b, .. }, Part::Main) | (Kind::Fingers { b, .. } | Kind::Tabs { into: b, .. } | Kind::Trim { tool: Some(b), .. }, Part::Into) => Some(b),
        _ => None,
    }
}
/// Eine Stelle, an der genau eine Fläche steht.
fn face_of(k: &mut Kind, p: Part) -> Option<&mut FaceRef> {
    match (k, p) {
        (Kind::Extrude { extent: Extent::ToFace(f), .. } | Kind::Emboss { face: f, .. }, Part::To) => Some(f),
        (Kind::Thread { face: f, .. } | Kind::Fold { face: f, .. } | Kind::Unfold { face: f, .. } | Kind::LayFlat { face: f, .. } | Kind::Tabs { face: f, .. } | Kind::Plane { def: PlaneDef::Tangent(f, _) }, Part::Main) => Some(f),
        _ => None,
    }
}
fn edges_of(k: &mut Kind) -> Option<&mut Vec<EdgeRef>> {
    match k {
        Kind::Fillet { edges, .. } | Kind::Chamfer { edges, .. } | Kind::Dogbone { edges, .. } | Kind::Flange { edges, .. } | Kind::Frame { edges, .. } | Kind::Weld { edges, .. } | Kind::SkinFill { edges, .. } | Kind::Extend { edges, .. } => Some(edges),
        _ => None,
    }
}
/// Zeile, in der die Kanten stehen.
fn edge_part(k: &Kind) -> Part {
    if matches!(k, Kind::Frame { .. } | Kind::SkinFill { .. }) { Part::Into } else { Part::Main }
}
fn items_of(k: &mut Kind) -> Option<&mut Items> {
    match k {
        Kind::Mirror { items, .. } | Kind::PatternRect { items, .. } | Kind::PatternCirc { items, .. } | Kind::PatternPath { items, .. } | Kind::PatternPoints { items, .. } => Some(items),
        _ => None,
    }
}
/// Skizze und Profile daraus.
fn profiles_of(k: &mut Kind) -> Option<(&mut u32, &mut Vec<RegionRef>)> {
    match k {
        Kind::Extrude { thin: Some(_), .. } => None,
        Kind::Extrude { sketch, profiles, .. } | Kind::Revolve { sketch, profiles, .. } | Kind::Sheet { sketch, profiles, .. } | Kind::Sweep { sketch, profiles, .. } | Kind::Emboss { sketch, profiles, .. } | Kind::Grid { sketch, profiles, .. } => Some((sketch, profiles)),
        _ => None,
    }
}
/// Skizze und Linien eines Wegs oder einer Wand.
fn lines_of(k: &mut Kind, p: Part) -> Option<(&mut u32, &mut Vec<u32>)> {
    match (k, p) {
        (Kind::Extrude { sketch, thin: Some(Thin { curves, .. }), .. } | Kind::Rib { sketch, curves, .. } | Kind::Wall { sketch, curves, .. } | Kind::Sheet { sketch, curves, .. } | Kind::SkinPull { sketch, curves, .. } | Kind::SkinTurn { sketch, curves, .. } | Kind::SkinSweep { sketch, curves, .. }, Part::Main) => Some((sketch, curves)),
        (Kind::Frame { sketch, curves, .. } | Kind::SkinFill { sketch, curves, .. }, Part::Main) => Some((sketch.get_or_insert(0), curves)),
        (Kind::Route { sketch: Some(sketch), curves, .. }, Part::Main) => Some((sketch, curves)),
        (Kind::SkinSweep { path, way: curves, .. } | Kind::Sweep { path, curves, .. } | Kind::PatternPath { path, curves, .. } | Kind::Plane { def: PlaneDef::Path { sketch: path, curves, .. } }, Part::Axis) => Some((path, curves)),
        _ => None,
    }
}
/// Eine Skizze als Ganzes.
fn sketch_of(k: &mut Kind, p: Part) -> Option<&mut u32> {
    match (k, p) {
        (Kind::SplitFace { sketch: Some(s), .. } | Kind::PatternPoints { sketch: s, .. } | Kind::Frame { own: Some(s), .. }, Part::Axis) => Some(s),
        _ => None,
    }
}
fn spots_of(k: &mut Kind) -> Option<&mut Spots> {
    match k {
        Kind::Hole { spots, .. } | Kind::Opening { spots, .. } | Kind::Part { spots, .. } | Kind::Boss { spots, .. } | Kind::Snap { spots, .. } => Some(spots),
        _ => None,
    }
}
fn point_of(k: &mut Kind, p: Part) -> Option<&mut PointRef> {
    match (k, p) {
        (Kind::Plane { def: PlaneDef::Through(a, ..) } | Kind::Axis { def: AxisRef::Points(a, _) } | Kind::Point { def: PointDef::On(a) }, Part::Point) => Some(a),
        (Kind::Plane { def: PlaneDef::Through(_, a, _) } | Kind::Axis { def: AxisRef::Points(_, a) }, Part::Point2) => Some(a),
        (Kind::Plane { def: PlaneDef::Through(_, _, a) }, Part::Point3) => Some(a),
        _ => None,
    }
}
fn bodies_of(k: &mut Kind, p: Part) -> Option<&mut Vec<BodyId>> {
    match (k, p) {
        (Kind::Combine { tools, .. }, Part::Targets) => Some(tools),
        (Kind::Extrude { targets, .. } | Kind::Sheet { targets, .. } | Kind::Revolve { targets, .. } | Kind::Sweep { targets, .. } | Kind::Loft { targets, .. } | Kind::Primitive { targets, .. } | Kind::Coil { targets, .. } | Kind::Rib { targets, .. } | Kind::Part { targets, .. } | Kind::Boss { targets, .. } | Kind::Snap { targets, .. } | Kind::Grid { targets, .. } | Kind::Gear { targets, .. } | Kind::Pulley { targets, .. } | Kind::Splined { targets, .. } | Kind::Brick { targets, .. } | Kind::Thicken { targets, .. } | Kind::Cage { targets, .. }, Part::Targets) => Some(targets),
        (Kind::Snap { into, .. }, Part::Into) => Some(into),
        (Kind::Split { bodies, .. } | Kind::Move { bodies, .. } | Kind::Scale { bodies, .. } | Kind::Warp { bodies, .. } | Kind::Remove { bodies } | Kind::Cells { bodies, .. } | Kind::Hull { bodies, .. } | Kind::Struts { bodies, .. } | Kind::MeshFix { bodies, .. } | Kind::Stitch { bodies, .. } | Kind::Thicken { bodies, .. } | Kind::Trim { bodies, .. }, Part::Main) => Some(bodies),
        (Kind::Slab { walls, .. } | Kind::Roof { walls, .. }, Part::Main) => Some(walls),
        (k, Part::Main) => items_of(k).map(|i| &mut i.bodies),
        _ => None,
    }
}
fn faces_of(k: &mut Kind) -> Option<&mut Vec<FaceRef>> {
    match k {
        Kind::Shell { open: f, .. } | Kind::Draft { faces: f, .. } | Kind::PushPull { faces: f, .. } | Kind::DeleteFace { faces: f } | Kind::SplitFace { faces: f, .. } | Kind::ReplaceFace { faces: f, .. } | Kind::Dome { faces: f, .. } | Kind::Lip { faces: f, .. } | Kind::SkinCopy { faces: f, .. } => Some(f),
        _ => None,
    }
}
fn plane_of(k: &mut Kind, p: Part) -> Option<&mut PlaneRef> {
    match (k, p) {
        (Kind::Primitive { on, .. } | Kind::Coil { on, .. } | Kind::Relief { on, .. } | Kind::Canvas { on, .. } | Kind::Gear { on, .. } | Kind::Pulley { on, .. } | Kind::Splined { on, .. } | Kind::Brick { on, .. } | Kind::Stairs { on, .. } | Kind::Furnish { on, .. }, Part::Plane) => Some(on),
        (Kind::Draft { plane, .. } | Kind::Mirror { plane, .. } | Kind::Split { by: plane, .. } | Kind::SplitFace { by: plane, .. } | Kind::ReplaceFace { by: plane, .. } | Kind::Trim { by: plane, .. }, Part::Plane) => Some(plane),
        (Kind::Plane { def: PlaneDef::Offset(p, _) | PlaneDef::Angle(p, ..) | PlaneDef::Middle(p, _) } | Kind::Axis { def: AxisRef::Planes(p, _) } | Kind::Point { def: PointDef::Meet(_, p) }, Part::Plane) => Some(p),
        (Kind::Plane { def: PlaneDef::Middle(_, p) } | Kind::Axis { def: AxisRef::Planes(_, p) }, Part::Plane2) => Some(p),
        _ => None,
    }
}
fn axis_of(k: &mut Kind, p: Part) -> Option<&mut AxisRef> {
    match (k, p) {
        (Kind::Fold { line: axis, .. } | Kind::Revolve { axis, .. } | Kind::SkinTurn { axis, .. } | Kind::Move { axis, .. } | Kind::Warp { axis, .. } | Kind::PatternCirc { axis, .. } | Kind::PatternRect { a: axis, .. } | Kind::Axis { def: axis } | Kind::Point { def: PointDef::Meet(axis, _) } | Kind::Plane { def: PlaneDef::Angle(_, axis, _) }, Part::Axis) => Some(axis),
        (Kind::PatternRect { b: Some((axis, ..)), .. }, Part::Axis2) => Some(axis),
        _ => None,
    }
}
fn flip<T>(v: &mut Vec<T>, new: T, same: impl Fn(&T) -> bool) {
    match v.iter().position(same) {
        Some(i) => _ = v.remove(i),
        None => v.push(new),
    }
}
/// Verweis ins Leere, bis etwas gewählt ist.
fn nowhere() -> FaceRef {
    FaceRef { body: BodyId(u32::MAX, 0), name: None, at: [f64::NAN; 3] }
}
fn set(f: &FaceRef) -> bool {
    f.at[0].is_finite()
}

/// Macht aus dem Angeklickten das, was eine Zeile annimmt.
pub fn adapt(p: &Pick, want: Want, st: &State) -> Option<Pick> {
    let surf = |b: &BodyId, f: u32| st.body(*b).ok().map(|x| x.solid.faces[f as usize].surf);
    let flat = |b: &BodyId, f: u32| matches!(surf(b, f), Some(Surf::Plane { .. }));
    Some(match (want, p) {
        (Want::Profile, Pick::Region(..) | Pick::Sketch(_)) => p.clone(),
        (Want::Profile, Pick::Curve(s, _)) => Pick::Sketch(*s),
        (Want::Face, Pick::Face(..)) | (Want::Edge, Pick::Edge(..) | Pick::Face(..)) | (Want::Path, Pick::Curve(..) | Pick::Sketch(_)) => p.clone(),
        // Ein geschlossener Zug ist ein Blechzuschnitt, ein offener wird zum gebogenen Streifen.
        (Want::Sheet, Pick::Curve(s, c)) => {
            let x = &st.sketches.get(s)?.sketch;
            if x.path(&x.chain(*c)).is_ok_and(|p| !p.1) { p.clone() } else { Pick::Sketch(*s) }
        }
        (Want::Sheet, Pick::Region(..) | Pick::Sketch(_)) => p.clone(),
        (Want::Spot | Want::Dots, Pick::Sketch(_)) | (Want::Point, Pick::Point(_)) | (Want::Corner, Pick::Point(PointRef::Corner { .. })) => p.clone(),
        (Want::Spot | Want::Dots, Pick::Point(PointRef::Sketch(s, _))) => Pick::Sketch(*s),
        (Want::Point, Pick::Step(i)) if st.points.contains_key(i) => Pick::Point(PointRef::Made(*i)),
        (Want::Point, Pick::Edge(b, e)) => {
            let s = &st.body(*b).ok()?.solid;
            Pick::Point(PointRef::Edge(EdgeRef::to(*b, s, &s.edges()[*e])))
        }
        (Want::Point, Pick::Face(b, f)) if matches!(surf(b, *f), Some(Surf::Sphere { .. } | Surf::Torus { .. })) => Pick::Point(PointRef::Face(FaceRef::to(*b, &st.body(*b).ok()?.solid, *f)?)),
        (Want::Path, Pick::Region(s, _)) => Pick::Sketch(*s),
        (Want::Spot | Want::Dots, Pick::Curve(s, _) | Pick::Region(s, _)) => Pick::Sketch(*s),
        (Want::Flat | Want::Spot, Pick::Face(b, f)) if flat(b, *f) => p.clone(),
        (Want::Round, Pick::Face(b, f)) if matches!(surf(b, *f), Some(Surf::Cylinder { .. })) => p.clone(),
        (Want::Plane, Pick::Plane(_)) | (Want::Axis, Pick::Axis(_)) => p.clone(),
        (Want::Plane, Pick::Face(b, f)) if flat(b, *f) => Pick::Plane(PlaneRef::Face(FaceRef::to(*b, &st.body(*b).ok()?.solid, *f)?)),
        (Want::Axis, Pick::Edge(b, e)) => {
            let s = &st.body(*b).ok()?.solid;
            Pick::Axis(AxisRef::Edge(EdgeRef::to(*b, s, &s.edges()[*e])))
        }
        (Want::Axis, Pick::Face(b, f)) if surf(b, *f).is_some_and(|s| s.axis().is_some() || matches!(s, Surf::Plane { .. })) => Pick::Axis(AxisRef::Face(FaceRef::to(*b, &st.body(*b).ok()?.solid, *f)?)),
        (Want::Axis, Pick::Curve(s, c)) if st.sketches.get(s)?.sketch.line(*c).is_some() => Pick::Axis(AxisRef::Line(*s, *c)),
        (Want::Body | Want::Item, Pick::Body(_)) | (Want::Item, Pick::Step(_)) => p.clone(),
        (Want::Body | Want::Item, Pick::Face(b, _) | Pick::Edge(b, _)) => Pick::Body(*b),
        _ => return None,
    })
}

/// Nimmt eine passende Auswahl auf oder wieder heraus.
pub fn put(k: &mut Kind, part: Part, p: &Pick, at: V3, st: &State) {
    take_up(k, part, p, at, st);
    if let (Kind::Sheet { profiles, curves, .. }, Part::Main) = (&mut *k, part) {
        if matches!(p, Pick::Region(..)) { curves.clear() } else { profiles.clear() }
    }
}
fn take_up(k: &mut Kind, part: Part, p: &Pick, at: V3, st: &State) {
    let solid = |b: &BodyId| st.body(*b).ok().map(|x| x.solid.clone());
    let face = |b: &BodyId, f: u32| solid(b).and_then(|s| FaceRef::to(*b, &s, f)).map(|r| FaceRef { at, ..r });
    let is = |r: &FaceRef, b: &BodyId, f: u32| st.face(r).is_ok_and(|(i, g)| st.bodies[i].id == *b && g == f);
    // Aus offenen Linien kann nur eine dünne Wand werden.
    if let (Kind::Extrude { sketch, thin: thin @ None, profiles, .. }, Part::Main, Pick::Sketch(s)) = (&mut *k, part, p) {
        if st.sketches.get(s).is_some_and(|x| x.regions.is_empty() && !x.sketch.curves.is_empty()) {
            (*sketch, *profiles, *thin) = (*s, vec![], Some(wall()));
            return;
        }
    }
    // Eine Fläche entsteht aus genau einem Linienzug.
    let one = matches!(k, Kind::SkinPull { .. } | Kind::SkinTurn { .. } | Kind::SkinSweep { .. });
    match p {
        Pick::Curve(s, _) | Pick::Sketch(s) if matches!(k, Kind::SkinLoft { .. }) => {
            let chain = match (p, st.sketches.get(s)) {
                (Pick::Curve(_, c), Some(x)) => x.sketch.chain(*c),
                _ => vec![],
            };
            if let Kind::SkinLoft { sections, .. } = k {
                flip(sections, (*s, chain.clone()), |x| *x == (*s, chain.clone()));
            }
        }
        Pick::Curve(s, _) | Pick::Sketch(s) if lines_of(k, part).is_some() => {
            let Some((sketch, curves)) = lines_of(k, part) else { return };
            if sketch != s {
                (*sketch, *curves) = (*s, vec![]);
            }
            match (p, st.sketches.get(s)) {
                // Ein Klick nimmt den ganzen Linienzug oder gibt ihn wieder frei. Ein Weg ist immer nur einer.
                (Pick::Curve(_, c), Some(x)) if part == Part::Main && curves.contains(c) => {
                    let gone = x.sketch.chain(*c);
                    curves.retain(|i| !gone.contains(i));
                }
                (Pick::Curve(_, c), Some(x)) => {
                    if part != Part::Main || one {
                        curves.clear();
                    }
                    curves.extend(x.sketch.chain(*c));
                }
                _ => curves.clear(),
            }
        }
        Pick::Curve(s, _) | Pick::Sketch(s) if sketch_of(k, part).is_some() => {
            if let Some(x) = sketch_of(k, part) {
                *x = *s;
            }
        }
        Pick::Region(s, i) => {
            let Some(pl) = st.sketches.get(s) else { return };
            let r = RegionRef::to(&pl.regions[*i]);
            if let Kind::Loft { sections, .. } = k {
                flip(sections, (*s, Some(r)), |x| x.0 == *s);
            } else if let Some((sketch, profiles)) = profiles_of(k) {
                if sketch != s {
                    (*sketch, *profiles) = (*s, vec![r]);
                } else {
                    flip(profiles, r, |x| x.find(&pl.regions) == Some(*i));
                }
            }
        }
        Pick::Sketch(s) => {
            if let Kind::Loft { sections, .. } = k {
                flip(sections, (*s, None), |x| x.0 == *s);
            } else if let Some((sketch, profiles)) = profiles_of(k) {
                (*sketch, *profiles) = (*s, vec![]);
            } else if let Some(spots) = spots_of(k) {
                *spots = Spots::Sketch { sketch: *s, points: vec![] };
            }
        }
        Pick::Face(b, f) => {
            let Some(r) = face(b, *f) else { return };
            if let Kind::Thread { face, more, .. } = k {
                let mut v: Vec<FaceRef> = std::iter::once(*face).filter(set).chain(std::mem::take(more)).collect();
                flip(&mut v, r, |x| is(x, b, *f));
                *face = if v.is_empty() { nowhere() } else { v.remove(0) };
                *more = v;
            } else if let Some(x) = face_of(k, part) {
                *x = r;
                if let Kind::LayFlat { down, .. } = k {
                    *down = None;
                }
            } else if let Some(spots) = spots_of(k) {
                let Ok(fr) = st.plane(&PlaneRef::Face(r)) else { return };
                let q = fr.to2(at).map(|v| Num::from((v * 10.0).round() / 10.0));
                match spots {
                    Spots::On { plane: PlaneRef::Face(old), at } if is(old, b, *f) => at.push(q),
                    _ => *spots = Spots::On { plane: PlaneRef::Face(r), at: vec![q] },
                }
            } else if let Some(edges) = edges_of(k) {
                // Eine Fläche steht für alle ihre Kanten.
                let Some(s) = solid(b) else { return };
                for (i, e) in s.edges().iter().enumerate().filter(|(_, e)| e.faces.contains(f) && !e.smooth) {
                    if !edges.iter().any(|x| st.edge(x).is_ok_and(|(j, g)| st.bodies[j].id == *b && g == i)) {
                        edges.push(EdgeRef::to(*b, &s, e));
                    }
                }
            } else if let Some(v) = faces_of(k) {
                flip(v, r, |x| is(x, b, *f));
                if let Kind::Shell { body, open, .. } = k {
                    *body = *b;
                    open.retain(|x| st.face(x).is_ok_and(|x| st.bodies[x.0].id == *b));
                }
            }
        }
        Pick::Edge(b, e) => {
            let (Some(s), Some(edges)) = (solid(b), edges_of(k)) else { return };
            flip(edges, EdgeRef::to(*b, &s, &s.edges()[*e]), |x| st.edge(x).is_ok_and(|(i, g)| st.bodies[i].id == *b && g == *e));
        }
        Pick::Step(s) => {
            if let Some(items) = items_of(k) {
                items.bodies.clear();
                flip(&mut items.steps, *s, |x| x == s);
            }
        }
        Pick::Body(b) => {
            if let Some(x) = body_of(k, part) {
                *x = *b;
                if let Kind::Combine { tools, .. } = k {
                    tools.retain(|x| x != b);
                }
                return;
            }
            if matches!(k, Kind::Combine { target, .. } if target == b) {
                return;
            }
            if let Some(v) = bodies_of(k, part) {
                flip(v, *b, |x| x == b);
            }
            if let (Some(items), Part::Main) = (items_of(k), part) {
                items.steps.clear();
            }
        }
        Pick::Plane(n) => {
            // Ein Klick an die Wand stellt das Stück davor, ein Klick auf den Boden legt die Ebene fest.
            if let (Kind::Furnish { on, at: a, turn, .. }, Ok(w)) = (&mut *k, st.plane(n)) {
                if matches!(n, PlaneRef::Face(_)) && w.n()[2].abs() < 0.02 {
                    if let Ok(f) = st.plane(on) {
                        let (q, r) = super::building::lean(&f, at, w.n());
                        (a[0], a[1], *turn) = (q[0].round().into(), q[1].round().into(), r.round().into());
                    }
                    return;
                }
            }
            let Some(r) = plane_of(k, part) else { return };
            *r = n.clone();
            if let (Kind::Primitive { at: a, on, .. } | Kind::Coil { at: a, on, .. } | Kind::Gear { at: a, on, .. } | Kind::Pulley { at: a, on, .. } | Kind::Splined { at: a, on, .. } | Kind::Brick { at: a, on, .. } | Kind::Stairs { at: a, on, .. } | Kind::Furnish { at: a, on, .. }, Ok(f)) = (k, st.plane(n)) {
                let q = f.to2(at);
                if matches!(on, PlaneRef::Face(_)) {
                    (a[0], a[1]) = (q[0].round().into(), q[1].round().into());
                }
            }
        }
        Pick::Axis(n) => {
            if let Some(r) = axis_of(k, part) {
                *r = n.clone();
            }
        }
        Pick::Point(n) => {
            if let Kind::Corner { at, .. } | Kind::Route { points: at, .. } = k {
                flip(at, n.clone(), |x| x == n);
            } else if let Some(r) = point_of(k, part) {
                *r = n.clone();
            }
        }
        Pick::Curve(..) | Pick::Comp(_) | Pick::Joint(_) | Pick::View(_) | Pick::Set(_) => {}
    }
}
pub fn clear(k: &mut Kind, part: Part) {
    let at = edge_part(k);
    if let Some(v) = bodies_of(k, part) {
        v.clear();
    }
    if let Some(b) = body_of(k, part) {
        *b = BodyId(u32::MAX, 0);
    }
    if let Some(f) = face_of(k, part) {
        *f = nowhere();
    }
    if let Kind::Thread { more, .. } = k {
        more.clear();
    }
    if let Some((s, c)) = lines_of(k, part) {
        (*s, *c) = (0, vec![]);
    }
    if let (Kind::Frame { sketch, .. } | Kind::SkinFill { sketch, .. }, Part::Main) = (&mut *k, part) {
        *sketch = None;
    }
    if let Some(s) = sketch_of(k, part) {
        *s = 0;
    }
    if let Some(e) = edges_of(k).filter(|_| part == at) {
        e.clear();
    }
    if let Some(p) = point_of(k, part) {
        *p = PointRef::Origin;
    }
    if part != Part::Main {
        return;
    }
    if let Some((s, p)) = profiles_of(k) {
        (*s, *p) = (0, vec![]);
    }
    if let Some(s) = spots_of(k) {
        *s = Spots::On { plane: PlaneRef::Xy, at: vec![] };
    }
    if let Some(i) = items_of(k) {
        *i = Items::default();
    }
    if let Some(v) = faces_of(k) {
        v.clear();
    }
    match k {
        Kind::LayFlat { down, .. } => *down = None,
        Kind::Loft { sections, .. } => sections.clear(),
        Kind::SkinLoft { sections, .. } => sections.clear(),
        Kind::Corner { at, .. } | Kind::Route { points: at, .. } => at.clear(),
        Kind::Cells { at, .. } => at.clear(),
        _ => {}
    }
}
/// Was gerade gewählt ist, zum Hervorheben in der Ansicht.
pub fn held(k: &Kind, part: Part, st: &State) -> Vec<Pick> {
    let mut k = k.clone();
    let face = |r: &FaceRef| set(r).then(|| st.face(r).ok().map(|(b, f)| Pick::Face(st.bodies[b].id, f))).flatten();
    let run = |s: &u32, c: &[u32]| if c.is_empty() { st.sketches.get(s).map(|_| Pick::Sketch(*s)).into_iter().collect() } else { c.iter().map(|c| Pick::Curve(*s, *c)).collect::<Vec<_>>() };
    if let (Kind::LayFlat { face, down: Some(_) }, Part::Main) = (&k, part) {
        return vec![Pick::Body(face.body)];
    }
    if let Kind::Thread { face: f, more, .. } = &k {
        return std::iter::once(f).chain(more).filter_map(face).collect();
    }
    if let Some(f) = face_of(&mut k, part) {
        return face(f).into_iter().collect();
    }
    if let Some(b) = body_of(&mut k, part) {
        return st.body(*b).map(|b| Pick::Body(b.id)).into_iter().collect();
    }
    let plate = matches!(&k, Kind::Sheet { profiles, .. } if !profiles.is_empty());
    if let Some((s, c)) = lines_of(&mut k, part).filter(|_| !plate) {
        return run(s, c);
    }
    if let Some(s) = sketch_of(&mut k, part) {
        return run(s, &[]);
    }
    if let Some(p) = point_of(&mut k, part) {
        return vec![Pick::Point(p.clone())];
    }
    if part == edge_part(&k) {
        if let Some(e) = edges_of(&mut k) {
            return e.iter().filter_map(|e| st.edge(e).ok()).map(|(b, e)| Pick::Edge(st.bodies[b].id, e)).collect();
        }
    }
    if part == Part::Main {
        if let Some((sketch, profiles)) = profiles_of(&mut k) {
            let Some(s) = st.sketches.get(sketch) else { return vec![] };
            return if profiles.is_empty() { vec![Pick::Sketch(*sketch)] } else { profiles.iter().filter_map(|p| p.find(&s.regions)).map(|i| Pick::Region(*sketch, i)).collect() };
        }
        if let Some(spots) = spots_of(&mut k) {
            return match spots {
                Spots::Sketch { sketch, .. } => vec![Pick::Sketch(*sketch)],
                Spots::On { plane, at } if !at.is_empty() => vec![Pick::Plane(plane.clone()); at.len()],
                _ => vec![],
            };
        }
        if let Some(i) = items_of(&mut k).filter(|i| !i.steps.is_empty()) {
            return i.steps.iter().map(|s| Pick::Step(*s)).collect();
        }
        if let Some(f) = faces_of(&mut k) {
            return f.iter().filter_map(face).collect();
        }
        match &k {
            Kind::Loft { sections, .. } => return sections.iter().map(|(s, r)| r.as_ref().and_then(|r| r.find(&st.sketches.get(s)?.regions)).map_or(Pick::Sketch(*s), |i| Pick::Region(*s, i))).collect(),
            Kind::SkinLoft { sections, .. } => return sections.iter().flat_map(|(s, c)| run(s, c)).collect(),
            Kind::Corner { at, .. } | Kind::Route { points: at, .. } => return at.iter().cloned().map(Pick::Point).collect(),
            _ => {}
        }
    }
    if let Some(v) = bodies_of(&mut k, part) {
        return v.iter().map(|b| Pick::Body(*b)).collect();
    }
    if let Some(p) = plane_of(&mut k, part) {
        return vec![Pick::Plane(p.clone())];
    }
    if let Some(a) = axis_of(&mut k, part) {
        if matches!(a, AxisRef::Line(0, _)) {
            return vec![];
        }
        return vec![Pick::Axis(a.clone())];
    }
    vec![]
}

/// Vorgabe für einen neuen Schritt.
pub fn fresh(c: CadCmd, st: &State) -> Option<Kind> {
    let n = |s: &str| Num::from(s);
    let z = || [n("0"), n("0"), n("0")];
    let size = |a: &str, b: &str, c: &str| [n(a), n(b), n(c)];
    let prim = |shape, size| Kind::Primitive { shape, on: PlaneRef::Xy, at: z(), turn: n("0"), size, op: Op::New, targets: vec![] };
    let only = || if st.bodies.len() == 1 { vec![st.bodies[0].id] } else { vec![] };
    let items = || Items { bodies: only(), steps: vec![] };
    // Die jüngste Skizze mit einem Profil ist fast immer gemeint.
    let last = st.sketches.iter().rev().find(|s| !s.1.regions.is_empty()).map_or(0, |s| *s.0);
    let open = || st.sketches.iter().rev().find(|s| !s.1.sketch.curves.is_empty()).map_or(0, |s| *s.0);
    let on_face = || Spots::On { plane: PlaneRef::Xy, at: vec![] };
    let none = || BodyId(u32::MAX, 0);
    let pair = |i: usize| if st.bodies.len() == 2 { st.bodies[i].id } else { none() };
    Some(match c {
        CadCmd::Rib => Kind::Rib { sketch: open(), curves: vec![], t: n("2"), side: 0, flip: false, web: false, targets: vec![] },
        CadCmd::Wall => Kind::Wall { sketch: open(), curves: vec![], t: n("240"), h: n("2500"), side: 0 },
        CadCmd::Slab => Kind::Slab { walls: vec![], t: n("200"), over: n("0"), below: false },
        CadCmd::Roof => Kind::Roof { walls: vec![], shape: Shape::Gable, pitch: n("38"), over: n("500"), t: n("220"), turn: 0, ends: true },
        CadCmd::Stairs => Kind::Stairs { on: PlaneRef::Xy, at: z(), turn: n("0"), plan: stairs::Plan::Straight, rise: n("2700"), width: n("900"), going: n("270"), n: n("0"), solid: false, right: false, rail: stairs::Rail::Both, cut: true },
        CadCmd::Furnish => Kind::Furnish { piece: Piece::default(), on: PlaneRef::Xy, at: z(), turn: n("0"), size: Piece::default().size().map(Num::from) },
        CadCmd::Door => Kind::Opening { spots: on_face(), fit: Fit::Door, w: n("885"), h: n("2010"), sill: n("0"), panes: n("1"), left: false, away: false, open: n("0") },
        CadCmd::Window => Kind::Opening { spots: on_face(), fit: Fit::Window, w: n("1200"), h: n("1200"), sill: n("900"), panes: n("2"), left: false, away: false, open: n("0") },
        CadCmd::Gap => Kind::Opening { spots: on_face(), fit: Fit::Gap, w: n("1000"), h: n("2100"), sill: n("0"), panes: n("1"), left: false, away: false, open: n("0") },
        CadCmd::Part => Kind::Part { spots: on_face(), kind: Stock::Socket, size: "M3".into(), len: n("12"), sunk: true, thread: false, bore: true, show: true, play: n("0.2"), flip: false, lift: n("0"), targets: vec![] },
        CadCmd::Extrude => Kind::Extrude { sketch: if last == 0 { open() } else { last }, profiles: vec![], extent: Extent::default(), start: n("0"), flip: false, taper: n("0"), thin: (last == 0 && open() != 0).then(wall), op: Op::New, targets: vec![] },
        CadCmd::Revolve => Kind::Revolve { sketch: last, profiles: vec![], axis: AxisRef::Z, angle: n("360"), middle: false, op: Op::New, targets: vec![] },
        CadCmd::Sweep => Kind::Sweep { sketch: last, profiles: vec![], path: 0, curves: vec![], twist: n("0"), op: Op::New, targets: vec![] },
        CadCmd::Loft => Kind::Loft { sections: vec![], smooth: false, closed: false, op: Op::New, targets: vec![] },
        CadCmd::Box => prim(Prim::Box, size("40", "30", "20")),
        CadCmd::Cylinder => prim(Prim::Cylinder, size("20", "30", "0")),
        CadCmd::Cone => prim(Prim::Cone, size("30", "10", "25")),
        CadCmd::Sphere => prim(Prim::Sphere, size("30", "0", "0")),
        CadCmd::Torus => prim(Prim::Torus, size("40", "8", "0")),
        CadCmd::Prism => prim(Prim::Prism, size("6", "20", "10")),
        CadCmd::Wedge => prim(Prim::Wedge, size("40", "20", "20")),
        CadCmd::Tube => prim(Prim::Tube, size("30", "24", "40")),
        CadCmd::Coil => Kind::Coil { on: PlaneRef::Xy, at: z(), d: n("20"), pitch: n("6"), turns: n("6"), size: n("2.5"), wire: Wire::default(), op: Op::New, targets: vec![] },
        CadCmd::Hole => Kind::Hole { spots: on_face(), d: n("5"), depth: None, flat: false, kind: HoleKind::Simple, thread: None, play: n("0"), flip: false, targets: vec![] },
        CadCmd::Thread => Kind::Thread { face: nowhere(), more: vec![], pitch: n("1.5"), left: false, play: n("0") },
        CadCmd::Fillet => Kind::Fillet { edges: vec![], r: n("2"), r2: None },
        CadCmd::DeleteFace => Kind::DeleteFace { faces: vec![] },
        CadCmd::SplitFace => Kind::SplitFace { faces: vec![], by: PlaneRef::Xz, sketch: None },
        CadCmd::ReplaceFace => Kind::ReplaceFace { faces: vec![], by: PlaneRef::Xy },
        CadCmd::Dome => Kind::Dome { faces: vec![], h: n("5") },
        CadCmd::Emboss => Kind::Emboss { sketch: last, profiles: vec![], face: nowhere(), h: n("1") },
        CadCmd::Corner => Kind::Corner { at: vec![], a: n("5") },
        CadCmd::Struts => Kind::Struts { bodies: only(), d: n("2"), mesh: false, keep: false },
        CadCmd::Cells => Kind::Cells { bodies: vec![], at: vec![], join: false, keep: false },
        CadCmd::Hull => Kind::Hull { bodies: vec![], shape: Wrap::default(), gap: n("0"), keep: true },
        CadCmd::MeshFix => Kind::MeshFix { bodies: only(), crumbs: n("1"), tol: n("0.05"), smooth: n("0") },
        CadCmd::Fingers => Kind::Fingers { a: pair(0), b: pair(1), n: n("5"), play: n("0.1") },
        CadCmd::Tabs => Kind::Tabs { face: nowhere(), into: none(), n: n("2"), w: n("10"), len: n("0"), play: n("0.1") },
        CadCmd::Dogbone => Kind::Dogbone { edges: vec![], d: n("3"), side: false },
        CadCmd::Boss => Kind::Boss { spots: on_face(), d: n("7"), h: n("12"), hole: n("2.5"), deep: n("0"), draft: n("1"), ribs: n("4"), reach: n("5"), flip: false, targets: vec![] },
        CadCmd::Lip => Kind::Lip { faces: vec![], w: n("1"), h: n("2"), play: n("0.15"), groove: false, outside: false },
        CadCmd::SnapHook => Kind::Snap { spots: on_face(), turn: n("0"), w: n("6"), t: n("1.6"), len: n("12"), hook: n("1.2"), angle: n("35"), flip: false, into: vec![], play: n("0.2"), targets: vec![] },
        CadCmd::Gear => Kind::Gear { on: PlaneRef::Xy, at: z(), turn: n("0"), kind: GearKind::Spur, m: n("2"), z: n("20"), width: n("8"), angle: n("20"), helix: n("0"), double: false, bore: n("5"), play: n("0.1"), op: Op::New, targets: vec![] },
        CadCmd::Pulley => Kind::Pulley { on: PlaneRef::Xy, at: z(), turn: n("0"), belt: Belt::default(), z: n("20"), width: n("7"), flange: n("1"), bore: n("5"), play: n("0.1"), op: Op::New, targets: vec![] },
        CadCmd::Splined => Kind::Splined { on: PlaneRef::Xy, at: z(), turn: n("0"), n: n("6"), inner: n("16"), outer: n("20"), b: n("4"), len: n("40"), play: n("0.2"), op: Op::New, targets: vec![] },
        CadCmd::Brick => return crate::ext::first_brick(),
        CadCmd::Metal => Kind::Sheet { sketch: if last == 0 { open() } else { last }, profiles: vec![], curves: vec![], width: n("40"), t: n("1.5"), r: n("1.5"), flip: false, op: Op::New, targets: vec![] },
        CadCmd::Flange => Kind::Flange { edges: vec![], len: n("20"), angle: n("90"), r: n("1.5"), gap: [n("0"), n("0")], seat: metal::Seat::default(), relief: n("0") },
        CadCmd::Fold => Kind::Fold { face: nowhere(), line: AxisRef::Line(0, 0), angle: n("90"), r: n("1.5"), k: n("0.44"), flip: false },
        CadCmd::Unfold => Kind::Unfold { face: nowhere(), k: n("0.44"), keep: true },
        CadCmd::Frame => {
            let (_, profile, size) = frame::PRESETS[2];
            Kind::Frame { sketch: Some(open()).filter(|s| *s != 0), curves: vec![], edges: vec![], profile, size: size.map(Num::from), own: None, turn: n("0"), corner: frame::Corner::default(), drop: false }
        }
        CadCmd::Route => Kind::Route { sketch: Some(open()).filter(|s| *s != 0), curves: vec![], points: vec![], d: n("10"), wall: n("1"), r: n("20"), soft: false, sag: n("0") },
        CadCmd::Weld => Kind::Weld { edges: vec![], a: n("3"), dash: None },
        CadCmd::SkinPull => Kind::SkinPull { sketch: open(), curves: vec![], a: n("20"), b: n("0"), taper: n("0") },
        CadCmd::SkinTurn => Kind::SkinTurn { sketch: open(), curves: vec![], axis: AxisRef::Z, angle: n("360") },
        CadCmd::SkinSweep => Kind::SkinSweep { sketch: 0, curves: vec![], path: 0, way: vec![], twist: n("0") },
        CadCmd::SkinLoft => Kind::SkinLoft { sections: vec![], smooth: true },
        CadCmd::SkinFill => Kind::SkinFill { sketch: None, curves: vec![], edges: vec![], rise: n("0") },
        CadCmd::SkinCopy => Kind::SkinCopy { faces: vec![], d: n("0") },
        CadCmd::SkinStitch => Kind::Stitch { bodies: vec![], tol: n("0.01") },
        CadCmd::SkinExtend => Kind::Extend { edges: vec![], d: n("5") },
        CadCmd::SkinThick => Kind::Thicken { bodies: vec![], a: n("2"), b: n("0"), op: Op::New, targets: vec![] },
        CadCmd::SkinTrim => Kind::Trim { bodies: vec![], by: PlaneRef::Xz, tool: None, keep: Keep::Front, drop: true },
        CadCmd::FreeForm => Kind::Cage { cage: super::free::first(), fine: 3, op: Op::New, targets: vec![] },
        CadCmd::Sculpt => Kind::Clay { body: only().first().copied().unwrap_or(BodyId(u32::MAX, 0)), strokes: vec![], fine: n("0") },
        CadCmd::PatPath => Kind::PatternPath { items: items(), path: open(), curves: vec![], n: n("5"), gap: None, align: true },
        CadCmd::PatPoints => Kind::PatternPoints { items: items(), sketch: st.sketches.iter().rev().find(|s| !pixelflop_cad::model::hole_spots(&s.1.sketch).is_empty()).map_or(0, |s| *s.0) },
        CadCmd::Grid => Kind::Grid { sketch: last, profiles: vec![], cell: Cell::default(), size: n("8"), wall: n("1.6"), border: n("2"), whole: false, depth: None, flip: false, targets: vec![] },
        CadCmd::PlaneThrough => Kind::Plane { def: PlaneDef::Through(PointRef::Origin, PointRef::Origin, PointRef::Origin) },
        CadCmd::PlaneTangent => Kind::Plane { def: PlaneDef::Tangent(nowhere(), n("0")) },
        CadCmd::PlanePath => Kind::Plane { def: PlaneDef::Path { sketch: open(), curves: vec![], at: n("50") } },
        CadCmd::AxisPoints => Kind::Axis { def: AxisRef::Points(PointRef::Origin, PointRef::Origin) },
        CadCmd::AxisPlanes => Kind::Axis { def: AxisRef::Planes(PlaneRef::Xy, PlaneRef::Xz) },
        CadCmd::Point => Kind::Point { def: PointDef::On(PointRef::Origin) },
        CadCmd::Chamfer => Kind::Chamfer { edges: vec![], a: n("1"), b: None },
        CadCmd::Shell => Kind::Shell { body: only().first().copied().unwrap_or(BodyId(u32::MAX, 0)), open: vec![], t: n("2") },
        CadCmd::Draft => Kind::Draft { faces: vec![], plane: PlaneRef::Xy, angle: n("3") },
        CadCmd::PushPull => Kind::PushPull { faces: vec![], d: n("5") },
        CadCmd::Combine => Kind::Combine { target: st.bodies.first().map_or(BodyId(u32::MAX, 0), |b| b.id), tools: st.bodies.iter().skip(1).take(usize::from(st.bodies.len() == 2)).map(|b| b.id).collect(), op: Op::Join, keep: false },
        CadCmd::Split => Kind::Split { bodies: only(), by: PlaneRef::Xz, pins: None },
        CadCmd::Move => Kind::Move { bodies: only(), shift: z(), axis: AxisRef::Z, angle: n("0"), spin: z(), copy: false },
        CadCmd::LayFlat => Kind::LayFlat { face: nowhere(), down: None },
        CadCmd::Warp => Kind::Warp { bodies: only(), how: Warp::Bend, axis: AxisRef::Z, v: n("45"), turn: n("0"), from: n("0"), to: n("100"), slim: false },
        CadCmd::Scale => Kind::Scale { bodies: only(), k: size("1.5", "1.5", "1.5") },
        CadCmd::Mirror => Kind::Mirror { items: items(), plane: PlaneRef::Yz, join: true },
        CadCmd::PatRect => Kind::PatternRect { items: items(), a: AxisRef::X, n: n("3"), gap: n("30"), b: None },
        CadCmd::PatCirc => Kind::PatternCirc { items: items(), axis: AxisRef::Z, n: n("6"), angle: n("360") },
        CadCmd::Remove => Kind::Remove { bodies: vec![] },
        CadCmd::PlaneOffset => Kind::Plane { def: PlaneDef::Offset(PlaneRef::Xy, n("20")) },
        CadCmd::PlaneAngle => Kind::Plane { def: PlaneDef::Angle(PlaneRef::Xy, AxisRef::X, n("45")) },
        CadCmd::PlaneMid => Kind::Plane { def: PlaneDef::Middle(PlaneRef::Xy, PlaneRef::Xy) },
        CadCmd::Axis => Kind::Axis { def: AxisRef::Z },
        _ => return None,
    })
}

/// Pfeile zum Ziehen.
pub fn handles(k: &Kind, st: &State, v: &Vars) -> Vec<Handle> {
    let get = |n: &Num| n.get(v).unwrap_or(0.0);
    let face = |f: &FaceRef| st.face(f).ok().and_then(|(b, f)| st.bodies[b].solid.face_point(f));
    match k {
        Kind::Extrude { sketch, profiles, extent: Extent::Dist(d) | Extent::Symmetric(d) | Extent::Both(d, _), flip, start, thin, .. } => {
            let Some(s) = st.sketches.get(sketch) else { return vec![] };
            let foot = match thin {
                Some(w) => w.curves.first().or_else(|| s.sketch.curves.iter().find(|c| !c.1.aux).map(|c| c.0)).map(|c| s.sketch.trace(*c)).and_then(|l| l.get(l.len() / 2).copied()),
                None => profiles.first().and_then(|p| p.find(&s.regions)).or((!s.regions.is_empty()).then_some(0)).map(|r| s.regions[r].point()),
            };
            let Some(foot) = foot else { return vec![] };
            let dir = mul(s.frame.n(), if *flip { -1.0 } else { 1.0 });
            let o = mad(s.frame.at(foot), dir, get(start));
            let mut l = vec![Handle { o, dir, v: get(d) * if matches!(k, Kind::Extrude { extent: Extent::Symmetric(_), .. }) { 0.5 } else { 1.0 } }];
            if let Kind::Extrude { extent: Extent::Both(_, b), .. } = k {
                l.push(Handle { o, dir: mul(dir, -1.0), v: get(b) });
            }
            l
        }
        Kind::SkinPull { sketch, curves, a, b, .. } => {
            let Some(s) = st.sketches.get(sketch) else { return vec![] };
            let foot = curves.first().or_else(|| s.sketch.curves.iter().find(|c| !c.1.aux).map(|c| c.0)).map(|c| s.sketch.trace(*c)).and_then(|l| l.get(l.len() / 2).copied());
            foot.map(|p| [(1.0, a), (-1.0, b)].map(|(k, d)| Handle { o: s.frame.at(p), dir: mul(s.frame.n(), k), v: get(d) })).into_iter().flatten().collect()
        }
        Kind::PushPull { faces, d } | Kind::Dome { faces, h: d } | Kind::SkinCopy { faces, d } => faces.first().and_then(face).map(|(o, dir)| Handle { o, dir, v: get(d) }).into_iter().collect(),
        Kind::Emboss { face: f, h, .. } if set(f) => face(f).map(|(o, dir)| Handle { o, dir, v: get(h) }).into_iter().collect(),
        Kind::Gear { on, at, .. } | Kind::Pulley { on, at, .. } | Kind::Splined { on, at, .. } | Kind::Brick { on, at, .. } | Kind::Stairs { on, at, .. } | Kind::Furnish { on, at, .. } => {
            let Ok(f) = st.plane(on) else { return vec![] };
            let a = at.each_ref().map(get);
            vec![Handle { o: f.up([0.0, a[1]], a[2]), dir: f.x, v: a[0] }, Handle { o: f.up([a[0], 0.0], a[2]), dir: f.y, v: a[1] }, Handle { o: f.at([a[0], a[1]]), dir: f.n(), v: a[2] }]
        }
        Kind::Point { def: PointDef::At(p) } => {
            let a = p.each_ref().map(get);
            (0..3)
                .map(|i| {
                    let (mut o, mut dir) = (a, [0.0; 3]);
                    (o[i], dir[i]) = (0.0, 1.0);
                    Handle { o, dir, v: a[i] }
                })
                .collect()
        }
        Kind::Fillet { edges, r, .. } | Kind::Chamfer { edges, a: r, .. } => {
            let Some((b, e)) = edges.first().and_then(|e| st.edge(e).ok()) else { return vec![] };
            let s = &st.bodies[b].solid;
            let n = s.edges()[e].faces.map(|f| s.face_point(f).map_or([0.0; 3], |p| p.1));
            let dir = unit(add(n[0], n[1]));
            vec![Handle { o: edges[0].at, dir: if len(dir) < 0.5 { [0.0, 0.0, 1.0] } else { dir }, v: get(r) }]
        }
        Kind::Primitive { shape, on, at, size, .. } => {
            let Ok(f) = st.plane(on) else { return vec![] };
            let (a, h) = (at.each_ref().map(get), tall(*shape));
            let up = f.up([a[0], a[1]], a[2]);
            let mut l = vec![Handle { o: f.up([0.0, a[1]], a[2]), dir: f.x, v: a[0] }, Handle { o: f.up([a[0], 0.0], a[2]), dir: f.y, v: a[1] }];
            l.push(match h {
                Some(i) => Handle { o: up, dir: f.n(), v: get(&size[i]) },
                None => Handle { o: f.at([a[0], a[1]]), dir: f.n(), v: a[2] },
            });
            l
        }
        Kind::Move { bodies, shift, axis, angle, .. } => {
            let mut b = Bounds::default();
            st.bodies.iter().filter(|x| bodies.contains(&x.id)).for_each(|x| b.join(&x.solid.bounds()));
            if b.is_empty() {
                return vec![];
            }
            let s = shift.each_ref().map(get);
            let c = st.axis(axis).map_or(b.center(), |(o, k)| Map::turn(o, k, get(angle).to_radians()).at(b.center()));
            (0..3)
                .map(|i| {
                    let mut o = add(c, s);
                    o[i] -= s[i];
                    let mut dir = [0.0; 3];
                    dir[i] = 1.0;
                    Handle { o, dir, v: s[i] }
                })
                .collect()
        }
        Kind::Warp { bodies, how, axis, v, turn, from, to, .. } => {
            let l = st.bodies.iter().filter(|x| bodies.contains(&x.id)).map(|x| &*x.solid);
            let Ok(z) = st.axis(axis).and_then(|a| pixelflop_cad::model::zone(l, a.1, [get(v), get(turn), get(from), get(to)], false)) else { return vec![] };
            let end = mad(z.o, z.a, z.to);
            let v = get(v);
            // Beim Strecken geht der Pfeil in Richtung der Achse, sonst quer dazu; ein Millimeter ist ein Grad oder ein Prozent.
            vec![match how {
                Warp::Stretch => Handle { o: end, dir: z.a, v },
                Warp::Taper => Handle { o: mad(end, z.d, -100.0 + z.r()), dir: z.d, v },
                _ => Handle { o: end, dir: if *how == Warp::Bend { z.d } else { cross(z.a, z.d) }, v },
            }]
        }
        Kind::Plane { def: PlaneDef::Offset(p, d) } => st.plane(p).map(|f| Handle { o: f.o, dir: f.n(), v: get(d) }).into_iter().collect(),
        _ => vec![],
    }
}
/// Welches Maß eines Grundkörpers die Höhe ist.
fn tall(p: Prim) -> Option<usize> {
    match p {
        Prim::Sphere | Prim::Torus => None,
        Prim::Cylinder => Some(1),
        _ => Some(2),
    }
}
pub fn pull(k: &mut Kind, i: usize, v: f64) {
    let v = if v.abs() < 1e-9 { 0.0 } else { v };
    let pos = || Num::from(v.max(0.0));
    match k {
        // Zwei Seiten haben je einen eigenen Pfeil und enden an der Skizze.
        Kind::Extrude { extent: Extent::Both(a, b), .. } => *(if i == 0 { a } else { b }) = pos(),
        Kind::SkinPull { b, .. } if i == 1 => *b = v.into(),
        Kind::Extrude { extent, flip, .. } => {
            if v < 0.0 {
                *flip = !*flip;
            }
            match extent {
                Extent::Dist(d) => *d = v.abs().into(),
                Extent::Symmetric(d) => *d = (v.abs() * 2.0).into(),
                _ => {}
            }
        }
        Kind::SkinPull { a: d, .. } | Kind::SkinCopy { d, .. } | Kind::PushPull { d, .. } | Kind::Dome { h: d, .. } | Kind::Emboss { h: d, .. } | Kind::Plane { def: PlaneDef::Offset(_, d) } => *d = v.into(),
        Kind::Gear { at, .. } | Kind::Pulley { at, .. } | Kind::Splined { at, .. } | Kind::Brick { at, .. } | Kind::Stairs { at, .. } | Kind::Furnish { at, .. } | Kind::Point { def: PointDef::At(at) } => at[i] = v.into(),
        Kind::Fillet { r, .. } | Kind::Chamfer { a: r, .. } => *r = pos(),
        Kind::Primitive { shape, at, size, .. } => match (i, tall(*shape)) {
            (0 | 1, _) => at[i] = v.into(),
            (_, Some(h)) => size[h] = pos(),
            _ => at[2] = v.into(),
        },
        Kind::Move { shift, .. } => shift[i] = v.into(),
        Kind::Warp { v: x, how, .. } => *x = if *how == Warp::Taper { v.max(1.0) } else { v }.into(),
        _ => {}
    }
}

/// Steigung des Regelgewindes zu einem Durchmesser.
pub fn coarse(d: f64) -> f64 {
    METRIC.iter().map(|m| (m.d, m.pitch)).chain([(12.0, 1.75), (16.0, 2.0), (20.0, 2.5), (24.0, 3.0), (30.0, 3.5)]).min_by(|a, b| (a.0 - d).abs().total_cmp(&(b.0 - d).abs())).map_or(1.0, |x| x.1)
}

/// Zahlenfeld, das auch Formeln annimmt. Gibt an, ob sich etwas geändert hat.
pub fn num_field(ui: &mut Ui, name: &str, n: &mut Num, vars: &Vars, unit: &str, focus: &mut bool) -> bool {
    num_edit(ui, name, n, vars, unit, std::mem::take(focus)).changed()
}
/// Markiert den ganzen Inhalt eines Textfelds, damit die erste Ziffer ihn ersetzt.
pub fn mark_all(ui: &Ui, x: &Response, text: &str) {
    let mut st = text_edit::TextEditState::load(ui.ctx(), x.id).unwrap_or_default();
    st.cursor.set_char_range(Some(text::CCursorRange::two(text::CCursor::new(0), text::CCursor::new(text.chars().count()))));
    st.store(ui.ctx(), x.id);
}
/// Dasselbe Feld mit seiner Antwort. Ein leeres Feld ist kein Fehler, solange darin getippt wird.
pub fn num_edit(ui: &mut Ui, name: &str, n: &mut Num, vars: &Vars, unit: &str, focus: bool) -> Response {
    let k = tk();
    ui.horizontal(|ui| {
        // In schmalen Boxen rückt das Feld näher, statt über den Rand zu ragen.
        let (r, x) = ui.allocate_exact_size(vec2(112.0f32.min((ui.available_width() - 100.0).max(44.0)), 24.0), Sense::hover());
        x.widget_info(|| WidgetInfo::labeled(Role::Label, true, name));
        ui.painter().text(r.left_center(), Align2::LEFT_CENTER, name, FontId::proportional(12.5), k.muted);
        let val = n.get(vars);
        let mut e = TextEdit::singleline(&mut n.0).desired_width((ui.available_width() - 66.0).clamp(56.0, 92.0)).margin(Margin::symmetric(6, 4));
        if val.is_err() {
            e = e.text_color(k.danger);
        }
        let o = e.show(ui);
        o.response.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, name));
        if focus {
            mark_all(ui, &o.response, &n.0);
            o.response.request_focus();
        }
        let blank = n.0.trim().is_empty();
        let shown = match (&val, n.plain()) {
            _ if blank => unit.into(),
            (Ok(v), None) => format!("= {} {unit}", show((v * 1000.0).round() / 1000.0)),
            (Err(_), _) => "?".into(),
            _ => unit.into(),
        };
        ui.label(RichText::new(shown).size(11.5).color(if val.is_err() && !blank { k.danger } else { k.muted }));
        if let (Err(e), false) = (&val, blank) {
            o.response.response.clone().on_hover_text(crate::lang::msg(e.message(de())));
        }
        o.response.response
    })
    .inner
}

impl App {
    /// Beginnt einen neuen Schritt und füllt ihn mit der aktuellen Auswahl.
    pub fn form_new(&mut self, c: CadCmd) {
        let Some(d) = self.mm() else { return };
        // Schritte arbeiten in der Lage, in der gezeichnet wurde.
        d.ground();
        d.film_close();
        let st = d.design.state();
        let Some(mut kind) = fresh(c, &st) else { return };
        let fixed = self.start_with(c, &mut kind, !st.bodies.is_empty());
        let Some(d) = self.mm() else { return };
        d.seat_new(&mut kind);
        let sel = std::mem::take(&mut d.sel);
        let mut part = None;
        for (p, at) in &sel {
            for (i, (pt, _, want)) in slots(&kind).into_iter().enumerate() {
                if let Some(x) = adapt(p, want, &st) {
                    // Die Vorgabe weicht der ersten eigenen Auswahl.
                    if part.is_none() {
                        clear(&mut kind, pt);
                    }
                    put(&mut kind, pt, &x, *at, &st);
                    // Wer Kanten wählt, meint nicht auch noch die letzte Skizze.
                    if let (Kind::Frame { sketch, .. }, Part::Into, None) = (&mut kind, pt, part) {
                        *sketch = None;
                    }
                    part = Some(i);
                    break;
                }
            }
        }
        let first = slots(&kind);
        let i = part.map_or(0, |i| if i + 1 < first.len() && onward(&kind, first[i].0) { i + 1 } else { i });
        // Ist die Zeile schon gefüllt, geht es bei der ersten weiter, der noch etwas fehlt.
        let part = first.get(i).copied().filter(|s| held(&kind, s.0, &st).is_empty()).or_else(|| missing(&kind, &st)).or(first.get(i).copied()).map_or(Part::Main, |s| s.0);
        if let (Kind::Thread { face, pitch, .. }, true) = (&mut kind, part == Part::Main) {
            suggest_pitch(face, pitch, &st);
        }
        let old = d.design.model.clone();
        let id = d.design.model.push(kind.clone());
        d.open_form(Form::new(id, true, kind, part, !fixed, old));
    }
    /// Öffnet einen vorhandenen Schritt; so lange zeigt die Ansicht den Stand direkt danach.
    pub fn form_edit(&mut self, id: u32) {
        let Some(d) = self.mm() else { return };
        let Some(i) = d.design.model.steps.iter().position(|s| s.id == id) else { return };
        let kind = d.design.model.steps[i].kind.clone();
        if let Kind::Sketch { .. } = kind {
            self.sketch_edit(id);
            return;
        }
        let old = d.design.model.clone();
        d.design.model.upto = Some(i + 1);
        let part = slots(&kind).first().map_or(Part::Main, |s| s.0);
        d.sel.clear();
        d.open_form(Form::new(id, false, kind, part, false, old));
    }
    pub fn form_end(&mut self, ok: bool) {
        let Some(d) = self.mm() else { return };
        let super::Mode::Form(f) = std::mem::take(&mut d.mode) else { return };
        d.touch();
        if !ok {
            d.design.model = f.old;
            d.design.update();
            d.touch();
            return;
        }
        if let Some(e) = d.design.error(f.id).cloned() {
            d.mode = super::Mode::Form(f);
            self.cad_fail(&e);
            return;
        }
        let label = kind_name(&f.kind).to_string();
        // Verbrauchte Skizzen verschwinden aus der Ansicht, bleiben aber im Browser.
        if f.fresh {
            for s in pixelflop_cad::model::uses(&f.kind) {
                if let Some(s) = d.design.model.step_mut(s).filter(|s| matches!(s.kind, Kind::Sketch { .. })) {
                    s.hidden = true;
                }
            }
        }
        d.design.model.upto = f.old.upto.map(|u| u + usize::from(f.fresh));
        d.design.record(&label, f.old);
        d.design.update();
        d.touch();
        let bad = d.design.errors.iter().filter(|e| e.is_some()).count();
        if !f.fresh && bad > 0 {
            self.toast(t("Spätere Schritte passen nicht mehr dazu. In der Zeitleiste sind sie rot markiert.", "Later steps no longer fit. They are marked red in the timeline."));
        }
    }

    /// Eingabefelder des offenen Schritts.
    pub fn form_ui(&mut self, ui: &mut Ui, f: &mut Form) {
        let k = tk();
        let Some(d) = self.mm() else { return };
        let vars = d.design.vars.clone();
        let base = d.design.before(f.id);
        let weld = d.design.state().welds.get(&f.id).copied();
        let err = d.design.error(f.id).cloned();
        let before = f.kind.clone();
        ui.label(RichText::new(kind_name(&f.kind)).font(semibold(14.5)));
        ui.add_space(4.0);
        ui.spacing_mut().item_spacing.y = 6.0;
        for (part, name, want) in slots(&f.kind) {
            let n = held(&f.kind, part, &base);
            let on = f.part == part;
            ui.horizontal(|ui| {
                let (r, x) = ui.allocate_exact_size(vec2((ui.available_width() - 30.0).max(60.0), 28.0), Sense::click());
                x.widget_info(|| WidgetInfo::selected(Role::Button, true, on, name));
                ui.painter().rect(r, k.rad(0.6), if on { k.soft } else { k.panel3 }, Stroke::new(1.0, if on { k.accent } else { k.border }), StrokeKind::Inside);
                ui.painter().text(r.left_center() + vec2(9.0, 0.0), Align2::LEFT_CENTER, name, FontId::proportional(12.5), k.text);
                let s = match (n.as_slice(), want) {
                    ([], _) if part == Part::Targets || matches!(f.kind, Kind::Cells { .. } | Kind::Hull { .. } | Kind::MeshFix { .. } | Kind::Stitch { .. } | Kind::Thicken { .. }) => t("alle", "all").to_string(),
                    ([], _) if optional(&f.kind, part) => t("ohne", "none").to_string(),
                    ([], _) => t("wählen", "choose").to_string(),
                    ([Pick::Plane(p)], Want::Plane) => plane_name(p).to_string(),
                    ([Pick::Axis(a)], _) => axis_name(a).to_string(),
                    ([Pick::Point(p)], Want::Point) => point_name(p).to_string(),
                    (v, _) => v.len().to_string(),
                };
                ui.painter().text(r.right_center() - vec2(9.0, 0.0), Align2::RIGHT_CENTER, s, FontId::proportional(12.0), if on { k.accent2 } else { k.muted });
                if x.on_hover_text(want_text(want)).clicked() {
                    f.part = part;
                }
                if !n.is_empty() && icon_button(ui, Icon::Close, 22.0, false, t("Auswahl leeren", "Clear selection")).clicked() {
                    clear(&mut f.kind, part);
                    f.part = part;
                }
            });
        }
        // Wo mehrere Stellen passen, soll man das auch wissen, bevor das Maß feststeht.
        let many = held(&f.kind, Part::Main, &base).len();
        if f.part == Part::Main && many > 0 && main_size(&mut f.kind).is_some() {
            let text = if many == 1 { t("Weitere Stellen anklicken oder gleich das Maß tippen. Ein zweiter Klick nimmt eine Stelle wieder heraus.", "Click more places or type the size right away. A second click removes a place again.").to_string() } else { t("Ein Maß für alle {}. Auch später ändern sie sich gemeinsam.", "One size for all {}. They also change together later.").replace("{}", &many.to_string()) };
            hint(ui, &text);
        }
        ui.add_space(4.0);
        kind_ui(ui, f, &vars, &base, weld);
        super::free::ui(ui, f, &vars, &base);
        if matches!(f.kind, Kind::LayFlat { .. }) {
            self.poses_ui(ui, f, &base);
        }
        if let Some(op) = op_mut(&mut f.kind) {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                for (o, n, i) in ops() {
                    if crate::cad::panels::toggle(ui, i, n, *op == o) {
                        *op = o;
                        f.auto = false;
                    }
                }
            });
        }
        if f.kind != before {
            f.stale = true;
        }
        if let Some(e) = &err {
            ui.add_space(4.0);
            // Solange nichts gewählt ist, ist das ein Hinweis und kein Fehler.
            let soft = matches!(e, Error::NoProfile | Error::NoSketch | Error::NoFace | Error::NoEdge | Error::NoBody | Error::Pick | Error::Sections | Error::Nothing | Error::NoAxis | Error::NoPlane | Error::NoRim | Error::NotOpen | Error::Empty) && f.fresh;
            let text = missing(&f.kind, &base).filter(|_| soft).map_or_else(|| crate::lang::msg(e.message(de())), |s| want_text(s.2).to_string());
            ui.add(Label::new(RichText::new(text).size(12.0).color(if soft { k.muted } else { k.danger })).wrap());
        }
    }
    /// Abschluss eines Schritts. Steht unter dem rollenden Teil und bleibt so immer erreichbar.
    pub fn form_foot(&mut self, ui: &mut Ui, f: &Form) -> Option<bool> {
        let good = self.m()?.design.error(f.id).is_none() && !f.stale;
        let mut end = None;
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.add_enabled_ui(good, |ui| {
                if primary(ui, t("Fertig", "Done")).clicked() {
                    end = Some(true);
                }
            });
            if ui.add(Button::new(t("Abbrechen", "Cancel")).min_size(vec2(84.0, 28.0))).clicked() {
                end = Some(false);
            }
        });
        end
    }
}
pub fn kind_name(k: &Kind) -> &'static str {
    let n = Kind::NAMES[k.index()];
    loc(if de() { n.1 } else { n.2 })
}
pub(super) fn ops() -> [(Op, &'static str, Icon); 4] {
    [(Op::New, t("Neuer Körper", "New body"), Icon::New), (Op::Join, t("Verbinden", "Join"), Icon::AddTo), (Op::Cut, t("Ausschneiden", "Cut"), Icon::Subtract), (Op::Intersect, t("Schnittmenge", "Intersect"), Icon::Intersect)]
}
pub fn plane_name(p: &PlaneRef) -> &'static str {
    match p {
        PlaneRef::Xy => t("Grundebene", "Ground plane"),
        PlaneRef::Xz => t("Vorderebene", "Front plane"),
        PlaneRef::Yz => t("Seitenebene", "Side plane"),
        PlaneRef::Made(_) => t("Eigene Ebene", "Custom plane"),
        PlaneRef::Face(_) => t("Fläche", "Face"),
        PlaneRef::Free(_) => t("Freie Lage", "Free position"),
    }
}
fn axis_name(a: &AxisRef) -> &'static str {
    match a {
        AxisRef::X => "X",
        AxisRef::Y => "Y",
        AxisRef::Z => "Z",
        AxisRef::Made(_) => t("Eigene Achse", "Custom axis"),
        AxisRef::Face(_) => t("Fläche", "Face"),
        AxisRef::Edge(_) => t("Kante", "Edge"),
        AxisRef::Line(..) => t("Skizzenlinie", "Sketch line"),
        AxisRef::Free(..) | AxisRef::Points(..) | AxisRef::Planes(..) => t("Freie Lage", "Free position"),
    }
}
fn point_name(p: &PointRef) -> &'static str {
    match p {
        PointRef::Origin => t("Ursprung", "Origin"),
        PointRef::Made(_) => t("Eigener Punkt", "Custom point"),
        PointRef::Corner { .. } => t("Ecke", "Corner"),
        PointRef::Edge(_) => t("Kante", "Edge"),
        PointRef::Face(_) => t("Fläche", "Face"),
        PointRef::Sketch(..) => t("Skizzenpunkt", "Sketch point"),
        PointRef::Free(_) => t("Freie Lage", "Free position"),
    }
}
pub fn want_text(w: Want) -> &'static str {
    match w {
        Want::Profile => t("Geschlossene Bereiche einer Skizze anklicken", "Click closed areas of a sketch"),
        Want::Face => t("Flächen anklicken", "Click faces"),
        Want::Flat => t("Ebene Flächen anklicken", "Click flat faces"),
        Want::Round => t("Eine zylindrische Fläche anklicken", "Click a cylindrical face"),
        Want::Edge => t("Kanten anklicken, eine Fläche nimmt alle ihre Kanten", "Click edges, a face takes all of its edges"),
        Want::Plane => t("Ebene oder ebene Fläche anklicken", "Click a plane or flat face"),
        Want::Axis => t("Achse, Kante, runde Fläche oder Skizzenlinie anklicken", "Click an axis, edge, round face or sketch line"),
        Want::Body => t("Körper anklicken", "Click bodies"),
        Want::Item => t("Körper anklicken oder Schritte in der Zeitleiste wählen", "Click bodies or choose steps in the timeline"),
        Want::Path => t("Linien einer Skizze anklicken", "Click lines of a sketch"),
        Want::Spot => t("Stellen auf einer ebenen Fläche oder eine Skizze mit Punkten anklicken", "Click spots on a flat face or a sketch with points"),
        Want::Dots => t("Eine Skizze mit Punkten anklicken oder im Browser wählen", "Click a sketch with points or choose it in the browser"),
        Want::Point => t("Ecke, Kante, Kugel, Skizzenpunkt oder eigenen Punkt anklicken", "Click a corner, edge, sphere, sketch point or custom point"),
        Want::Sheet => t("Geschlossene Bereiche oder einen offenen Linienzug einer Skizze anklicken", "Click closed areas or an open run of lines of a sketch"),
        Want::Corner => t("Ecken eines Körpers anklicken", "Click corners of a body"),
    }
}
/// Größenangabe in der Schreibweise der Sprache.
pub fn size_text(s: &str) -> String {
    if de() || !s.contains('×') { s.into() } else { s.replace(',', ".") }
}
fn suggest_pitch(face: &FaceRef, pitch: &mut Num, st: &State) {
    if let Some(Surf::Cylinder { r, .. }) = set(face).then(|| st.face(face).ok()).flatten().map(|(b, f)| st.bodies[b].solid.faces[f as usize].surf) {
        *pitch = coarse(r * 2.0).into();
    }
}
/// Einzelne Angaben sind mit einem Klick erledigt, dann geht es mit der nächsten Zeile weiter.
fn onward(k: &Kind, part: Part) -> bool {
    matches!(
        (k, part),
        (Kind::Combine { .. } | Kind::Fingers { .. } | Kind::Tabs { .. } | Kind::Fold { .. } | Kind::Trim { .. } | Kind::SkinTurn { .. } | Kind::SkinSweep { .. }, Part::Main)
            | (Kind::Plane { .. } | Kind::Axis { .. }, Part::Plane | Part::Point | Part::Point2)
            | (Kind::Point { .. }, Part::Axis)
    )
}
/// Zeilen, die leer bleiben dürfen.
fn optional(k: &Kind, p: Part) -> bool {
    // Ein Rahmen braucht Linien oder Kanten, nicht beides.
    if let (Kind::Frame { sketch, edges, .. } | Kind::SkinFill { sketch, edges, .. }, Part::Main | Part::Into) = (k, p) {
        return if p == Part::Main { !edges.is_empty() } else { sketch.is_some() };
    }
    p == Part::Targets || matches!((k, p), (Kind::Snap { .. }, Part::Into) | (Kind::Cells { .. } | Kind::Hull { .. } | Kind::MeshFix { .. } | Kind::Stitch { .. } | Kind::Thicken { .. }, Part::Main))
}
/// Die erste Zeile, die noch leer ist, aber eine Angabe braucht.
fn missing(k: &Kind, st: &State) -> Option<(Part, &'static str, Want)> {
    slots(k).into_iter().find(|s| !optional(k, s.0) && held(k, s.0, st).is_empty())
}
/// Neue Auswahl aus der Ansicht für die aktive Zeile.
pub fn take(f: &mut Form, p: &Pick, at: V3, st: &State) -> bool {
    let Some((part, _, want)) = slots(&f.kind).into_iter().find(|s| s.0 == f.part) else { return false };
    let Some(x) = adapt(p, want, st) else { return false };
    put(&mut f.kind, part, &x, at, st);
    if let Kind::Thread { face, pitch, .. } = &mut f.kind {
        suggest_pitch(face, pitch, st);
    }
    if onward(&f.kind, part) {
        let s = slots(&f.kind);
        if let Some(n) = s.iter().position(|x| x.0 == part).and_then(|i| s.get(i + 1)) {
            f.part = n.0;
        }
    }
    f.stale = true;
    // Nach jedem Klick steht das Maß bereit: Weitere Stellen anklicken oder gleich tippen.
    f.focus = true;
    f.spot = Some(at);
    true
}
/// Verknüpfung nach Lage: auf einer Fläche nach außen anfügen, nach innen ausschneiden.
pub fn auto_op(f: &mut Form, st: &State) {
    if !f.auto {
        return;
    }
    let on_face = |p: &PlaneRef| matches!(p, PlaneRef::Face(_));
    let op = match &f.kind {
        Kind::Extrude { sketch, flip, .. } => match st.sketches.get(sketch) {
            Some(s) if on_face(&s.sketch.on) => Some(if *flip { Op::Cut } else { Op::Join }),
            _ => Some(Op::New),
        },
        Kind::Primitive { on, .. } | Kind::Coil { on, .. } | Kind::Gear { on, .. } | Kind::Pulley { on, .. } | Kind::Splined { on, .. } | Kind::Brick { on, .. } => Some(if on_face(on) { Op::Join } else { Op::New }),
        _ => None,
    };
    if let (Some(o), Some(m)) = (op, op_mut(&mut f.kind)) {
        *m = o;
    }
}

pub(super) fn kind_ui(ui: &mut Ui, f: &mut Form, v: &Vars, st: &State, st_weld: Option<(f64, f64, usize)>) {
    let fo = &mut f.focus;
    let mm = "mm";
    match &mut f.kind {
        Kind::Extrude { extent, start, flip, taper, thin, profiles, .. } => {
            let mut on = thin.is_some();
            if crate::widgets::tick(ui, &mut on, t("Dünne Wand entlang der Linien", "Thin wall along the lines")).changed() {
                *thin = on.then(wall);
                profiles.clear();
                f.part = Part::Main;
            }
            if let Some(w) = thin {
                num_field(ui, t("Wandstärke", "Wall thickness"), &mut w.t, v, mm, &mut false);
                side_ui(ui, &mut w.side);
            }
            let mut e = match extent {
                Extent::Dist(_) => 0,
                Extent::Both(..) => 1,
                Extent::Symmetric(_) => 2,
                Extent::Through => 3,
                Extent::ThroughBoth => 4,
                Extent::ToFace(_) => 5,
            };
            let d = match extent {
                Extent::Dist(d) | Extent::Both(d, _) | Extent::Symmetric(d) => d.clone(),
                _ => "10".into(),
            };
            let opts = [
                (0, t("Länge", "Distance")),
                (1, t("Zwei Seiten", "Two sides")),
                (2, t("Symmetrisch", "Symmetric")),
                (3, t("Durch alles", "Through all")),
                (4, t("Durch alles, beidseitig", "Through all, both ways")),
                (5, t("Bis Fläche", "To face")),
            ];
            if choice(ui, "extent", &mut e, &opts, 200.0) {
                *extent = match e {
                    0 => Extent::Dist(d),
                    1 => Extent::Both(d.clone(), d),
                    2 => Extent::Symmetric(d),
                    3 => Extent::Through,
                    4 => Extent::ThroughBoth,
                    _ => Extent::ToFace(nowhere()),
                };
                f.part = if e == 5 { Part::To } else { Part::Main };
            }
            match extent {
                Extent::Dist(d) => _ = num_field(ui, t("Länge", "Distance"), d, v, mm, fo),
                Extent::Symmetric(d) => _ = num_field(ui, t("Gesamtlänge", "Total length"), d, v, mm, fo),
                Extent::Both(a, b) => {
                    num_field(ui, t("Seite 1", "Side 1"), a, v, mm, fo);
                    num_field(ui, t("Seite 2", "Side 2"), b, v, mm, fo);
                }
                _ => {}
            }
            num_field(ui, t("Schräge", "Taper"), taper, v, "°", &mut false);
            num_field(ui, t("Startabstand", "Start offset"), start, v, mm, &mut false);
            crate::widgets::tick(ui, flip, t("Richtung umkehren", "Reverse direction"));
        }
        Kind::Revolve { angle, middle, .. } => {
            num_field(ui, t("Winkel", "Angle"), angle, v, "°", fo);
            crate::widgets::tick(ui, middle, t("Beidseitig", "Both directions"));
        }
        Kind::Sweep { twist, .. } => _ = num_field(ui, t("Verdrehung", "Twist"), twist, v, "°", fo),
        Kind::Loft { smooth, closed, .. } => {
            crate::widgets::tick(ui, smooth, t("Weich verlaufend", "Smooth"));
            crate::widgets::tick(ui, closed, t("Zum Ring schließen", "Close into a ring"));
        }
        Kind::Primitive { shape, at, turn, size, .. } => {
            let (w, dp, h, dia) = (t("Breite", "Width"), t("Tiefe", "Depth"), t("Höhe", "Height"), t("Durchmesser", "Diameter"));
            let l: &[&str] = match shape {
                Prim::Box | Prim::Wedge => &[w, dp, h],
                Prim::Cylinder => &[dia, h],
                Prim::Cone => &[t("Durchmesser unten", "Bottom diameter"), t("Durchmesser oben", "Top diameter"), h],
                Prim::Sphere => &[dia],
                Prim::Torus => &[dia, t("Dicke", "Thickness")],
                Prim::Prism => &[t("Ecken", "Sides"), t("Schlüsselweite", "Width across flats"), h],
                Prim::Tube => &[t("Außen", "Outside"), t("Innen", "Inside"), h],
            };
            for (i, n) in l.iter().enumerate() {
                num_field(ui, n, &mut size[i], v, if *shape == Prim::Prism && i == 0 { "" } else { mm }, fo);
            }
            ui.add_space(4.0);
            for (i, n) in ["X", "Y", t("Abstand", "Offset")].iter().enumerate() {
                num_field(ui, n, &mut at[i], v, mm, &mut false);
            }
            num_field(ui, t("Drehung", "Rotation"), turn, v, "°", &mut false);
        }
        Kind::Coil { at, d, pitch, turns, size, wire, .. } => {
            num_field(ui, t("Durchmesser", "Diameter"), d, v, mm, fo);
            num_field(ui, t("Steigung", "Pitch"), pitch, v, mm, fo);
            num_field(ui, t("Windungen", "Turns"), turns, v, "", fo);
            num_field(ui, t("Dicke", "Thickness"), size, v, mm, fo);
            let list: Vec<(Wire, &str)> = wires().to_vec();
            choice(ui, "wire", wire, &list, 200.0);
            for (i, n) in ["X", "Y", t("Abstand", "Offset")].iter().enumerate() {
                num_field(ui, n, &mut at[i], v, mm, &mut false);
            }
        }
        Kind::Hole { spots, d, depth, flat, kind, thread, play, flip, .. } => {
            ui.horizontal(|ui| {
                ui.menu_button(t("Schraube", "Screw"), |ui| {
                    for m in &METRIC {
                        let (nom, free, pitch, head) = (m.d, m.free, m.pitch, m.socket[0]);
                        ui.menu_button(m.name, |ui| {
                            if ui.button(t("Durchgangsloch", "Clearance hole")).clicked() {
                                (*d, *thread, *kind) = (free.into(), None, HoleKind::Simple);
                            }
                            if ui.button(t("Zylinderkopf versenkt", "Counterbored head")).clicked() {
                                (*d, *thread, *kind) = (free.into(), None, HoleKind::Bore { d: (head + 0.5).into(), depth: nom.into() });
                            }
                            if ui.button(t("Senkkopf", "Countersunk head")).clicked() {
                                (*d, *thread, *kind) = (free.into(), None, HoleKind::Sink { d: (nom * 2.0).into(), angle: 90.0.into() });
                            }
                            if ui.button(t("Innengewinde", "Internal thread")).clicked() {
                                (*d, *thread, *kind) = (nom.into(), Some(pitch.into()), HoleKind::Simple);
                            }
                        });
                    }
                });
                if let Some((dia, p)) = threads_ui(ui, None) {
                    (*d, *thread, *kind) = (dia.into(), Some(p.into()), HoleKind::Simple);
                }
            });
            num_field(ui, t("Durchmesser", "Diameter"), d, v, mm, fo);
            let mut through = depth.is_none();
            if crate::widgets::tick(ui, &mut through, t("Durch alles", "Through all")).changed() {
                *depth = (!through).then(|| "10".into());
            }
            if let Some(x) = depth {
                num_field(ui, t("Tiefe", "Depth"), x, v, mm, &mut false);
                crate::widgets::tick(ui, flat, t("Flacher Grund", "Flat bottom"));
            }
            let mut n = match kind {
                HoleKind::Simple => 0,
                HoleKind::Bore { .. } => 1,
                HoleKind::Sink { .. } => 2,
            };
            if choice(ui, "hole", &mut n, &[(0, t("Einfach", "Plain")), (1, t("Zylindersenkung", "Counterbore")), (2, t("Kegelsenkung", "Countersink"))], 200.0) {
                let dia = d.get(v).unwrap_or(5.0);
                *kind = match n {
                    0 => HoleKind::Simple,
                    1 => HoleKind::Bore { d: (dia * 2.0).into(), depth: dia.into() },
                    _ => HoleKind::Sink { d: (dia * 2.0).into(), angle: 90.0.into() },
                };
            }
            match kind {
                HoleKind::Simple => {}
                HoleKind::Bore { d, depth } => {
                    num_field(ui, t("Senkung", "Head diameter"), d, v, mm, &mut false);
                    num_field(ui, t("Senktiefe", "Head depth"), depth, v, mm, &mut false);
                }
                HoleKind::Sink { d, angle } => {
                    num_field(ui, t("Senkung", "Head diameter"), d, v, mm, &mut false);
                    num_field(ui, t("Senkwinkel", "Head angle"), angle, v, "°", &mut false);
                }
            }
            let mut on = thread.is_some();
            if crate::widgets::tick(ui, &mut on, t("Gewinde", "Thread")).changed() {
                *thread = on.then(|| coarse(d.get(v).unwrap_or(5.0)).into());
            }
            if let Some(p) = thread {
                num_field(ui, t("Steigung", "Pitch"), p, v, mm, &mut false);
            }
            num_field(ui, t("Spiel für Druck", "Print clearance"), play, v, mm, &mut false);
            crate::widgets::tick(ui, flip, t("Richtung umkehren", "Reverse direction"));
            spots_ui(ui, spots);
        }
        Kind::Part { spots, kind, size, len, sunk, thread, bore, show, play, flip, lift, .. } => {
            ui.horizontal(|ui| {
                if choice(ui, "stock", kind, &Stock::ALL.map(|s| (s, stock_name(s))), 168.0) && !kind.sizes().contains(&size.as_str()) {
                    *size = if *kind == Stock::Bearing { "608" } else { "M3" }.into();
                }
                let list: Vec<(&str, &str)> = kind.sizes().into_iter().map(|s| (s, s)).collect();
                let mut z = list.iter().find(|s| s.0 == size).map_or("", |s| s.0);
                if choice(ui, "stock-size", &mut z, &list, 76.0) {
                    *size = z.into();
                }
            });
            if kind.screw() {
                num_field(ui, t("Länge", "Length"), len, v, mm, fo);
            }
            crate::widgets::tick(ui, bore, t("Passende Bohrung", "Matching hole"));
            if *bore {
                num_field(ui, t("Spiel für Druck", "Print clearance"), play, v, mm, &mut false);
            }
            if !matches!(kind, Stock::Flat | Stock::Insert) {
                crate::widgets::tick(ui, sunk, t("Bündig versenken", "Sink flush"));
            }
            crate::widgets::tick(ui, show, t("Teil als Körper zeigen", "Show the part as a body"));
            if *show && (kind.screw() || *kind == Stock::Nut) {
                crate::widgets::tick(ui, thread, t("Echtes Gewinde", "Real thread"));
            }
            if *show {
                num_field(ui, t("Abstand zur Fläche", "Distance to the Face"), lift, v, mm, &mut false);
            }
            crate::widgets::tick(ui, flip, t("Richtung umkehren", "Reverse direction"));
            if let Some(m) = metric(size).filter(|_| kind.screw() && *bore) {
                hint(ui, &t("Durchgangsloch {} mm", "Clearance hole {} mm").replace("{}", &super::num(m.free)));
            }
            spots_ui(ui, spots);
        }
        Kind::Rib { t: w, side, flip, web, .. } => {
            ui.horizontal(|ui| {
                ui.selectable_value(web, false, t("Rippe", "Rib")).on_hover_text(t("Füllt in der Skizzenebene bis zum Körper", "Fills up to the body within the sketch plane"));
                ui.selectable_value(web, true, t("Steg", "Web")).on_hover_text(t("Füllt quer zur Skizzenebene bis zum Körper", "Fills up to the body across the sketch plane"));
            });
            num_field(ui, t("Dicke", "Thickness"), w, v, mm, fo);
            side_ui(ui, side);
            crate::widgets::tick(ui, flip, t("Richtung umkehren", "Reverse direction"));
        }
        Kind::Wall { t: w, h, side, .. } => {
            num_field(ui, t("Dicke", "Thickness"), w, v, mm, fo);
            num_field(ui, t("Höhe", "Height"), h, v, mm, &mut false);
            side_ui(ui, side);
            hint(ui, t("Wände, die sich treffen, verbinden sich von selbst.", "Walls that meet are joined automatically."));
        }
        Kind::Slab { t: w, over, below, .. } => {
            ui.horizontal(|ui| {
                ui.selectable_value(below, false, t("Decke", "Ceiling")).on_hover_text(t("Liegt auf den Wänden", "Rests on the walls"));
                ui.selectable_value(below, true, t("Bodenplatte", "Base slab")).on_hover_text(t("Liegt unter den Wänden", "Lies below the walls"));
            });
            num_field(ui, t("Dicke", "Thickness"), w, v, mm, fo);
            num_field(ui, t("Überstand", "Overhang"), over, v, mm, &mut false);
            hint(ui, t("Ohne Auswahl gelten die obersten Wände.", "Without a selection the topmost walls count."));
        }
        Kind::Roof { shape, pitch, over, t: w, turn, ends, .. } => {
            choice(ui, "roof", shape, &[(Shape::Gable, t("Satteldach", "Gable roof")), (Shape::Hip, t("Walmdach", "Hip roof")), (Shape::Shed, t("Pultdach", "Shed roof"))], 200.0);
            num_field(ui, t("Neigung", "Pitch"), pitch, v, "°", fo);
            num_field(ui, t("Überstand", "Overhang"), over, v, mm, &mut false);
            num_field(ui, t("Dicke", "Thickness"), w, v, mm, &mut false);
            match shape {
                Shape::Gable => {
                    let mut across = *turn % 2 == 1;
                    if crate::widgets::tick(ui, &mut across, t("First quer zur langen Seite", "Ridge across the long side")).changed() {
                        *turn = u8::from(across);
                    }
                }
                Shape::Shed => {
                    if ui.button(t("Hohe Seite wechseln", "Change the high side")).clicked() {
                        *turn = (*turn + 1) % 4;
                    }
                }
                Shape::Hip => {}
            }
            crate::widgets::tick(ui, ends, t("Wände bis unter das Dach ziehen", "Extend the walls up to the roof"));
            hint(ui, t("Ohne Auswahl gelten die obersten Wände.", "Without a selection the topmost walls count."));
        }
        Kind::Stairs { at, turn, plan, rise, width, going, n, solid, right, rail, cut, .. } => {
            use stairs::{Plan, Rail};
            choice(ui, "stairs", plan, &[(Plan::Straight, t("Gerade", "Straight")), (Plan::Corner, t("Über Eck mit Podest", "Quarter turn with landing")), (Plan::Back, t("Gegenläufig mit Podest", "Half turn with landing")), (Plan::Spiral, t("Wendeltreppe", "Spiral"))], 200.0);
            num_field(ui, t("Höhe", "Height"), rise, v, mm, fo);
            num_field(ui, t("Laufbreite", "Stair width"), width, v, mm, &mut false);
            num_field(ui, t("Auftritt", "Tread depth"), going, v, mm, &mut false);
            num_field(ui, t("Steigungen", "Risers"), n, v, "", &mut false);
            if let (Ok(h), Ok(g), Ok(k)) = (rise.get(v), going.get(v), n.get(v)) {
                let (k, r) = stairs::Stairs { plan: *plan, rise: h, width: 1.0, going: g, n: k.round().clamp(0.0, 999.0) as usize, solid: *solid, right: *right, rail: *rail }.steps();
                let walk = g + 2.0 * r;
                hint(ui, &format!("{k} × {} mm, {} {}", super::num((r * 10.0).round() / 10.0), t("Schrittmaß", "stride"), super::num(walk.round())));
                if !(590.0..=650.0).contains(&walk) {
                    hint(ui, t("Bequem ist ein Schrittmaß von 590 bis 650 mm.", "A stride of 590 to 650 mm is comfortable."));
                }
            }
            crate::widgets::tick(ui, solid, t("Massiv statt Holzstufen", "Solid instead of wooden treads"));
            if *plan != Plan::Straight {
                crate::widgets::tick(ui, right, t("Rechts herum", "Turn right"));
            }
            choice(ui, "stairs-rail", rail, &[(Rail::None, t("Ohne Geländer", "No railing")), (Rail::Left, t("Geländer links", "Railing on the left")), (Rail::Right, t("Geländer rechts", "Railing on the right")), (Rail::Both, t("Geländer beidseitig", "Railing on both sides"))], 200.0);
            crate::widgets::tick(ui, cut, t("Decke darüber öffnen", "Open the slab above"));
            seat_ui(ui, at, turn, v);
        }
        Kind::Furnish { piece, on, at, turn, size } => {
            if let Some(p) = super::building::pieces_ui(ui, *piece) {
                (*piece, *size) = (p, p.size().map(Num::from));
            }
            for (i, n) in [t("Breite", "Width"), t("Tiefe", "Depth"), t("Höhe", "Height")].into_iter().enumerate() {
                num_field(ui, n, &mut size[i], v, mm, &mut false);
            }
            seat_ui(ui, at, turn, v);
            ui.horizontal(|ui| {
                if ui.button(t("Viertel drehen", "Quarter turn")).clicked() {
                    *turn = ((turn.get(v).unwrap_or(0.0) + 90.0) % 360.0).into();
                }
                if ui.button(t("An die nächste Wand", "To the nearest wall")).clicked() {
                    if let (Ok(seat), Ok(x), Ok(y)) = (st.plane(on), at[0].get(v), at[1].get(v)) {
                        if let Some((p, n)) = super::building::beside(st, &f.old, seat.at([x, y])) {
                            let (q, r) = super::building::lean(&seat, p, n);
                            (at[0], at[1], *turn) = (q[0].round().into(), q[1].round().into(), r.round().into());
                        }
                    }
                }
            });
            hint(ui, t("Ein Klick auf eine Wand stellt das Stück davor, ein Klick auf einen Boden stellt es dorthin.", "Click a wall to put the piece in front of it, click a floor to put it there."));
        }
        Kind::Opening { fit, w, h, sill, panes, left, away, open, .. } => {
            choice(ui, "fit", fit, &[(Fit::Door, t("Tür", "Door")), (Fit::Window, t("Fenster", "Window")), (Fit::Gap, t("Durchbruch", "Wall Opening"))], 200.0);
            num_field(ui, t("Breite", "Width"), w, v, mm, fo);
            num_field(ui, t("Höhe", "Height"), h, v, mm, &mut false);
            num_field(ui, if *fit == Fit::Window { t("Brüstung", "Sill height") } else { t("Über dem Boden", "Above the floor") }, sill, v, mm, &mut false);
            if *fit != Fit::Gap {
                num_field(ui, t("Flügel", "Leaves"), panes, v, "", &mut false);
            }
            if *fit == Fit::Door {
                num_field(ui, t("Geöffnet", "Opened"), open, v, "°", &mut false);
                crate::widgets::tick(ui, left, t("Anschlag auf der anderen Seite", "Hinges on the other side"));
                crate::widgets::tick(ui, away, t("Zur anderen Seite öffnen", "Open to the other side"));
            }
            hint(ui, t("Die Stelle bestimmt nur die Lage entlang der Wand. Die Höhe kommt aus dem Feld.", "The spot only sets the position along the wall. The height comes from the field."));
        }
        Kind::Cloud { blob, k, edge, tol, smooth } => {
            num_field(ui, t("Maßstab", "Scale"), k, v, "", &mut false);
            num_field(ui, t("Feinheit", "Fineness"), edge, v, mm, fo);
            num_field(ui, t("Abweichung", "Deviation"), tol, v, mm, &mut false);
            num_field(ui, t("Glätten bis", "Smooth up to"), smooth, v, mm, &mut false);
            hint(ui, t("Ein kleinerer Wert bei Feinheit zeigt mehr Einzelheiten, braucht aber dichte Punkte. Glätten erkennt Ebenen, Zylinder und Kugeln.", "A smaller fineness shows more detail but needs dense points. Smoothing recognizes planes, cylinders and spheres."));
            if let Some(Blob::Cloud(c)) = f.old.blobs.get(blob) {
                hint(ui, &format!("{} {}", t("Punkte:", "Points:"), c.p.len()));
            }
        }
        Kind::Split { pins, .. } => {
            let mut on = pins.is_some();
            if crate::widgets::tick(ui, &mut on, t("Mit Passstiften", "With alignment pins")).changed() {
                *pins = on.then(Pins::default);
            }
            if let Some(p) = pins {
                choice(ui, "pins", &mut p.kind, &[(PinKind::Loose, t("Lose Stifte", "Loose pins")), (PinKind::Fixed, t("Zapfen und Loch", "Peg and hole")), (PinKind::Holes, t("Nur Löcher", "Holes only"))], 200.0);
                num_field(ui, t("Anzahl", "Count"), &mut p.n, v, "", fo);
                num_field(ui, t("Durchmesser", "Diameter"), &mut p.d, v, mm, &mut false);
                num_field(ui, t("Tiefe je Seite", "Depth per side"), &mut p.depth, v, mm, &mut false);
                num_field(ui, t("Spiel für Druck", "Print clearance"), &mut p.play, v, mm, &mut false);
            }
        }
        Kind::Thread { face, pitch, left, play, .. } => {
            let dia = set(face).then(|| st.face(face).ok()).flatten().and_then(|(b, f)| if let Surf::Cylinder { r, .. } = st.bodies[b].solid.faces[f as usize].surf { Some(r * 2.0) } else { None });
            if let Some((_, p)) = threads_ui(ui, dia) {
                *pitch = p.into();
            }
            num_field(ui, t("Steigung", "Pitch"), pitch, v, mm, fo);
            num_field(ui, t("Spiel für Druck", "Print clearance"), play, v, mm, &mut false);
            crate::widgets::tick(ui, left, t("Linksgewinde", "Left-handed"));
        }
        Kind::Fillet { r, r2, .. } => {
            num_field(ui, t("Radius", "Radius"), r, v, mm, fo);
            let mut two = r2.is_some();
            if crate::widgets::tick(ui, &mut two, t("Anderer Radius am Ende", "Different radius at the end")).changed() {
                *r2 = two.then(|| r.clone());
            }
            if let Some(r) = r2 {
                num_field(ui, t("Radius am Ende", "End radius"), r, v, mm, &mut false);
            }
        }
        Kind::SplitFace { sketch, .. } => {
            let mut on = sketch.is_some();
            ui.horizontal(|ui| {
                ui.selectable_value(&mut on, false, t("An einer Ebene", "At a plane"));
                ui.selectable_value(&mut on, true, t("An einer Skizze", "At a sketch"));
            });
            if on != sketch.is_some() {
                *sketch = on.then(|| st.sketches.keys().last().copied().unwrap_or(0));
                f.part = if on { Part::Axis } else { Part::Plane };
            }
        }
        Kind::Dome { h, .. } => _ = num_field(ui, t("Höhe", "Height"), h, v, mm, fo),
        Kind::Emboss { h, .. } => {
            num_field(ui, t("Höhe", "Height"), h, v, mm, fo);
            hint(ui, t("Eine negative Höhe prägt nach innen.", "A negative height engraves inward."));
        }
        Kind::Corner { a, .. } => _ = num_field(ui, t("Abstand", "Offset"), a, v, mm, fo),
        Kind::Hull { shape, gap, keep, .. } => {
            choice(ui, "wrap", shape, &[(Wrap::Convex, t("Eng anliegend", "Tight hull")), (Wrap::Box, t("Quader", "Box")), (Wrap::Cylinder, t("Zylinder", "Cylinder"))], 200.0);
            num_field(ui, t("Zugabe", "Margin"), gap, v, mm, fo);
            crate::widgets::tick(ui, keep, t("Ausgangskörper behalten", "Keep original bodies"));
        }
        Kind::Fingers { n, play, .. } => {
            num_field(ui, t("Anzahl", "Count"), n, v, "", fo);
            num_field(ui, t("Spiel", "Clearance"), play, v, mm, &mut false);
        }
        Kind::Tabs { n, w, len, play, .. } => {
            num_field(ui, t("Anzahl", "Count"), n, v, "", fo);
            num_field(ui, t("Breite", "Width"), w, v, mm, fo);
            num_field(ui, t("Länge", "Length"), len, v, mm, &mut false);
            num_field(ui, t("Spiel", "Clearance"), play, v, mm, &mut false);
            hint(ui, t("Bei Länge 0 gehen die Zapfen genau durch das Gegenstück.", "With length 0 the tabs go exactly through the counterpart."));
        }
        Kind::Dogbone { d, side, .. } => {
            num_field(ui, t("Fräser", "Cutter"), d, v, mm, fo);
            crate::widgets::tick(ui, side, t("Nur zu einer Seite", "To one side only"));
        }
        Kind::Boss { spots, d, h, hole, deep, draft, ribs, reach, flip, .. } => {
            ui.menu_button(t("Schraube", "Screw"), |ui| {
                for m in &METRIC {
                    if ui.button(m.name).clicked() {
                        // Kernloch zum Selbstschneiden, Wand etwa so dick wie die Schraube.
                        (*hole, *d) = (((m.d * 8.4).round() / 10.0).into(), ((m.d * 23.0).round() / 10.0).into());
                    }
                }
            });
            num_field(ui, t("Durchmesser", "Diameter"), d, v, mm, fo);
            num_field(ui, t("Höhe", "Height"), h, v, mm, fo);
            num_field(ui, t("Schraubloch", "Screw hole"), hole, v, mm, &mut false);
            num_field(ui, t("Lochtiefe", "Hole depth"), deep, v, mm, &mut false);
            num_field(ui, t("Schräge", "Taper"), draft, v, "°", &mut false);
            num_field(ui, t("Rippen", "Ribs"), ribs, v, "", &mut false);
            num_field(ui, t("Rippenbreite", "Rib reach"), reach, v, mm, &mut false);
            crate::widgets::tick(ui, flip, t("Richtung umkehren", "Reverse direction"));
            spots_ui(ui, spots);
        }
        Kind::Lip { w, h, play, groove, outside, .. } => {
            ui.horizontal(|ui| {
                ui.selectable_value(groove, false, t("Steg", "Lip"));
                ui.selectable_value(groove, true, t("Nut", "Groove"));
            });
            num_field(ui, t("Breite", "Width"), w, v, mm, fo);
            num_field(ui, t("Höhe", "Height"), h, v, mm, fo);
            num_field(ui, t("Spiel", "Clearance"), play, v, mm, &mut false);
            crate::widgets::tick(ui, outside, t("An der Außenseite", "Along the outside"));
        }
        Kind::Snap { spots, turn, w, t: thick, len, hook, angle, flip, into, play, .. } => {
            num_field(ui, t("Länge", "Length"), len, v, mm, fo);
            num_field(ui, t("Breite", "Width"), w, v, mm, fo);
            num_field(ui, t("Dicke", "Thickness"), thick, v, mm, &mut false);
            num_field(ui, t("Haken", "Hook"), hook, v, mm, &mut false);
            num_field(ui, t("Einführwinkel", "Lead-in angle"), angle, v, "°", &mut false);
            num_field(ui, t("Drehung", "Rotation"), turn, v, "°", &mut false);
            if !into.is_empty() {
                num_field(ui, t("Spiel", "Clearance"), play, v, mm, &mut false);
            }
            crate::widgets::tick(ui, flip, t("Richtung umkehren", "Reverse direction"));
            spots_ui(ui, spots);
        }
        Kind::Gear { at, turn, kind, m, z, width, angle, helix, double, bore, play, .. } => {
            choice(ui, "gear", kind, &[(GearKind::Spur, t("Stirnrad", "Spur gear")), (GearKind::Inner, t("Hohlrad", "Ring gear")), (GearKind::Rack, t("Zahnstange", "Rack"))], 200.0);
            num_field(ui, t("Modul", "Module"), m, v, mm, fo);
            num_field(ui, t("Zähne", "Teeth"), z, v, "", fo);
            num_field(ui, t("Breite", "Width"), width, v, mm, fo);
            num_field(ui, match kind {
                GearKind::Spur => t("Bohrung", "Hole"),
                GearKind::Inner => t("Außen", "Outside"),
                GearKind::Rack => t("Sockel", "Base"),
            }, bore, v, mm, &mut false);
            num_field(ui, t("Schrägung", "Helix angle"), helix, v, "°", &mut false);
            if helix.get(v).is_ok_and(|h| h != 0.0) {
                crate::widgets::tick(ui, double, t("Pfeilverzahnung", "Herringbone teeth"));
            }
            num_field(ui, t("Eingriffswinkel", "Pressure angle"), angle, v, "°", &mut false);
            num_field(ui, t("Spiel", "Clearance"), play, v, mm, &mut false);
            if let (Ok(m), Ok(z), true) = (m.get(v), z.get(v), *kind != GearKind::Rack) {
                hint(ui, &t("Teilkreis {} mm. Zwei Räder greifen im Abstand der halben Summe ihrer Teilkreise.", "Pitch circle {} mm. Two gears mesh at half the sum of their pitch circles.").replace("{}", &super::num(m * z)));
            }
            seat_ui(ui, at, turn, v);
        }
        Kind::Sheet { sketch, curves, width, t: thick, r, flip, .. } => {
            let strip = !curves.is_empty() || st.sketches.get(sketch).is_some_and(|s| s.regions.is_empty());
            num_field(ui, t("Blechdicke", "Sheet thickness"), thick, v, mm, fo);
            if strip {
                num_field(ui, t("Breite", "Width"), width, v, mm, &mut false);
                num_field(ui, t("Biegeradius innen", "Inner bend radius"), r, v, mm, &mut false);
            }
            crate::widgets::tick(ui, flip, t("Material auf der anderen Seite", "Material on the other side"));
        }
        Kind::Flange { len, angle, r, gap, seat, relief, .. } => {
            num_field(ui, t("Länge", "Length"), len, v, mm, fo);
            num_field(ui, t("Biegewinkel", "Bend angle"), angle, v, "°", &mut false);
            num_field(ui, t("Biegeradius innen", "Inner bend radius"), r, v, mm, &mut false);
            choice(ui, "seat", seat, &[(metal::Seat::Inside, t("Lasche innerhalb der Kante", "Flange inside the edge")), (metal::Seat::Outside, t("Lasche außen an der Kante", "Flange outside the edge")), (metal::Seat::Bend, t("Biegung beginnt an der Kante", "Bend starts at the edge"))], 230.0);
            num_field(ui, t("Abstand am Anfang", "Gap at the start"), &mut gap[0], v, mm, &mut false);
            num_field(ui, t("Abstand am Ende", "Gap at the end"), &mut gap[1], v, mm, &mut false);
            num_field(ui, t("Freischnitt", "Relief cut"), relief, v, mm, &mut false);
        }
        Kind::Fold { angle, r, k, flip, .. } => {
            num_field(ui, t("Biegewinkel", "Bend angle"), angle, v, "°", fo);
            num_field(ui, t("Biegeradius innen", "Inner bend radius"), r, v, mm, &mut false);
            num_field(ui, t("K-Faktor", "K-factor"), k, v, "", &mut false);
            crate::widgets::tick(ui, flip, t("Andere Seite biegen", "Bend the other side"));
            hint(ui, t("Ein negativer Winkel biegt nach unten.", "A negative angle bends downward."));
        }
        Kind::Unfold { k, keep, .. } => {
            num_field(ui, t("K-Faktor", "K-factor"), k, v, "", fo);
            crate::widgets::tick(ui, keep, t("Gebogenes Teil behalten", "Keep the bent part"));
            hint(ui, t("Der K-Faktor sagt, wo im Blech die Länge beim Biegen gleich bleibt: 0,33 bei engen, 0,5 bei weiten Radien.", "The K-factor tells where in the sheet the length stays the same when bending: 0.33 for tight, 0.5 for wide radii."));
        }
        Kind::Frame { profile, size, own, turn, corner, drop, edges, .. } => {
            let mut mine = own.is_some();
            let list: Vec<_> = frame::Profile::ALL.iter().map(|p| (Some(p.0), loc(if de() { p.1 } else { p.2 }))).chain([(None, t("Eigener Querschnitt", "Custom section"))]).collect();
            let mut p = (!mine).then_some(*profile);
            if choice(ui, "profile", &mut p, &list, 230.0) {
                mine = p.is_none();
                if let Some(p) = p {
                    if let Some(x) = frame::PRESETS.iter().find(|x| x.1 == p).filter(|_| p != *profile) {
                        *size = x.2.map(Num::from);
                    }
                    *profile = p;
                }
                *own = mine.then_some(0);
                f.part = if mine { Part::Axis } else { Part::Main };
            }
            if !mine {
                let same = |x: &[f64; 4]| size.iter().zip(x).zip(profile.sizes()).all(|((a, b), need)| !need || a.get(v).is_ok_and(|a| (a - b).abs() < 1e-9));
                let mut i = frame::PRESETS.iter().position(|x| x.1 == *profile && same(&x.2)).unwrap_or(usize::MAX);
                let names: Vec<(usize, String)> = frame::PRESETS.iter().enumerate().filter(|x| x.1.1 == *profile).map(|(i, x)| (i, size_text(x.0))).collect();
                let mut opts: Vec<(usize, &str)> = names.iter().map(|x| (x.0, x.1.as_str())).collect();
                if i == usize::MAX {
                    opts.push((i, t("Eigene Größe", "Custom size")));
                }
                if choice(ui, "profile-size", &mut i, &opts, 230.0) {
                    if let Some(x) = frame::PRESETS.get(i) {
                        *size = x.2.map(Num::from);
                    }
                }
                let need = profile.sizes();
                let names = [if need[1] { t("Breite", "Width") } else { t("Durchmesser", "Diameter") }, t("Höhe", "Height"), if *profile == frame::Profile::Slot { t("Nutbreite", "Slot width") } else { t("Wandstärke", "Wall thickness") }, t("Flanschdicke", "Flange thickness")];
                for ((s, n), _) in size.iter_mut().zip(names).zip(need).filter(|x| x.1) {
                    num_field(ui, n, s, v, mm, fo);
                }
            }
            num_field(ui, t("Drehung", "Rotation"), turn, v, "°", &mut false);
            ui.horizontal(|ui| {
                ui.selectable_value(corner, frame::Corner::Miter, t("Gehrung", "Miter"));
                ui.selectable_value(corner, frame::Corner::Butt, t("Stumpf gestoßen", "Butt joint"));
            });
            if !edges.is_empty() {
                crate::widgets::tick(ui, drop, t("Körper der Kanten entfernen", "Remove the body of the edges"));
            }
        }
        Kind::Route { sketch, d, wall, r, soft, sag, .. } => {
            let mut free = sketch.is_none();
            ui.horizontal(|ui| {
                ui.selectable_value(&mut free, false, t("Entlang einer Skizze", "Along a sketch"));
                ui.selectable_value(&mut free, true, t("Durch Punkte", "Through points"));
            });
            if free != sketch.is_none() {
                *sketch = (!free).then(|| st.sketches.keys().last().copied().unwrap_or(0));
            }
            num_field(ui, t("Außendurchmesser", "Outer diameter"), d, v, mm, fo);
            num_field(ui, t("Wandstärke", "Wall thickness"), wall, v, mm, &mut false);
            hint(ui, t("Wandstärke 0 ergibt ein volles Kabel.", "Wall thickness 0 makes a solid cable."));
            if free {
                ui.horizontal(|ui| {
                    ui.selectable_value(soft, false, t("Gerade mit Bögen", "Straight with bends"));
                    ui.selectable_value(soft, true, t("Weich wie ein Kabel", "Soft like a cable"));
                });
            }
            if free && *soft {
                num_field(ui, t("Durchhang", "Sag"), sag, v, mm, &mut false);
            } else {
                num_field(ui, t("Biegeradius", "Bend radius"), r, v, mm, &mut false);
            }
        }
        Kind::Weld { a, dash, .. } => {
            num_field(ui, t("Nahtdicke a", "Throat thickness a"), a, v, mm, fo);
            let mut on = dash.is_some();
            if crate::widgets::tick(ui, &mut on, t("Unterbrochene Naht", "Interrupted seam")).changed() {
                *dash = on.then(|| [Num::from("30"), Num::from("30")]);
            }
            if let Some([l, g]) = dash {
                num_field(ui, t("Nahtlänge", "Seam length"), l, v, mm, &mut false);
                num_field(ui, t("Lücke", "Gap"), g, v, mm, &mut false);
            }
            if let Some((_, len, n)) = st_weld {
                hint(ui, &t("Nähte: {}, zusammen {} mm", "Seams: {}, {} mm in total").replacen("{}", &n.to_string(), 1).replacen("{}", &super::num(len), 1));
            }
        }
        Kind::Pulley { at, turn, belt, z, width, flange, bore, play, .. } => {
            choice(ui, "belt", belt, &Belt::ALL.map(|b| (b, b.name())), 200.0);
            num_field(ui, t("Zähne", "Teeth"), z, v, "", fo);
            num_field(ui, t("Breite", "Width"), width, v, mm, fo);
            num_field(ui, t("Bordscheibe", "Flange"), flange, v, mm, &mut false);
            num_field(ui, t("Bohrung", "Hole"), bore, v, mm, &mut false);
            num_field(ui, t("Spiel", "Clearance"), play, v, mm, &mut false);
            if let Ok(z) = z.get(v) {
                hint(ui, &format!("{} {} mm", t("Außendurchmesser", "Outer diameter"), super::num(belt.outer(z.max(0.0) as usize))));
            }
            seat_ui(ui, at, turn, v);
        }
        Kind::Splined { at, turn, n, inner, outer, b, len, play, op, .. } => {
            ui.menu_button(t("Größe", "Size"), |ui| {
                for s in SPLINES {
                    if ui.button(s.0).clicked() {
                        (*n, *inner, *outer, *b) = ((s.1 as f64).into(), s.2.into(), s.3.into(), s.4.into());
                    }
                }
            });
            num_field(ui, t("Keile", "Splines"), n, v, "", fo);
            num_field(ui, t("Innen", "Inside"), inner, v, mm, fo);
            num_field(ui, t("Außen", "Outside"), outer, v, mm, fo);
            num_field(ui, t("Keilbreite", "Spline width"), b, v, mm, fo);
            num_field(ui, t("Länge", "Length"), len, v, mm, &mut false);
            if *op == Op::Cut {
                num_field(ui, t("Spiel", "Clearance"), play, v, mm, &mut false);
            }
            seat_ui(ui, at, turn, v);
        }
        k @ Kind::Brick { .. } => {
            crate::ext::brick_ui(ui, k, v, fo);
            if let Kind::Brick { at, turn, .. } = k {
                seat_ui(ui, at, turn, v);
            }
        }
        Kind::MeshFix { crumbs, tol, smooth, .. } => {
            num_field(ui, t("Krümel bis", "Crumbs up to"), crumbs, v, "mm³", fo);
            num_field(ui, t("Abweichung", "Deviation"), tol, v, mm, &mut false);
            num_field(ui, t("Glätten bis", "Smooth up to"), smooth, v, mm, &mut false);
            hint(ui, t("Die Abweichung verringert die Dreiecke. Glätten erkennt Ebenen, Zylinder und Kugeln. 0 schaltet aus.", "Deviation reduces the triangles. Smoothing recognizes planes, cylinders and spheres. 0 turns it off."));
            let n: usize = held(&f.kind, Part::Main, st).iter().filter_map(|p| if let Pick::Body(b) = p { st.body(*b).ok() } else { None }).map(|b| b.solid.tris.len()).sum();
            hint(ui, &format!("{} {n}", t("Dreiecke vorher:", "Triangles before:")));
        }
        Kind::PatternPath { n, gap, align, .. } => {
            num_field(ui, t("Anzahl", "Count"), n, v, "", fo);
            let mut on = gap.is_some();
            if crate::widgets::tick(ui, &mut on, t("Fester Abstand", "Fixed spacing")).changed() {
                *gap = on.then(|| "10".into());
            }
            if let Some(g) = gap {
                num_field(ui, t("Abstand", "Offset"), g, v, mm, &mut false);
            }
            crate::widgets::tick(ui, align, t("Mit dem Weg drehen", "Turn with the path"));
        }
        Kind::PatternPoints { .. } => hint(ui, t("Der Punkt, der dem Original am nächsten liegt, gehört ihm.", "The point closest to the original belongs to it.")),
        Kind::Grid { cell, size, wall, border, whole, depth, flip, .. } => {
            choice(ui, "cell", cell, &[(Cell::Hex, t("Waben", "Honeycomb")), (Cell::Square, t("Quadrate", "Squares")), (Cell::Round, t("Kreise", "Circles")), (Cell::Triangle, t("Dreiecke", "Triangles"))], 200.0);
            num_field(ui, t("Öffnung", "Opening"), size, v, mm, fo);
            num_field(ui, t("Steg", "Web"), wall, v, mm, fo);
            num_field(ui, t("Rand", "Rim"), border, v, mm, &mut false);
            crate::widgets::tick(ui, whole, t("Nur ganze Öffnungen", "Whole openings only"));
            let mut through = depth.is_none();
            if crate::widgets::tick(ui, &mut through, t("Durch alles", "Through all")).changed() {
                *depth = (!through).then(|| "2".into());
            }
            if let Some(x) = depth {
                num_field(ui, t("Tiefe", "Depth"), x, v, mm, &mut false);
            }
            crate::widgets::tick(ui, flip, t("Richtung umkehren", "Reverse direction"));
        }
        Kind::Struts { d, mesh, keep, .. } => {
            num_field(ui, t("Durchmesser", "Diameter"), d, v, mm, fo);
            crate::widgets::tick(ui, mesh, t("Alle Kanten des Netzes", "All edges of the mesh")).on_hover_text(t("Für runde und freie Formen ohne scharfe Kanten. Je einfacher das Netz, desto klarer das Gerüst.", "For round and free shapes without sharp edges. The simpler the mesh, the clearer the frame."));
            crate::widgets::tick(ui, keep, t("Ausgangskörper behalten", "Keep original bodies"));
        }
        Kind::Cells { bodies, at, join, keep } => {
            crate::widgets::tick(ui, join, t("Zu einem Körper verbinden", "Join into one body"));
            crate::widgets::tick(ui, keep, t("Ausgangskörper behalten", "Keep original bodies"));
            if ui.button(t("Zellen einzeln wählen", "Choose individual cells")).clicked() {
                let l: Vec<_> = st.bodies.iter().filter(|b| bodies.is_empty() || bodies.contains(&b.id)).map(|b| b.solid.clone()).collect();
                f.cells = pixelflop_cad::joints::cells(&l).unwrap_or_default().iter().filter_map(|s| Some((pixelflop_cad::joints::within(s)?, s.mass().volume))).take(60).collect();
            }
            for (i, (p, vol)) in f.cells.iter().enumerate() {
                let mut on = at.is_empty() || at.contains(p);
                if crate::widgets::tick(ui, &mut on, format!("{} {}: {} cm³", t("Zelle", "Cell"), i + 1, super::num(vol / 1000.0))).changed() {
                    if at.is_empty() {
                        *at = f.cells.iter().map(|c| c.0).collect();
                    }
                    at.retain(|x| x != p);
                    if on {
                        at.push(*p);
                    }
                }
            }
        }
        Kind::Point { def } => {
            let mut n = match def {
                PointDef::On(_) => 0,
                PointDef::At(_) => 1,
                PointDef::Meet(..) => 2,
            };
            if choice(ui, "point", &mut n, &[(0, t("An einer Ecke oder Kante", "At a corner or edge")), (1, t("Freie Lage", "Free position")), (2, t("Achse trifft Ebene", "Axis meets plane"))], 200.0) {
                (*def, f.part) = match n {
                    0 => (PointDef::On(PointRef::Origin), Part::Point),
                    1 => (PointDef::At(["0".into(), "0".into(), "0".into()]), Part::Main),
                    _ => (PointDef::Meet(AxisRef::Z, PlaneRef::Xy), Part::Axis),
                };
            }
            if let PointDef::At(p) = def {
                for (i, n) in ["X", "Y", "Z"].iter().enumerate() {
                    num_field(ui, n, &mut p[i], v, mm, fo);
                }
            }
        }
        Kind::Plane { def: PlaneDef::Tangent(_, w) } => _ = num_field(ui, t("Winkel", "Angle"), w, v, "°", fo),
        Kind::Plane { def: PlaneDef::Path { at, .. } } => _ = num_field(ui, t("Stelle", "Position"), at, v, "%", fo),
        Kind::Chamfer { a, b, .. } => {
            num_field(ui, t("Breite", "Width"), a, v, mm, fo);
            let mut two = b.is_some();
            if crate::widgets::tick(ui, &mut two, t("Zwei Breiten", "Two widths")).changed() {
                *b = two.then(|| a.clone());
            }
            if let Some(b) = b {
                num_field(ui, t("Zweite Breite", "Second width"), b, v, mm, &mut false);
            }
        }
        Kind::SkinPull { a, b, taper, .. } => {
            num_field(ui, t("Länge", "Distance"), a, v, mm, fo);
            num_field(ui, t("Seite 2", "Side 2"), b, v, mm, &mut false);
            num_field(ui, t("Schräge", "Taper"), taper, v, "°", &mut false);
        }
        Kind::SkinTurn { angle, .. } => _ = num_field(ui, t("Winkel", "Angle"), angle, v, "°", fo),
        Kind::SkinSweep { twist, .. } => _ = num_field(ui, t("Verdrehung", "Twist"), twist, v, "°", fo),
        Kind::SkinLoft { smooth, .. } => _ = crate::widgets::tick(ui, smooth, t("Weich geschwungen", "Smooth curves")),
        Kind::SkinFill { rise, .. } => _ = num_field(ui, t("Wölbung", "Bulge"), rise, v, mm, fo),
        Kind::SkinCopy { d, .. } => _ = num_field(ui, t("Abstand", "Offset"), d, v, mm, fo),
        Kind::Stitch { tol, .. } => {
            num_field(ui, t("Größte Lücke", "Largest gap"), tol, v, mm, fo);
            hint(ui, t("Schließen die Flächen rundum, entsteht ein Körper.", "If the surfaces close all round, they become a body."));
        }
        Kind::Extend { d, .. } => _ = num_field(ui, t("Länge", "Distance"), d, v, mm, fo),
        Kind::Thicken { a, b, .. } => {
            num_field(ui, t("Vorderseite", "Front side"), a, v, mm, fo);
            num_field(ui, t("Rückseite", "Back side"), b, v, mm, &mut false);
        }
        Kind::Trim { tool, keep, drop, .. } => {
            let mut body = tool.is_some();
            if choice(ui, "trim-by", &mut body, &[(false, t("An einer Ebene", "At a plane")), (true, t("An einer Fläche oder einem Körper", "At a surface or body"))], 230.0) {
                *tool = body.then_some(BodyId(u32::MAX, 0));
                f.part = if body { Part::Into } else { Part::Plane };
            }
            ui.horizontal_wrapped(|ui| {
                for (x, n, i) in [(Keep::Front, t("Vorn behalten", "Keep front"), Icon::SkinTrim), (Keep::Back, t("Hinten behalten", "Keep back"), Icon::CadMirror), (Keep::Both, t("Beide", "Both"), Icon::CadSplit)] {
                    if crate::cad::panels::toggle(ui, i, n, *keep == x) {
                        *keep = x;
                    }
                }
            });
            if body {
                crate::widgets::tick(ui, drop, t("Schneidkörper danach entfernen", "Remove the cutting body afterwards"));
            }
        }
        Kind::Shell { t: w, .. } => {
            num_field(ui, t("Wandstärke", "Wall thickness"), w, v, mm, fo);
            hint(ui, t("Ohne offene Fläche entsteht ein geschlossener Hohlraum.", "Without an open face the cavity stays closed."));
        }
        Kind::Draft { angle, .. } => _ = num_field(ui, t("Winkel", "Angle"), angle, v, "°", fo),
        Kind::PushPull { d, .. } => _ = num_field(ui, t("Abstand", "Offset"), d, v, mm, fo),
        Kind::Combine { op, keep, .. } => {
            ui.horizontal_wrapped(|ui| {
                for (o, n, i) in &ops()[1..] {
                    if crate::cad::panels::toggle(ui, *i, n, op == o) {
                        *op = *o;
                    }
                }
            });
            crate::widgets::tick(ui, keep, t("Werkzeugkörper behalten", "Keep tool bodies"));
        }
        Kind::Move { shift, angle, spin, copy, .. } => {
            for (i, n) in ["X", "Y", "Z"].iter().enumerate() {
                num_field(ui, n, &mut shift[i], v, mm, fo);
            }
            section(ui, t("Um die eigene Mitte drehen", "Rotate about its center"));
            for (i, n) in [t("Um X", "About X"), t("Um Y", "About Y"), t("Um Z", "About Z")].iter().enumerate() {
                num_field(ui, n, &mut spin[i], v, "°", &mut false);
            }
            hint(ui, t("Pfeile verschieben, Ringe drehen. Bei jedem Vielfachen von 15° rastet die Drehung ein.", "Arrows move, rings rotate. The rotation snaps at every multiple of 15°."));
            section(ui, t("Um die Drehachse drehen", "Rotate about the axis"));
            num_field(ui, t("Drehwinkel", "Rotation angle"), angle, v, "°", &mut false);
            crate::widgets::tick(ui, copy, t("Kopie erstellen", "Create a copy"));
        }
        Kind::Warp { how, v: amount, turn, from, to, slim, .. } => {
            let old = *how;
            choice(ui, "warp", how, &[(Warp::Bend, t("Biegen", "Bend")), (Warp::Twist, t("Verdrehen", "Twist")), (Warp::Taper, t("Verjüngen", "Taper")), (Warp::Stretch, t("Strecken", "Stretch"))], 200.0);
            if *how != old {
                *amount = Num::from(match how {
                    Warp::Bend => 45.0,
                    Warp::Twist => 90.0,
                    Warp::Taper => 50.0,
                    Warp::Stretch => 10.0,
                });
            }
            match how {
                Warp::Bend => {
                    num_field(ui, t("Winkel", "Angle"), amount, v, "°", fo);
                    num_field(ui, t("Seite", "Side"), turn, v, "°", &mut false);
                }
                Warp::Twist => _ = num_field(ui, t("Winkel", "Angle"), amount, v, "°", fo),
                Warp::Taper => _ = num_field(ui, t("Größe am Ende", "Size at the end"), amount, v, "%", fo),
                Warp::Stretch => {
                    num_field(ui, t("Verlängern um", "Lengthen by"), amount, v, mm, fo);
                    crate::widgets::tick(ui, slim, t("In der Mitte schlanker", "Slimmer in the middle"));
                }
            }
            section(ui, t("Bereich", "Range"));
            num_field(ui, t("Von", "From"), from, v, "%", &mut false);
            num_field(ui, t("Bis", "To"), to, v, "%", &mut false);
            hint(ui, t("Gemessen entlang der Richtung. Außerhalb des Bereichs bleibt der Körper, wie er ist.", "Measured along the direction. Outside this range the body stays as it is."));
        }
        Kind::Scale { k, .. } => {
            let mut same = k[0] == k[1] && k[1] == k[2];
            let id = ui.scope_id().with("same");
            same &= ui.data(|d| d.get_temp(id)).unwrap_or(true);
            if crate::widgets::tick(ui, &mut same, t("Gleichmäßig", "Uniform")).changed() {
                ui.data_mut(|d| d.insert_temp(id, same));
                if same {
                    (k[1], k[2]) = (k[0].clone(), k[0].clone());
                }
            }
            if same {
                if num_field(ui, t("Faktor", "Factor"), &mut k[0], v, "×", fo) {
                    (k[1], k[2]) = (k[0].clone(), k[0].clone());
                }
            } else {
                for (i, n) in ["X", "Y", "Z"].iter().enumerate() {
                    num_field(ui, n, &mut k[i], v, "×", fo);
                }
            }
        }
        Kind::Mirror { join, .. } => _ = crate::widgets::tick(ui, join, t("Mit dem Original verbinden", "Join with the original")),
        Kind::PatternRect { n, gap, b, .. } => {
            num_field(ui, t("Anzahl", "Count"), n, v, "", fo);
            num_field(ui, t("Abstand", "Offset"), gap, v, mm, fo);
            let mut two = b.is_some();
            if crate::widgets::tick(ui, &mut two, t("Zweite Richtung", "Second direction")).changed() {
                *b = two.then(|| (AxisRef::Y, "2".into(), gap.clone()));
            }
            if let Some((_, n, gap)) = b {
                num_field(ui, t("Anzahl", "Count"), n, v, "", &mut false);
                num_field(ui, t("Abstand", "Offset"), gap, v, mm, &mut false);
            }
        }
        Kind::PatternCirc { n, angle, .. } => {
            num_field(ui, t("Anzahl", "Count"), n, v, "", fo);
            num_field(ui, t("Gesamtwinkel", "Total angle"), angle, v, "°", fo);
        }
        Kind::Plane { def: PlaneDef::Offset(_, d) } => _ = num_field(ui, t("Abstand", "Offset"), d, v, mm, fo),
        Kind::Plane { def: PlaneDef::Angle(_, _, d) } => _ = num_field(ui, t("Winkel", "Angle"), d, v, "°", fo),
        Kind::Relief { width, base, height, invert, .. } => {
            num_field(ui, t("Breite", "Width"), width, v, mm, fo);
            num_field(ui, t("Sockel", "Base"), base, v, mm, fo);
            num_field(ui, t("Höhe", "Height"), height, v, mm, fo);
            crate::widgets::tick(ui, invert, t("Dunkel wird hoch", "Dark becomes high"));
        }
        Kind::Canvas { at, width, opacity, .. } => {
            num_field(ui, t("Breite", "Width"), width, v, mm, fo);
            num_field(ui, "X", &mut at[0], v, mm, &mut false);
            num_field(ui, "Y", &mut at[1], v, mm, &mut false);
            let mut o = *opacity as f32 / 2.55;
            crate::widgets::slider(ui, t("Deckkraft", "Opacity"), &mut o, 5.0..=100.0, "%");
            *opacity = (o * 2.55).round() as u8;
        }
        _ => {}
    }
}
/// Lage und Drehung auf der gewählten Ebene.
fn seat_ui(ui: &mut Ui, at: &mut [Num; 3], turn: &mut Num, v: &Vars) {
    ui.add_space(4.0);
    for (i, n) in ["X", "Y", t("Abstand", "Offset")].iter().enumerate() {
        num_field(ui, n, &mut at[i], v, "mm", &mut false);
    }
    num_field(ui, t("Drehung", "Rotation"), turn, v, "°", &mut false);
}
/// Gewindereihen nach Norm. Mit Durchmesser nur, was darauf passt. Ergibt Nennmaß und Steigung.
fn threads_ui(ui: &mut Ui, dia: Option<f64>) -> Option<(f64, f64)> {
    let mut got = None;
    ui.menu_button(t("Gewindereihe", "Thread series"), |ui| {
        let mut none = true;
        for (name, list) in &THREADS {
            let list: Vec<_> = list.iter().filter(|x| dia.is_none_or(|d| (x.1 - d).abs() < 0.03 * d + 0.05)).collect();
            if list.is_empty() {
                continue;
            }
            none = false;
            ui.menu_button(series_name(name), |ui| {
                ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                    for (n, d, p) in list {
                        if ui.button(format!("{n}  ·  {} × {} mm", super::num(*d), super::num(*p))).clicked() {
                            got = Some((*d, *p));
                            ui.close();
                        }
                    }
                });
            });
        }
        if none {
            ui.label(t("Zu diesem Durchmesser gibt es kein Normgewinde.", "There is no standard thread for this diameter."));
        }
    });
    got
}
fn series_name(s: &str) -> &'static str {
    match s {
        "M" => t("Metrisch, Regelgewinde", "Metric coarse"),
        "MF" => t("Metrisch, Feingewinde", "Metric fine"),
        "UNC" => t("Zoll, grob (UNC)", "Inch coarse (UNC)"),
        "UNF" => t("Zoll, fein (UNF)", "Inch fine (UNF)"),
        _ => t("Rohrgewinde (G)", "Pipe thread (G)"),
    }
}
fn wires() -> [(Wire, &'static str); 3] {
    [(Wire::Round, t("Rund", "Round")), (Wire::Square, t("Quadratisch", "Square")), (Wire::Triangle, t("Dreieckig", "Triangular"))]
}
/// Platzhalter für die Fläche, wenn eine Richtung zählt. Ohne NaN, sonst gälte der Schritt in jedem Bild als geändert.
fn lying(body: BodyId) -> FaceRef {
    FaceRef { body, name: None, at: [0.0; 3] }
}
/// Vorgabe für eine dünne Wand.
fn wall() -> Thin {
    Thin { t: "2".into(), side: 0, curves: vec![] }
}
pub fn stock_name(s: Stock) -> &'static str {
    match s {
        Stock::Socket => t("Zylinderkopfschraube", "Socket head screw"),
        Stock::Flat => t("Senkkopfschraube", "Countersunk screw"),
        Stock::Hex => t("Sechskantschraube", "Hex head screw"),
        Stock::Nut => t("Mutter", "Nut"),
        Stock::Washer => t("Unterlegscheibe", "Washer"),
        Stock::Insert => t("Einpressmutter", "Heat-set insert"),
        Stock::Bearing => t("Kugellager", "Ball bearing"),
    }
}
/// Auf welcher Seite der Linie das Material liegt.
fn side_ui(ui: &mut Ui, side: &mut i8) {
    ui.horizontal(|ui| {
        for (v, n) in [(-1, t("Links", "Left")), (0, t("Mittig", "Centered")), (1, t("Rechts", "Right"))] {
            ui.selectable_value(side, v, n);
        }
    });
}
/// Gewählte Stellen einer Fläche mit ihren Koordinaten.
fn spots_ui(ui: &mut Ui, spots: &mut Spots) {
    if let Spots::On { at, .. } = spots {
        let mut gone = None;
        for (i, p) in at.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{}", i + 1)).color(tk().muted));
                for q in p.iter_mut() {
                    ui.add(TextEdit::singleline(&mut q.0).desired_width(70.0));
                }
                if icon_button(ui, Icon::Close, 20.0, false, t("Entfernen", "Remove")).clicked() {
                    gone = Some(i);
                }
            });
        }
        if let Some(i) = gone {
            at.remove(i);
        }
    }
}

impl App {
    /// Schlägt Lagen für den Druck vor, die beste zuerst.
    fn poses_ui(&self, ui: &mut Ui, f: &mut Form, base: &State) {
        let Kind::LayFlat { face, down } = &mut f.kind else { return };
        let limits = self.set.print3d;
        ui.add_space(4.0);
        if crate::cad::panels::toggle(ui, Icon::CadOrient, t("Lage vorschlagen", "Suggest orientation"), false) {
            if let Some(b) = base.body(face.body).ok().or(base.bodies.first()) {
                f.poses = pixelflop_cad::parts::poses(&b.solid, limits.angle, limits.room);
                f.poses.truncate(5);
                if let Some(p) = f.poses.first() {
                    (*face, *down) = (lying(b.id), Some(p.down));
                }
            }
        }
        for (i, p) in f.poses.iter().enumerate() {
            let on = down.is_some_and(|d| dist(d, p.down) < 1e-9);
            let n = |v: f64| super::num((v * 10.0).round() / 10.0);
            let mut s = if p.overhang < 1.0 { t("Ohne Stützen", "No supports").to_string() } else { format!("{} {} mm²", t("Stützen:", "Supports:"), n(p.overhang)) };
            s += &format!("\n{} {} mm², {} {} mm", t("Auflage", "Contact"), n(p.bed), t("Höhe", "Height"), n(p.height));
            if !p.fits {
                s += &format!("\n{}", t("Zu groß für den Bauraum", "Too large for the build volume"));
            }
            let title = if i == 0 { t("Empfohlen", "Recommended").to_string() } else { format!("{} {}", t("Lage", "Orientation"), i + 1) };
            let x = ui.add(Button::selectable(on, RichText::new(format!("{title}: {s}")).size(12.0)).wrap().min_size(vec2(ui.available_width(), 0.0)));
            if x.clicked() {
                *face = lying(if base.body(face.body).is_ok() { face.body } else { base.bodies.first().map_or(face.body, |b| b.id) });
                *down = Some(p.down);
            }
        }
    }
    /// Beginnt das Auflegen gleich mit der besten Lage.
    pub fn cad_orient(&mut self) {
        let limits = self.set.print3d;
        let Some(d) = self.mm() else { return };
        let st = d.design.state();
        let id = d.picked_bodies().first().copied().or_else(|| st.bodies.iter().find(|b| !d.hidden(b.id)).map(|b| b.id));
        let Some(b) = id.and_then(|i| st.body(i).ok()) else {
            self.toast(t("Es gibt noch keinen Körper.", "There is no body yet."));
            return;
        };
        let mut poses = pixelflop_cad::parts::poses(&b.solid, limits.angle, limits.room);
        poses.truncate(5);
        d.sel.clear();
        self.form_new(CadCmd::LayFlat);
        if let Some(super::CadDoc { mode: super::Mode::Form(f), .. }) = self.mm() {
            f.kind = Kind::LayFlat { face: lying(b.id), down: poses.first().map(|p| p.down) };
            (f.poses, f.stale) = (poses, true);
        }
    }
    /// Teilt zu große Körper mit Passstiften, bis jedes Stück in den Bauraum passt.
    pub fn cad_split_fit(&mut self) {
        let room = self.set.print3d.room;
        let Some(d) = self.mm() else { return };
        let picked = d.picked_bodies();
        let st = d.design.state();
        let todo: Vec<(BodyId, Vec<pixelflop_cad::math::Frame>)> = st.bodies.iter().filter(|b| if picked.is_empty() { !d.hidden(b.id) } else { picked.contains(&b.id) }).map(|b| (b.id, pixelflop_cad::parts::cuts(&b.solid.bounds(), room))).filter(|x| !x.1.is_empty()).collect();
        if todo.is_empty() {
            self.toast(if st.bodies.is_empty() { t("Es gibt noch keinen Körper.", "There is no body yet.") } else { t("Alles passt schon in den Bauraum.", "Everything already fits the build volume.") });
            return;
        }
        let old = d.design.model.clone();
        // Alle Schnitte zusammen zählen im Verlauf als einer.
        let add = |d: &mut super::CadDoc, k: Kind| {
            let was = d.design.model.clone();
            let id = d.design.model.push(k);
            d.design.update();
            let e = d.design.error(id).cloned();
            if e.is_some() {
                d.design.model = was;
                d.design.update();
            }
            e.map_or(Ok(()), Err)
        };
        let mut fail = None;
        for (id, cuts) in todo {
            let mut mine = vec![id];
            for f in cuts {
                let st = d.design.state();
                // Nur die Stücke, durch die der Schnitt wirklich läuft.
                let k = (0..3).max_by(|a, b| f.n()[*a].abs().total_cmp(&f.n()[*b].abs())).unwrap_or(0);
                let hit: Vec<BodyId> = mine.iter().copied().filter(|b| st.body(*b).is_ok_and(|b| b.solid.bounds().min[k] < f.o[k] - 1e-6 && b.solid.bounds().max[k] > f.o[k] + 1e-6)).collect();
                if hit.is_empty() {
                    continue;
                }
                let split = |bodies: Vec<BodyId>, pins| Kind::Split { bodies, by: PlaneRef::Free(f), pins };
                // Wo kein Stift Platz hat, bleibt es beim glatten Schnitt.
                let r = add(d, split(hit.clone(), Some(Pins::default()))).or_else(|_| add(d, split(hit, None)));
                match r {
                    Ok(()) => {
                        let new = d.design.state();
                        mine.retain(|b| new.body(*b).is_ok());
                        mine.extend(new.bodies.iter().map(|b| b.id).filter(|b| st.body(*b).is_err()));
                    }
                    Err(e) => fail = Some(e),
                }
            }
        }
        d.design.record(CadCmd::SplitFit.name(), old);
        d.touch();
        let n = d.design.state().bodies.len();
        match fail {
            Some(e) => self.cad_fail(&e),
            None => self.toast(t("Geteilt, jetzt {} Körper.", "Split, now {} bodies.").replace("{}", &n.to_string())),
        }
    }
}
