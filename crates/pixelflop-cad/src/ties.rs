//! Bezüge eines Schritts auf andere: lesen, und beim Kopieren auf die neuen Schritte umhängen.

use crate::model::{Extent, Items, Kind, PlaneDef, PointDef, Spots};
use crate::refs::{AxisRef, BodyId, EdgeRef, FaceRef, PlaneRef, PointRef};
use crate::sketch::Shape;
use crate::solid::Name;

/// Bekommt jede Schrittnummer und ob sie nur aus dem Namen einer Fläche stammt.
type Visit<'a> = dyn FnMut(&mut u32, bool) + 'a;

fn body(b: &mut BodyId, f: &mut Visit) {
    f(&mut b.0, false);
}
fn ids(l: &mut [BodyId], f: &mut Visit) {
    l.iter_mut().for_each(|b| body(b, f));
}
fn names<'a>(l: impl IntoIterator<Item = &'a mut Name>, f: &mut Visit) {
    l.into_iter().for_each(|n| f(&mut n.feat, true));
}
fn face(x: &mut FaceRef, f: &mut Visit) {
    body(&mut x.body, f);
    names(&mut x.name, f);
}
fn faces<'a>(l: impl IntoIterator<Item = &'a mut FaceRef>, f: &mut Visit) {
    l.into_iter().for_each(|x| face(x, f));
}
fn edge(x: &mut EdgeRef, f: &mut Visit) {
    body(&mut x.body, f);
    names(x.names.iter_mut().flatten(), f);
}
fn edges(l: &mut [EdgeRef], f: &mut Visit) {
    l.iter_mut().for_each(|x| edge(x, f));
}
fn plane(p: &mut PlaneRef, f: &mut Visit) {
    match p {
        PlaneRef::Made(i) => f(i, false),
        PlaneRef::Face(x) => face(x, f),
        PlaneRef::Xy | PlaneRef::Xz | PlaneRef::Yz | PlaneRef::Free(_) => {}
    }
}
fn axis(a: &mut AxisRef, f: &mut Visit) {
    match a {
        AxisRef::Made(i) | AxisRef::Line(i, _) => f(i, false),
        AxisRef::Face(x) => face(x, f),
        AxisRef::Edge(x) => edge(x, f),
        AxisRef::Points(p, q) => [p, q].into_iter().for_each(|p| point(p, f)),
        AxisRef::Planes(p, q) => [p, q].into_iter().for_each(|p| plane(p, f)),
        AxisRef::X | AxisRef::Y | AxisRef::Z | AxisRef::Free(..) => {}
    }
}
fn point(p: &mut PointRef, f: &mut Visit) {
    match p {
        PointRef::Made(i) | PointRef::Sketch(i, _) => f(i, false),
        PointRef::Corner { body: b, names: n, .. } => {
            body(b, f);
            names(n, f);
        }
        PointRef::Edge(x) => edge(x, f),
        PointRef::Face(x) => face(x, f),
        PointRef::Origin | PointRef::Free(_) => {}
    }
}
fn spots(s: &mut Spots, f: &mut Visit) {
    match s {
        Spots::Sketch { sketch, .. } => f(sketch, false),
        Spots::On { plane: p, .. } => plane(p, f),
    }
}
fn items(i: &mut Items, f: &mut Visit) {
    ids(&mut i.bodies, f);
    i.steps.iter_mut().for_each(|s| f(s, false));
}

/// Besucht jede Schrittnummer in einer Angabe.
pub fn visit(k: &mut Kind, f: &mut Visit) {
    match k {
        Kind::Sketch { sketch } => {
            plane(&mut sketch.on, f);
            for c in sketch.curves.values_mut() {
                if let Shape::Fixed { link: Some(e), .. } = &mut c.shape {
                    edge(e, f);
                }
            }
        }
        Kind::Extrude { sketch, extent, targets, .. } => {
            f(sketch, false);
            if let Extent::ToFace(x) = extent {
                face(x, f);
            }
            ids(targets, f);
        }
        Kind::Revolve { sketch, axis: a, targets, .. } => {
            f(sketch, false);
            axis(a, f);
            ids(targets, f);
        }
        Kind::Sweep { sketch, path, targets, .. } => {
            f(sketch, false);
            f(path, false);
            ids(targets, f);
        }
        Kind::Loft { sections, targets, .. } => {
            sections.iter_mut().for_each(|s| f(&mut s.0, false));
            ids(targets, f);
        }
        Kind::Primitive { on, targets, .. } | Kind::Coil { on, targets, .. } | Kind::Gear { on, targets, .. } | Kind::Pulley { on, targets, .. } | Kind::Splined { on, targets, .. } | Kind::Brick { on, targets, .. } => {
            plane(on, f);
            ids(targets, f);
        }
        Kind::Slab { walls, .. } | Kind::Roof { walls, .. } => ids(walls, f),
        Kind::Stairs { on, .. } | Kind::Furnish { on, .. } | Kind::Relief { on, .. } | Kind::Canvas { on, .. } => plane(on, f),
        Kind::Snap { spots: s, into, targets, .. } => {
            ids(into, f);
            spots(s, f);
            ids(targets, f);
        }
        Kind::Hole { spots: s, targets, .. } | Kind::Part { spots: s, targets, .. } | Kind::Boss { spots: s, targets, .. } => {
            spots(s, f);
            ids(targets, f);
        }
        Kind::Rib { sketch, targets, .. } | Kind::Grid { sketch, targets, .. } | Kind::Sheet { sketch, targets, .. } => {
            f(sketch, false);
            ids(targets, f);
        }
        Kind::Thread { face: x, more, .. } => faces(std::iter::once(x).chain(more), f),
        Kind::LayFlat { face: x, .. } | Kind::Unfold { face: x, .. } => face(x, f),
        Kind::Fillet { edges: e, .. } | Kind::Chamfer { edges: e, .. } | Kind::Dogbone { edges: e, .. } | Kind::Flange { edges: e, .. } | Kind::Weld { edges: e, .. } | Kind::Extend { edges: e, .. } => edges(e, f),
        Kind::Shell { body: b, open, .. } => {
            body(b, f);
            faces(open, f);
        }
        Kind::Draft { faces: l, plane: p, .. } | Kind::ReplaceFace { faces: l, by: p } => {
            faces(l, f);
            plane(p, f);
        }
        Kind::PushPull { faces: l, .. } | Kind::DeleteFace { faces: l } | Kind::Dome { faces: l, .. } | Kind::Lip { faces: l, .. } | Kind::SkinCopy { faces: l, .. } => faces(l, f),
        Kind::SplitFace { faces: l, by, sketch } => {
            faces(l, f);
            match sketch {
                Some(s) => f(s, false),
                None => plane(by, f),
            }
        }
        Kind::Emboss { sketch, face: x, .. } => {
            f(sketch, false);
            face(x, f);
        }
        Kind::Corner { at, .. } => at.iter_mut().for_each(|p| point(p, f)),
        Kind::Cells { bodies, .. } | Kind::Hull { bodies, .. } | Kind::Struts { bodies, .. } | Kind::MeshFix { bodies, .. } | Kind::Stitch { bodies, .. } | Kind::Scale { bodies, .. } | Kind::Remove { bodies } => ids(bodies, f),
        Kind::Fingers { a, b, .. } => {
            body(a, f);
            body(b, f);
        }
        Kind::Tabs { face: x, into, .. } => {
            face(x, f);
            body(into, f);
        }
        Kind::PatternPath { items: i, path: s, .. } | Kind::PatternPoints { items: i, sketch: s } => {
            items(i, f);
            f(s, false);
        }
        Kind::Fold { face: x, line, .. } => {
            face(x, f);
            axis(line, f);
        }
        Kind::Frame { sketch, edges: e, own, .. } => {
            sketch.iter_mut().chain(own).for_each(|s| f(s, false));
            edges(e, f);
        }
        Kind::Route { sketch, points, .. } => {
            sketch.iter_mut().for_each(|s| f(s, false));
            points.iter_mut().for_each(|p| point(p, f));
        }
        Kind::SkinPull { sketch, .. } | Kind::Wall { sketch, .. } => f(sketch, false),
        Kind::SkinTurn { sketch, axis: a, .. } => {
            f(sketch, false);
            axis(a, f);
        }
        Kind::SkinSweep { sketch, path, .. } => {
            f(sketch, false);
            f(path, false);
        }
        Kind::SkinLoft { sections, .. } => sections.iter_mut().for_each(|s| f(&mut s.0, false)),
        Kind::SkinFill { sketch, edges: e, .. } => {
            sketch.iter_mut().for_each(|s| f(s, false));
            edges(e, f);
        }
        Kind::Thicken { bodies, targets, .. } => {
            ids(bodies, f);
            ids(targets, f);
        }
        Kind::Trim { bodies, by, tool, .. } => {
            ids(bodies, f);
            match tool {
                Some(t) => body(t, f),
                None => plane(by, f),
            }
        }
        Kind::Cage { targets, .. } => ids(targets, f),
        Kind::Clay { body: b, .. } => body(b, f),
        Kind::Point { def } => match def {
            PointDef::At(_) => {}
            PointDef::On(p) => point(p, f),
            PointDef::Meet(a, p) => {
                axis(a, f);
                plane(p, f);
            }
        },
        Kind::Combine { target, tools, .. } => {
            body(target, f);
            ids(tools, f);
        }
        Kind::Split { bodies, by, .. } => {
            ids(bodies, f);
            plane(by, f);
        }
        Kind::Move { bodies, axis: a, .. } | Kind::Warp { bodies, axis: a, .. } => {
            ids(bodies, f);
            axis(a, f);
        }
        Kind::Mirror { items: i, plane: p, .. } => {
            items(i, f);
            plane(p, f);
        }
        Kind::PatternRect { items: i, a, b, .. } => {
            items(i, f);
            axis(a, f);
            if let Some(b) = b {
                axis(&mut b.0, f);
            }
        }
        Kind::PatternCirc { items: i, axis: a, .. } => {
            items(i, f);
            axis(a, f);
        }
        Kind::Plane { def } => match def {
            PlaneDef::Offset(p, _) => plane(p, f),
            PlaneDef::Angle(p, a, _) => {
                plane(p, f);
                axis(a, f);
            }
            PlaneDef::Middle(p, q) => {
                plane(p, f);
                plane(q, f);
            }
            PlaneDef::Points(..) => {}
            PlaneDef::Through(a, b, c) => [a, b, c].into_iter().for_each(|p| point(p, f)),
            PlaneDef::Tangent(x, _) => face(x, f),
            PlaneDef::Path { sketch, .. } => f(sketch, false),
        },
        Kind::Axis { def } => axis(def, f),
        Kind::Opening { spots: s, .. } => spots(s, f),
        Kind::Mesh { .. } | Kind::Cloud { .. } | Kind::Link { .. } => {}
    }
}
fn collect(k: &Kind, with_names: bool) -> Vec<u32> {
    let mut v = vec![];
    // Beim Besuchen ändert sich nichts; die Kopie erspart einen zweiten, lesenden Besucher.
    visit(&mut k.clone(), &mut |i, name| {
        if *i != 0 && (with_names || !name) {
            v.push(*i);
        }
    });
    v.sort_unstable();
    v.dedup();
    v
}
/// Schritte, auf die sich eine Angabe direkt bezieht.
pub fn uses(k: &Kind) -> Vec<u32> {
    collect(k, false)
}
/// Wie `uses`, dazu die Schritte, aus denen die gewählten Flächen und Kanten stammen.
pub fn roots(k: &Kind) -> Vec<u32> {
    collect(k, true)
}
