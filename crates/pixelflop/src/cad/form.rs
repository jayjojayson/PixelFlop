//! Arbeitsschritte einstellen: welche Auswahl ein Schritt braucht, seine Maße und die Pfeile zum Ziehen in der Ansicht.

use super::Pick;
use super::cmd::CadCmd;
use crate::app::App;
use crate::icons::Icon;
use crate::lang::{de, loc, t};
use crate::theme::{semibold, tk};
use crate::widgets::{choice, hint, icon_button, primary};
use eframe::egui::*;
use pixelflop_cad::expr::{Num, Vars, show};
use pixelflop_cad::make::{Prim, Wire};
use pixelflop_cad::math::*;
use pixelflop_cad::model::{Extent, HoleKind, Items, Kind, Model, Pins, PlaneDef, Spots, State, Thin};
use pixelflop_cad::parts::{METRIC, PinKind, Pose, Stock, metric};
use pixelflop_cad::refs::{AxisRef, BodyId, EdgeRef, FaceRef, PlaneRef};
use pixelflop_cad::region::RegionRef;
use pixelflop_cad::solid::{Op, Surf};
use pixelflop_cad::Error;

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
}
/// Auswahlzeile eines Schritts.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Main,
    To,
    Targets,
    Axis,
    Axis2,
    Plane,
    Plane2,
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
    /// Griff, der gerade gezogen wird: Nummer, Wert am Anfang und Stelle auf seiner Achse.
    pub grab: Option<(usize, f64, f64)>,
    /// Vorschläge für die Lage auf dem Druckbett.
    pub poses: Vec<Pose>,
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
        Kind::Primitive { .. } | Kind::Coil { .. } | Kind::Relief { .. } | Kind::Canvas { .. } => vec![(Part::Plane, t("Ebene oder Fläche", "Plane or face"), Want::Plane)],
        Kind::Hole { .. } => vec![(Part::Main, t("Stellen", "Positions"), Want::Spot)],
        Kind::Part { .. } => vec![(Part::Main, t("Stellen", "Positions"), Want::Spot), (Part::Targets, t("Betroffene Körper", "Affected bodies"), Want::Body)],
        Kind::Rib { .. } => vec![(Part::Main, t("Linien", "Lines"), Want::Path), (Part::Targets, t("Betroffene Körper", "Affected bodies"), Want::Body)],
        Kind::Thread { .. } => vec![(Part::Main, t("Runde Fläche", "Round face"), Want::Round)],
        Kind::Fillet { .. } | Kind::Chamfer { .. } => vec![(Part::Main, t("Kanten", "Edges"), Want::Edge)],
        Kind::Shell { .. } => vec![(Part::Main, t("Offene Flächen", "Open faces"), Want::Face)],
        Kind::Draft { .. } => vec![(Part::Main, t("Flächen", "Faces"), Want::Flat), (Part::Plane, t("Feste Ebene", "Fixed plane"), Want::Plane)],
        Kind::PushPull { .. } => vec![(Part::Main, t("Flächen", "Faces"), Want::Face)],
        Kind::Combine { .. } => vec![(Part::Main, t("Zielkörper", "Target body"), Want::Body), (Part::Targets, t("Werkzeugkörper", "Tool bodies"), Want::Body)],
        Kind::Split { .. } => vec![(Part::Main, bodies, Want::Body), (Part::Plane, t("Trennebene", "Cutting plane"), Want::Plane)],
        Kind::Move { .. } => vec![(Part::Main, bodies, Want::Body), (Part::Axis, t("Drehachse", "Rotation axis"), Want::Axis)],
        Kind::LayFlat { .. } => vec![(Part::Main, t("Fläche nach unten", "Face to put down"), Want::Flat)],
        Kind::Scale { .. } | Kind::Remove { .. } => vec![(Part::Main, bodies, Want::Body)],
        Kind::Mirror { .. } => vec![(Part::Main, t("Körper oder Schritte", "Bodies or steps"), Want::Item), (Part::Plane, t("Spiegelebene", "Mirror plane"), Want::Plane)],
        Kind::PatternRect { b, .. } => {
            let mut v = vec![(Part::Main, t("Körper oder Schritte", "Bodies or steps"), Want::Item), (Part::Axis, t("Richtung", "Direction"), Want::Axis)];
            if b.is_some() {
                v.push((Part::Axis2, t("Zweite Richtung", "Second direction"), Want::Axis));
            }
            v
        }
        Kind::PatternCirc { .. } => vec![(Part::Main, t("Körper oder Schritte", "Bodies or steps"), Want::Item), (Part::Axis, t("Achse", "Axis"), Want::Axis)],
        Kind::Plane { def } => match def {
            PlaneDef::Offset(..) => vec![(Part::Plane, t("Ebene oder Fläche", "Plane or face"), Want::Plane)],
            PlaneDef::Angle(..) => vec![(Part::Plane, t("Ebene oder Fläche", "Plane or face"), Want::Plane), (Part::Axis, t("Achse oder Kante", "Axis or edge"), Want::Axis)],
            PlaneDef::Middle(..) => vec![(Part::Plane, t("Erste Ebene", "First plane"), Want::Plane), (Part::Plane2, t("Zweite Ebene", "Second plane"), Want::Plane)],
            PlaneDef::Points(..) => vec![],
        },
        Kind::Axis { .. } => vec![(Part::Axis, t("Kante oder runde Fläche", "Edge or round face"), Want::Axis)],
        Kind::Sketch { .. } | Kind::Mesh { .. } => vec![],
    };
    if op_of(k).is_some_and(|o| *o != Op::New) {
        v.push((Part::Targets, t("Betroffene Körper", "Affected bodies"), Want::Body));
    }
    v
}
/// Verknüpfung eines Schritts, der einen neuen Körper erzeugt.
pub fn op_of(k: &Kind) -> Option<&Op> {
    match k {
        Kind::Extrude { op, .. } | Kind::Revolve { op, .. } | Kind::Sweep { op, .. } | Kind::Loft { op, .. } | Kind::Primitive { op, .. } | Kind::Coil { op, .. } => Some(op),
        _ => None,
    }
}
fn op_mut(k: &mut Kind) -> Option<&mut Op> {
    match k {
        Kind::Extrude { op, .. } | Kind::Revolve { op, .. } | Kind::Sweep { op, .. } | Kind::Loft { op, .. } | Kind::Primitive { op, .. } | Kind::Coil { op, .. } => Some(op),
        _ => None,
    }
}
fn bodies_of(k: &mut Kind, p: Part) -> Option<&mut Vec<BodyId>> {
    match (k, p) {
        (Kind::Combine { tools, .. }, Part::Targets) => Some(tools),
        (Kind::Extrude { targets, .. } | Kind::Revolve { targets, .. } | Kind::Sweep { targets, .. } | Kind::Loft { targets, .. } | Kind::Primitive { targets, .. } | Kind::Coil { targets, .. } | Kind::Rib { targets, .. } | Kind::Part { targets, .. }, Part::Targets) => Some(targets),
        (Kind::Split { bodies, .. } | Kind::Move { bodies, .. } | Kind::Scale { bodies, .. } | Kind::Remove { bodies }, Part::Main) => Some(bodies),
        (Kind::Mirror { items, .. } | Kind::PatternRect { items, .. } | Kind::PatternCirc { items, .. }, Part::Main) => Some(&mut items.bodies),
        _ => None,
    }
}
fn faces_of(k: &mut Kind) -> Option<&mut Vec<FaceRef>> {
    match k {
        Kind::Shell { open: f, .. } | Kind::Draft { faces: f, .. } | Kind::PushPull { faces: f, .. } => Some(f),
        _ => None,
    }
}
fn plane_of(k: &mut Kind, p: Part) -> Option<&mut PlaneRef> {
    match (k, p) {
        (Kind::Primitive { on, .. } | Kind::Coil { on, .. } | Kind::Relief { on, .. } | Kind::Canvas { on, .. }, Part::Plane) => Some(on),
        (Kind::Draft { plane, .. } | Kind::Mirror { plane, .. } | Kind::Split { by: plane, .. }, Part::Plane) => Some(plane),
        (Kind::Plane { def: PlaneDef::Offset(p, _) | PlaneDef::Angle(p, ..) | PlaneDef::Middle(p, _) }, Part::Plane) => Some(p),
        (Kind::Plane { def: PlaneDef::Middle(_, p) }, Part::Plane2) => Some(p),
        _ => None,
    }
}
fn axis_of(k: &mut Kind, p: Part) -> Option<&mut AxisRef> {
    match (k, p) {
        (Kind::Revolve { axis, .. } | Kind::Move { axis, .. } | Kind::PatternCirc { axis, .. } | Kind::PatternRect { a: axis, .. } | Kind::Axis { def: axis } | Kind::Plane { def: PlaneDef::Angle(_, axis, _) }, Part::Axis) => Some(axis),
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
        (Want::Spot, Pick::Sketch(_)) => p.clone(),
        (Want::Path, Pick::Region(s, _)) => Pick::Sketch(*s),
        (Want::Spot, Pick::Curve(s, _) | Pick::Region(s, _)) => Pick::Sketch(*s),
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
    let solid = |b: &BodyId| st.body(*b).ok().map(|x| x.solid.clone());
    let face = |b: &BodyId, f: u32| solid(b).and_then(|s| FaceRef::to(*b, &s, f)).map(|r| FaceRef { at, ..r });
    let is = |r: &FaceRef, b: &BodyId, f: u32| st.face(r).is_ok_and(|(i, g)| st.bodies[i].id == *b && g == f);
    match (&mut *k, part, p) {
        (Kind::Extrude { sketch, thin: Some(Thin { curves, .. }), .. } | Kind::Rib { sketch, curves, .. }, Part::Main, Pick::Curve(s, _) | Pick::Sketch(s)) => {
            if sketch != s {
                (*sketch, *curves) = (*s, vec![]);
            }
            match (p, st.sketches.get(s)) {
                // Ein Klick nimmt den ganzen Linienzug oder gibt ihn wieder frei.
                (Pick::Curve(_, c), Some(x)) if curves.contains(c) => {
                    let gone = x.sketch.chain(*c);
                    curves.retain(|i| !gone.contains(i));
                }
                (Pick::Curve(_, c), Some(x)) => curves.extend(x.sketch.chain(*c)),
                _ => curves.clear(),
            }
        }
        // Aus offenen Linien kann nur eine dünne Wand werden.
        (Kind::Extrude { sketch, thin: thin @ None, profiles, .. }, Part::Main, Pick::Sketch(s)) if st.sketches.get(s).is_some_and(|x| x.regions.is_empty() && !x.sketch.curves.is_empty()) => {
            (*sketch, *profiles, *thin) = (*s, vec![], Some(wall()));
        }
        (Kind::Extrude { sketch, profiles, .. } | Kind::Revolve { sketch, profiles, .. } | Kind::Sweep { sketch, profiles, .. }, Part::Main, Pick::Region(s, i)) => {
            let Some(pl) = st.sketches.get(s) else { return };
            let r = RegionRef::to(&pl.regions[*i]);
            if sketch != s {
                (*sketch, *profiles) = (*s, vec![r]);
            } else {
                flip(profiles, r, |x| x.find(&pl.regions) == Some(*i));
            }
        }
        (Kind::Extrude { sketch, profiles, .. } | Kind::Revolve { sketch, profiles, .. } | Kind::Sweep { sketch, profiles, .. }, Part::Main, Pick::Sketch(s)) => {
            (*sketch, *profiles) = (*s, vec![]);
        }
        (Kind::Loft { sections, .. }, Part::Main, Pick::Region(..) | Pick::Sketch(_)) => {
            let (s, r) = match p {
                Pick::Region(s, i) => (*s, st.sketches.get(s).map(|x| RegionRef::to(&x.regions[*i]))),
                Pick::Sketch(s) => (*s, None),
                _ => return,
            };
            flip(sections, (s, r), |x| x.0 == s);
        }
        (Kind::Sweep { path, curves, .. }, Part::Axis, Pick::Curve(s, _)) | (Kind::Sweep { path, curves, .. }, Part::Axis, Pick::Sketch(s)) => {
            if path != s {
                (*path, *curves) = (*s, vec![]);
            }
            if let Pick::Curve(_, c) = p {
                *curves = st.sketches.get(s).map_or(vec![], |x| x.sketch.chain(*c));
            }
        }
        (Kind::Extrude { extent: Extent::ToFace(r), .. }, Part::To, Pick::Face(b, f)) | (Kind::Thread { face: r, .. } | Kind::LayFlat { face: r, .. }, Part::Main, Pick::Face(b, f)) => {
            if let Some(n) = face(b, *f) {
                *r = n;
            }
            if let Kind::LayFlat { down, .. } = k {
                *down = None;
            }
        }
        (Kind::Hole { spots, .. } | Kind::Part { spots, .. }, Part::Main, Pick::Sketch(s)) => *spots = Spots::Sketch { sketch: *s, points: vec![] },
        (Kind::Hole { spots, .. } | Kind::Part { spots, .. }, Part::Main, Pick::Face(b, f)) => {
            let Some(r) = face(b, *f) else { return };
            let Ok(fr) = st.plane(&PlaneRef::Face(r)) else { return };
            let q = fr.to2(at).map(|v| Num::from((v * 10.0).round() / 10.0));
            match spots {
                Spots::On { plane: PlaneRef::Face(old), at } if is(old, b, *f) => at.push(q),
                _ => *spots = Spots::On { plane: PlaneRef::Face(r), at: vec![q] },
            }
        }
        (Kind::Fillet { edges, .. } | Kind::Chamfer { edges, .. }, Part::Main, Pick::Edge(b, e)) => {
            let Some(s) = solid(b) else { return };
            flip(edges, EdgeRef::to(*b, &s, &s.edges()[*e]), |x| st.edge(x).is_ok_and(|(i, g)| st.bodies[i].id == *b && g == *e));
        }
        // Eine Fläche steht für alle ihre Kanten.
        (Kind::Fillet { edges, .. } | Kind::Chamfer { edges, .. }, Part::Main, Pick::Face(b, f)) => {
            let Some(s) = solid(b) else { return };
            for (i, e) in s.edges().iter().enumerate().filter(|(_, e)| e.faces.contains(f) && !e.smooth) {
                if !edges.iter().any(|x| st.edge(x).is_ok_and(|(j, g)| st.bodies[j].id == *b && g == i)) {
                    edges.push(EdgeRef::to(*b, &s, e));
                }
            }
        }
        (Kind::Combine { target, tools, .. }, Part::Main, Pick::Body(b)) => {
            *target = *b;
            tools.retain(|x| x != b);
        }
        (Kind::Mirror { items, .. } | Kind::PatternRect { items, .. } | Kind::PatternCirc { items, .. }, Part::Main, Pick::Step(s)) => {
            items.bodies.clear();
            flip(&mut items.steps, *s, |x| x == s);
        }
        _ => {
            if let (Some(v), Pick::Face(b, f)) = (faces_of(k), p) {
                if let Some(r) = face(b, *f) {
                    flip(v, r, |x| is(x, b, *f));
                }
                if let Kind::Shell { body, open, .. } = k {
                    *body = *b;
                    open.retain(|x| st.face(x).is_ok_and(|x| st.bodies[x.0].id == *b));
                }
                return;
            }
            if let Pick::Body(b) = p {
                if let Kind::Combine { target, .. } = k {
                    if target == b {
                        return;
                    }
                }
                if let Some(v) = bodies_of(k, part) {
                    flip(v, *b, |x| x == b);
                }
                if let Kind::Mirror { items, .. } | Kind::PatternRect { items, .. } | Kind::PatternCirc { items, .. } = k {
                    items.steps.clear();
                }
            }
            if let (Pick::Plane(n), Some(r)) = (p, plane_of(k, part)) {
                *r = n.clone();
                if let (Kind::Primitive { at: a, on, .. } | Kind::Coil { at: a, on, .. }, Ok(f)) = (k, st.plane(n)) {
                    let q = f.to2(at);
                    if matches!(on, PlaneRef::Face(_)) {
                        (a[0], a[1]) = (q[0].round().into(), q[1].round().into());
                    }
                }
                return;
            }
            if let (Pick::Axis(n), Some(r)) = (p, axis_of(k, part)) {
                *r = n.clone();
            }
        }
    }
}
pub fn clear(k: &mut Kind, part: Part) {
    if let Some(v) = bodies_of(k, part) {
        v.clear();
    }
    match (&mut *k, part) {
        (Kind::Extrude { sketch, thin: Some(Thin { curves, .. }), .. } | Kind::Rib { sketch, curves, .. }, Part::Main) => (*sketch, *curves) = (0, vec![]),
        (Kind::LayFlat { face, down }, Part::Main) => (*face, *down) = (nowhere(), None),
        (Kind::Extrude { sketch, profiles, .. } | Kind::Revolve { sketch, profiles, .. } | Kind::Sweep { sketch, profiles, .. }, Part::Main) => (*sketch, *profiles) = (0, vec![]),
        (Kind::Loft { sections, .. }, Part::Main) => sections.clear(),
        (Kind::Sweep { path, curves, .. }, Part::Axis) => (*path, *curves) = (0, vec![]),
        (Kind::Hole { spots, .. } | Kind::Part { spots, .. }, Part::Main) => *spots = Spots::On { plane: PlaneRef::Xy, at: vec![] },
        (Kind::Fillet { edges, .. } | Kind::Chamfer { edges, .. }, Part::Main) => edges.clear(),
        (Kind::Mirror { items, .. } | Kind::PatternRect { items, .. } | Kind::PatternCirc { items, .. }, Part::Main) => *items = Items::default(),
        (Kind::Thread { face, .. } | Kind::Extrude { extent: Extent::ToFace(face), .. }, Part::Main | Part::To) => *face = nowhere(),
        (Kind::Combine { target, .. }, Part::Main) => *target = BodyId(u32::MAX, 0),
        _ => {}
    }
    if part == Part::Main {
        if let Some(v) = faces_of(k) {
            v.clear();
        }
    }
}
/// Was gerade gewählt ist, zum Hervorheben in der Ansicht.
pub fn held(k: &Kind, part: Part, st: &State) -> Vec<Pick> {
    let mut k = k.clone();
    let face = |r: &FaceRef| set(r).then(|| st.face(r).ok().map(|(b, f)| Pick::Face(st.bodies[b].id, f))).flatten();
    let run = |s: &u32, c: &[u32]| if c.is_empty() { st.sketches.get(s).map(|_| Pick::Sketch(*s)).into_iter().collect() } else { c.iter().map(|c| Pick::Curve(*s, *c)).collect::<Vec<_>>() };
    match (&k, part) {
        (Kind::Extrude { sketch: s, thin: Some(Thin { curves, .. }), .. } | Kind::Rib { sketch: s, curves, .. }, Part::Main) => return run(s, curves),
        (Kind::LayFlat { face, down: Some(_) }, Part::Main) => return vec![Pick::Body(face.body)],
        (Kind::Extrude { sketch, profiles, .. } | Kind::Revolve { sketch, profiles, .. } | Kind::Sweep { sketch, profiles, .. }, Part::Main) => {
            let Some(s) = st.sketches.get(sketch) else { return vec![] };
            return if profiles.is_empty() { vec![Pick::Sketch(*sketch)] } else { profiles.iter().filter_map(|p| p.find(&s.regions)).map(|i| Pick::Region(*sketch, i)).collect() };
        }
        (Kind::Loft { sections, .. }, Part::Main) => return sections.iter().map(|(s, r)| r.as_ref().and_then(|r| r.find(&st.sketches.get(s)?.regions)).map_or(Pick::Sketch(*s), |i| Pick::Region(*s, i))).collect(),
        (Kind::Sweep { path, curves, .. }, Part::Axis) => return run(path, curves),
        (Kind::Extrude { extent: Extent::ToFace(f), .. }, Part::To) | (Kind::Thread { face: f, .. } | Kind::LayFlat { face: f, .. }, Part::Main) => return face(f).into_iter().collect(),
        (Kind::Hole { spots, .. } | Kind::Part { spots, .. }, Part::Main) => {
            return match spots {
                Spots::Sketch { sketch, .. } => vec![Pick::Sketch(*sketch)],
                Spots::On { plane, at } if !at.is_empty() => vec![Pick::Plane(plane.clone()); at.len()],
                _ => vec![],
            };
        }
        (Kind::Fillet { edges, .. } | Kind::Chamfer { edges, .. }, Part::Main) => return edges.iter().filter_map(|e| st.edge(e).ok()).map(|(b, e)| Pick::Edge(st.bodies[b].id, e)).collect(),
        (Kind::Combine { target, .. }, Part::Main) => return st.body(*target).map(|b| Pick::Body(b.id)).into_iter().collect(),
        (Kind::Mirror { items, .. } | Kind::PatternRect { items, .. } | Kind::PatternCirc { items, .. }, Part::Main) if !items.steps.is_empty() => return items.steps.iter().map(|s| Pick::Step(*s)).collect(),
        _ => {}
    }
    if part == Part::Main {
        if let Some(f) = faces_of(&mut k) {
            return f.iter().filter_map(face).collect();
        }
    }
    if let Some(v) = bodies_of(&mut k, part) {
        return v.iter().map(|b| Pick::Body(*b)).collect();
    }
    if let Some(p) = plane_of(&mut k, part) {
        return vec![Pick::Plane(p.clone())];
    }
    if let Some(a) = axis_of(&mut k, part) {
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
    Some(match c {
        CadCmd::Rib => Kind::Rib { sketch: open(), curves: vec![], t: n("2"), side: 0, flip: false, web: false, targets: vec![] },
        CadCmd::Part => Kind::Part { spots: on_face(), kind: Stock::Socket, size: "M3".into(), len: n("12"), sunk: true, thread: false, bore: true, show: true, play: n("0.2"), flip: false, targets: vec![] },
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
        CadCmd::Thread => Kind::Thread { face: nowhere(), pitch: n("1.5"), left: false, play: n("0") },
        CadCmd::Fillet => Kind::Fillet { edges: vec![], r: n("2") },
        CadCmd::Chamfer => Kind::Chamfer { edges: vec![], a: n("1"), b: None },
        CadCmd::Shell => Kind::Shell { body: only().first().copied().unwrap_or(BodyId(u32::MAX, 0)), open: vec![], t: n("2") },
        CadCmd::Draft => Kind::Draft { faces: vec![], plane: PlaneRef::Xy, angle: n("3") },
        CadCmd::PushPull => Kind::PushPull { faces: vec![], d: n("5") },
        CadCmd::Combine => Kind::Combine { target: st.bodies.first().map_or(BodyId(u32::MAX, 0), |b| b.id), tools: st.bodies.iter().skip(1).take(usize::from(st.bodies.len() == 2)).map(|b| b.id).collect(), op: Op::Join, keep: false },
        CadCmd::Split => Kind::Split { bodies: only(), by: PlaneRef::Xz, pins: None },
        CadCmd::Move => Kind::Move { bodies: only(), shift: z(), axis: AxisRef::Z, angle: n("0"), copy: false },
        CadCmd::LayFlat => Kind::LayFlat { face: nowhere(), down: None },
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
            vec![Handle { o: mad(s.frame.at(foot), dir, get(start)), dir, v: get(d) * if matches!(k, Kind::Extrude { extent: Extent::Symmetric(_), .. }) { 0.5 } else { 1.0 } }]
        }
        Kind::PushPull { faces, d } => faces.first().and_then(face).map(|(o, dir)| Handle { o, dir, v: get(d) }).into_iter().collect(),
        Kind::Fillet { edges, r } | Kind::Chamfer { edges, a: r, .. } => {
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
        Kind::Move { bodies, shift, .. } => {
            let mut b = Bounds::default();
            st.bodies.iter().filter(|x| bodies.contains(&x.id)).for_each(|x| b.join(&x.solid.bounds()));
            if b.is_empty() {
                return vec![];
            }
            let s = shift.each_ref().map(get);
            (0..3)
                .map(|i| {
                    let mut o = add(b.center(), s);
                    o[i] -= s[i];
                    let mut dir = [0.0; 3];
                    dir[i] = 1.0;
                    Handle { o, dir, v: s[i] }
                })
                .collect()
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
        Kind::Extrude { extent, flip, .. } => {
            if v < 0.0 {
                *flip = !*flip;
            }
            match extent {
                Extent::Dist(d) | Extent::Both(d, _) => *d = v.abs().into(),
                Extent::Symmetric(d) => *d = (v.abs() * 2.0).into(),
                _ => {}
            }
        }
        Kind::PushPull { d, .. } | Kind::Plane { def: PlaneDef::Offset(_, d) } => *d = v.into(),
        Kind::Fillet { r, .. } | Kind::Chamfer { a: r, .. } => *r = pos(),
        Kind::Primitive { shape, at, size, .. } => match (i, tall(*shape)) {
            (0 | 1, _) => at[i] = v.into(),
            (_, Some(h)) => size[h] = pos(),
            _ => at[2] = v.into(),
        },
        Kind::Move { shift, .. } => shift[i] = v.into(),
        _ => {}
    }
}

/// Steigung des Regelgewindes zu einem Durchmesser.
pub fn coarse(d: f64) -> f64 {
    METRIC.iter().map(|m| (m.d, m.pitch)).chain([(12.0, 1.75), (16.0, 2.0), (20.0, 2.5), (24.0, 3.0), (30.0, 3.5)]).min_by(|a, b| (a.0 - d).abs().total_cmp(&(b.0 - d).abs())).map_or(1.0, |x| x.1)
}

/// Zahlenfeld, das auch Formeln annimmt. Gibt an, ob sich etwas geändert hat.
pub fn num_field(ui: &mut Ui, name: &str, n: &mut Num, vars: &Vars, unit: &str, focus: &mut bool) -> bool {
    let k = tk();
    ui.horizontal(|ui| {
        let (r, x) = ui.allocate_exact_size(vec2(112.0, 24.0), Sense::hover());
        x.widget_info(|| WidgetInfo::labeled(Role::Label, true, name));
        ui.painter().text(r.left_center(), Align2::LEFT_CENTER, name, FontId::proportional(12.5), k.muted);
        let val = n.get(vars);
        let mut e = TextEdit::singleline(&mut n.0).desired_width((ui.available_width() - 66.0).clamp(56.0, 92.0)).margin(Margin::symmetric(6, 4));
        if val.is_err() {
            e = e.text_color(k.danger);
        }
        let o = e.show(ui);
        o.response.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, name));
        if std::mem::take(focus) {
            let mut st = o.state;
            st.cursor.set_char_range(Some(text::CCursorRange::two(text::CCursor::new(0), text::CCursor::new(n.0.chars().count()))));
            st.store(ui.ctx(), o.response.id);
            o.response.request_focus();
        }
        let shown = match (&val, n.plain()) {
            (Ok(v), None) => format!("= {} {unit}", show((v * 1000.0).round() / 1000.0)),
            (Err(_), _) => "?".into(),
            _ => unit.into(),
        };
        ui.label(RichText::new(shown).size(11.5).color(if val.is_err() { k.danger } else { k.muted }));
        if let Err(e) = &val {
            o.response.response.clone().on_hover_text(crate::lang::msg(e.message(de())));
        }
        o.response.changed()
    })
    .inner
}

impl App {
    /// Beginnt einen neuen Schritt und füllt ihn mit der aktuellen Auswahl.
    pub fn form_new(&mut self, c: CadCmd) {
        let Some(d) = self.mm() else { return };
        let st = d.design.state();
        let Some(mut kind) = fresh(c, &st) else { return };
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
                    part = Some(i);
                    break;
                }
            }
        }
        let first = slots(&kind);
        let part = first.get(part.map_or(0, |i| if i + 1 < first.len() && matches!(kind, Kind::Combine { .. }) { i + 1 } else { i })).map_or(Part::Main, |s| s.0);
        if let (Kind::Thread { face, pitch, .. }, true) = (&mut kind, part == Part::Main) {
            suggest_pitch(face, pitch, &st);
        }
        let old = d.design.model.clone();
        let id = d.design.model.push(kind.clone());
        d.open_form(Form { id, fresh: true, kind, part, auto: true, old, stale: true, focus: true, grab: None, poses: vec![] });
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
        d.open_form(Form { id, fresh: false, kind, part, auto: false, old, stale: true, focus: true, grab: None, poses: vec![] });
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
    pub fn form_ui(&mut self, ui: &mut Ui, f: &mut Form) -> Option<bool> {
        let k = tk();
        let d = self.mm()?;
        let vars = d.design.vars.clone();
        let base = d.design.before(f.id);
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
                    ([], _) if part == Part::Targets => t("alle", "all").to_string(),
                    ([], _) => t("wählen", "choose").to_string(),
                    ([Pick::Plane(p)], Want::Plane) => plane_name(p).to_string(),
                    ([Pick::Axis(a)], _) => axis_name(a).to_string(),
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
        ui.add_space(4.0);
        kind_ui(ui, f, &vars);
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
            let soft = matches!(e, Error::NoProfile | Error::NoSketch | Error::NoFace | Error::NoEdge | Error::NoBody | Error::Pick | Error::Sections | Error::Nothing) && f.fresh;
            ui.add(Label::new(RichText::new(crate::lang::msg(e.message(de()))).size(12.0).color(if soft { k.muted } else { k.danger })).wrap());
        }
        let mut end = None;
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.add_enabled_ui(err.is_none() && !f.stale, |ui| {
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
fn ops() -> [(Op, &'static str, Icon); 4] {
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
        AxisRef::Free(..) => t("Freie Lage", "Free position"),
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
    }
}
fn suggest_pitch(face: &FaceRef, pitch: &mut Num, st: &State) {
    if let Some(Surf::Cylinder { r, .. }) = set(face).then(|| st.face(face).ok()).flatten().map(|(b, f)| st.bodies[b].solid.faces[f as usize].surf) {
        *pitch = coarse(r * 2.0).into();
    }
}
/// Neue Auswahl aus der Ansicht für die aktive Zeile.
pub fn take(f: &mut Form, p: &Pick, at: V3, st: &State) -> bool {
    let Some((part, _, want)) = slots(&f.kind).into_iter().find(|s| s.0 == f.part) else { return false };
    let Some(x) = adapt(p, want, st) else { return false };
    put(&mut f.kind, part, &x, at, st);
    if let Kind::Thread { face, pitch, .. } = &mut f.kind {
        suggest_pitch(face, pitch, st);
    }
    // Einzelne Angaben sind mit einem Klick erledigt, dann geht es mit der nächsten Zeile weiter.
    let next = matches!((&f.kind, part), (Kind::Combine { .. }, Part::Main) | (Kind::Plane { def: PlaneDef::Angle(..) | PlaneDef::Middle(..) }, Part::Plane));
    if next {
        let s = slots(&f.kind);
        if let Some(n) = s.iter().position(|x| x.0 == part).and_then(|i| s.get(i + 1)) {
            f.part = n.0;
        }
    }
    f.stale = true;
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
        Kind::Primitive { on, .. } | Kind::Coil { on, .. } => Some(if on_face(on) { Op::Join } else { Op::New }),
        _ => None,
    };
    if let (Some(o), Some(m)) = (op, op_mut(&mut f.kind)) {
        *m = o;
    }
}

fn kind_ui(ui: &mut Ui, f: &mut Form, v: &Vars) {
    let fo = &mut f.focus;
    let mm = "mm";
    match &mut f.kind {
        Kind::Extrude { extent, start, flip, taper, thin, profiles, .. } => {
            let mut on = thin.is_some();
            if ui.checkbox(&mut on, t("Dünne Wand entlang der Linien", "Thin wall along the lines")).changed() {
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
            ui.checkbox(flip, t("Richtung umkehren", "Reverse direction"));
        }
        Kind::Revolve { angle, middle, .. } => {
            num_field(ui, t("Winkel", "Angle"), angle, v, "°", fo);
            ui.checkbox(middle, t("Beidseitig", "Both directions"));
        }
        Kind::Sweep { twist, .. } => _ = num_field(ui, t("Verdrehung", "Twist"), twist, v, "°", fo),
        Kind::Loft { smooth, closed, .. } => {
            ui.checkbox(smooth, t("Weich verlaufend", "Smooth"));
            ui.checkbox(closed, t("Zum Ring schließen", "Close into a ring"));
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
            });
            num_field(ui, t("Durchmesser", "Diameter"), d, v, mm, fo);
            let mut through = depth.is_none();
            if ui.checkbox(&mut through, t("Durch alles", "Through all")).changed() {
                *depth = (!through).then(|| "10".into());
            }
            if let Some(x) = depth {
                num_field(ui, t("Tiefe", "Depth"), x, v, mm, &mut false);
                ui.checkbox(flat, t("Flacher Grund", "Flat bottom"));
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
            if ui.checkbox(&mut on, t("Gewinde", "Thread")).changed() {
                *thread = on.then(|| coarse(d.get(v).unwrap_or(5.0)).into());
            }
            if let Some(p) = thread {
                num_field(ui, t("Steigung", "Pitch"), p, v, mm, &mut false);
            }
            num_field(ui, t("Spiel für Druck", "Print clearance"), play, v, mm, &mut false);
            ui.checkbox(flip, t("Richtung umkehren", "Reverse direction"));
            spots_ui(ui, spots);
        }
        Kind::Part { spots, kind, size, len, sunk, thread, bore, show, play, flip, .. } => {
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
                num_field(ui, t("Länge", "Distance"), len, v, mm, fo);
            }
            ui.checkbox(bore, t("Passende Bohrung", "Matching hole"));
            if *bore {
                num_field(ui, t("Spiel für Druck", "Print clearance"), play, v, mm, &mut false);
            }
            if !matches!(kind, Stock::Flat | Stock::Insert) {
                ui.checkbox(sunk, t("Bündig versenken", "Sink flush"));
            }
            ui.checkbox(show, t("Teil als Körper zeigen", "Show the part as a body"));
            if *show && (kind.screw() || *kind == Stock::Nut) {
                ui.checkbox(thread, t("Echtes Gewinde", "Real thread"));
            }
            ui.checkbox(flip, t("Richtung umkehren", "Reverse direction"));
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
            ui.checkbox(flip, t("Richtung umkehren", "Reverse direction"));
        }
        Kind::Split { pins, .. } => {
            let mut on = pins.is_some();
            if ui.checkbox(&mut on, t("Mit Passstiften", "With alignment pins")).changed() {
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
        Kind::Thread { pitch, left, play, .. } => {
            num_field(ui, t("Steigung", "Pitch"), pitch, v, mm, fo);
            num_field(ui, t("Spiel für Druck", "Print clearance"), play, v, mm, &mut false);
            ui.checkbox(left, t("Linksgewinde", "Left-handed"));
        }
        Kind::Fillet { r, .. } => _ = num_field(ui, t("Radius", "Radius"), r, v, mm, fo),
        Kind::Chamfer { a, b, .. } => {
            num_field(ui, t("Breite", "Width"), a, v, mm, fo);
            let mut two = b.is_some();
            if ui.checkbox(&mut two, t("Zwei Breiten", "Two widths")).changed() {
                *b = two.then(|| a.clone());
            }
            if let Some(b) = b {
                num_field(ui, t("Zweite Breite", "Second width"), b, v, mm, &mut false);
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
            ui.checkbox(keep, t("Werkzeugkörper behalten", "Keep tool bodies"));
        }
        Kind::Move { shift, angle, copy, .. } => {
            for (i, n) in ["X", "Y", "Z"].iter().enumerate() {
                num_field(ui, n, &mut shift[i], v, mm, fo);
            }
            num_field(ui, t("Drehwinkel", "Rotation angle"), angle, v, "°", &mut false);
            ui.checkbox(copy, t("Kopie erstellen", "Create a copy"));
        }
        Kind::Scale { k, .. } => {
            let mut same = k[0] == k[1] && k[1] == k[2];
            let id = ui.scope_id().with("same");
            same &= ui.data(|d| d.get_temp(id)).unwrap_or(true);
            if ui.checkbox(&mut same, t("Gleichmäßig", "Uniform")).changed() {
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
        Kind::Mirror { join, .. } => _ = ui.checkbox(join, t("Mit dem Original verbinden", "Join with the original")),
        Kind::PatternRect { n, gap, b, .. } => {
            num_field(ui, t("Anzahl", "Count"), n, v, "", fo);
            num_field(ui, t("Abstand", "Offset"), gap, v, mm, fo);
            let mut two = b.is_some();
            if ui.checkbox(&mut two, t("Zweite Richtung", "Second direction")).changed() {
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
            ui.checkbox(invert, t("Dunkel wird hoch", "Dark becomes high"));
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
