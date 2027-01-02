//! Ansicht des Modells: Kamera, Auswahl mit der Maus, Griffe, Blickwürfel und Einblendungen.

use super::cmd::CadCmd;
use super::form::{self, Part, Want, adapt};
use super::looks::{GONE, NEW};
use super::{CadDoc, Mode, Pick, menu, num};
use crate::app::App;
use crate::commands::Cmd;
use crate::icons::Icon;
use crate::lang::t;
use crate::mouse::{self, Job, Place};
use crate::theme::{Tokens, semibold, tk};
use crate::widgets::icon_button;
use eframe::egui::*;
use pixelflop_cad::inspect::{self, Thing};
use pixelflop_cad::asm::{Apart, Spot};
use pixelflop_cad::extra::Side;
use pixelflop_cad::course::faces_of;
use pixelflop_cad::math::{self, Bounds, Frame, Map, V2, V3, dot, mad, sub};
use pixelflop_cad::skin::Finish;
use pixelflop_cad::model::{Blob, Kind, State};
use pixelflop_cad::refs::{AxisRef, BodyId, PlaneRef, PointRef, corners};
use pixelflop_cad::solid::{Surf, ray_tri};
use pixelflop_cad::view::{Camera, Item, Line, Scene, edge_lines, render};
use rayon::prelude::*;

/// Alles, wovon das gezeichnete Bild abhängt.
#[derive(Clone, PartialEq)]
pub struct Shown {
    cam: Camera,
    size: [usize; 2],
    fine: usize,
    rev: u64,
    hover: Option<Pick>,
    sel: Vec<Pick>,
    look: Tokens,
    flux: u64,
    section: Option<super::Section>,
    play: Option<usize>,
}

/// Umrechnung zwischen Fenster und Raum.
#[derive(Clone, Copy)]
pub struct Eye {
    pub cam: Camera,
    pub r: Rect,
}
impl Eye {
    pub fn to(&self, p: V3) -> Option<Pos2> {
        self.cam.project(p, self.r.width() as f64, self.r.height() as f64).map(|(q, _)| self.r.min + vec2(q[0] as f32, q[1] as f32))
    }
    /// Entfernung eines Punkts für die Perspektive, sonst überall gleich.
    fn deep(&self, p: V3) -> f64 {
        if self.cam.persp { self.cam.project(p, self.r.width() as f64, self.r.height() as f64).map_or(1.0, |x| 1.0 / x.1) } else { 1.0 }
    }
    fn local(&self, p: Pos2) -> V2 {
        [(p.x - self.r.min.x) as f64, (p.y - self.r.min.y) as f64]
    }
    pub fn ray(&self, p: Pos2) -> (V3, V3) {
        self.cam.ray(self.local(p), self.r.width() as f64, self.r.height() as f64)
    }
    pub fn on(&self, p: Pos2, f: &Frame) -> Option<V2> {
        self.cam.on_plane(self.local(p), self.r.width() as f64, self.r.height() as f64, f)
    }
    /// Millimeter je Bildpunkt auf Höhe des Ziels.
    pub fn px(&self) -> f64 {
        self.cam.span / self.r.height().max(1.0) as f64
    }
}
/// Runder Schritt aus 1, 2 oder 5, der mindestens `v` groß ist.
impl CadDoc {
    /// Ist gerade das gerenderte Bild zu sehen?
    pub fn lit(&self) -> bool {
        self.live.is_some() && matches!(self.mode, Mode::Idle | Mode::Measure(_) | Mode::Mark(_)) && self.play.is_none() && self.diff.is_none() && self.section.is_none() && self.probe.is_none() && self.check.is_none() && self.bench.as_ref().is_none_or(|b| b.drawn().is_none()) && !self.extent().is_empty()
    }
}
pub fn nice(v: f64) -> f64 {
    let e = 10f64.powf(v.max(1e-9).log10().floor());
    [1.0, 2.0, 5.0, 10.0].into_iter().map(|k| k * e).find(|s| *s >= v * 0.999_999).unwrap_or(e * 10.0)
}

fn rgb(c: Color32) -> [f32; 3] {
    [c.r(), c.g(), c.b()].map(|v| v as f32 / 255.0)
}
fn rgba(c: Color32, a: f32) -> [f32; 4] {
    let c = rgb(c);
    [c[0], c[1], c[2], a]
}

/// Baut aus dem Stand eines Modells, was zu zeichnen ist. Ohne `extras` nur die Körper.
pub fn scene(d: &CadDoc, st: &State, k: &Tokens, extras: bool) -> Scene {
    let mut s = Scene { cap: rgb(BRAND_CAP), clip: d.section.filter(|_| extras).map(|s| s.plane()), wire: d.wire && extras, zebra: d.zebra && extras, ..Default::default() };
    let sketching = extras && matches!(d.mode, Mode::Sketch(_));
    let ink = if k.dark { Color32::from_rgb(12, 13, 16) } else { Color32::from_rgb(38, 42, 52) };
    let accent = rgb(k.accent);
    if let Some(x) = d.diff.as_ref().filter(|_| extras && d.play.is_none()) {
        for (side, solid) in &x.parts {
            let (c, a) = match side {
                Side::Both => (Color32::from_gray(if k.dark { 150 } else { 190 }), 0.5),
                Side::New => (crate::widgets::rgb([NEW[0], NEW[1], NEW[2]]), 0.9),
                Side::Gone => (crate::widgets::rgb([GONE[0], GONE[1], GONE[2]]), 0.9),
            };
            s.items.push(Item { ghost: *side == Side::Gone, ..Item::new(solid.clone(), rgb(c)) });
            s.lines.extend(edge_lines(solid, rgba(ink, a), 1.1, true));
        }
        return s;
    }
    if let Some(x) = d.bench.as_ref().filter(|_| extras && d.play.is_none() && !sketching).and_then(|b| b.drawn()) {
        s.items.extend(x.items.iter().cloned());
        s.lines.extend(x.lines.iter().copied());
        return s;
    }
    if extras {
        s.lines.extend(super::bench::arrows(d));
    }
    let marked = d.bench.as_ref().filter(|_| extras).map(|b| b.marks(d)).unwrap_or_default();
    let painted = d.painted();
    // Gewählte Schritte zeigen sich an den Flächen, die von ihnen stammen, sonst an den Körpern, die sie verändern.
    let steps = if extras && !sketching && matches!(d.mode, Mode::Idle) { d.picked_steps() } else { vec![] };
    let lit = if steps.is_empty() { vec![] } else { faces_of(st, &steps) };
    let whole: Vec<BodyId> = if lit.is_empty() { steps.iter().flat_map(|i| d.design.changed(*i)).collect() } else { vec![] };
    for b in st.bodies.iter().filter(|b| !d.hidden(b.id)) {
        let mut color = d.color(b.id).map(|v| v as f32 / 255.0);
        let source = d.design.model.asm.source(b.id);
        let look = d.look(b.id);
        let finish = Finish::of(look);
        let mut tint: Vec<(u32, [f32; 3], f32)> = painted.get(&source).map(|v| v.iter().filter(|p| (p.0 as usize) < b.solid.faces.len()).map(|(f, c)| (*f, *c, 1.0)).collect()).unwrap_or_default();
        tint.extend(marked.iter().filter(|m| m.0 == source).map(|m| (m.1, m.2, 0.75)));
        let tex = look.and_then(|l| l.skin.as_ref()).and_then(|x| d.tex(x, d.color(b.id), &b.solid.bounds())).map(|x| (x, if d.flat() { Map::ONE } else { d.map(b.id).back() }));
        let owner = d.design.model.asm.owner(b.id);
        let mut hot = 0.0f32;
        if whole.contains(&source) {
            hot = 0.15;
            color = std::array::from_fn(|i| color[i] + (accent[i] - color[i]) * hot);
        }
        let own = lit.iter().find(|l| l.0 == b.id).map_or(&[][..], |l| &l.1);
        for f in own {
            match tint.iter_mut().find(|t| t.0 == *f) {
                Some(t) => t.1 = std::array::from_fn(|i| t.1[i] + (accent[i] - t.1[i]) * 0.5),
                None => tint.push((*f, accent, 0.5)),
            }
        }
        if extras {
            for (p, w) in d.sel.iter().map(|p| (&p.0, 0.6)).chain(d.hover.iter().map(|p| (&p.0, 0.28))) {
                match p {
                    Pick::Body(x) if *x == b.id => {
                        color = std::array::from_fn(|i| color[i] + (accent[i] - color[i]) * w * 0.25);
                        hot = hot.max(w * 0.25);
                    }
                    Pick::Comp(c) if owner == Some(*c) => {
                        color = std::array::from_fn(|i| color[i] + (accent[i] - color[i]) * w * 0.25);
                        hot = hot.max(w * 0.25);
                    }
                    Pick::Face(x, f) if *x == b.id && (*f as usize) < b.solid.faces.len() => match tint.iter_mut().find(|t| t.0 == *f) {
                        Some(t) => t.1 = std::array::from_fn(|i| t.1[i] + (accent[i] - t.1[i]) * w),
                        None => tint.push((*f, accent, w)),
                    },
                    _ => {}
                }
            }
        }
        let paint = d.check.as_ref().filter(|c| extras && c.rev == d.rev && d.play.is_none()).and_then(|c| c.list.iter().find(|x| x.0 == b.id)).map(|x| x.2.clone());
        let paint = paint.or_else(|| d.probe.as_ref().filter(|_| extras && d.play.is_none() && !sketching).and_then(|p| p.paint.get(&b.id)).filter(|p| p.len() == b.solid.tris.len()).cloned());
        if tex.is_some() && hot > 0.0 {
            // Über einer Textur trägt jede Fläche die Farbe der Auswahl.
            tint.extend((0..b.solid.faces.len() as u32).filter(|f| !tint.iter().any(|t| t.0 == *f)).collect::<Vec<_>>().into_iter().map(|f| (f, accent, hot)));
        }
        s.items.push(Item { solid: b.solid.clone(), color, tint, paint, ghost: sketching, tex, gloss: finish.gloss, metal: finish.metal, clear: finish.clear });
        // Gewählte Körper zeigt vor allem ihr Umriss, damit der Werkstoff zu erkennen bleibt.
        if hot > 0.0 && !sketching {
            s.lines.extend(edge_lines(&b.solid, rgba(k.accent2, if hot > 0.12 { 1.0 } else { 0.7 }), if hot > 0.12 { 2.2 } else { 1.6 }, false));
        } else if (d.edges || d.wire || !extras) && look.is_none_or(|l| !l.bare) {
            let c = if s.wire || sketching { rgba(k.muted, 0.8) } else { rgba(ink, 0.85) };
            s.lines.extend(edge_lines(&b.solid, c, if sketching { 1.0 } else { 1.25 }, true));
        }
        for e in b.solid.edges().iter().filter(|e| !own.is_empty() && !e.smooth && e.faces.iter().any(|f| own.contains(f))) {
            s.lines.extend(b.solid.edge_pts(e).windows(2).map(|q| Line { a: q[0], b: q[1], color: rgba(k.accent2, 1.0), width: 2.0, over: false }));
        }
        if extras {
            for (p, w) in d.sel.iter().map(|p| (&p.0, 3.0)).chain(d.hover.iter().map(|p| (&p.0, 2.5))) {
                if let Pick::Edge(x, e) = p {
                    if let Some(e) = b.solid.edges().get(*e).filter(|_| *x == b.id) {
                        s.lines.extend(b.solid.edge_pts(e).windows(2).map(|q| Line { a: q[0], b: q[1], color: rgba(k.accent2, 1.0), width: w, over: true }));
                    }
                }
            }
        }
    }
    if !extras {
        return s;
    }
    // Sichtbare Skizzen außer der offenen.
    for (id, p) in &st.sketches {
        let picked = steps.contains(id);
        if !(d.seen(*id) || picked) || matches!(&d.mode, Mode::Sketch(e) if e.id == Some(*id)) {
            continue;
        }
        for (c, v) in &p.sketch.curves {
            let on = |l: &Pick| matches!(l, Pick::Sketch(x) if x == id) || matches!(l, Pick::Curve(x, y) if x == id && y == c);
            let hot = d.sel.iter().any(|x| on(&x.0)) || d.hover.as_ref().is_some_and(|x| on(&x.0));
            let color = rgba(if hot { k.accent2 } else if v.aux { k.muted } else { k.accent }, if v.aux { 0.6 } else { 1.0 });
            for l in p.sketch.strokes(*c) {
                for q in l.windows(2) {
                    s.lines.push(Line { a: p.frame.at(q[0]), b: p.frame.at(q[1]), color, width: if hot { 2.6 } else { 1.7 }, over: false });
                }
            }
        }
    }
    s
}
/// Die Szene mit allem, was gerade gewählt ist oder unter dem Mauszeiger liegt.
fn full(d: &mut CadDoc, shown: &State, base: &State, k: &Tokens, shades: &[Pick]) -> Scene {
    // Beim Einstellen eines Schritts zählt seine Auswahl, nicht die alte.
    let (keep, over) = (std::mem::take(&mut d.sel), d.hover.clone());
    let form = matches!(d.mode, Mode::Form(_));
    if form {
        d.hover = None;
    } else {
        d.sel = shades.iter().map(|p| (p.clone(), [0.0; 3])).collect();
    }
    let mut s = scene(d, shown, k, true);
    (d.sel, d.hover) = (keep, over);
    if form {
        // Flächen und Kanten gehören zum Stand vor dem Schritt; ihre Umrisse liegen über der Vorschau.
        for (p, w) in shades.iter().map(|p| (p, 3.0)).chain(d.hover.iter().map(|h| (&h.0, 2.2))) {
            outline(&mut s, p, base, k, w);
        }
    }
    s
}
/// Raster auf der Grundebene oder der Skizze, mit einem Abstand passend zum Zoom, und die Achsen.
fn ground(d: &CadDoc, k: &Tokens) -> Vec<Line> {
    let mut v = vec![];
    let sketching = matches!(d.mode, Mode::Sketch(_));
    let f = match &d.mode {
        Mode::Sketch(e) => e.frame,
        _ => Frame::XY,
    };
    let step = nice(d.cam.span / 24.0);
    let mid = f.to2(d.cam.target).map(|v| (v / (step * 10.0)).round() * step * 10.0);
    let n = 40;
    let soft = if k.dark { Color32::WHITE } else { Color32::BLACK };
    for i in -n..=n {
        for turn in [false, true] {
            let o = i as f64 * step;
            let w = n as f64 * step;
            let at = |u: f64| f.at(if turn { [mid[0] + u, mid[1] + o] } else { [mid[0] + o, mid[1] + u] });
            let c = mid[usize::from(turn)] + o;
            let big = (c / step).round() as i64 % 10 == 0;
            // Nach außen verblassen.
            let fade = 1.0 - (i as f32 / n as f32).abs();
            for (a, b) in [(-w, 0.0), (0.0, w)] {
                v.push(Line { a: at(a), b: at(b), color: rgba(soft, (if big { 0.13 } else { 0.055 }) * fade), width: 1.0, over: false });
            }
        }
    }
    let far = 40.0 * step;
    for (dir, c) in [([1.0, 0.0, 0.0], AXES[0]), ([0.0, 1.0, 0.0], AXES[1]), ([0.0, 0.0, 1.0], AXES[2])] {
        if sketching && dot(dir, f.n()).abs() > 0.5 {
            continue;
        }
        let up = dir[2] > 0.5 && !sketching;
        v.push(Line { a: if up { [0.0; 3] } else { math::mul(dir, -far) }, b: math::mul(dir, if up { step * 3.0 } else { far }), color: rgba(c, 0.55), width: 1.3, over: false });
    }
    v
}
const BRAND_CAP: Color32 = Color32::from_rgb(0xff, 0x9f, 0x43);
pub const AXES: [Color32; 3] = [Color32::from_rgb(0xe5, 0x53, 0x4b), Color32::from_rgb(0x3e, 0xb8, 0x6a), Color32::from_rgb(0x4f, 0x8c, 0xff)];

/// Größe eigener Ebenen und der Achsen.
fn plane_size(b: &Bounds) -> f64 {
    (math::len(b.size()) * 0.3).clamp(5.0, 1e5)
}
/// Halbe Kantenlänge der Grundebenen: 50 mm im Ganzen, bei kleinen Modellen weniger, bei sehr großen gerade noch gut zu treffen.
pub fn base_size(b: &Bounds) -> f64 {
    let far = math::len(b.size());
    (far * 0.3).clamp(5.0, 25.0).max(far * 0.04)
}
fn quad(f: &Frame, r: f64) -> [V3; 4] {
    [[-r, -r], [r, -r], [r, r], [-r, r]].map(|p| f.at(p))
}
/// Plätze der Namen im Fenster. An den kleinen Grundebenen stehen sie außen an einer freien Ecke, damit sie sich nicht verdecken.
fn plane_names(eye: &Eye, l: &[(PlaneRef, Frame, f64)]) -> Vec<Option<Rect>> {
    let mut used: Vec<Rect> = vec![];
    l.iter()
        .map(|(r, f, s)| {
            let size = vec2(form::plane_name(r).chars().count() as f32 * 6.2 + 4.0, 15.0);
            let v = quad(f, *s).map(|v| eye.to(v));
            let r = if matches!(r, PlaneRef::Xy | PlaneRef::Xz | PlaneRef::Yz) {
                let mid = eye.to(f.at([0.0; 2]))?;
                let spots: Vec<Rect> = [3, 2, 0, 1].iter().filter_map(|i| v[*i]).map(|q| {
                    let side = |d: f32| if d < 0.0 { -1.0 } else { 1.0 };
                    let (x, y) = (side(q.x - mid.x), side(q.y - mid.y));
                    Rect::from_center_size(q + vec2(x * (size.x / 2.0 + 3.0), y * 9.0), size)
                }).collect();
                *spots.iter().find(|s| !used.iter().any(|u| u.expand(2.0).intersects(**s))).or(spots.first())?
            } else {
                Rect::from_min_size(v[3]? + vec2(6.0, 4.0), size)
            };
            used.push(r);
            Some(r)
        })
        .collect()
}
/// Ebenen und Achsen, die gerade zu sehen und zu treffen sind.
fn planes(d: &CadDoc, st: &State, b: &Bounds) -> Vec<(PlaneRef, Frame, f64)> {
    let want = matches!(d.mode, Mode::Place) || active_want(d) == Some(Want::Plane);
    let (r, own) = (base_size(b), plane_size(b) * 0.8);
    let mut v = vec![];
    if want || (d.origin && !matches!(&d.mode, Mode::Sketch(_)) && !matches!(&d.mode, Mode::Form(f) if matches!(f.kind, Kind::Cage { .. } | Kind::Clay { .. }))) {
        v.extend([(PlaneRef::Xy, Frame::XY, r), (PlaneRef::Xz, Frame::XZ, r), (PlaneRef::Yz, Frame::YZ, r)]);
    }
    if !matches!(d.mode, Mode::Sketch(_)) {
        v.extend(st.planes.iter().filter(|(i, _)| d.seen(**i) && d.design.model.step(**i).is_some_and(|s| !matches!(s.kind, Kind::Canvas { .. }))).map(|(i, f)| (PlaneRef::Made(*i), *f, own)));
    }
    v
}
fn axes(d: &CadDoc, st: &State, b: &Bounds) -> Vec<(AxisRef, V3, V3)> {
    let r = plane_size(b) * 1.25;
    let mut v = vec![];
    if active_want(d) == Some(Want::Axis) {
        v.extend([(AxisRef::X, [-r, 0.0, 0.0], [r, 0.0, 0.0]), (AxisRef::Y, [0.0, -r, 0.0], [0.0, r, 0.0]), (AxisRef::Z, [0.0, 0.0, -r * 0.4], [0.0, 0.0, r])]);
    }
    if !matches!(d.mode, Mode::Sketch(_)) {
        v.extend(st.axes.iter().filter(|(i, _)| d.seen(**i)).map(|(i, (o, a))| (AxisRef::Made(*i), mad(*o, *a, -r), mad(*o, *a, r))));
    }
    v
}
pub fn active_want(d: &CadDoc) -> Option<Want> {
    match &d.mode {
        Mode::Form(f) => form::slots(&f.kind).into_iter().find(|s| s.0 == f.part).map(|s| s.2),
        _ => None,
    }
}
/// Punkte, die gerade zu sehen und zu treffen sind, außer den Ecken der Körper.
fn dots(d: &CadDoc, st: &State) -> Vec<(Pick, V3)> {
    let want = active_want(d);
    let mut v = vec![];
    if !matches!(d.mode, Mode::Sketch(_)) && matches!(want, None | Some(Want::Point)) {
        v.extend(st.points.iter().filter(|(i, _)| d.seen(**i)).map(|(i, p)| (Pick::Step(*i), *p)));
    }
    if want == Some(Want::Point) {
        v.push((Pick::Point(PointRef::Origin), [0.0; 3]));
    }
    if matches!(want, Some(Want::Point | Want::Spot | Want::Dots)) {
        for (id, s) in st.sketches.iter().filter(|s| d.design.model.step(*s.0).is_some_and(|x| !x.hidden || want != Some(Want::Point))) {
            v.extend(s.sketch.points.iter().filter(|p| *p.0 != pixelflop_cad::sketch::ORIGIN).map(|(i, p)| (Pick::Point(PointRef::Sketch(*id, *i)), s.frame.at(*p))));
        }
    }
    v
}
/// Ebene der Schnittansicht, falls sie an ist.
pub fn slab(d: &CadDoc) -> Option<(V3, f64)> {
    d.section.map(|s| s.plane())
}
pub fn measurable(p: &Pick) -> bool {
    matches!(p, Pick::Body(_) | Pick::Face(..) | Pick::Edge(..))
}

/// Alles unter dem Mauszeiger, das Naheliegendste zuerst.
pub fn hits(d: &CadDoc, st: &State, eye: &Eye, at: Pos2) -> Vec<(Pick, V3)> {
    let (o, dir) = eye.ray(at);
    let clip = slab(d);
    let seen = |p: V3| clip.is_none_or(|(n, h)| dot(n, p) <= h + 1e-6);
    let free = matches!(d.mode, Mode::Measure(_));
    let bodies: Vec<_> = st.bodies.iter().filter(|b| !d.hidden(b.id) && (free || !d.locked(b.id))).collect();
    let face = bodies
        .iter()
        .filter_map(|b| {
            let s = &b.solid;
            (0..s.tris.len()).into_par_iter().with_min_len(4096).filter_map(|i| ray_tri(o, dir, s.tri(i)).filter(|t| *t > 0.0 && seen(mad(o, dir, *t))).map(|t| (t, i))).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(t, i)| (t, b.id, s.of[i]))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0));
    let front = face.map_or(f64::INFINITY, |f| f.0);
    let slack = eye.px() * 9.0;
    let near = |a: V3, b: V3| -> Option<(f32, V3)> {
        let (p, q) = (eye.to(a)?, eye.to(b)?);
        let v = q - p;
        let k = if v.length_sq() > 0.0 { ((at - p).dot(v) / v.length_sq()).clamp(0.0, 1.0) } else { 0.0 };
        // In der Perspektive liegt die Bildmitte einer Strecke nicht auf ihrer halben Länge.
        let (za, zb) = (eye.deep(a), eye.deep(b));
        let k3 = k as f64 * za / (zb - k as f64 * (zb - za));
        let w = math::lerp(a, b, k3.clamp(0.0, 1.0));
        (dot(sub(w, o), dir) <= front + slack && seen(w)).then_some(((p + v * k).distance(at), w))
    };
    let best = |v: Option<(f32, V3, Pick)>, n: Option<(f32, V3)>, p: &dyn Fn() -> Pick, reach: f32| match n {
        Some((x, w)) if x <= reach && v.as_ref().is_none_or(|v| x < v.0) => Some((x, w, p())),
        _ => v,
    };
    let mut out = vec![];
    let bounds = d.bounds();
    let mut a = None;
    for (r, p, q) in axes(d, st, &bounds) {
        a = best(a, near(p, q), &|| Pick::Axis(r.clone()), 6.0);
    }
    let mut pt = None;
    for (p, w) in dots(d, st) {
        pt = best(pt, near(w, w), &|| p.clone(), 9.0);
    }
    if matches!(active_want(d), Some(Want::Point | Want::Corner)) {
        for b in &bodies {
            for v in corners(&b.solid) {
                let w = b.solid.verts[v as usize];
                pt = best(pt, near(w, w), &|| Pick::Point(PointRef::corner(b.id, &b.solid, v)), 9.0);
            }
        }
    }
    let mut e = None;
    for b in &bodies {
        for (i, x) in b.solid.edges().iter().enumerate().filter(|e| !e.1.smooth) {
            for w in b.solid.edge_pts(x).windows(2) {
                e = best(e, near(w[0], w[1]), &|| Pick::Edge(b.id, i), 6.0);
            }
        }
    }
    let mut c = None;
    let mut reg = None;
    for (id, s) in st.sketches.iter().filter(|(id, _)| d.design.model.step(**id).is_some_and(|x| !x.hidden || active_want(d).is_some_and(|w| matches!(w, Want::Profile | Want::Path | Want::Spot | Want::Dots)))) {
        for cu in s.sketch.curves.keys() {
            for w in s.sketch.strokes(*cu).iter().flat_map(|l| l.windows(2)) {
                c = best(c, near(s.frame.at(w[0]), s.frame.at(w[1])), &|| Pick::Curve(*id, *cu), 6.0);
            }
        }
        if let Some(q) = eye.on(at, &s.frame) {
            let w = s.frame.at(q);
            let t = dot(sub(w, o), dir);
            if t <= front + slack && reg.as_ref().is_none_or(|r: &(f64, Pick, V3)| t < r.0) {
                if let Some(i) = s.regions.iter().position(|r| r.contains(q)) {
                    reg = Some((t, Pick::Region(*id, i), w));
                }
            }
        }
    }
    for x in [pt, a, c, e].into_iter().flatten() {
        out.push((x.2, x.1));
    }
    // Ebenen liegen im Bild über den Körpern. An Rand und Namen sind sie deshalb vor jeder Fläche zu treffen, die kleinen
    // Grundebenen eines größeren Modells überall. Erscheinen sie nur für einen Befehl von selbst, geht die Fläche vor.
    let grip = if d.origin { 6.0 } else { 2.5 };
    let (mut top, mut pl) = (vec![], vec![]);
    let all = planes(d, st, &bounds);
    let names = plane_names(eye, &all);
    for ((r, f, s), name) in all.into_iter().zip(names) {
        let edge = quad(&f, s).map(|v| eye.to(v));
        let rim = (0..4).any(|i| matches!((edge[i], edge[(i + 1) % 4]), (Some(a), Some(b)) if reach(at, a, b) <= grip));
        let name = name.is_some_and(|r| r.contains(at));
        let small = d.origin && matches!(r, PlaneRef::Xy | PlaneRef::Xz | PlaneRef::Yz) && math::len(bounds.size()) > s * 5.0;
        let q = eye.on(at, &f);
        let w = q.map_or(f.o, |q| f.at(q));
        let inside = q.is_some_and(|q| q[0].abs() <= s && q[1].abs() <= s);
        let far = dot(sub(w, o), dir);
        if rim || name || inside && small {
            top.push((far, Pick::Plane(r), w));
        } else if inside {
            pl.push((far, Pick::Plane(r), w));
        }
    }
    for l in [&mut top, &mut pl] {
        l.sort_by(|a: &(f64, Pick, V3), b| a.0.total_cmp(&b.0));
    }
    out.extend(top.into_iter().map(|p| (p.1, p.2)));
    if let Some((_, p, w)) = reg {
        out.push((p, w));
    }
    if let Some((t, b, f)) = face {
        out.push((Pick::Face(b, f), mad(o, dir, t)));
    }
    out.extend(pl.into_iter().map(|p| (p.1, p.2)));
    out
}
/// Abstand eines Punkts von einer Strecke im Fenster.
fn reach(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let v = b - a;
    let k = if v.length_sq() > 0.0 { ((p - a).dot(v) / v.length_sq()).clamp(0.0, 1.0) } else { 0.0 };
    (a + v * k).distance(p)
}
fn thing<'a>(p: &Pick, st: &'a State) -> Option<Thing<'a>> {
    Some(match p {
        Pick::Body(b) => Thing::Body(&st.body(*b).ok()?.solid),
        Pick::Face(b, f) => Thing::Face(&st.body(*b).ok()?.solid, *f),
        Pick::Edge(b, e) => Thing::Edge(&st.body(*b).ok()?.solid, *e),
        _ => return None,
    })
}
/// Zeilen mit den Maßen einer Auswahl.
pub fn facts(d: &CadDoc, p: &Pick) -> Vec<(&'static str, String)> {
    let st = d.here();
    let mut v = vec![];
    match p {
        Pick::Edge(b, e) => {
            if let Ok(b) = st.body(*b) {
                let (l, r) = inspect::edge_size(&b.solid, *e);
                v.push((t("Länge", "Length"), format!("{} mm", num(l))));
                if let Some(r) = r {
                    v.push((t("Radius", "Radius"), format!("{} mm", num(r))));
                    v.push((t("Durchmesser", "Diameter"), format!("{} mm", num(r * 2.0))));
                }
            }
        }
        Pick::Face(b, f) => {
            if let Ok(b) = st.body(*b) {
                v.push((t("Fläche", "Area"), format!("{} mm²", num(b.solid.face_area(*f)))));
                match b.solid.faces[*f as usize].surf {
                    Surf::Cylinder { r, .. } | Surf::Sphere { r, .. } => v.push((t("Durchmesser", "Diameter"), format!("{} mm", num(r * 2.0)))),
                    Surf::Torus { small, .. } => v.push((t("Radius", "Radius"), format!("{} mm", num(small)))),
                    _ => {}
                }
            }
        }
        Pick::Body(b) => {
            if let Ok(b) = st.body(*b) {
                let (m, s) = (b.solid.mass(), b.solid.bounds().size());
                let mat = d.look(b.id).map_or(0, |l| l.material);
                v.push((t("Größe", "Size"), format!("{} × {} × {} mm", num(s[0]), num(s[1]), num(s[2]))));
                if b.solid.is_open() {
                    v.push((t("Offene Fläche", "Open surface"), format!("{} cm²", num(m.area / 100.0))));
                    return v;
                }
                v.push((t("Volumen", "Volume"), super::space(m.volume)));
                v.push((t("Oberfläche", "Surface"), format!("{} cm²", num(m.area / 100.0))));
                v.push((t("Gewicht", "Weight"), super::weight(super::grams(m.volume, mat))));
            }
        }
        _ => {}
    }
    v
}

/// Abstand und Winkel zwischen zwei Auswahlen.
pub fn between(d: &CadDoc, a: &Pick, b: &Pick) -> Vec<(&'static str, String)> {
    let st = d.here();
    let (Some(x), Some(y)) = (thing(a, &st), thing(b, &st)) else { return vec![] };
    let g = inspect::gap(x, y);
    let mut v = vec![(t("Abstand", "Distance"), format!("{} mm", num(g.d)))];
    for (i, n) in ["X", "Y", "Z"].into_iter().enumerate() {
        v.push((n, format!("{} mm", num((g.b[i] - g.a[i]).abs()))));
    }
    if let Some(w) = g.angle {
        v.push((t("Winkel", "Angle"), format!("{}°", num(w))));
    }
    v
}

fn blend(a: &Camera, b: &Camera, k: f64) -> Camera {
    let m = |a: f64, b: f64| a + (b - a) * k;
    let turn = (b.yaw - a.yaw + math::PI).rem_euclid(math::TAU) - math::PI;
    Camera { target: math::lerp(a.target, b.target, k), yaw: a.yaw + turn * k, pitch: m(a.pitch, b.pitch), span: a.span * (b.span / a.span).powf(k), persp: b.persp }
}

enum Do {
    Run(CadCmd),
    Sketch(PlaneRef),
    Edit(u32),
    Toast(&'static str),
    Join(Pick, V3),
    Menu(menu::Job),
}

impl App {
    pub fn cad_view(&mut self, ui: &mut Ui) {
        let k = tk();
        let whole = ui.available_rect_before_wrap();
        crate::layout::backdrop(ui.painter(), whole);
        let blocked = self.dialog.is_some();
        let resp = ui.interact(whole, Id::unique("cad-view"), if blocked { Sense::hover() } else { Sense::click_and_drag() });
        let simple = self.set.simple;
        let clip = self.clip_full();
        let liked = self.liked();
        let mut todo = vec![];
        self.form_apply();
        let still = k.still;
        let free = self.free_rect(whole);
        // Mit vier Ansichten gilt die Maus der, über der sie steht; während eines Zugs bleibt es dieselbe.
        let panes = self.m().filter(|d| d.quad.is_some()).map(|_| split(free));
        let mouse = ui.input(|i| i.pointer.hover_pos().filter(|_| !i.pointer.any_down() && !i.pointer.any_released()));
        if let (Some(p), Some(d)) = (&panes, self.mm()) {
            if let (Some(q), Some(i)) = (&mut d.quad, mouse.and_then(|m| p.iter().position(|r| r.contains(m)))) {
                if q.at != i && d.goal.is_none() {
                    q.cams[q.at] = d.cam;
                    d.cam = q.cams[i];
                    q.at = i;
                }
            }
        }
        let at = self.m().and_then(|d| d.quad.as_ref()).map_or(0, |q| q.at);
        let r = panes.map_or(whole, |p| p[at]);
        self.ui.canvas = Some(r);
        let on_card = ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| self.cad.cards.iter().any(|c| c.contains(p)));
        if self.m().is_none() {
            return;
        }
        if matches!(self.m().map(|d| &d.mode), Some(Mode::Sheet(_))) {
            self.sheet_view(ui, &resp, whole);
            return self.mouse_taps(&resp);
        }
        self.shelf_drag(ui.ctx(), r);
        let carried = self.cad.shelf.drag.is_some();
        let mut card = self.cad.card.take();
        let fast = self.set.gpu;
        let printer = self.set.printer.clone();
        let (beam, last) = (self.cad.beam.clone(), self.cad.shot.clone());
        let Some(d) = self.mm() else { return };
        let ctx = ui.ctx().clone();
        d.play_tick(ctx.input(|i| i.time), &ctx);
        d.film_tick(ctx.input(|i| i.time), &ctx);
        d.bench_tick(&ctx, &printer);
        let playing = d.play.is_some() || d.film.as_ref().is_some_and(|f| f.since.is_some());
        let shown = d.shown();

        // Kamera
        let delta = ui.input(|i| i.pointer.delta());
        let sketching = matches!(d.mode, Mode::Sketch(_));
        let cube = if panes.is_some() { Rect::from_min_size(pos2(r.max.x - 76.0, r.min.y + 8.0), Vec2::splat(68.0)) } else { Rect::from_min_size(pos2(r.max.x - 112.0, r.min.y + 12.0), Vec2::splat(100.0)) };
        let on_cube = resp.hover_pos().is_some_and(|p| cube.contains(p));
        let grabbed = matches!(&d.mode, Mode::Form(f) if f.grab.is_some() || f.turn.is_some());
        let eye = Eye { cam: d.cam, r };
        // Was das Ziehen bewegt, legt die Mausbelegung fest. In Skizzen und auf Griffen gehört links dem Werkzeug.
        let left = resp.dragged_by(PointerButton::Primary);
        let mut way = None;
        if d.band.is_none() && resp.dragged() && !(left && grabbed) {
            let tool = left && (sketching || on_handle(d, &eye, &resp));
            way = mouse::drag(ui, &resp, Place::Model, tool, None);
            if way == Some(Job::Box) {
                if resp.drag_started() && !playing {
                    let base = if let Mode::Form(f) = &d.mode { d.design.before(f.id) } else { shown.clone() };
                    d.band = ui.input(|i| i.pointer.press_origin()).filter(|p| !cube.contains(*p) && super::band::fits(d, &base));
                }
                way = if d.band.is_some() { None } else { mouse::drag(ui, &resp, Place::Model, tool, way) };
            }
        }
        if let Some(j) = way.filter(|_| delta != Vec2::ZERO) {
            d.goal = None;
            if j == Job::Turn {
                d.cam.yaw -= delta.x as f64 * mouse::turn();
                d.cam.pitch = (d.cam.pitch + delta.y as f64 * mouse::turn()).clamp(-math::PI / 2.0, math::PI / 2.0);
            } else if j == Job::Zoom {
                let at = ui.input(|i| i.pointer.press_origin()).unwrap_or(r.center());
                zoom_at(&mut d.cam, r, at, 1.0 / f64::from(mouse::pull(delta)));
            } else {
                let [x, y, _] = d.cam.axes();
                let s = eye.px();
                d.cam.target = mad(mad(d.cam.target, x, -delta.x as f64 * s), y, delta.y as f64 * s);
            }
        }
        if resp.contains_pointer() && !blocked && !on_card {
            let (f, by) = mouse::wheel(ui, Place::Model);
            if (f - 1.0).abs() > 1e-4 {
                d.goal = None;
                zoom_at(&mut d.cam, r, resp.hover_pos().unwrap_or(r.center()), 1.0 / f64::from(f));
            }
            if by != Vec2::ZERO {
                d.goal = None;
                let ([x, y, _], s) = (d.cam.axes(), Eye { cam: d.cam, r }.px());
                d.cam.target = mad(mad(d.cam.target, x, -f64::from(by.x) * s), y, f64::from(by.y) * s);
            }
        }
        if let Some(g) = d.goal {
            let n = blend(&d.cam, &g, if still { 1.0 } else { 0.28 });
            let done = still || (math::dist(n.target, g.target) < g.span * 1e-3 && (n.span / g.span - 1.0).abs() < 1e-3 && (n.pitch - g.pitch).abs() < 1e-3 && ((n.yaw - g.yaw).sin()).abs() < 1e-3);
            d.cam = if done { g } else { n };
            if done {
                d.goal = None;
            }
            ctx.request_repaint();
        }
        let eye = Eye { cam: d.cam, r };
        let moving = way.is_some() || d.goal.is_some();

        // Treffen
        let base = match &d.mode {
            Mode::Form(f) => d.design.before(f.id),
            _ => shown.clone(),
        };
        let pointer = resp.hover_pos().filter(|p| r.contains(*p) && d.diff.is_none() && d.bench.as_ref().is_none_or(|b| b.drawn().is_none())).filter(|_| !on_cube && !blocked && !moving && !playing && !on_card && d.band.is_none());
        if carried {
            // Den Körper unter einer gezogenen Oberfläche hat sie selbst schon bestimmt.
        } else if !sketching {
            let found = pointer.map(|p| hits(d, &base, &eye, p)).unwrap_or_default();
            let want = active_want(d);
            let pick = match &d.mode {
                Mode::Form(f) if super::free::owns(f, &base) => None,
                Mode::Form(_) => want.and_then(|w| found.into_iter().find(|h| adapt(&h.0, w, &base).is_some())),
                Mode::Place => found.into_iter().find(|h| adapt(&h.0, Want::Plane, &base).is_some() && !matches!(h.0, Pick::Region(..))),
                Mode::Measure(_) => found.into_iter().find(|h| measurable(&h.0)),
                Mode::Join(_) | Mode::Mark(_) => found.into_iter().find(|h| matches!(h.0, Pick::Face(..) | Pick::Edge(..))),
                _ => found.into_iter().next(),
            };
            d.hover = pick.map(|(p, w)| match (&d.mode, p) {
                // Kurven stehen für ihre ganze Skizze, außer ein Schritt fragt genau danach.
                (Mode::Idle, Pick::Curve(s, _)) => (Pick::Sketch(s), w),
                (Mode::Form(_), p @ (Pick::Face(b, _) | Pick::Edge(b, _))) => (if matches!(want, Some(Want::Body | Want::Item)) { Pick::Body(b) } else { p }, w),
                (_, p) => (p, w),
            });
        } else {
            d.hover = None;
        }
        if d.hover.is_some() {
            ctx.set_cursor_icon(CursorIcon::PointingHand);
        }

        // Klicken
        let clicked = resp.clicked_by(PointerButton::Primary) && !on_cube && !playing;
        let double = resp.double_clicked_by(PointerButton::Primary) && !on_cube && !playing;
        let hover = d.hover.clone();
        match &mut d.mode {
            Mode::Sketch(_) => {}
            Mode::Place if clicked => {
                if let Some(Pick::Plane(p)) = hover.as_ref().and_then(|h| adapt(&h.0, Want::Plane, &base)) {
                    todo.push(Do::Sketch(p));
                }
            }
            Mode::Form(f) => {
                if let (true, Some((p, w)), false) = (clicked, &hover, super::free::owns(f, &base)) {
                    form::take(f, p, *w, &base);
                }
            }
            Mode::Measure(v) if clicked => {
                if let Some(h) = hover {
                    if v.len() >= 2 {
                        v.clear();
                    }
                    v.push(h);
                } else {
                    v.clear();
                }
                d.rev += 1;
            }
            Mode::Join(_) if clicked => {
                if let Some((p, w)) = hover {
                    todo.push(Do::Join(p, w));
                }
            }
            Mode::Idle if double => {
                if let Some((p, w)) = hover {
                    match p {
                        Pick::Sketch(s) | Pick::Curve(s, _) | Pick::Region(s, _) => todo.push(Do::Edit(s)),
                        // Erst der Körper, noch einmal doppelt das ganze Bauteil.
                        Pick::Face(b, _) | Pick::Edge(b, _) => d.sel = vec![(Pick::Body(b), w)],
                        Pick::Body(b) => d.sel = d.design.model.asm.owner(b).map(|c| (Pick::Comp(c), w)).into_iter().collect(),
                        Pick::Plane(PlaneRef::Made(i)) => todo.push(Do::Edit(i)),
                        _ => {}
                    }
                }
            }
            Mode::Idle if clicked => {
                d.note = None;
                let more = ui.input(|i| i.modifiers.shift || i.modifiers.command);
                match hover {
                    Some(h) => {
                        let at = d.sel.iter().position(|s| s.0 == h.0);
                        if !more {
                            d.sel.clear();
                        }
                        match at {
                            Some(i) if more => _ = d.sel.remove(i),
                            _ => d.sel.push(h),
                        }
                    }
                    None if !more => d.sel.clear(),
                    None => {}
                }
            }
            _ => {}
        }
        // Rechtsklick wählt, was darunter liegt, und öffnet die passenden Befehle.
        if !sketching {
            if resp.secondary_clicked() && !on_cube && !playing && matches!(d.mode, Mode::Idle) {
                d.aim(d.hover.clone());
                d.rev += 1;
            }
            let d = &*d;
            resp.context_menu(|ui| {
                let mut jobs = vec![];
                let first = d.sel.first().map(|p| &p.0);
                let l = match d.mode {
                    Mode::Idle if first.is_none() => [menu::list(d, None, clip), vec![menu::Entry::Line], menu::liked(&liked)].concat(),
                    Mode::Idle => menu::list(d, first, clip),
                    _ => menu::busy(d),
                };
                menu::show(ui, &l, simple, &mut jobs);
                todo.extend(jobs.into_iter().map(Do::Menu));
            });
        } else {
            if let (true, Some(m), Mode::Sketch(s)) = (resp.secondary_clicked() && !on_cube, resp.interact_pointer_pos(), &mut d.mode) {
                s.point_at(&eye, m);
            }
            let mut open = false;
            if let Mode::Sketch(s) = &d.mode {
                resp.context_menu(|ui| {
                    open = true;
                    let mut jobs = vec![];
                    menu::show(ui, &menu::drawn(s), simple, &mut jobs);
                    todo.extend(jobs.into_iter().map(Do::Menu));
                });
            }
            if let (true, Mode::Sketch(s)) = (open, &mut d.mode) {
                s.menu = true;
            }
        }

        // Bild
        let ppp = ctx.pixels_per_point() as f64;
        let shades: Vec<Pick> = match &d.mode {
            _ if playing => vec![],
            Mode::Form(f) => form::slots(&f.kind).iter().flat_map(|s| form::held(&f.kind, s.0, &base)).collect(),
            Mode::Measure(v) => v.iter().map(|p| p.0.clone()).collect(),
            _ => d.sel.iter().map(|p| p.0.clone()).collect(),
        };
        let quick = card.as_ref().is_some_and(|c| c.alive()) && fast;
        let fine = if moving && !quick { 1 } else { 2 };
        // Die Ansicht, in der gearbeitet wird, kommt zuletzt und liegt oben.
        let mut views: Vec<(usize, Rect, Camera)> = match (&d.quad, &panes) {
            (Some(q), Some(p)) => (0..4).filter(|i| *i != at).map(|i| (i, p[i], q.cams[i])).collect(),
            _ => vec![],
        };
        views.push((at, r, d.cam));
        let mut signs = vec![];
        for (pane, r, cam) in views {
        let size = [(r.width() as f64 * ppp).round().max(1.0) as usize, (r.height() as f64 * ppp).round().max(1.0) as usize];
        let key = Shown { cam, size, fine, rev: d.rev, flux: d.flux, hover: d.hover.as_ref().map(|h| h.0.clone()), sel: shades.clone(), look: k, section: d.section, play: d.play.map(|p| p.at) };
        let mut image = None;
        // Die gerenderte Ansicht gilt für das Modell selbst. Beim Bauen und Prüfen zählt das gewohnte Bild.
        let mut lit = false;
        if pane == at && d.lit() && let Some(mut l) = d.live.take() {
            l.look(d, beam.as_ref(), d.last_shot(&last), cam, size, &ctx);
            image = l.tex.as_ref().map(|t| t.id());
            lit = image.is_some();
            d.live = Some(l);
        }
        if let Some(c) = card.as_mut().filter(|_| quick && !lit) {
            // Ohne Blick und Bildgröße: davon hängt nicht ab, was auf der Grafikkarte liegt.
            let still = Shown { cam: Camera::default(), size: [0; 2], ..key.clone() };
            let now = Some((d.uid, key.clone()));
            image = if c.shown[pane] == now {
                c.image(pane)
            } else {
                let ready = c.holds(d.uid, &still) || c.load(d.uid, Some(still), &full(d, &shown, &base, &k, &shades)).is_some();
                if ready { c.draw(pane, &cam, size, &ground(d, &k)) } else { None }
            };
            c.shown[pane] = now.filter(|_| image.is_some());
            if image.is_some() {
                (d.tex[pane], d.key[pane]) = (None, None);
            }
        }
        if image.is_none() {
            if d.key[pane].as_ref() != Some(&key) || d.tex[pane].is_none() {
                let mut s = full(d, &shown, &base, &k, &shades);
                s.lines.extend(ground(d, &k));
                let p = render(&s, &cam, size[0], size[1], fine);
                let img = ColorImage::from_rgba_premultiplied(size, &p.rgba);
                match &mut d.tex[pane] {
                    Some(t) => t.set(img, TextureOptions::LINEAR),
                    None => d.tex[pane] = Some(ctx.load_texture("cad", img, TextureOptions::LINEAR)),
                }
                d.key[pane] = Some(key);
            }
            image = d.tex[pane].as_ref().map(|t| t.id());
        }
        let p = ui.painter().with_clip_rect(r);
        let eye = Eye { cam, r };
        canvases(d, &shown, &eye, &p, &ctx);
        if let Some(t) = image {
            p.image(t, r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        if lit {
            // Gewähltes ist im gerenderten Bild nicht zu erkennen, darum liegt es als Umriss darüber.
            let mut s = Scene::default();
            shades.iter().for_each(|x| outline(&mut s, x, &shown, &k, 2.0));
            d.hover.iter().for_each(|h| outline(&mut s, &h.0, &shown, &k, 1.5));
            p.extend(s.lines.iter().filter_map(|l| Some(Shape::line_segment([eye.to(l.a)?, eye.to(l.b)?], Stroke::new(l.width, k.accent2)))));
        }
        overlays(d, &base, &eye, &p, &shades);
        extras_ui(d, &eye, &p);
        let list = super::mark::paint(d, &|v| eye.to(v), &p, 1.0, d.note, None);
        if pane == at {
            signs = list;
        }
        if panes.is_some() {
            let on = pane == at;
            p.rect_stroke(r, 0.0, Stroke::new(if on { 2.0 } else { 1.0 }, if on { k.accent } else { k.border2 }), StrokeKind::Inside);
        }
        }
        if fine == 1 {
            // Nach der Bewegung noch einmal fein.
            ctx.request_repaint();
        }
        let p = ui.painter().with_clip_rect(r);
        handles_ui(d, &base, &eye, &p, &resp, ui);
        if !blocked && !playing {
            super::mark::work(d, &eye, &p, ui, &signs, clicked);
        }
        let vars = d.design.vars.clone();
        if let (Mode::Form(f), false, false) = (&mut d.mode, moving, blocked || playing) {
            form::spot_ui(f, &base, &eye, &vars, &ctx);
        }
        super::band::work(d, &base, &eye, &p, &resp);
        super::free::work(d, &base, &eye, &p, &resp, !on_cube && !blocked && !playing && !on_card);
        if let Some(b) = cube_ui(&d.cam, cube, &p, resp.hover_pos(), clicked || resp.clicked_by(PointerButton::Primary)) {
            let mut g = d.cam;
            g.look(b);
            d.goal = Some(g);
        }
        if !playing {
            measure_ui(d, &shown, &eye, &p);
        }
        if sketching {
            self.sketch_view(ui, &resp, &eye, moving);
        }
        self.cad.card = card;
        if !on_cube && !on_card {
            self.mouse_taps(&resp);
        }
        // Die Leiste steht immer in der Mitte der Zeichenfläche, egal, wo die Boxen gerade sind.
        self.view_bar(ui, whole, &mut todo);
        for x in todo {
            match x {
                Do::Run(c) => self.cad_run(c),
                Do::Sketch(p) => self.sketch_new(p),
                Do::Edit(i) => self.form_edit(i),
                Do::Toast(s) => self.toast(s),
                Do::Join(p, w) => self.join_pick(&(p, w)),
                Do::Menu(j) => self.cad_job(j),
            }
        }
    }

    /// Rechnet den offenen Schritt neu, wenn sich eine Angabe geändert hat.
    pub fn form_apply(&mut self) {
        let Some(d) = self.mm() else { return };
        let Mode::Form(f) = &mut d.mode else { return };
        if !std::mem::take(&mut f.stale) {
            return;
        }
        let base = d.design.before(f.id);
        form::auto_op(f, &base);
        if let Some(s) = d.design.model.step_mut(f.id) {
            s.kind = f.kind.clone();
        }
        d.design.update();
        d.rev += 1;
        d.check = None;
    }

    /// Kleine Leiste unten in der Ansicht, dazu Hinweise und der Schieber des Schnitts.
    fn view_bar(&mut self, ui: &mut Ui, r: Rect, todo: &mut Vec<Do>) {
        let k = tk();
        let simple = self.set.simple;
        let mut trace = self.cad.trace;
        let Some(d) = self.mm() else { return };
        let hint = match &d.mode {
            Mode::Place => Some(t("Ebene oder ebene Fläche für die Skizze anklicken", "Click a plane or flat face for the sketch").to_string()),
            Mode::Form(f) => super::free::help(f, &d.design.before(f.id)).or_else(|| active_want(d).map(form::want_text)).map(Into::into),
            Mode::Mark(m) => Some(super::mark::marking_hint(m).to_string()),
            Mode::Measure(_) => Some(t("Eine oder zwei Flächen, Kanten oder Körper anklicken", "Click one or two faces, edges or bodies").to_string()),
            Mode::Sketch(s) => Some(s.hint()),
            Mode::Join(j) => Some(match j.first {
                None => t("Stelle am beweglichen Teil anklicken", "Click the spot on the moving part").into(),
                Some(_) => t("Gegenstück anklicken", "Click the counterpart").into(),
            }),
            Mode::Idle if d.play.is_some() => d.marker().checked_sub(1).and_then(|i| d.design.model.steps.get(i)).map(|s| d.step_name(s)),
            Mode::Idle if d.design.model.steps.is_empty() => Some(t("Mit „Skizze erstellen“ beginnen oder einen Grundkörper setzen", "Start with “Create Sketch” or place a basic shape").to_string()),
            _ => None,
        };
        if let Some(h) = hint {
            let g = ui.painter().layout(h, FontId::proportional(12.5), k.text, (r.width() - 60.0).max(120.0));
            let b = Rect::from_center_size(pos2(r.center().x, r.min.y + 26.0), g.size() + vec2(24.0, 12.0));
            ui.painter().rect(b, k.rad(1.2), k.panel2.gamma_multiply(0.94), Stroke::new(1.0, k.border2), StrokeKind::Inside);
            ui.painter().galley(b.min + vec2(12.0, 6.0), g, k.text);
        }
        let icons: Vec<CadCmd> = [CadCmd::Home, CadCmd::Fit, CadCmd::Top, CadCmd::LookAt, CadCmd::Persp, CadCmd::Edges, CadCmd::Wire, CadCmd::Origin, CadCmd::Section, CadCmd::Explode, CadCmd::Quad, CadCmd::Live].into_iter().filter(|c| !simple || c.simple()).collect();
        let w = icons.len() as f32 * 30.0 + 12.0;
        let b = Rect::from_center_size(pos2(r.center().x, r.max.y - 28.0), vec2(w, 36.0));
        let show = |ui: &mut Ui, b: Rect, f: &mut dyn FnMut(&mut Ui)| {
            ui.painter().rect(b, k.rad(1.2), k.panel2.gamma_multiply(0.94), Stroke::new(1.0, k.border), StrokeKind::Inside);
            ui.interact(b, Id::unique(("bar", b.min.y as i32)), Sense::click_and_drag());
            let mut c = ui.new_child(UiBuilder::new().max_rect(b.shrink2(vec2(6.0, 0.0))).layout(Layout::left_to_right(Align::Center)));
            c.spacing_mut().item_spacing.x = 2.0;
            f(&mut c);
        };
        let on = |c: CadCmd, d: &CadDoc| match c {
            CadCmd::Persp => d.cam.persp,
            CadCmd::Edges => d.edges,
            CadCmd::Wire => d.wire,
            CadCmd::Origin => d.origin,
            CadCmd::Section => d.section.is_some(),
            CadCmd::Explode => d.apart,
            CadCmd::Quad => d.quad.is_some(),
            CadCmd::Live => d.live.is_some(),
            _ => false,
        };
        show(ui, b, &mut |ui| {
            for c in &icons {
                if icon_button(ui, c.icon(), 28.0, on(*c, d), c.name()).clicked() {
                    if *c == CadCmd::LookAt && d.sel.is_empty() {
                        todo.push(Do::Toast(t("Zuerst eine ebene Fläche oder Ebene wählen.", "Select a flat face or plane first.")));
                    } else {
                        todo.push(Do::Run(*c));
                    }
                }
            }
        });
        if !d.solo.is_empty() && matches!(d.mode, Mode::Idle) {
            let name = t("Isolieren beenden", "End Isolation");
            let wide = ui.painter().layout_no_wrap(name.into(), FontId::proportional(12.5), k.text).size().x + 28.0;
            show(ui, Rect::from_center_size(pos2(r.center().x, r.min.y + 26.0), vec2(wide, 32.0)), &mut |ui| {
                if ui.button(name).clicked() {
                    todo.push(Do::Menu(menu::Job::Solo));
                }
            });
        }
        if let Some(mut s) = d.section {
            let bounds = d.bounds();
            let b = Rect::from_center_size(pos2(r.center().x, r.max.y - 70.0), vec2(if simple { 360.0 } else { 540.0 }, 36.0));
            show(ui, b, &mut |ui| {
                for (i, n) in ["X", "Y", "Z"].iter().enumerate() {
                    if ui.selectable_label(s.axis == i, *n).clicked() {
                        (s.axis, s.at) = (i, bounds.center()[i]);
                    }
                }
                ui.spacing_mut().slider_width = 150.0;
                let (lo, hi) = (bounds.min[s.axis] - 0.01, bounds.max[s.axis] + 0.01);
                ui.add(Slider::new(&mut s.at, lo..=hi).suffix(" mm").max_decimals(1));
                if icon_button(ui, Icon::Swap, 26.0, s.flip, t("Andere Seite", "Other side")).clicked() {
                    s.flip = !s.flip;
                }
                if !simple {
                    ui.add_space(6.0);
                    let auto = pixelflop_cad::outline::fine(bounds.size().into_iter().fold(0.0, f64::max));
                    let mut v = if trace > 0.0 { trace } else { auto };
                    let x = ui.add(DragValue::new(&mut v).range(0.001..=10.0).speed(0.01).max_decimals(3).prefix("± ").suffix(" mm"));
                    if x.on_hover_text(t("So weit darf die Skizze vom Schnitt abweichen. Mehr glättet ein raues Netz.", "How far the sketch may stray from the section. More smooths a rough mesh.")).changed() {
                        trace = v;
                    }
                    if ui.button(t("Skizze", "Sketch")).on_hover_text(CadCmd::CutSketch.tip()).clicked() {
                        todo.push(Do::Run(CadCmd::CutSketch));
                    }
                }
            });
            if d.section != Some(s) {
                d.section = Some(s);
            }
        }
        let mut up = if d.section.is_some() { 112.0 } else { 70.0 };
        if let Some(l) = &d.live {
            let at = pos2(r.center().x, r.max.y - up);
            if d.lit() {
                let text = l.state();
                let name = t("Licht und Kamera …", "Light and Camera…");
                let wide = |s: &str| ui.painter().layout_no_wrap(s.into(), FontId::proportional(12.5), k.text).size().x;
                // Die Breite bleibt gleich, während die Zahlen laufen.
                let w = (wide(&text) + wide(name) + 52.0).max(390.0);
                show(ui, Rect::from_center_size(at, vec2(w, 34.0)), &mut |ui| {
                    ui.label(RichText::new(text.as_str()).size(12.5));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button(name).clicked() {
                            todo.push(Do::Run(CadCmd::Render));
                        }
                    });
                });
            } else {
                // Nur gemalt: Beim Skizzieren und Bauen gehen Klicks an dieser Stelle ins Modell.
                let g = ui.painter().layout_no_wrap(t("Gerenderte Ansicht ruht, solange du baust oder prüfst", "The rendered view pauses while you build or check").into(), FontId::proportional(12.5), k.muted);
                let b = Rect::from_center_size(at, g.size() + vec2(24.0, 12.0));
                ui.painter().rect(b, k.rad(1.2), k.panel2.gamma_multiply(0.94), Stroke::new(1.0, k.border2), StrokeKind::Inside);
                ui.painter().galley(b.min + vec2(12.0, 6.0), g, k.muted);
            }
            up += 42.0;
        }
        if d.apart {
            let b = Rect::from_center_size(pos2(r.center().x, r.max.y - up), vec2(360.0, 36.0));
            let (mut way, mut v) = (d.design.model.asm.apart, d.spread);
            show(ui, b, &mut |ui| {
                for (a, n) in [(Apart::Center, t("Mitte", "Center")), (Apart::X, "X"), (Apart::Y, "Y"), (Apart::Z, "Z")] {
                    if ui.selectable_label(way == a, n).clicked() {
                        way = a;
                    }
                }
                ui.spacing_mut().slider_width = 150.0;
                let x = ui.add(Slider::new(&mut v, 0.0..=2.0).show_value(false));
                x.widget_info(|| WidgetInfo::slider(true, v, t("Abstand der Teile", "Distance between parts")));
            });
            if way != d.design.model.asm.apart {
                d.design.edit(t("Explosionsrichtung", "Explosion direction"), |m| m.asm.apart = way);
                d.touch();
            }
            if v != d.spread {
                d.spread = v;
                d.pose();
            }
        }
        self.cad.trace = trace;
    }

    pub fn cad_keys(&mut self, ctx: &Context) {
        if self.dialog.is_some() || ctx.any_popup_open() {
            return;
        }
        let typing = ctx.text_edit_focused();
        let events = ctx.input(|i| i.events.clone());
        for e in events {
            if !typing && matches!(e, Event::Key { key: Key::Tab, .. }) {
                // Tab wechselt hier zwischen den Maßen und nicht zwischen den Knöpfen des Fensters.
                ctx.memory_mut(|m| m.move_focus(FocusDirection::None));
            }
            if !typing && self.sketch_typed(&e) {
                continue;
            }
            if !typing && matches!(self.m().map(|d| &d.mode), Some(Mode::Idle)) && self.body_key(&e) {
                continue;
            }
            let Event::Key { key, pressed: true, modifiers: m, repeat, .. } = e else { continue };
            let form = matches!(self.m().map(|d| &d.mode), Some(Mode::Form(_)));
            // Beim Umbenennen gehören Eingabe und Escape dem Textfeld.
            let own = self.cad.rename.is_none() && self.cad.naming.is_none() && (!typing || form);
            if own && matches!(key, Key::Enter | Key::Escape) {
                self.cad_enter(key == Key::Enter);
                continue;
            }
            if typing && !(m.command && matches!(key, Key::S | Key::N | Key::O | Key::W | Key::Q)) {
                continue;
            }
            let key = if key == Key::Equals { Key::Plus } else { key };
            // Tasten ohne Zusatz gehören zuerst den Werkzeugen des 3D-Bereichs.
            let sketching = matches!(self.m().map(|d| &d.mode), Some(Mode::Sketch(_)));
            let paper = matches!(self.m().map(|d| &d.mode), Some(Mode::Sheet(_)));
            let c = CadCmd::ALL.iter().copied().find(|c| c.shortcut() == Some(key) && c.draws() == sketching && (c.paper() == paper || c == &CadCmd::Drawing) && self.cad_shows(*c));
            if let Some(c) = c.filter(|_| !m.command && !m.alt && !m.shift) {
                if !repeat {
                    self.cad_run(c);
                }
                continue;
            }
            let hit = Cmd::all().into_iter().find(|c| c.shortcut().is_some_and(|(cm, k)| k == key && cm.command == m.command && cm.alt == m.alt && (cm.shift == m.shift || k == Key::Plus)));
            if let Some(c) = hit.filter(|c| m.command || !matches!(c, Cmd::QuickMask)) {
                if !repeat || matches!(c, Cmd::Undo | Cmd::Redo | Cmd::ZoomIn | Cmd::ZoomOut) {
                    self.run(if c == Cmd::New { Cmd::X(crate::more::Extra::NewModel) } else { c });
                }
                continue;
            }
            if !m.command && !m.alt && !repeat && matches!(key, Key::Backspace | Key::Delete) {
                self.run(Cmd::Clear);
            }
        }
    }
    pub(super) fn cad_enter(&mut self, ok: bool) {
        let Some(d) = self.mm() else { return };
        match &mut d.mode {
            Mode::Form(f) => {
                // Escape gibt beim freien Formen erst die Auswahl frei und wirft keine Arbeit weg.
                if !ok && (f.free.changed() || !f.free.grip.is_empty()) {
                    if f.free.grip.is_empty() {
                        self.toast(t("„Fertig“ übernimmt die Form, „Abbrechen“ verwirft sie.", "“Done” keeps the shape, “Cancel” discards it."));
                    } else {
                        f.free.grip = pixelflop_cad::cage::Grip::default();
                    }
                    return;
                }
                if ok && f.stale {
                    self.form_apply();
                }
                self.form_end(ok);
            }
            Mode::Sketch(s) => s.enter(ok),
            Mode::Sheet(e) => e.enter(ok),
            Mode::Idle => {
                if !ok {
                    d.play = None;
                    if d.diff.take().is_some() {
                        d.rev += 1;
                    }
                    d.sel.clear();
                    d.note = None;
                }
            }
            _ => {
                d.mode = Mode::Idle;
                d.rev += 1;
            }
        }
    }
}
/// Vier gleich große Felder mit schmaler Fuge.
fn split(r: Rect) -> [Rect; 4] {
    let (c, g) = (r.center(), 2.0);
    [
        Rect::from_min_max(r.min, c - Vec2::splat(g)),
        Rect::from_min_max(pos2(c.x + g, r.min.y), pos2(r.max.x, c.y - g)),
        Rect::from_min_max(pos2(r.min.x, c.y + g), pos2(c.x - g, r.max.y)),
        Rect::from_min_max(c + Vec2::splat(g), r.max),
    ]
}
/// Gelenke, Schwerpunkt und Nummern der Stückliste.
fn extras_ui(d: &CadDoc, eye: &Eye, p: &Painter) {
    let k = tk();
    if let Some((c, _)) = d.world.center.filter(|_| d.mass) {
        if let Some(q) = eye.to(c) {
            let r = 9.0;
            p.circle(q, r, Color32::WHITE, Stroke::new(1.5, Color32::BLACK));
            for a in [0.0f32, std::f32::consts::PI] {
                let arc = (0..=8).map(|i| { let w = a + i as f32 / 8.0 * std::f32::consts::FRAC_PI_2; q + vec2(w.cos(), w.sin()) * r });
                p.add(Shape::convex_polygon(std::iter::once(q).chain(arc).collect(), Color32::BLACK, Stroke::NONE));
            }
            tag(p, q - vec2(0.0, 22.0), t("Schwerpunkt", "Center of mass"));
        }
    }
    if let Some(q) = d.mark.filter(|_| !d.flat()).and_then(|m| eye.to(m)) {
        p.circle_stroke(q, 11.0, Stroke::new(4.0, Color32::from_black_alpha(140)));
        p.circle_stroke(q, 11.0, Stroke::new(2.0, k.danger));
        p.circle_filled(q, 2.5, k.danger);
    }
    let st = d.design.state();
    let mark = |spot: &Spot, m: &Map, c: Color32| {
        let Ok(f) = spot.frame(&st) else { return };
        let (o, n) = (m.at(f.o), m.dir(f.n()));
        let far = eye.px() * 34.0;
        if let (Some(a), Some(b), Some(q)) = (eye.to(mad(o, n, -far)), eye.to(mad(o, n, far)), eye.to(o)) {
            p.line_segment([a, b], Stroke::new(2.0, c));
            p.circle(q, 5.0, k.panel2, Stroke::new(2.0, c));
        }
    };
    let place = |c: u32| d.world.pose.maps.get(&c).copied().unwrap_or(Map::ONE);
    if let Mode::Join(j) = &d.mode {
        if let Some((b, s)) = &j.first {
            mark(s, &d.map(*b), k.accent2);
        }
    } else if !d.flat() {
        for (x, _) in &d.sel {
            if let Pick::Joint(j) = x {
                if let Some(j) = d.design.model.asm.joint(*j) {
                    mark(&j.at, &place(j.a), BRAND_CAP);
                }
            }
        }
    }
}
/// Zoomt so, dass der Punkt unter dem Zeiger stehen bleibt.
pub fn zoom_at(c: &mut Camera, r: Rect, at: Pos2, k: f64) {
    let f = Frame::on(c.target, c.axes()[2]);
    let old = Eye { cam: *c, r }.on(at, &f).map(|p| f.at(p));
    c.span = (c.span * k).clamp(0.05, 1e5);
    if let (Some(a), Some(b)) = (old, Eye { cam: *c, r }.on(at, &f).map(|p| f.at(p))) {
        c.target = math::add(c.target, sub(a, b));
    }
}
/// Umriss einer Auswahl als Linien über allem.
fn outline(s: &mut Scene, p: &Pick, st: &State, k: &Tokens, width: f32) {
    let mut add = |pts: &[V3]| s.lines.extend(pts.windows(2).map(|w| Line { a: w[0], b: w[1], color: rgba(k.accent2, 1.0), width, over: true }));
    match p {
        Pick::Edge(b, e) => {
            if let Some((b, e)) = st.body(*b).ok().and_then(|b| Some((b, b.solid.edges().get(*e)?))) {
                add(&b.solid.edge_pts(e));
            }
        }
        Pick::Face(b, f) => {
            if let Ok(b) = st.body(*b) {
                b.solid.edges().iter().filter(|e| e.faces.contains(f)).for_each(|e| add(&b.solid.edge_pts(e)));
            }
        }
        Pick::Body(b) => {
            if let Ok(b) = st.body(*b) {
                b.solid.edges().iter().filter(|e| !e.smooth).for_each(|e| add(&b.solid.edge_pts(e)));
            }
        }
        _ => {}
    }
}
fn poly(p: &Painter, eye: &Eye, pts: &[V3], fill: Color32, line: Stroke) {
    let v: Option<Vec<Pos2>> = pts.iter().map(|q| eye.to(*q)).collect();
    if let Some(v) = v {
        p.add(Shape::convex_polygon(v, fill, line));
    }
}
/// Füllt ein Profil einer Skizze.
pub fn fill_region(p: &Painter, eye: &Eye, f: &Frame, r: &pixelflop_cad::make::Region, c: Color32) {
    let pts: Option<Vec<Pos2>> = r.loops().flat_map(|l| l.pts.iter()).map(|q| eye.to(f.at(*q))).collect();
    let Some(pts) = pts else { return };
    let mut m = Mesh::default();
    pts.iter().for_each(|q| m.colored_vertex(*q, c));
    r.fill().iter().for_each(|t| m.add_triangle(t[0], t[1], t[2]));
    p.add(m);
}
fn overlays(d: &CadDoc, st: &State, eye: &Eye, p: &Painter, sel: &[Pick]) {
    let k = tk();
    let b = d.bounds();
    let hot = |x: &Pick| sel.contains(x) || d.hover.as_ref().is_some_and(|h| h.0 == *x);
    let all = planes(d, st, &b);
    let names = plane_names(eye, &all);
    for ((r, f, s), name) in all.into_iter().zip(names) {
        let c = match r {
            PlaneRef::Xy => AXES[2],
            PlaneRef::Xz => AXES[1],
            PlaneRef::Yz => AXES[0],
            _ => BRAND_CAP,
        };
        let on = hot(&Pick::Plane(r.clone()));
        poly(p, eye, &quad(&f, s), c.gamma_multiply(if on { 0.32 } else { 0.10 }), Stroke::new(if on { 2.0 } else { 1.0 }, c.gamma_multiply(if on { 0.95 } else { 0.5 })));
        if let Some(q) = name {
            p.text(q.center(), Align2::CENTER_CENTER, form::plane_name(&r), FontId::proportional(11.0), c.gamma_multiply(0.95));
        }
    }
    for (r, a, b) in axes(d, st, &b) {
        let c = match r {
            AxisRef::X => AXES[0],
            AxisRef::Y => AXES[1],
            AxisRef::Z => AXES[2],
            _ => BRAND_CAP,
        };
        let on = hot(&Pick::Axis(r));
        if let (Some(a), Some(b)) = (eye.to(a), eye.to(b)) {
            p.line_segment([a, b], Stroke::new(if on { 3.0 } else { 1.6 }, c));
        }
    }
    for (x, at) in dots(d, st) {
        let Some(q) = eye.to(at) else { continue };
        let on = hot(&x) || matches!(x, Pick::Step(i) if sel.contains(&Pick::Point(PointRef::Made(i))));
        let c = if on { k.accent2 } else if matches!(x, Pick::Step(_)) { BRAND_CAP } else { k.accent };
        p.circle(q, if on { 5.0 } else { 3.2 }, c, Stroke::new(1.0, k.panel2));
    }
    // Gewählte Punkte bleiben sichtbar, auch wenn gerade nach etwas anderem gefragt wird.
    for x in sel.iter().chain(d.hover.iter().map(|h| &h.0)) {
        if let Pick::Point(r) = x {
            if let Some(q) = st.point(r).ok().and_then(|w| eye.to(w)) {
                p.circle(q, 5.0, k.accent2, Stroke::new(1.5, k.panel2));
            }
        }
    }
    // Beim Nachbauen einer Punktwolke bleiben die Messpunkte sichtbar.
    if let Mode::Form(f) = &d.mode
        && let Kind::Cloud { blob, k: scale, .. } = &f.kind
        && let (Some(Blob::Cloud(c)), Ok(s)) = (d.design.model.blobs.get(blob), scale.get(&d.design.vars))
    {
        for w in c.p.iter().step_by(c.p.len() / 6000 + 1) {
            if let Some(q) = eye.to(w.map(|v| f64::from(v) * s)) {
                p.rect_filled(Rect::from_center_size(q, Vec2::splat(2.0)), 0.0, BRAND_CAP);
            }
        }
    }
    let choose = active_want(d) == Some(Want::Profile);
    for (id, s) in &st.sketches {
        let vis = d.seen(*id);
        if !choose && !vis {
            continue;
        }
        for (i, r) in s.regions.iter().enumerate() {
            let x = Pick::Region(*id, i);
            let h = d.hover.as_ref().is_some_and(|h| h.0 == x);
            let s2 = sel.contains(&x) || (sel.contains(&Pick::Sketch(*id)) && choose);
            let a = if h { 0.45 } else if s2 { 0.32 } else if choose { 0.10 } else { 0.0 };
            if a > 0.0 {
                fill_region(p, eye, &s.frame, r, k.accent.gamma_multiply(a));
            }
        }
        if choose && !vis {
            for c in s.sketch.curves.keys() {
                for l in s.sketch.strokes(*c) {
                    let l: Option<Vec<Pos2>> = l.iter().map(|q| eye.to(s.frame.at(*q))).collect();
                    p.add(Shape::line(l.unwrap_or_default(), Stroke::new(1.3, k.accent.gamma_multiply(0.7))));
                }
            }
        }
    }
}
/// Bildvorlagen hinter dem Modell, in Streifen zerlegt, damit die Perspektive stimmt.
fn canvases(d: &mut CadDoc, st: &State, eye: &Eye, p: &Painter, ctx: &Context) {
    for s in &d.design.model.steps {
        let Kind::Canvas { blob, at, width, opacity, .. } = &s.kind else { continue };
        let (false, Some(f), Some(Blob::Image(w, h, px))) = (s.hidden || s.off, st.planes.get(&s.id), d.design.model.blobs.get(blob)) else { continue };
        let tex = d.images.entry(*blob).or_insert_with(|| ctx.load_texture("vorlage", ColorImage::from_rgba_unmultiplied([*w, *h], px), TextureOptions::LINEAR));
        let v = &d.design.vars;
        let (x, y, bw) = (at[0].get(v).unwrap_or(0.0), at[1].get(v).unwrap_or(0.0), width.get(v).unwrap_or(100.0));
        let bh = bw * *h as f64 / *w as f64;
        let n = 12u32;
        let mut m = Mesh::with_texture(tex.id());
        let mut ok = true;
        for j in 0..=n {
            for i in 0..=n {
                let (a, b) = (i as f64 / n as f64, j as f64 / n as f64);
                match eye.to(f.at([x + (a - 0.5) * bw, y + (0.5 - b) * bh])) {
                    Some(q) => m.vertices.push(epaint::Vertex { pos: q, uv: pos2(a as f32, b as f32), color: Color32::WHITE.gamma_multiply_u8(*opacity) }),
                    None => ok = false,
                }
                if i > 0 && j > 0 {
                    let q = j * (n + 1) + i;
                    m.add_triangle(q - n - 2, q - n - 1, q);
                    m.add_triangle(q - n - 2, q, q - 1);
                }
            }
        }
        if ok {
            p.add(m);
        }
    }
}

pub const ARROW: f32 = 44.0;
/// Fuß und Spitze eines Griffs im Fenster.
fn arrow(h: &form::Handle, eye: &Eye) -> Option<(Pos2, Pos2)> {
    let a = eye.to(mad(h.o, h.dir, h.v))?;
    let b = eye.to(mad(h.o, h.dir, h.v + eye.px() * 40.0))?;
    let v = b - a;
    // Zeigt der Pfeil genau zum Betrachter, bleibt nur ein Punkt.
    (v.length() > 4.0).then(|| (a + v.normalized() * 6.0, a + v.normalized() * ARROW))
}
fn form_handles(d: &CadDoc, base: &State) -> Vec<form::Handle> {
    match &d.mode {
        Mode::Form(f) => form::handles(&f.kind, base, &d.design.vars),
        _ => vec![],
    }
}
pub fn handle_at(list: &[form::Handle], eye: &Eye, p: Pos2) -> Option<usize> {
    list.iter().enumerate().filter_map(|(i, h)| arrow(h, eye).map(|a| (i, pixelflop_cad::sketch::seg_dist([a.0.x as f64, a.0.y as f64], [a.1.x as f64, a.1.y as f64], [p.x as f64, p.y as f64])))).filter(|x| x.1 < 9.0).min_by(|a, b| a.1.total_cmp(&b.1)).map(|x| x.0)
}
fn on_handle(d: &CadDoc, eye: &Eye, resp: &Response) -> bool {
    let Mode::Form(f) = &d.mode else { return false };
    let from = resp.ctx.input(|i| i.pointer.press_origin());
    let base = d.design.before(f.id);
    f.grab.is_some() || from.is_some_and(|p| handle_at(&form_handles(d, &base), eye, p).is_some() || super::rings::holds(d, f, &base, eye, p) || super::free::holds(d, f, &base, eye, p))
}
/// Stelle auf der Achse eines Griffs, die dem Zeiger am nächsten ist.
pub fn along(h: &form::Handle, eye: &Eye, p: Pos2) -> Option<f64> {
    let (o, dir) = eye.ray(p);
    let w = sub(h.o, o);
    let (b, d, e) = (dot(h.dir, dir), dot(h.dir, w), dot(dir, w));
    let k = 1.0 - b * b;
    (k > 1e-4).then_some((b * e - d) / k)
}
fn handles_ui(d: &mut CadDoc, base: &State, eye: &Eye, p: &Painter, resp: &Response, ui: &Ui) {
    let k = tk();
    let list = form_handles(d, base);
    let Mode::Form(f) = &mut d.mode else { return };
    let mouse = resp.interact_pointer_pos().or(resp.hover_pos());
    if resp.drag_started_by(PointerButton::Primary) {
        if let Some(from) = ui.input(|i| i.pointer.press_origin()) {
            f.grab = handle_at(&list, eye, from).and_then(|i| along(&list[i], eye, from).map(|a| (i, list[i].v, a)));
        }
    }
    let hot = f.grab.map(|g| g.0).or_else(|| mouse.and_then(|m| handle_at(&list, eye, m)));
    if let (Some((i, v0, a0)), Some(m)) = (f.grab, mouse) {
        if let Some(a) = list.get(i).and_then(|h| along(h, eye, m)).filter(|_| resp.dragged_by(PointerButton::Primary)) {
            let step = nice(eye.px() * 3.0);
            let v = ((v0 + a - a0) / step).round() * step;
            if list.get(i).is_some_and(|h| (h.v - v).abs() > 1e-9) {
                let turned = list.len() == 1 && matches!(f.kind, Kind::Extrude { .. }) && v < 0.0;
                form::pull(&mut f.kind, i, v);
                if turned {
                    // Der Pfeil zeigt jetzt andersherum.
                    f.grab = Some((i, -v0, -a0));
                }
                f.stale = true;
                ui.ctx().request_repaint();
            }
        }
    }
    if !resp.dragged() {
        f.grab = None;
    }
    for (i, h) in list.iter().enumerate() {
        let on = hot == Some(i);
        let c = if list.len() >= 3 { AXES[(0..3).max_by(|a, b| h.dir[*a].abs().total_cmp(&h.dir[*b].abs())).unwrap_or(0)] } else if i == 1 { AXES[0] } else { k.accent };
        let c = if on { k.accent2 } else { c };
        let Some((b, v)) = draw_arrow(p, h, eye, c, on) else { continue };
        if on {
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
            if f.grab.is_some() {
                tag(p, b + v * 22.0, &format!("{} mm", num(h.v)));
            }
        }
    }
    let busy = hot.is_some();
    super::rings::work(d, base, eye, p, resp, ui, busy);
}
/// Zeichnet einen Pfeil; gibt Spitze und Richtung im Fenster.
pub fn draw_arrow(p: &Painter, h: &form::Handle, eye: &Eye, c: Color32, on: bool) -> Option<(Pos2, Vec2)> {
    let (a, b) = arrow(h, eye)?;
    let v = (b - a).normalized();
    p.line_segment([a, b - v * 8.0], Stroke::new(if on { 4.0 } else { 3.0 }, c));
    let n = vec2(-v.y, v.x) * 6.5;
    p.add(Shape::convex_polygon(vec![b + v * 3.0, b - v * 11.0 + n, b - v * 11.0 - n], c, Stroke::NONE));
    Some((b, v))
}
/// Beschriftung mit Hintergrund.
pub fn tag(p: &Painter, at: Pos2, s: &str) -> Rect {
    tag_in(p, at, s, tk().text)
}
pub fn tag_in(p: &Painter, at: Pos2, s: &str, col: Color32) -> Rect {
    let k = tk();
    let g = p.layout_no_wrap(s.into(), FontId::proportional(if col == k.text { 12.0 } else { 13.0 }), col);
    let r = Rect::from_center_size(at, g.size() + vec2(12.0, 6.0));
    p.rect(r, k.rad(0.6), k.panel2.gamma_multiply(0.95), Stroke::new(1.0, k.border2), StrokeKind::Inside);
    p.galley(r.min + vec2(6.0, 3.0), g, k.text);
    r
}
fn measure_ui(d: &CadDoc, st: &State, eye: &Eye, p: &Painter) {
    let Mode::Measure(v) = &d.mode else { return };
    let k = tk();
    if let [a, b] = v.as_slice() {
        if let (Some(x), Some(y)) = (thing(&a.0, st), thing(&b.0, st)) {
            let g = inspect::gap(x, y);
            if let (Some(p1), Some(p2)) = (eye.to(g.a), eye.to(g.b)) {
                p.line_segment([p1, p2], Stroke::new(2.0, k.accent2));
                [p1, p2].iter().for_each(|q| _ = p.circle_filled(*q, 4.0, k.accent2));
                let mut s = format!("{} mm", num(g.d));
                if let Some(w) = g.angle.filter(|w| *w > 0.01) {
                    s += &format!("  ·  {}°", num(w));
                }
                tag(p, p1.lerp(p2, 0.5) - vec2(0.0, 18.0), &s);
            }
        }
    } else if let [(x, at)] = v.as_slice() {
        if let (Some(q), Some(f)) = (eye.to(*at), facts(d, x).first()) {
            tag(p, q - vec2(0.0, 22.0), &format!("{}: {}", f.0, f.1));
        }
    }
}
/// Würfel oben rechts; ein Klick auf Fläche, Kante oder Ecke dreht die Ansicht dorthin.
fn cube_ui(cam: &Camera, r: Rect, p: &Painter, mouse: Option<Pos2>, clicked: bool) -> Option<V3> {
    let k = tk();
    let [x, y, z] = cam.axes();
    let s = r.width() * 0.29;
    let to = |v: V3| r.center() + vec2(dot(v, x) as f32, -dot(v, y) as f32) * s;
    let names = [t("RECHTS", "RIGHT"), t("LINKS", "LEFT"), t("HINTEN", "BACK"), t("VORN", "FRONT"), t("OBEN", "TOP"), t("UNTEN", "BOTTOM")];
    let mut hit = None;
    for (i, n) in names.iter().enumerate() {
        let a = i / 2;
        let g = if i % 2 == 0 { 1.0 } else { -1.0 };
        let mut dir = [0.0; 3];
        dir[a] = g;
        let front = dot(dir, z);
        if front <= 0.02 {
            continue;
        }
        let (mut u, mut v) = ([0.0; 3], [0.0; 3]);
        u[(a + 1) % 3] = 1.0;
        v[(a + 2) % 3] = 1.0;
        let c = |i: f64, j: f64| math::add(dir, math::add(math::mul(u, i), math::mul(v, j)));
        let q = [c(-1.0, -1.0), c(1.0, -1.0), c(1.0, 1.0), c(-1.0, 1.0)].map(to);
        // Umrechnung der Maus in die Fläche.
        let (o, e, f) = (to(dir), to(c(1.0, 0.0)) - to(dir), to(c(0.0, 1.0)) - to(dir));
        let det = e.x * f.y - e.y * f.x;
        let cell = mouse.and_then(|m| {
            let w = m - o;
            let (i, j) = ((w.x * f.y - w.y * f.x) / det, (e.x * w.y - e.y * w.x) / det);
            (det.abs() > 1.0 && i.abs() <= 1.0 && j.abs() <= 1.0).then_some([i, j].map(|t| if t > 0.6 { 1.0 } else if t < -0.6 { -1.0 } else { 0.0 }))
        });
        let shade = 0.55 + 0.45 * front as f32;
        p.add(Shape::convex_polygon(q.to_vec(), k.panel3.lerp_to_gamma(k.panel2, shade).gamma_multiply(0.96), Stroke::new(1.0, k.border2)));
        if let Some([i, j]) = cell {
            hit = Some(c(i, j));
            let part = |t: f64| if t == 0.0 { (-0.6, 0.6) } else if t > 0.0 { (0.6, 1.0) } else { (-1.0, -0.6) };
            let ((i0, i1), (j0, j1)) = (part(i), part(j));
            p.add(Shape::convex_polygon([c(i0, j0), c(i1, j0), c(i1, j1), c(i0, j1)].map(to).to_vec(), k.accent.gamma_multiply(0.45), Stroke::NONE));
        }
        if front > 0.35 {
            p.text(o, Align2::CENTER_CENTER, n, semibold(8.5), k.text.gamma_multiply(front as f32));
        }
    }
    for (a, c) in AXES.iter().enumerate() {
        let mut v = [-1.25; 3];
        let o = to(v);
        v[a] = 1.6;
        p.line_segment([o, to(v)], Stroke::new(1.6, *c));
        p.text(to(v), Align2::CENTER_CENTER, ["X", "Y", "Z"][a], semibold(9.0), *c);
    }
    hit.filter(|_| clicked)
}
/// Nur für Tests: Fensterpunkt einer Stelle im Raum.
pub fn screen(app: &App, p: V3) -> Option<Pos2> {
    Eye { cam: app.m()?.cam, r: app.ui.canvas? }.to(p)
}
/// Die aktive Zeile eines offenen Schritts setzen, etwa aus dem Browser.
pub fn feed(d: &mut CadDoc, p: Pick) -> bool {
    let Mode::Form(f) = &mut d.mode else { return false };
    let base = d.design.before(f.id);
    let _ = Part::Main;
    form::take(f, &p, [0.0; 3], &base)
}
