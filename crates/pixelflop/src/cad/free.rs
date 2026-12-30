//! Bedienung der freien Formen: ein Netz mit Ecken, Kanten und Flächen ziehen und mit dem Pinsel modellieren.

use super::form::{Form, Handle, Part, num_field};
use super::panels::toggle;
use super::view::{self, AXES, Eye, nice};
use super::CadDoc;
use crate::icons::Icon;
use crate::lang::{de, t};
use crate::mouse;
use crate::theme::tk;
use crate::widgets::{choice, hint, section, slider, slider_log};
use eframe::egui::*;
use pixelflop_cad::Error;
use pixelflop_cad::cage::{Cage, Grip, Rib, Start};
use pixelflop_cad::clay::{Stroke as Line, Tool, default_fine};
use pixelflop_cad::expr::Vars;
use pixelflop_cad::math::{Frame as Plane, *};
use pixelflop_cad::model::{Kind, State};
use pixelflop_cad::sketch::seg_dist;
use pixelflop_cad::solid::{Op, Solid, ray_tri};
use rayon::prelude::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Level {
    Vert,
    Edge,
    Face,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Act {
    Move,
    Size,
    Turn,
}
/// Handgriffe an der Auswahl eines Netzes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Job {
    Extrude,
    Inset,
    Slice,
    Sharp,
    Soft,
    Bridge,
    Fill,
    Flatten,
    Delete,
    Refine,
    All,
}
impl Job {
    const ALL: [Job; 11] = [Job::Extrude, Job::Inset, Job::Slice, Job::Sharp, Job::Soft, Job::Bridge, Job::Fill, Job::Flatten, Job::Delete, Job::Refine, Job::All];
    pub fn name(self) -> (&'static str, &'static str) {
        match self {
            Job::Extrude => (t("Herausziehen", "Extrude"), t("Flächen oder offene Kanten um ein Stück verlängern, danach am Pfeil ziehen", "Extend faces or open edges by a bit, then drag the arrow")),
            Job::Inset => (t("Einrücken", "Inset"), t("In jede gewählte Fläche eine kleinere setzen", "Put a smaller face into each selected one")),
            Job::Slice => (t("Teilen", "Split"), t("Einen Kantenzug quer zur gewählten Kante einfügen", "Insert an edge loop across the selected edge")),
            Job::Sharp => (t("Scharf", "Sharp"), t("Gewählte Kanten bleiben Knicke", "Selected edges stay creases")),
            Job::Soft => (t("Weich", "Soft"), t("Gewählte Kanten werden wieder rund", "Selected edges become round again")),
            Job::Bridge => (t("Verbinden", "Join"), t("Zwei Flächen durch einen Kanal oder zwei offene Ränder durch einen Streifen verbinden", "Connect two faces with a channel or two open rims with a strip")),
            Job::Fill => (t("Schließen", "Close"), t("Offene Ränder mit Flächen füllen", "Fill open rims with faces")),
            Job::Flatten => (t("Ebnen", "Flatten"), t("Die Auswahl in eine Ebene drücken", "Press the selection into a plane")),
            Job::Delete => (t("Löschen", "Delete"), t("Flächen entfernen oder Kanten auflösen", "Remove faces or dissolve edges")),
            Job::Refine => (t("Verfeinern", "Refine"), t("Jedes Feld in vier teilen, die Form bleibt gleich", "Split each field into four, the shape stays the same")),
            Job::All => (t("Alles wählen", "Select All"), t("Das ganze Netz wählen", "Select the whole cage")),
        }
    }
}

struct Grab {
    /// 0 bis 2 Achsen, 3 nach außen, 4 gleichmäßig.
    i: usize,
    from: f64,
    cage: Cage,
    o: V3,
    dir: V3,
}
/// Was beim Bearbeiten freier Formen neben dem Schritt selbst gemerkt wird.
pub struct Edit {
    pub level: Level,
    pub act: Act,
    pub grip: Grip,
    grab: Option<Grab>,
    past: Vec<Kind>,
    next: Vec<Kind>,
    start: Start,
    size: V3,
    n: [usize; 3],
    pub brush: Line,
    /// Letzte Stelle des laufenden Strichs im Fenster.
    live: Option<Pos2>,
    err: Option<Error>,
}
impl Default for Edit {
    fn default() -> Self {
        Edit { level: Level::Face, act: Act::Move, grip: Grip::default(), grab: None, past: vec![], next: vec![], start: Start::Box, size: [40.0; 3], n: [2; 3], brush: Line { k: 0.5, ..Line::default() }, live: None, err: None }
    }
}
/// Netz, mit dem ein neuer Schritt beginnt.
pub fn first() -> Cage {
    let e = Edit::default();
    Cage::start(e.start, e.size, e.n)
}
impl Edit {
    fn keep(&mut self, k: &Kind) {
        self.past.push(k.clone());
        self.next.clear();
        if self.past.len() > 60 {
            self.past.remove(0);
        }
        self.err = None;
    }
    pub fn changed(&self) -> bool {
        !self.past.is_empty()
    }
}
/// Zurück oder vor innerhalb des offenen Schritts. Gibt an, ob es etwas gab.
pub fn step(f: &mut Form, back: bool) -> bool {
    let e = &mut f.free;
    let (from, to) = if back { (&mut e.past, &mut e.next) } else { (&mut e.next, &mut e.past) };
    let Some(k) = from.pop() else { return false };
    to.push(std::mem::replace(&mut f.kind, k));
    (e.grab, e.live) = (None, None);
    tidy(f);
    f.stale = true;
    true
}
/// Wirft Ausgewähltes weg, das es im Netz nicht mehr gibt.
fn tidy(f: &mut Form) {
    let Kind::Cage { cage, .. } = &f.kind else { return };
    let (nv, nf, edges) = (cage.verts.len() as u32, cage.faces.len() as u32, cage.edges());
    let g = &mut f.free.grip;
    g.verts.retain(|v| *v < nv);
    g.faces.retain(|v| *v < nf);
    g.edges.retain(|e| edges.contains_key(e));
}
/// Gehört die Maus gerade dem Netz oder dem Pinsel und nicht einer Auswahlzeile?
pub fn owns(f: &Form, base: &State) -> bool {
    match &f.kind {
        Kind::Cage { op, .. } => *op == Op::New || f.part != Part::Targets,
        Kind::Clay { body, .. } => base.body(*body).is_ok(),
        _ => false,
    }
}
pub fn help(f: &Form, base: &State) -> Option<&'static str> {
    owns(f, base).then(|| match f.kind {
        Kind::Cage { .. } => t("Ecken, Kanten oder Flächen anklicken und an den Pfeilen ziehen. Umschalttaste wählt mehrere", "Click corners, edges or faces and drag the arrows. Shift selects several"),
        _ => t("Über den Körper streichen. Umschalttaste glättet, Strg oder Cmd kehrt um", "Brush over the body. Shift smooths, Ctrl or Cmd inverts"),
    })
}

pub fn run(f: &mut Form, j: Job) {
    let was = f.kind.clone();
    let (Kind::Cage { cage, .. }, e) = (&mut f.kind, &mut f.free) else { return };
    let size = len(Bounds::of(cage.verts.iter().copied()).size());
    let g = e.grip.clone();
    if g.is_empty() && !matches!(j, Job::Refine | Job::All | Job::Fill) {
        e.err = Some(Error::Pick);
        return;
    }
    let r = match j {
        Job::Extrude => cage.extrude(&g, nice(size * 0.06)).map(|g| e.grip = g),
        Job::Inset => cage.inset(&g, 0.3).map(|g| e.grip = g),
        Job::Slice => match g.edges.first() {
            Some(x) => cage.slice(*x, 0.5).map(|g| (e.grip, e.level) = (g, Level::Edge)),
            None => Err(Error::Pick),
        },
        Job::Sharp | Job::Soft => {
            cage.crease(&g, j == Job::Sharp);
            Ok(())
        }
        Job::Bridge => cage.bridge(&g).map(|()| e.grip = Grip::default()),
        Job::Fill => cage.fill(&g).map(|()| e.grip = Grip::default()),
        Job::Flatten => cage.flatten(&g),
        Job::Delete => cage.delete(&g).map(|()| e.grip = Grip::default()),
        Job::Refine => {
            if cage.faces.len() > 3000 {
                Err(Error::Size)
            } else {
                cage.refine();
                e.grip = Grip::default();
                Ok(())
            }
        }
        Job::All => {
            e.grip = match e.level {
                Level::Vert => Grip::vert(0..cage.verts.len() as u32),
                Level::Edge => Grip::edge(cage.edges().into_keys()),
                Level::Face => Grip::face(0..cage.faces.len() as u32),
            };
            return;
        }
    };
    match r {
        Ok(()) => {
            e.keep(&was);
            f.stale = true;
        }
        Err(x) => {
            f.kind = was;
            f.free.err = Some(x);
        }
    }
}

fn mirror_ui(ui: &mut Ui, m: &mut [bool; 3]) -> bool {
    let mut hit = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new(t("Spiegeln", "Mirror")).size(12.5).color(tk().muted)).on_hover_text(t("Spiegelbildlich durch den Ursprung arbeiten", "Work mirrored through the origin"));
        for (i, n) in ["X", "Y", "Z"].iter().enumerate() {
            hit |= crate::widgets::tick(ui, &mut m[i], *n).changed();
        }
    });
    hit
}
/// Felder im Aufgabenfenster.
pub fn ui(ui: &mut Ui, f: &mut Form, v: &Vars, st: &State) {
    match f.kind {
        Kind::Cage { .. } => cage_ui(ui, f),
        Kind::Clay { .. } => clay_ui(ui, f, v, st),
        _ => {}
    }
}
fn cage_ui(ui: &mut Ui, f: &mut Form) {
    let k = tk();
    let mut job = None;
    let was = f.kind.clone();
    let (Kind::Cage { cage, fine, .. }, e) = (&mut f.kind, &mut f.free) else { return };
    if f.fresh && !e.changed() && e.grip.is_empty() {
        section(ui, t("Ausgangsform", "Start Shape"));
        let mut hit = choice(ui, "cage-start", &mut e.start, &[(Start::Box, t("Quader", "Box")), (Start::Ball, t("Kugel", "Sphere")), (Start::Cylinder, t("Zylinder", "Cylinder")), (Start::Ring, t("Ring", "Torus")), (Start::Sheet, t("Offene Fläche", "Open surface"))], 200.0);
        if hit {
            e.n = match e.start {
                Start::Cylinder => [8, 1, 2],
                Start::Ring => [8, 1, 4],
                _ => [2; 3],
            };
            e.size = if e.start == Start::Ring { [60.0, 60.0, 15.0] } else { [40.0; 3] };
        }
        let row = |ui: &mut Ui, name: &str, add: &mut dyn FnMut(&mut Ui)| {
            ui.horizontal(|ui| {
                ui.add_sized([70.0, 20.0], Label::new(RichText::new(name).size(12.5).color(k.muted)));
                add(ui);
            });
        };
        row(ui, t("Größe", "Size"), &mut |ui| {
            let n = if e.start == Start::Sheet { 2 } else { 3 };
            // Für drei Einheiten ist die Box zu schmal, eine am Ende genügt.
            e.size.iter_mut().take(n).enumerate().for_each(|(i, s)| hit |= ui.add(DragValue::new(s).range(0.5..=2000.0).speed(0.5).max_decimals(2).suffix(if i + 1 == n { " mm" } else { "" })).changed());
        });
        row(ui, t("Felder", "Fields"), &mut |ui| {
            for (i, n) in e.n.iter_mut().enumerate() {
                let (low, on) = match e.start {
                    Start::Box | Start::Ball => (1, true),
                    Start::Cylinder => (if i == 0 { 3 } else { 1 }, i != 1),
                    Start::Ring => (3, i != 1),
                    Start::Sheet => (1, i < 2),
                };
                if on {
                    hit |= ui.add(DragValue::new(n).range(low..=16).speed(0.1)).changed();
                }
            }
        });
        if hit {
            *cage = Cage { mirror: cage.mirror, ..Cage::start(e.start, e.size, e.n) };
            e.grip = Grip::default();
        }
    }
    section(ui, t("Auswahl", "Select"));
    ui.horizontal_wrapped(|ui| {
        for (l, n, i) in [(Level::Vert, t("Ecken", "Corners"), Icon::CadCorner), (Level::Edge, t("Kanten", "Edges"), Icon::CadChamfer), (Level::Face, t("Flächen", "Faces"), Icon::CadPush)] {
            if toggle(ui, i, n, e.level == l) {
                if e.level != l {
                    e.grip = Grip::default();
                }
                e.level = l;
                f.part = Part::Main;
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        for (a, n, i) in [(Act::Move, t("Bewegen", "Move"), Icon::Move), (Act::Size, t("Größe", "Size"), Icon::CadScale), (Act::Turn, t("Drehen", "Rotate"), Icon::CadRevolve)] {
            if toggle(ui, i, n, e.act == a) {
                e.act = a;
            }
        }
    });
    if let Some((o, _)) = cage.pivot(&e.grip) {
        ui.horizontal(|ui| {
            for (i, n) in ["X", "Y", "Z"].iter().enumerate() {
                let mut x = o[i];
                let r = ui.add(DragValue::new(&mut x).speed(0.1).max_decimals(2).prefix(format!("{n} ")).suffix(" mm"));
                if r.changed() {
                    cage.shift(&e.grip, &|mut p| {
                        p[i] += x - o[i];
                        p
                    });
                }
                // Ein ganzer Zug am Feld ist ein Schritt zurück.
                if r.drag_started() || (r.changed() && !r.dragged()) {
                    e.keep(&was);
                }
            }
        });
    }
    ui.horizontal_wrapped(|ui| {
        // Ohne Auswahl bleibt nur, was ohne sie Sinn ergibt.
        for j in Job::ALL.into_iter().filter(|j| !e.grip.is_empty() || matches!(j, Job::Refine | Job::All | Job::Fill)) {
            let (n, tip) = j.name();
            if ui.button(n).on_hover_text(tip).clicked() {
                job = Some(j);
            }
        }
    });
    if let Some(x) = &e.err {
        ui.add(Label::new(RichText::new(crate::lang::msg(x.message(de()))).size(12.0).color(k.danger)).wrap());
    }
    mirror_ui(ui, &mut cage.mirror);
    ui.horizontal(|ui| {
        let l = ui.label(t("Feinheit", "Fineness"));
        ui.add(Slider::new(fine, 1..=5)).labelled_by(l.id);
    });
    if let Some(j) = job {
        run(f, j);
    }
}
fn clay_ui(ui: &mut Ui, f: &mut Form, v: &Vars, st: &State) {
    let (Kind::Clay { body, fine, strokes }, e) = (&mut f.kind, &mut f.free) else { return };
    let Ok(b) = st.body(*body) else { return };
    let size = len(b.solid.bounds().size());
    let brush = &mut e.brush;
    if brush.r <= 0.0 {
        brush.r = nice(size * 0.05);
    }
    ui.horizontal_wrapped(|ui| {
        for (x, n, i) in [
            (Tool::Pull, t("Auftragen", "Add"), Icon::ClayAdd),
            (Tool::Inflate, t("Aufblasen", "Inflate"), Icon::ClayPuff),
            (Tool::Smooth, t("Glätten", "Smooth"), Icon::ClaySoft),
            (Tool::Flatten, t("Ebnen", "Flatten"), Icon::ClayFlat),
            (Tool::Pinch, t("Kneifen", "Pinch"), Icon::ClayPinch),
            (Tool::Crease, t("Rille", "Groove"), Icon::ClayLine),
            (Tool::Grab, t("Greifen", "Grab"), Icon::ClayGrab),
        ] {
            if toggle(ui, i, n, brush.tool == x) {
                brush.tool = x;
            }
        }
    });
    let mut r = brush.r as f32;
    if slider_log(ui, t("Größe", "Size"), &mut r, (size * 0.004) as f32..=(size * 0.4) as f32, "mm").changed() {
        brush.r = f64::from(r);
    }
    let mut k = brush.k as f32 * 100.0;
    slider(ui, t("Stärke", "Strength"), &mut k, 1.0..=100.0, "%");
    brush.k = f64::from(k) / 100.0;
    crate::widgets::tick(ui, &mut brush.flip, t("Umkehren", "Invert"));
    mirror_ui(ui, &mut brush.mirror);
    num_field(ui, t("Feinheit", "Fineness"), fine, v, "mm", &mut false);
    if fine.get(v) == Ok(0.0) {
        hint(ui, &format!("{} {} mm", t("Von selbst:", "Automatic:"), super::num(default_fine(&b.solid))));
    }
    hint(ui, &format!("{}: {}", t("Striche", "Strokes"), strokes.len()));
}

/// Trifft der Zeiger den bearbeiteten Körper? Stelle und Normale.
fn touch(d: &CadDoc, f: &Form, eye: &Eye, at: Pos2) -> Option<(V3, V3)> {
    let Kind::Clay { body, .. } = &f.kind else { return None };
    let st = d.design.state();
    let s: &Solid = &st.body(*body).ok()?.solid;
    let (o, dir) = eye.ray(at);
    let (h, i) = (0..s.tris.len()).into_par_iter().with_min_len(4096).filter_map(|i| ray_tri(o, dir, s.tri(i)).map(|h| (h, i))).min_by(|a, b| a.0.total_cmp(&b.0))?;
    let n = s.tri_normal(i);
    Some((mad(o, dir, h), if dot(n, dir) > 0.0 { mul(n, -1.0) } else { n }))
}
/// Pfeile an der Auswahl.
fn arrows(f: &Form) -> Vec<Handle> {
    let Kind::Cage { cage, .. } = &f.kind else { return vec![] };
    let Some((o, n)) = cage.pivot(&f.free.grip) else { return vec![] };
    let mut l: Vec<Handle> = (0..3).map(|i| Handle { o, dir: std::array::from_fn(|k| f64::from(u8::from(k == i))), v: 0.0 }).collect();
    if f.free.act == Act::Move && n.iter().all(|x| x.abs() < 0.995) {
        l.push(Handle { o, dir: n, v: 0.0 });
    }
    l
}
fn ring(h: &Handle, eye: &Eye) -> Vec<Pos2> {
    let f = Plane::on(h.o, h.dir);
    (0..=48).filter_map(|i| { let a = TAU * f64::from(i) / 48.0; eye.to(f.at([a.cos() * eye.px() * 62.0, a.sin() * eye.px() * 62.0])) }).collect()
}
fn far(l: &[Pos2], m: Pos2) -> f64 {
    let q = |p: Pos2| [f64::from(p.x), f64::from(p.y)];
    l.windows(2).map(|w| seg_dist(q(w[0]), q(w[1]), q(m))).fold(f64::INFINITY, f64::min)
}
fn handle_at(f: &Form, eye: &Eye, m: Pos2) -> Option<usize> {
    let l = arrows(f);
    if f.free.act == Act::Size && l.first().and_then(|h| eye.to(h.o)).is_some_and(|p| p.distance(m) < 9.0) {
        return Some(4);
    }
    if f.free.act == Act::Turn {
        return l.iter().enumerate().map(|(i, h)| (i, far(&ring(h, eye), m))).filter(|x| x.1 < 7.0).min_by(|a, b| a.1.total_cmp(&b.1)).map(|x| x.0);
    }
    view::handle_at(&l, eye, m)
}
/// Beginnt an dieser Stelle ein Zug am Netz oder ein Strich statt einer Drehung der Ansicht?
pub fn holds(d: &CadDoc, f: &Form, base: &State, eye: &Eye, from: Pos2) -> bool {
    f.free.grab.is_some() || f.free.live.is_some() || (owns(f, base) && (handle_at(f, eye, from).is_some() || touch(d, f, eye, from).is_some()))
}
/// Was unter dem Zeiger liegt.
fn find(cage: &Cage, level: Level, eye: &Eye, m: Pos2) -> Option<Grip> {
    let (o, dir) = eye.ray(m);
    let p: Vec<Option<Pos2>> = cage.verts.iter().map(|v| eye.to(*v)).collect();
    let front: Vec<bool> = (0..cage.faces.len() as u32).map(|f| dot(cage.normal(f), dir) < 0.0).collect();
    let deep = |q: V3| dot(sub(q, o), dir);
    // Zugewandtes zuerst, dann das Nächste.
    let best = |l: &mut dyn Iterator<Item = (bool, f64, Grip)>| l.min_by(|a, b| b.0.cmp(&a.0).then(a.1.total_cmp(&b.1))).map(|x| x.2);
    match level {
        Level::Vert => {
            let mut near = vec![false; p.len()];
            cage.faces.iter().zip(&front).filter(|x| *x.1).for_each(|(f, _)| f.iter().for_each(|v| near[*v as usize] = true));
            best(&mut (0..p.len()).filter_map(|i| Some((near[i], f64::from(p[i]?.distance(m)), Grip::vert([i as u32])))).filter(|x| x.1 < 11.0))
        }
        Level::Edge => best(&mut cage.edges().into_iter().filter_map(|(e, f)| Some((f.iter().any(|f| front[*f as usize]), far(&[p[e[0] as usize]?, p[e[1] as usize]?], m), Grip::edge([e])))).filter(|x| x.1 < 9.0)),
        Level::Face => best(&mut (0..cage.faces.len()).filter_map(|i| {
            let l: Vec<V2> = cage.faces[i].iter().map(|v| p[*v as usize].map(|q| [f64::from(q.x), f64::from(q.y)])).collect::<Option<_>>()?;
            pixelflop_cad::make::inside(&l, [f64::from(m.x), f64::from(m.y)]).then(|| (front[i], deep(cage.middle(i as u32)), Grip::face([i as u32])))
        })),
    }
}
fn swap<T: Ord + Copy>(a: &mut std::collections::BTreeSet<T>, b: &std::collections::BTreeSet<T>) {
    b.iter().for_each(|x| if !a.remove(x) { a.insert(*x); });
}
/// Zeichnet Netz und Pinsel und verarbeitet die Maus. `on` ist falsch, wenn der Zeiger etwas anderem gehört.
pub fn work(d: &mut CadDoc, base: &State, eye: &Eye, p: &Painter, resp: &Response, on: bool) {
    if !matches!(&d.mode, super::Mode::Form(f) if owns(f, base)) {
        return;
    }
    let super::Mode::Form(mut f) = std::mem::take(&mut d.mode) else { return };
    match f.kind {
        Kind::Cage { .. } => cage_work(&mut f, eye, p, resp, on),
        Kind::Clay { .. } => clay_work(d, &mut f, eye, p, resp, on),
        _ => {}
    }
    d.mode = super::Mode::Form(f);
}
fn cage_work(f: &mut Form, eye: &Eye, p: &Painter, resp: &Response, on: bool) {
    let k = tk();
    let ctx = resp.ctx.clone();
    let mouse = resp.interact_pointer_pos().or(resp.hover_pos()).filter(|_| on || f.free.grab.is_some());
    let (origin, more) = ctx.input(|i| (i.pointer.press_origin(), i.modifiers.shift || i.modifiers.command));
    let alt = mouse::taken(&ctx, mouse::Place::Model);
    let list = arrows(f);
    let angle = |m: Pos2, o: V3| eye.to(o).map(|c| f64::from((m - c).angle()));
    // Zug beginnen
    if resp.drag_started_by(PointerButton::Primary) && on && !alt {
        if let Some((i, from)) = origin.and_then(|m| Some((handle_at(f, eye, m)?, m))) {
            let h = list[i.min(list.len() - 1)];
            let a = match (f.free.act, i) {
                (_, 4) => Some(f64::from(from.x)),
                (Act::Turn, _) => angle(from, h.o),
                _ => view::along(&h, eye, from),
            };
            if let (Some(a), Kind::Cage { cage, .. }) = (a, &f.kind) {
                f.free.grab = Some(Grab { i, from: a, cage: cage.clone(), o: h.o, dir: h.dir });
                let was = f.kind.clone();
                f.free.keep(&was);
            }
        }
    }
    let mut note = None;
    if let (Some(g), Some(m), Kind::Cage { cage, .. }) = (&f.free.grab, mouse, &mut f.kind) {
        let h = Handle { o: g.o, dir: g.dir, v: 0.0 };
        let mut new = g.cage.clone();
        let grip = &f.free.grip;
        match f.free.act {
            Act::Move => {
                if let Some(a) = view::along(&h, eye, m) {
                    let s = nice(eye.px() * 3.0);
                    let v = ((a - g.from) / s).round() * s;
                    new.shift(grip, &|p| mad(p, g.dir, v));
                    note = Some(format!("{} mm", super::num(v)));
                }
            }
            Act::Size => {
                let reach = eye.px() * f64::from(view::ARROW);
                let s = if g.i == 4 { 1.0 + (f64::from(m.x) - g.from) / 100.0 } else { view::along(&h, eye, m).map_or(1.0, |a| (reach + a - g.from) / reach) };
                let s = ((s * 20.0).round() / 20.0).max(0.0);
                new.shift(grip, &|p| {
                    let q = sub(p, g.o);
                    if g.i == 4 { mad(g.o, q, s) } else { mad(p, g.dir, dot(q, g.dir) * (s - 1.0)) }
                });
                note = Some(format!("{} %", super::num(s * 100.0)));
            }
            Act::Turn => {
                if let Some(a) = angle(m, g.o) {
                    // Im Fenster zeigt y nach unten, darum dreht sich der Sinn um.
                    let side = if dot(g.dir, eye.ray(m).1) < 0.0 { -1.0 } else { 1.0 };
                    let mut w = (a - g.from) * side;
                    w -= TAU * (w / TAU).round();
                    let w = (w.to_degrees() / 5.0).round() * 5.0;
                    let (s, c) = w.to_radians().sin_cos();
                    new.shift(grip, &|p| {
                        let q = sub(p, g.o);
                        add(g.o, add(add(mul(q, c), mul(cross(g.dir, q), s)), mul(g.dir, dot(g.dir, q) * (1.0 - c))))
                    });
                    note = Some(format!("{} °", super::num(w)));
                }
            }
        }
        if new != *cage {
            *cage = new;
            f.stale = true;
            ctx.request_repaint();
        }
    }
    if !resp.dragged() {
        f.free.grab = None;
    }
    let held = f.free.grab.as_ref().map(|g| g.i);
    let hot = held.or_else(|| mouse.and_then(|m| handle_at(f, eye, m)));
    let Kind::Cage { cage, .. } = &f.kind else { return };
    let over = if hot.is_none() && !resp.dragged() { mouse.and_then(|m| find(cage, f.free.level, eye, m)) } else { None };
    // Auswählen; ein Doppelklick auf eine Kante nimmt den ganzen Zug.
    if resp.clicked_by(PointerButton::Primary) && on && hot.is_none() {
        let e = &mut f.free;
        match &over {
            Some(g) if resp.double_clicked() && e.level == Level::Edge => {
                e.grip.edges.extend(g.edges.first().map(|x| cage.run(*x)).unwrap_or_default());
            }
            Some(g) if more => {
                swap(&mut e.grip.verts, &g.verts);
                swap(&mut e.grip.edges, &g.edges);
                swap(&mut e.grip.faces, &g.faces);
            }
            Some(g) => e.grip = g.clone(),
            None if !more => e.grip = Grip::default(),
            None => {}
        }
    }
    // Netz
    let q: Vec<Option<Pos2>> = cage.verts.iter().map(|v| eye.to(*v)).collect();
    let g = &f.free.grip;
    let has = |a: &Grip, i: u32| a.faces.contains(&i);
    for (i, l) in cage.faces.iter().enumerate() {
        let (sel, hov) = (has(g, i as u32), over.as_ref().is_some_and(|o| has(o, i as u32)));
        if sel || hov {
            if let Some(l) = l.iter().map(|v| q[*v as usize]).collect::<Option<Vec<_>>>() {
                // Vielecke können im Fenster eingebuchtet sein, darum in Dreiecken.
                let mut m = Mesh::default();
                let c = k.accent.gamma_multiply(if sel { 0.45 } else { 0.22 });
                l.iter().for_each(|x| m.colored_vertex(*x, c));
                (1..l.len() as u32 - 1).for_each(|j| m.add_triangle(0, j, j + 1));
                p.add(m);
            }
        }
    }
    let (_, dir) = eye.ray(eye.r.center());
    let front: Vec<bool> = (0..cage.faces.len() as u32).map(|f| dot(cage.normal(f), dir) < 0.0).collect();
    let pick = |e: &Rib| g.edges.contains(e);
    for (e, l) in cage.edges() {
        let (Some(a), Some(b)) = (q[e[0] as usize], q[e[1] as usize]) else { continue };
        let near = l.iter().any(|f| front[*f as usize]);
        let hov = over.as_ref().is_some_and(|o| o.edges.contains(&e));
        let (w, c) = if pick(&e) || hov { (3.0, k.accent2) } else if cage.sharp.contains(&e) { (2.4, Color32::from_rgb(240, 140, 50)) } else { (1.2, k.accent) };
        p.line_segment([a, b], Stroke::new(w, c.gamma_multiply(if near { 0.95 } else { 0.3 })));
    }
    if f.free.level == Level::Vert {
        for (i, x) in q.iter().enumerate() {
            let on = g.verts.contains(&(i as u32)) || over.as_ref().is_some_and(|o| o.verts.contains(&(i as u32)));
            if let Some(x) = x {
                p.circle(*x, if on { 5.0 } else { 3.4 }, if on { k.accent2 } else { k.accent }, Stroke::new(1.0, k.panel2));
            }
        }
    }
    // Griffe
    let list = arrows(f);
    if f.free.act == Act::Turn {
        for (i, h) in list.iter().enumerate() {
            p.add(Shape::line(ring(h, eye), Stroke::new(if hot == Some(i) { 4.0 } else { 2.4 }, if hot == Some(i) { k.accent2 } else { AXES[i.min(2)] })));
        }
    } else {
        for (i, h) in list.iter().enumerate() {
            view::draw_arrow(p, h, eye, if hot == Some(i) { k.accent2 } else if i < 3 { AXES[i] } else { k.accent }, hot == Some(i));
        }
        if let Some(c) = list.first().filter(|_| f.free.act == Act::Size).and_then(|h| eye.to(h.o)) {
            p.rect(Rect::from_center_size(c, Vec2::splat(11.0)), 2.0, if hot == Some(4) { k.accent2 } else { k.accent }, Stroke::new(1.0, k.panel2), StrokeKind::Inside);
        }
    }
    if hot.is_some() {
        ctx.set_cursor_icon(CursorIcon::Grab);
    } else if over.is_some() {
        ctx.set_cursor_icon(CursorIcon::PointingHand);
    }
    if let (Some(s), Some(m)) = (note, mouse) {
        view::tag(p, m + vec2(0.0, -26.0), &s);
    }
}
fn clay_work(d: &CadDoc, f: &mut Form, eye: &Eye, p: &Painter, resp: &Response, on: bool) {
    let ctx = resp.ctx.clone();
    let (press, down, mods) = ctx.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down(), i.modifiers));
    let mouse = resp.interact_pointer_pos().or(resp.hover_pos()).filter(|_| on || f.free.live.is_some());
    if !ctx.text_edit_focused() {
        let k = ctx.input(|i| i32::from(i.key_pressed(Key::CloseBracket)) - i32::from(i.key_pressed(Key::OpenBracket)));
        f.free.brush.r *= 1.15f64.powi(k);
    }
    let hit = mouse.and_then(|m| touch(d, f, eye, m).map(|h| (m, h)));
    let r = f.free.brush.r;
    if r <= 0.0 {
        return;
    }
    // Strich beginnen
    let start = press || (resp.drag_started_by(PointerButton::Primary) && f.free.live.is_none());
    if let (true, Some((m, h))) = (start && on && !mouse::taken(&ctx, mouse::Place::Model) && resp.is_pointer_button_down_on(), hit) {
        let was = f.kind.clone();
        f.free.keep(&was);
        let mut s = f.free.brush.clone();
        if mods.shift {
            s.tool = Tool::Smooth;
        }
        s.flip ^= mods.command;
        s.p = vec![h.0];
        if let Kind::Clay { strokes, .. } = &mut f.kind {
            strokes.push(s);
        }
        (f.free.live, f.stale) = (Some(m), true);
    }
    if let (Some(from), Some(m), true) = (f.free.live, mouse, down) {
        let n = ((f64::from((m - from).length()) * eye.px() / (r * 0.2)).ceil() as usize).clamp(1, 40);
        let mut new = vec![];
        let Kind::Clay { strokes, .. } = &f.kind else { return };
        let Some(s) = strokes.last() else { return };
        let mut last = s.p[s.p.len() - 1];
        for i in 1..=n {
            let q = from + (m - from) * (i as f32 / n as f32);
            // Beim Greifen folgt der Ton dem Zeiger parallel zum Bild.
            let at = if s.tool == Tool::Grab {
                let (o, dir) = eye.ray(q);
                let n = eye.ray(eye.r.center()).1;
                Some(mad(o, dir, dot(sub(s.p[0], o), n) / dot(dir, n)))
            } else {
                touch(d, f, eye, q).map(|h| h.0)
            };
            if let Some(x) = at.filter(|x| dist(*x, last) >= r * if s.tool == Tool::Grab { 0.05 } else { 0.18 }) {
                new.push(x);
                last = x;
            }
        }
        if !new.is_empty() {
            f.free.live = Some(m);
            f.stale = true;
            if let Kind::Clay { strokes, .. } = &mut f.kind {
                if let Some(s) = strokes.last_mut() {
                    s.p.append(&mut new);
                }
            }
        }
        ctx.request_repaint();
    }
    if !down {
        f.free.live = None;
    }
    if let Some((_, (o, n))) = hit {
        let k = tk();
        let g = Plane::on(o, n);
        let l: Vec<Pos2> = (0..=48).filter_map(|i| { let a = TAU * f64::from(i) / 48.0; eye.to(g.at([a.cos() * r, a.sin() * r])) }).collect();
        p.add(Shape::line(l.clone(), Stroke::new(3.0, k.panel2.gamma_multiply(0.6))));
        p.add(Shape::line(l, Stroke::new(1.6, k.accent2)));
        if let Some(c) = eye.to(o) {
            p.circle_filled(c, 2.2, k.accent2);
        }
        ctx.set_cursor_icon(CursorIcon::Crosshair);
    }
}
