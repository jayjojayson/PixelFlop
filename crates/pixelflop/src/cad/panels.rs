//! Browser links, Eigenschaften und Parameter rechts, Zeitleiste unten.

use super::cmd::{CadCmd, Group};
use super::form::{self, Want};
use super::{CadDoc, Mode, Pick, grams, menu, num, view};
use crate::app::App;
use crate::icons::{self, Icon};
use crate::lang::{de, loc, msg, t};
use crate::theme::{semibold, tk};
use crate::widgets::{choice, color3_button, hint, icon_button, section};
use eframe::egui::*;
use pixelflop_cad::expr::{Num, Param};
use pixelflop_cad::house::Fit;
use pixelflop_cad::make::Prim;
use pixelflop_cad::model::{Kind, MATERIALS, PlaneDef};
use pixelflop_cad::refs::{AxisRef, BodyId, PlaneRef};

/// Umschaltknopf mit Symbol und Text.
pub fn toggle(ui: &mut Ui, icon: Icon, name: &str, on: bool) -> bool {
    let k = tk();
    let g = ui.painter().layout_no_wrap(name.into(), FontId::proportional(12.0), if on { k.accent2 } else { k.text });
    let (r, x) = ui.allocate_exact_size(vec2(g.size().x + 36.0, 26.0), Sense::click());
    x.widget_info(|| WidgetInfo::selected(Role::Button, true, on, name));
    let edge = if on { k.accent } else if x.hovered() { k.border2 } else { k.border };
    ui.painter().rect(r, k.rad(0.6), if on { k.soft } else { k.panel3 }, Stroke::new(1.0, edge), StrokeKind::Inside);
    icons::paint(ui.painter(), Rect::from_center_size(r.left_center() + vec2(15.0, 0.0), Vec2::splat(15.0)), icon, if on { k.accent2 } else { k.text });
    ui.painter().galley(pos2(r.min.x + 27.0, r.center().y - g.size().y / 2.0), g, k.text);
    x.clicked()
}

/// Textfeld, das seinen Inhalt erst beim Verlassen oder mit der Eingabetaste meldet.
pub fn commit(ui: &mut Ui, id: Id, cur: &str, width: f32, name: &str, bad: bool) -> Option<String> {
    let mut s = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| cur.to_string());
    let mut e = TextEdit::singleline(&mut s).id(id.with("edit")).desired_width(width).margin(Margin::symmetric(6, 4));
    if bad {
        e = e.text_color(tk().danger);
    }
    let r = ui.add(e);
    r.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, name));
    let leave = r.lost_focus();
    let esc = ui.input(|i| i.key_pressed(Key::Escape));
    if r.has_focus() || r.changed() && !leave {
        ui.data_mut(|d| d.insert_temp(id, s));
        return None;
    }
    ui.data_mut(|d| d.remove::<String>(id));
    (leave && !esc && s != cur).then_some(s)
}

fn kind_cmd(k: &Kind) -> CadCmd {
    match k {
        Kind::Sketch { .. } => CadCmd::Sketch,
        Kind::Extrude { .. } => CadCmd::Extrude,
        Kind::Revolve { .. } => CadCmd::Revolve,
        Kind::Sweep { .. } => CadCmd::Sweep,
        Kind::Loft { .. } => CadCmd::Loft,
        Kind::Primitive { shape, .. } => match shape {
            Prim::Box => CadCmd::Box,
            Prim::Cylinder => CadCmd::Cylinder,
            Prim::Cone => CadCmd::Cone,
            Prim::Sphere => CadCmd::Sphere,
            Prim::Torus => CadCmd::Torus,
            Prim::Prism => CadCmd::Prism,
            Prim::Wedge => CadCmd::Wedge,
            Prim::Tube => CadCmd::Tube,
        },
        Kind::Coil { .. } => CadCmd::Coil,
        Kind::Hole { .. } => CadCmd::Hole,
        Kind::Wall { .. } => CadCmd::Wall,
        Kind::Slab { .. } => CadCmd::Slab,
        Kind::Roof { .. } => CadCmd::Roof,
        Kind::Stairs { .. } => CadCmd::Stairs,
        Kind::Furnish { .. } => CadCmd::Furnish,
        Kind::Opening { fit, .. } => match fit {
            Fit::Door => CadCmd::Door,
            Fit::Window => CadCmd::Window,
            Fit::Gap => CadCmd::Gap,
        },
        Kind::Cloud { .. } => CadCmd::ImportCloud,
        Kind::Rib { .. } => CadCmd::Rib,
        Kind::Part { .. } => CadCmd::Part,
        Kind::Thread { .. } => CadCmd::Thread,
        Kind::Fillet { .. } => CadCmd::Fillet,
        Kind::Chamfer { .. } => CadCmd::Chamfer,
        Kind::Shell { .. } => CadCmd::Shell,
        Kind::Draft { .. } => CadCmd::Draft,
        Kind::PushPull { .. } => CadCmd::PushPull,
        Kind::Combine { .. } => CadCmd::Combine,
        Kind::Split { .. } => CadCmd::Split,
        Kind::Move { .. } => CadCmd::Move,
        Kind::LayFlat { .. } => CadCmd::LayFlat,
        Kind::Scale { .. } => CadCmd::Scale,
        Kind::Warp { .. } => CadCmd::Warp,
        Kind::Mirror { .. } => CadCmd::Mirror,
        Kind::PatternRect { .. } => CadCmd::PatRect,
        Kind::PatternCirc { .. } => CadCmd::PatCirc,
        Kind::Remove { .. } => CadCmd::Remove,
        Kind::DeleteFace { .. } => CadCmd::DeleteFace,
        Kind::SplitFace { .. } => CadCmd::SplitFace,
        Kind::ReplaceFace { .. } => CadCmd::ReplaceFace,
        Kind::Dome { .. } => CadCmd::Dome,
        Kind::Emboss { .. } => CadCmd::Emboss,
        Kind::Corner { .. } => CadCmd::Corner,
        Kind::Cells { .. } => CadCmd::Cells,
        Kind::Struts { .. } => CadCmd::Struts,
        Kind::Hull { .. } => CadCmd::Hull,
        Kind::Fingers { .. } => CadCmd::Fingers,
        Kind::Tabs { .. } => CadCmd::Tabs,
        Kind::Dogbone { .. } => CadCmd::Dogbone,
        Kind::Boss { .. } => CadCmd::Boss,
        Kind::Lip { .. } => CadCmd::Lip,
        Kind::Snap { .. } => CadCmd::SnapHook,
        Kind::Gear { .. } => CadCmd::Gear,
        Kind::Pulley { .. } => CadCmd::Pulley,
        Kind::Splined { .. } => CadCmd::Splined,
        Kind::Brick { .. } => CadCmd::Brick,
        Kind::MeshFix { .. } => CadCmd::MeshFix,
        Kind::Sheet { .. } => CadCmd::Metal,
        Kind::Flange { .. } => CadCmd::Flange,
        Kind::Fold { .. } => CadCmd::Fold,
        Kind::Unfold { .. } => CadCmd::Unfold,
        Kind::Frame { .. } => CadCmd::Frame,
        Kind::Route { .. } => CadCmd::Route,
        Kind::Weld { .. } => CadCmd::Weld,
        Kind::SkinPull { .. } => CadCmd::SkinPull,
        Kind::SkinTurn { .. } => CadCmd::SkinTurn,
        Kind::SkinSweep { .. } => CadCmd::SkinSweep,
        Kind::SkinLoft { .. } => CadCmd::SkinLoft,
        Kind::SkinFill { .. } => CadCmd::SkinFill,
        Kind::SkinCopy { .. } => CadCmd::SkinCopy,
        Kind::Stitch { .. } => CadCmd::SkinStitch,
        Kind::Extend { .. } => CadCmd::SkinExtend,
        Kind::Thicken { .. } => CadCmd::SkinThick,
        Kind::Trim { .. } => CadCmd::SkinTrim,
        Kind::Cage { .. } => CadCmd::FreeForm,
        Kind::Clay { .. } => CadCmd::Sculpt,
        Kind::PatternPath { .. } => CadCmd::PatPath,
        Kind::PatternPoints { .. } => CadCmd::PatPoints,
        Kind::Grid { .. } => CadCmd::Grid,
        Kind::Point { .. } => CadCmd::Point,
        Kind::Plane { def } => match def {
            PlaneDef::Offset(..) => CadCmd::PlaneOffset,
            PlaneDef::Angle(..) => CadCmd::PlaneAngle,
            PlaneDef::Middle(..) => CadCmd::PlaneMid,
            PlaneDef::Points(..) | PlaneDef::Through(..) => CadCmd::PlaneThrough,
            PlaneDef::Tangent(..) => CadCmd::PlaneTangent,
            PlaneDef::Path { .. } => CadCmd::PlanePath,
        },
        Kind::Axis { def: AxisRef::Points(..) } => CadCmd::AxisPoints,
        Kind::Axis { def: AxisRef::Planes(..) } => CadCmd::AxisPlanes,
        Kind::Axis { .. } => CadCmd::Axis,
        Kind::Mesh { .. } => CadCmd::ImportMesh,
        Kind::Relief { .. } => CadCmd::Relief,
        Kind::Canvas { .. } => CadCmd::Canvas,
        Kind::Link { .. } => CadCmd::Link,
    }
}
/// Womit ein Schritt im Browser und in der Ansicht vertreten ist.
pub fn step_pick(id: u32, k: &Kind) -> Pick {
    match k {
        Kind::Sketch { .. } => Pick::Sketch(id),
        Kind::Plane { .. } => Pick::Plane(PlaneRef::Made(id)),
        Kind::Axis { .. } => Pick::Axis(AxisRef::Made(id)),
        _ => Pick::Step(id),
    }
}

/// Zeile im Browser.
struct Row {
    pick: Pick,
    icon: CadCmd,
    name: String,
    /// Sichtbar oder nicht; ohne Wert gibt es kein Auge.
    seen: Option<bool>,
    dot: Option<Color32>,
    /// Kennfarbe und Schloss.
    tag: Option<Color32>,
    lock: bool,
    bad: bool,
}

pub enum Act {
    Pick(Pick, bool),
    Open(Pick),
    Seen(Pick),
    Rename(Pick),
    Named(Pick, String),
    Off(u32),
    To(usize),
    Del(u32),
    Cmd(CadCmd),
    Drop(Pick),
    Order(u32, usize),
    /// Vor einem Menü die Zeile wählen, für die es gilt.
    Aim(Pick),
    Menu(Option<Pick>, menu::Job),
}

impl App {
    /// Auswahl aus Browser oder Zeitleiste, je nachdem, was gerade läuft.
    pub fn cad_choose(&mut self, p: Pick, add: bool) {
        let Some(d) = self.mm() else { return };
        let st = d.design.state();
        match &mut d.mode {
            Mode::Form(_) => {
                if let Pick::Set(i) = p {
                    return self.use_set(i);
                }
                _ = super::view::feed(d, p)
            }
            Mode::Place => {
                if let Some(Pick::Plane(p)) = form::adapt(&p, Want::Plane, &st) {
                    self.sketch_new(p);
                }
            }
            Mode::Measure(v) => {
                if view::measurable(&p) {
                    if v.len() > 1 {
                        v.clear();
                    }
                    v.push((p, [0.0; 3]));
                    d.rev += 1;
                }
            }
            Mode::Sketch(_) | Mode::Join(_) | Mode::Mark(_) | Mode::Sheet(_) => {}
            Mode::Idle => {
                d.note = None;
                if let (Pick::View(i), false) = (&p, add) {
                    d.view_to(*i);
                }
                if let (Pick::Set(i), false) = (&p, add) {
                    let i = *i;
                    self.use_set(i);
                    return;
                }
                if let Some(i) = d.sel.iter().position(|s| s.0 == p).filter(|_| add) {
                    d.sel.remove(i);
                } else {
                    if !add {
                        d.sel.clear();
                    }
                    d.sel.push((p, [0.0; 3]));
                }
                d.rev += 1;
            }
        }
    }
    pub fn cad_do(&mut self, a: Act) {
        match a {
            Act::Pick(p, add) => return self.cad_choose(p, add),
            Act::Cmd(c) => return self.cad_run(c),
            Act::Menu(p, j) => {
                if let Some(d) = self.mm().filter(|d| matches!(d.mode, Mode::Idle)) {
                    if p.is_some() {
                        d.aim(p.as_ref().map(menu::plain));
                    }
                    self.cad_job(j);
                }
                return;
            }
            _ => {}
        }
        // Alles Weitere ändert das Modell und braucht einen ruhigen Stand.
        if !matches!(self.m().map(|d| &d.mode), Some(Mode::Idle)) {
            return;
        }
        let Some(d) = self.mm() else { return };
        match a {
            Act::Open(p) => match p {
                Pick::Sketch(i) | Pick::Step(i) | Pick::Plane(PlaneRef::Made(i)) | Pick::Axis(AxisRef::Made(i)) => self.form_edit(i),
                Pick::Joint(_) => self.cad_do(Act::Pick(p, false)),
                p => self.cad_do(Act::Rename(p)),
            },
            Act::Seen(p) => {
                match p {
                    Pick::Body(b) => {
                        let h = !d.hidden(b);
                        // Beim Isolieren holt das Auge den Körper nur wieder dazu.
                        if let Some(i) = d.solo.iter().position(|x| *x == b) {
                            d.solo.remove(i);
                            if !d.hidden(b) {
                                return d.touch();
                            }
                        }
                        d.design.edit(t("Sichtbarkeit", "Visibility"), |m| {
                            let b = m.asm.source(b);
                            m.look_mut(b).hidden = h;
                        });
                    }
                    Pick::Comp(c) => d.design.edit(t("Sichtbarkeit", "Visibility"), |m| {
                        if let Some(c) = m.asm.comp_mut(c) {
                            c.hidden = !c.hidden;
                        }
                    }),
                    Pick::Joint(j) => d.design.edit(t("Gelenk aussetzen", "Suppress joint"), |m| {
                        if let Some(j) = m.asm.joint_mut(j) {
                            j.off = !j.off;
                        }
                    }),
                    Pick::Sketch(i) | Pick::Step(i) | Pick::Plane(PlaneRef::Made(i)) | Pick::Axis(AxisRef::Made(i)) => d.design.edit(t("Sichtbarkeit", "Visibility"), |m| {
                        if let Some(s) = m.step_mut(i) {
                            s.hidden = !s.hidden;
                        }
                    }),
                    _ => (d.origin, d.guide) = (!d.origin, false),
                }
                d.touch();
            }
            Act::Rename(p) => {
                let n = match &p {
                    Pick::Body(b) => d.body_name(*b),
                    Pick::Comp(c) => d.comp_name(*c),
                    Pick::Joint(j) => d.joint_name(*j),
                    Pick::View(i) => d.design.model.views.get(*i).map_or_else(String::new, |v| v.name.clone()),
                    Pick::Set(i) => d.design.model.sets.get(*i).map_or_else(String::new, |s| s.name.clone()),
                    Pick::Sketch(i) | Pick::Step(i) | Pick::Plane(PlaneRef::Made(i)) | Pick::Axis(AxisRef::Made(i)) => d.design.model.step(*i).map_or_else(String::new, |s| d.step_name(s)),
                    _ => return,
                };
                self.cad.rename = Some((p, n, true));
            }
            Act::Named(p, n) => {
                let n = n.trim().to_string();
                d.design.edit(t("Umbenennen", "Rename"), |m| match p {
                    Pick::Body(b) => {
                        let b = m.asm.source(b);
                        m.look_mut(b).name = n;
                    }
                    Pick::Comp(c) => _ = m.asm.comp_mut(c).map(|c| c.name = n),
                    Pick::Joint(j) => _ = m.asm.joint_mut(j).map(|j| j.name = n),
                    Pick::View(i) => _ = m.views.get_mut(i).map(|v| v.name = n),
                    Pick::Set(i) => _ = m.sets.get_mut(i).map(|s| s.name = n),
                    Pick::Sketch(i) | Pick::Step(i) | Pick::Plane(PlaneRef::Made(i)) | Pick::Axis(AxisRef::Made(i)) => {
                        if let Some(s) = m.step_mut(i) {
                            s.name = n;
                        }
                    }
                    _ => {}
                });
                d.touch();
            }
            Act::Off(i) => {
                d.design.edit(t("Schritt ein- oder ausschalten", "Turn step on or off"), |m| {
                    if let Some(s) = m.step_mut(i) {
                        s.off = !s.off;
                    }
                });
                d.touch();
            }
            Act::To(n) => {
                d.design.edit(t("Zeitmarke", "Time marker"), |m| m.upto = (n < m.steps.len()).then_some(n));
                d.touch();
            }
            Act::Del(i) => self.cad_delete_steps(&[i]),
            Act::Drop(p) => {
                d.sel = vec![(p, [0.0; 3])];
                self.asm_delete();
            }
            Act::Order(i, to) => {
                let ok = d.design.reorder(t("Schritt verschoben", "Step moved"), i, to);
                d.touch();
                if !ok {
                    self.toast(t("Der Schritt braucht einen anderen und kann nicht davor liegen.", "The step needs another one and cannot come before it."));
                }
            }
            Act::Aim(p) => {
                d.aim(Some(menu::plain(&p)));
                d.rev += 1;
            }
            Act::Pick(..) | Act::Cmd(_) | Act::Menu(..) => {}
        }
    }

    // ---- Browser ----

    pub fn cad_browser(&mut self, ui: &mut Ui) {
        let k = tk();
        let simple = self.set.simple;
        let mut acts = vec![];
        let mut rename = self.cad.rename.take();
        let mut search = std::mem::take(&mut self.cad.search);
        let Some(d) = self.m() else { return };
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            let e = ui.add(TextEdit::singleline(&mut search).hint_text(t("Im Modell suchen", "Search the model")).desired_width(ui.available_width() - 10.0).margin(Margin::symmetric(8, 5)));
            e.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, t("Im Modell suchen", "Search the model")));
        });
        ui.add_space(4.0);
        let st = d.design.state();
        let plane = |p: PlaneRef| Row { name: form::plane_name(&p).into(), pick: Pick::Plane(p), icon: CadCmd::PlaneOffset, seen: None, dot: None, tag: None, lock: false, bad: false };
        let axis = |a: AxisRef, n: &str| Row { name: format!("{} {n}", t("Achse", "Axis")), pick: Pick::Axis(a), icon: CadCmd::Axis, seen: None, dot: None, tag: None, lock: false, bad: false };
        let mut root = vec![plane(PlaneRef::Xy), plane(PlaneRef::Xz), plane(PlaneRef::Yz)];
        if !simple {
            root.extend([axis(AxisRef::X, "X"), axis(AxisRef::Y, "Y"), axis(AxisRef::Z, "Z")]);
        }
        let steps = |want: fn(&Kind) -> bool| -> Vec<Row> {
            let end = d.design.model.upto.unwrap_or(usize::MAX);
            d.design.model.steps.iter().take(end).filter(|s| !s.off && want(&s.kind)).map(|s| Row { pick: step_pick(s.id, &s.kind), icon: kind_cmd(&s.kind), name: d.step_name(s), seen: Some(!s.hidden), dot: None, tag: None, lock: false, bad: d.design.error(s.id).is_some() }).collect()
        };
        let asm = &d.design.model.asm;
        let extra = |pick, icon, name, seen, bad| Row { pick, icon, name, seen, dot: None, tag: None, lock: false, bad };
        let comps = asm.comps.iter().map(|c| extra(Pick::Comp(c.id), if c.of.is_some() { CadCmd::CompCopy } else { CadCmd::Component }, d.comp_name(c.id), Some(!c.hidden), d.world.pose.errors.contains_key(&c.id))).collect();
        let joints = asm.joints.iter().map(|j| extra(Pick::Joint(j.id), CadCmd::Joint, d.joint_name(j.id), Some(!j.off), d.world.pose.errors.contains_key(&j.id))).collect();
        let views = d.design.model.views.iter().enumerate().map(|(i, v)| extra(Pick::View(i), CadCmd::SaveView, v.name.clone(), None, false)).collect();
        let sets = d.design.model.sets.iter().enumerate().map(|(i, s)| extra(Pick::Set(i), CadCmd::KeepSet, s.name.clone(), None, false)).collect();
        let bodies = st.bodies.iter().map(|b| Row { pick: Pick::Body(b.id), icon: CadCmd::Box, name: d.body_name(b.id), seen: Some(!d.hidden(b.id)), dot: Some(crate::widgets::rgb(d.color(b.id))), tag: d.look(b.id).and_then(|l| l.tag).map(crate::widgets::rgb), lock: d.locked(b.id), bad: false }).collect();
        let groups = [
            (t("Ursprung", "Origin"), root, true),
            (t("Bauteile", "Components"), comps, false),
            (t("Gelenke", "Joints"), joints, false),
            (t("Körper", "Bodies"), bodies, false),
            (t("Skizzen", "Sketches"), steps(|k| matches!(k, Kind::Sketch { .. })), false),
            (t("Hilfsgeometrie", "Construction"), steps(|k| matches!(k, Kind::Plane { .. } | Kind::Axis { .. } | Kind::Point { .. })), false),
            (t("Vorlagen", "References"), steps(|k| matches!(k, Kind::Canvas { .. })), false),
            (t("Ansichten", "Views"), views, false),
            (t("Auswahlsätze", "Selection Sets"), sets, false),
        ];
        let q = search.to_lowercase();
        ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            for (name, rows, folded) in groups {
                let rows: Vec<Row> = rows.into_iter().filter(|r| r.name.to_lowercase().contains(&q)).collect();
                if rows.is_empty() {
                    continue;
                }
                let id = Id::unique(("cad-group", name));
                let mut open = ui.data_mut(|d| *d.get_persisted_mut_or(id, !folded));
                let (r, x) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
                x.widget_info(|| WidgetInfo::selected(Role::Button, true, open, name));
                fold(ui.painter(), r.left_center() + vec2(15.0, 0.0), open, k.muted);
                ui.painter().text(r.left_center() + vec2(26.0, 0.0), Align2::LEFT_CENTER, name, semibold(12.0), k.text);
                if folded {
                    let e = Rect::from_center_size(pos2(r.max.x - 20.0, r.center().y), Vec2::splat(22.0));
                    if eye(ui, e, d.origin, id) {
                        acts.push(Act::Seen(Pick::Plane(PlaneRef::Xy)));
                    }
                } else {
                    ui.painter().text(pos2(r.max.x - 14.0, r.center().y), Align2::RIGHT_CENTER, rows.len().to_string(), FontId::proportional(11.0), k.muted);
                }
                if x.clicked() {
                    open = !open;
                    ui.data_mut(|d| d.insert_persisted(id, open));
                }
                if open || !q.is_empty() {
                    for row in rows {
                        self.browser_row(ui, d, row, &mut rename, &mut acts);
                    }
                }
                ui.add_space(4.0);
            }
        });
        self.cad.search = search;
        self.cad.rename = rename;
        acts.into_iter().for_each(|a| self.cad_do(a));
    }
    fn browser_row(&self, ui: &mut Ui, d: &CadDoc, row: Row, rename: &mut Option<(Pick, String, bool)>, acts: &mut Vec<Act>) {
        let k = tk();
        let (r, x) = ui.allocate_exact_size(vec2(ui.available_width(), 25.0), Sense::click());
        let on = d.sel.iter().any(|s| s.0 == row.pick);
        x.widget_info(|| WidgetInfo::selected(Role::Button, true, on, &row.name));
        let inner = r.shrink2(vec2(6.0, 0.5));
        if on || x.hovered() {
            ui.painter().rect_filled(inner, k.rad(0.6), if on { k.soft } else { k.panel3 });
        }
        let faint = row.seen == Some(false);
        let col = if row.bad { k.danger } else if faint { k.muted } else { k.text };
        row.icon.paint(ui.painter(), Rect::from_center_size(r.left_center() + vec2(32.0, 0.0), Vec2::splat(16.0)), if faint { 0.45 } else { 1.0 });
        if let Some(c) = row.tag {
            ui.painter().rect_filled(Rect::from_center_size(r.left_center() + vec2(16.0, 0.0), vec2(4.0, 17.0)), 2.0, c);
        }
        let at = r.left_center() + vec2(46.0, 0.0);
        if let Some((_, text, fresh)) = rename.as_mut().filter(|n| n.0 == row.pick) {
            let e = ui.put(Rect::from_min_max(pos2(at.x - 4.0, r.min.y + 1.0), pos2(r.max.x - 34.0, r.max.y - 1.0)), TextEdit::singleline(text).margin(Margin::symmetric(4, 3)));
            if std::mem::take(fresh) {
                e.request_focus();
            }
            if e.lost_focus() {
                if !ui.input(|i| i.key_pressed(Key::Escape)) {
                    acts.push(Act::Named(row.pick.clone(), text.clone()));
                }
                *rename = None;
            }
        } else {
            let mut x0 = at.x;
            if let Some(c) = row.dot {
                ui.painter().circle_filled(pos2(x0 + 5.0, at.y), 4.5, c);
                x0 += 15.0;
            }
            let g = ui.painter().layout(row.name.clone(), FontId::proportional(12.5), col, f32::INFINITY);
            let end = if row.lock { 50.0 } else { 32.0 };
            if row.lock {
                icons::paint(ui.painter(), Rect::from_center_size(pos2(r.max.x - 41.0, at.y), Vec2::splat(13.0)), Icon::Lock, k.muted);
            }
            ui.painter().with_clip_rect(Rect::from_min_max(r.min, pos2(r.max.x - end, r.max.y))).galley(pos2(x0, at.y - g.size().y / 2.0), g, col);
        }
        if let Some(s) = row.seen {
            if eye(ui, Rect::from_center_size(pos2(r.max.x - 20.0, r.center().y), Vec2::splat(22.0)), s, x.id) {
                acts.push(Act::Seen(row.pick.clone()));
            }
        }
        if x.double_clicked() {
            acts.push(Act::Open(row.pick));
            return;
        }
        if x.clicked() {
            acts.push(Act::Pick(row.pick.clone(), ui.input(|i| i.modifiers.command || i.modifiers.shift)));
        }
        if x.secondary_clicked() && matches!(d.mode, Mode::Idle) {
            acts.push(Act::Aim(row.pick.clone()));
        }
        let clip = self.cad.clip.is_some();
        Popup::context_menu(&x).show(|ui| {
            let mut jobs = vec![];
            menu::show(ui, &menu::list(d, Some(&row.pick), clip), self.set.simple, &mut jobs);
            acts.extend(jobs.into_iter().map(|j| Act::Menu(Some(row.pick.clone()), j)));
        });
    }

    // ---- Zeitleiste ----

    pub fn cad_timeline(&mut self, ui: &mut Ui) {
        let k = tk();
        let (seek, simple) = (self.cad.seek.take(), self.set.simple);
        let Some(d) = self.m() else { return };
        let mut acts = vec![];
        let n = d.design.model.steps.len();
        let upto = d.marker();
        let playing = d.play.is_some();
        let idle = matches!(d.mode, Mode::Idle);
        ui.horizontal_centered(|ui| {
            ui.add_space(8.0);
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.add_enabled_ui(idle && n > 0, |ui| {
                for (i, name, to) in [
                    (Icon::StepFirst, t("An den Anfang", "To the start"), 0),
                    (Icon::StepBack, t("Einen Schritt zurück", "One step back"), upto.saturating_sub(1)),
                    (Icon::StepNext, t("Einen Schritt vor", "One step forward"), (upto + 1).min(n)),
                    (Icon::StepLast, t("Ans Ende", "To the end"), n),
                ] {
                    if i == Icon::StepNext && play_button(ui, playing) {
                        acts.push(Act::Cmd(CadCmd::Play));
                    }
                    if icon_button(ui, i, 24.0, false, name).clicked() && (to != upto || playing) {
                        acts.push(Act::To(to));
                    }
                }
            });
            crate::widgets::vline(ui);
            if n == 0 {
                hint(ui, t("Hier erscheint jeder Arbeitsschritt. Doppelklick öffnet ihn wieder.", "Every step appears here. Double-click opens it again."));
            }
            ScrollArea::horizontal().auto_shrink(false).stick_to_right(true).show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    let mut spots: Vec<Rect> = vec![];
                    let mut drag = None;
                    for (i, s) in d.design.model.steps.iter().enumerate() {
                        if i == upto {
                            marker(ui);
                        }
                        let (r, x) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::click_and_drag());
                        spots.push(r);
                        let name = d.step_name(s);
                        let p = step_pick(s.id, &s.kind);
                        let open = matches!(&d.mode, Mode::Form(f) if f.id == s.id) || matches!(&d.mode, Mode::Sketch(e) if e.id == Some(s.id));
                        let on = open || d.sel.iter().any(|x| x.0 == p || x.0 == Pick::Step(s.id));
                        let err = d.design.error(s.id);
                        x.widget_info(|| WidgetInfo::selected(Role::Button, true, on, &name));
                        let late = i >= upto || s.off;
                        let line = if err.is_some() { k.danger } else if on { k.accent } else if x.hovered() { k.border2 } else { k.border };
                        ui.painter().rect(r, k.rad(0.7), if on { k.soft } else { k.panel3 }, Stroke::new(if err.is_some() { 1.6 } else { 1.0 }, line), StrokeKind::Inside);
                        kind_cmd(&s.kind).paint(ui.painter(), r.shrink(5.5), if late { 0.35 } else { 1.0 });
                        if s.off {
                            ui.painter().line_segment([r.left_bottom() + vec2(6.0, -6.0), r.right_top() + vec2(-6.0, 6.0)], Stroke::new(1.4, k.muted));
                        }
                        if x.dragged() && idle {
                            drag = Some(i);
                        }
                        if x.drag_stopped() && idle {
                            if let Some(at) = ui.input(|i| i.pointer.latest_pos()) {
                                acts.push(Act::Order(s.id, usize::MAX - at.x.max(0.0) as usize));
                            }
                        }
                        if x.double_clicked() {
                            acts.push(Act::Open(Pick::Step(s.id)));
                        } else if x.clicked() {
                            acts.push(Act::Pick(p.clone(), ui.input(|i| i.modifiers.command || i.modifiers.shift)));
                        }
                        let x = x.on_hover_ui(|ui| {
                            ui.label(RichText::new(&name).strong());
                            if name != form::kind_name(&s.kind) {
                                ui.label(RichText::new(form::kind_name(&s.kind)).size(11.5).color(k.muted));
                            }
                            if let Some(e) = err {
                                ui.label(RichText::new(msg(e.message(de()))).size(11.5).color(k.danger));
                            }
                        });
                        if seek == Some(s.id) {
                            x.scroll_to_me(Some(Align::Center));
                        }
                        Popup::context_menu(&x).show(|ui| {
                            let mut jobs = vec![];
                            menu::show(ui, &menu::step(d, i), simple, &mut jobs);
                            acts.extend(jobs.into_iter().map(|j| Act::Menu(None, j)));
                        });
                    }
                    if upto == n && n > 0 {
                        marker(ui);
                    }
                    // Einfügestelle beim Verschieben
                    let slot = |x: f32, from: usize| spots.iter().enumerate().filter(|(i, r)| *i != from && r.center().x < x).count();
                    if let (Some(i), Some(p)) = (drag, ui.input(|i| i.pointer.latest_pos())) {
                        let to = slot(p.x, i);
                        let r = spots[to];
                        let x = if to > i { r.max.x + 1.5 } else { r.min.x - 1.5 };
                        ui.painter().vline(x, r.y_range(), Stroke::new(2.5, k.accent));
                    }
                    for a in &mut acts {
                        if let Act::Order(id, to) = a {
                            let from = d.design.model.steps.iter().position(|s| s.id == *id).unwrap_or(0);
                            *to = slot((usize::MAX - *to) as f32, from);
                        }
                    }
                    acts.retain(|a| !matches!(a, Act::Order(id, to) if d.design.model.steps.get(*to).is_some_and(|s| s.id == *id)));
                });
            });
        });
        acts.into_iter().for_each(|a| self.cad_do(a));
    }

    // ---- Rechte Seite ----

    /// Eingaben zum laufenden Befehl.
    fn cad_task(&mut self, ui: &mut Ui) {
        let Some(d) = self.mm() else { return };
        match &d.mode {
            Mode::Form(_) => {
                let Mode::Form(mut f) = std::mem::take(&mut d.mode) else { return };
                let room = (ui.available_height() - 50.0).max(60.0);
                ScrollArea::vertical().auto_shrink([false, true]).max_height(room).show(ui, |ui| self.form_ui(ui, &mut f));
                let end = self.form_foot(ui, &f);
                if let Some(d) = self.mm() {
                    d.mode = Mode::Form(f);
                }
                if let Some(ok) = end {
                    self.form_end(ok);
                }
            }
            Mode::Sketch(_) => {
                ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| self.sketch_ui(ui));
            }
            Mode::Place => {
                ui.label(RichText::new(t("Neue Skizze", "New Sketch")).font(semibold(14.5)));
                hint(ui, t("Worauf soll gezeichnet werden? Eine Ebene oder ebene Fläche anklicken oder hier wählen.", "What do you want to draw on? Click a plane or flat face, or choose here."));
                ui.add_space(6.0);
                let mut go = None;
                for p in [PlaneRef::Xy, PlaneRef::Xz, PlaneRef::Yz] {
                    if toggle(ui, Icon::CadPlane, form::plane_name(&p), false) {
                        go = Some(p);
                    }
                }
                ui.add_space(6.0);
                if ui.button(t("Abbrechen", "Cancel")).clicked() {
                    d.mode = Mode::Idle;
                    d.rev += 1;
                }
                if let Some(p) = go {
                    self.sketch_new(p);
                }
            }
            Mode::Join(_) => self.join_ui(ui),
            _ => {}
        }
    }

    fn cad_props(&mut self, ui: &mut Ui) {
        let mut acts = vec![];
        let Some(d) = self.mm() else { return };
        let k = tk();
        let fact = |ui: &mut Ui, n: &str, v: &str| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(n).color(k.muted));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.add(Label::new(v).truncate()));
            });
        };
        if let Mode::Measure(v) = &d.mode {
            section(ui, t("Messen", "Measure"));
            if v.is_empty() {
                hint(ui, t("Eine Fläche, Kante oder einen Körper anklicken. Mit einer zweiten Auswahl erscheinen Abstand und Winkel.", "Click a face, an edge or a body. A second pick shows distance and angle."));
            }
            for (i, (p, _)) in v.iter().enumerate() {
                let n = match p {
                    Pick::Body(b) => d.body_name(*b),
                    Pick::Face(..) => t("Fläche", "Face").into(),
                    Pick::Edge(..) => t("Kante", "Edge").into(),
                    _ => String::new(),
                };
                section(ui, &format!("{} · {n}", i + 1));
                view::facts(d, p).iter().for_each(|(n, v)| fact(ui, n, v));
            }
            if let [a, b] = &v[..] {
                section(ui, t("Zwischen beiden", "Between both"));
                view::between(d, &a.0, &b.0).iter().for_each(|(n, v)| fact(ui, n, v));
            }
            ui.add_space(6.0);
            if crate::widgets::primary(ui, t("Messen beenden", "Stop measuring")).clicked() {
                d.mode = Mode::Idle;
                d.rev += 1;
            }
            return;
        }
        if matches!(d.mode, Mode::Mark(_)) {
            return self.marking_ui(ui);
        }
        if d.note.is_some() && d.sel.is_empty() {
            return self.label_ui(ui);
        }
        if d.film.is_some() {
            self.film_ui(ui);
            return;
        }
        if d.bench.is_some() {
            self.bench_ui(ui);
            return;
        }
        let part = d.sel.iter().find_map(|s| if let Pick::Comp(_) | Pick::Joint(_) = s.0 { Some(s.0.clone()) } else { None });
        match part {
            Some(Pick::Comp(c)) => return self.comp_ui(ui, c),
            Some(Pick::Joint(j)) => return self.joint_ui(ui, j),
            _ => {}
        }
        let Some(d) = self.mm() else { return };
        let st = d.here();
        let bodies: Vec<BodyId> = d.sel.iter().filter_map(|s| if let Pick::Body(b) = s.0 { Some(b) } else { None }).collect();
        let other: Vec<Pick> = d.sel.iter().map(|s| s.0.clone()).filter(|p| matches!(p, Pick::Face(..) | Pick::Edge(..))).collect();
        if bodies.is_empty() && other.is_empty() {
            // Überblick über das ganze Modell
            section(ui, t("Modell", "Model"));
            let seen: Vec<_> = st.bodies.iter().filter(|b| !d.hidden(b.id)).collect();
            if seen.is_empty() {
                hint(ui, t("Noch kein Körper. Zeichne eine Skizze und ziehe sie mit „Extrudieren“ in die Höhe.", "No body yet. Draw a sketch and pull it up with “Extrude”."));
                ui.horizontal_wrapped(|ui| {
                    for c in [CadCmd::Sketch, CadCmd::Extrude, CadCmd::Box, CadCmd::Cylinder] {
                        if toggle(ui, c.icon(), c.name(), false) {
                            acts.push(Act::Cmd(c));
                        }
                    }
                });
            } else {
                let mut b = pixelflop_cad::math::Bounds::default();
                seen.iter().for_each(|x| b.join(&x.solid.bounds()));
                let s = b.size();
                let (mut vol, mut g) = (0.0, 0.0);
                for x in &seen {
                    let v = x.solid.mass().volume;
                    vol += v;
                    g += grams(v, d.look(x.id).map_or(0, |l| l.material));
                }
                fact(ui, t("Körper", "Bodies"), &seen.len().to_string());
                fact(ui, t("Größe", "Size"), &format!("{} × {} × {} mm", num(s[0]), num(s[1]), num(s[2])));
                fact(ui, t("Volumen", "Volume"), &super::space(vol));
                fact(ui, t("Gewicht", "Weight"), &super::weight(g));
            }
        }
        if let [b] = bodies[..] {
            section(ui, t("Körper", "Body"));
            let name = d.body_name(b);
            if let Some(n) = commit(ui, Id::unique(("body-name", b.0, b.1)), &name, ui.available_width() - 14.0, t("Name", "Name"), false) {
                acts.push(Act::Named(Pick::Body(b), n));
            }
        } else if bodies.len() > 1 {
            section(ui, &t("{} Körper gewählt", "{} bodies selected").replace("{}", &bodies.len().to_string()));
        }
        if let Some(b) = bodies.first().copied() {
            let (mut col, mut mat) = (d.color(b), d.look(b).map_or(0, |l| l.material));
            // Farbe und Werkstoff einer Kopie sind die ihres Vorbilds.
            let own: Vec<BodyId> = bodies.iter().map(|b| d.design.model.asm.source(*b)).collect();
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.label(RichText::new(t("Farbe", "Color")).color(k.muted));
                if color3_button(ui, &mut col, t("Farbe", "Color")) {
                    let l = own.clone();
                    d.design.tweak(t("Farbe", "Color"), |m| l.iter().for_each(|b| m.look_mut(*b).color = Some(col)));
                    d.touch();
                }
                for c in menu::PALETTE {
                    if crate::widgets::swatch(ui, crate::widgets::rgb(c), Vec2::splat(13.0), &format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])).clicked() {
                        d.design.edit(t("Farbe", "Color"), |m| own.iter().for_each(|b| m.look_mut(*b).color = Some(c)));
                        d.touch();
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new(t("Werkstoff", "Material")).color(k.muted));
                let list: Vec<(usize, &str)> = MATERIALS.iter().enumerate().map(|(i, m)| (i, loc(if de() { m.0 } else { m.1 }))).collect();
                if choice(ui, "cad-material", &mut mat, &list, 130.0) {
                    d.design.edit(t("Werkstoff", "Material"), |m| own.iter().for_each(|b| m.look_mut(*b).dress(mat)));
                    d.touch();
                }
            });
            if !self.set.simple {
                self.finish_ui(ui, &bodies);
            }
            let Some(d) = self.mm() else { return };
            for b in &bodies {
                if bodies.len() > 1 {
                    section(ui, &d.body_name(*b));
                }
                view::facts(d, &Pick::Body(*b)).iter().for_each(|(n, v)| fact(ui, n, v));
            }
        }
        let Some(d) = self.mm() else { return };
        for p in &other {
            section(ui, if matches!(p, Pick::Face(..)) { t("Fläche", "Face") } else { t("Kante", "Edge") });
            view::facts(d, p).iter().for_each(|(n, v)| fact(ui, n, v));
        }
        if other.iter().any(|p| matches!(p, Pick::Face(..))) && !self.set.simple {
            self.paint_ui(ui);
        }
        let Some(d) = self.mm() else { return };
        // Naheliegende nächste Schritte zur Auswahl
        let next: &[CadCmd] = match d.sel.first().map(|s| &s.0) {
            Some(Pick::Face(..)) => &[CadCmd::Sketch, CadCmd::PushPull, CadCmd::Hole, CadCmd::Part, CadCmd::Shell, CadCmd::DeleteFace, CadCmd::LayFlat],
            Some(Pick::Edge(..)) => &[CadCmd::Fillet, CadCmd::Chamfer, CadCmd::Chain, CadCmd::Alike],
            Some(Pick::Region(..) | Pick::Sketch(_)) => &[CadCmd::Extrude, CadCmd::Revolve, CadCmd::EditSketch],
            Some(Pick::Body(_)) => &[CadCmd::Move, CadCmd::Combine, CadCmd::Component, CadCmd::Orient, CadCmd::ExportStl, CadCmd::Send],
            Some(Pick::Plane(_)) => &[CadCmd::Sketch],
            _ => &[],
        };
        if !next.is_empty() {
            section(ui, t("Damit weiterarbeiten", "Continue with"));
            ui.horizontal_wrapped(|ui| {
                for c in next {
                    if toggle(ui, c.icon(), c.name(), false) {
                        acts.push(Act::Cmd(*c));
                    }
                }
            });
        }
        let checked = d.check.is_some();
        if bodies.is_empty() && other.is_empty() {
            self.notes_ui(ui);
        }
        if checked {
            self.check_ui(ui);
        }
        if self.probing() {
            self.probe_ui(ui);
        }
        acts.into_iter().for_each(|a| self.cad_do(a));
    }

    /// Ergebnis der Druckprüfung mit den Grenzwerten des Druckers.
    fn check_ui(&mut self, ui: &mut Ui) {
        let k = tk();
        let mut p = self.set.print3d;
        ui.add_space(4.0);
        ui.separator();
        section(ui, t("Druckprüfung", "Print Check"));
        let Some(c) = self.m().and_then(|d| d.check.as_ref().map(|c| (d, c))) else { return };
        let line = |ui: &mut Ui, ok: bool, s: String| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(15.0), Sense::hover());
                icons::paint(ui.painter(), r, if ok { Icon::Check } else { Icon::Warn }, if ok { k.ok } else { k.danger });
                ui.add(Label::new(RichText::new(s).size(12.0)).wrap());
            });
        };
        for (b, r, _) in &c.1.list {
            if c.1.list.len() > 1 {
                section(ui, &c.0.body_name(*b));
            }
            line(ui, r.closed, if r.closed { t("Netz ist geschlossen", "Mesh is closed").into() } else { t("Netz hat Löcher", "Mesh has holes").into() });
            line(ui, r.fits, if r.fits { t("Passt in den Bauraum", "Fits the build volume").into() } else { t("Zu groß für den Bauraum", "Too large for the build volume").into() });
            line(ui, r.overhang < 1.0, if r.overhang < 1.0 { t("Keine Überhänge", "No overhangs").into() } else { format!("{} {} mm²", t("Braucht Stützen:", "Needs supports:"), num(r.overhang)) });
            line(ui, r.bed >= 20.0, format!("{} {} mm²", t("Auflage auf dem Druckbett:", "Contact with the print bed:"), num(r.bed)));
            if r.thin.is_finite() {
                line(ui, r.thin >= p.wall - 1e-6, format!("{} {} mm", t("Dünnste Wand:", "Thinnest wall:"), num(r.thin)));
            }
            if r.parts > 1 {
                line(ui, false, t("{} getrennte Teile", "{} separate parts").replace("{}", &r.parts.to_string()));
            }
        }
        let (big, hang) = (c.1.list.iter().any(|x| !x.1.fits), c.1.list.iter().any(|x| x.1.overhang >= 1.0));
        let mut go = None;
        ui.horizontal_wrapped(|ui| {
            for (on, c) in [(hang, CadCmd::Orient), (big, CadCmd::SplitFit), (true, CadCmd::Send)] {
                if on && toggle(ui, c.icon(), c.name(), false) {
                    go = Some(c);
                }
            }
        });
        section(ui, t("Drucker", "Printer"));
        self.slicer_ui(ui);
        ui.horizontal(|ui| {
            ui.label(RichText::new(t("Bauraum", "Build volume")).color(k.muted));
            for (v, u) in p.room.iter_mut().zip(["", "", " mm"]) {
                ui.add(DragValue::new(v).range(20.0..=2000.0).speed(1.0).max_decimals(0).suffix(u));
            }
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new(t("Überhang ab", "Overhang from")).color(k.muted));
            ui.add(DragValue::new(&mut p.angle).range(20.0..=80.0).speed(0.5).max_decimals(0).suffix("°"));
            ui.label(RichText::new(t("Wand ab", "Wall from")).color(k.muted));
            ui.add(DragValue::new(&mut p.wall).range(0.1..=5.0).speed(0.05).max_decimals(2).suffix(" mm"));
        });
        if p != self.set.print3d {
            self.set.print3d = p;
            self.cad_check();
        }
        if let Some(c) = go {
            self.cad_run(c);
        }
    }

    fn cad_params(&mut self, ui: &mut Ui) {
        let k = tk();
        hint(ui, t("Benannte Maße für jedes Zahlenfeld, zum Beispiel wand * 2 + 1. Einheiten wie cm oder in sind erlaubt.", "Named dimensions for every number field, for example wall * 2 + 1. Units such as cm or in are allowed."));
        let Some(d) = self.mm() else { return };
        let mut fail = false;
        let mut remove = None;
        for i in 0..d.design.model.params.len() {
            let p = d.design.model.params[i].clone();
            let bad = d.design.param_errors.get(i).cloned().flatten();
            let id = Id::unique(("cad-param", d.uid, i));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if let Some(n) = commit(ui, id.with(0), &p.name, 78.0, t("Name", "Name"), false) {
                    fail |= !d.rename_param(i, n.trim());
                }
                ui.label("=");
                if let Some(n) = commit(ui, id.with(1), &p.expr.0, 74.0, &p.name, bad.is_some()) {
                    d.edit_params(t("Parameter ändern", "Change parameter"), |m| m.params[i].expr = Num(n.clone()));
                }
                let v = d.design.vars.0.get(&p.name).map_or("?".into(), |v| num(*v));
                let x = ui.add_sized(vec2(48.0, 18.0), Label::new(RichText::new(v).size(11.5).color(if bad.is_some() { k.danger } else { k.muted })).truncate());
                if let Some(e) = &bad {
                    x.on_hover_text(msg(e.message(de())));
                }
                if icon_button(ui, Icon::Trash, 22.0, false, t("Parameter löschen", "Delete parameter")).clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            d.edit_params(t("Parameter löschen", "Delete parameter"), |m| _ = m.params.remove(i));
        }
        ui.add_space(4.0);
        if toggle(ui, Icon::Plus, t("Parameter hinzufügen", "Add parameter"), false) {
            let n = (1..).map(|i| format!("{}{i}", t("mass", "size"))).find(|n| !d.design.model.params.iter().any(|p| p.name == *n)).unwrap_or_default();
            d.edit_params(t("Parameter hinzufügen", "Add parameter"), |m| m.params.push(Param { name: n.clone(), expr: 10.0.into(), note: String::new() }));
        }
        let bad = d.design.errors.iter().filter(|e| e.is_some()).count();
        if bad > 0 {
            ui.label(RichText::new(t("{} Schritte haben einen Fehler, siehe Zeitleiste.", "{} steps have an error, see the timeline.").replace("{}", &bad.to_string())).size(12.0).color(k.danger));
        }
        if fail {
            self.toast(t("Dieser Name ist nicht möglich oder schon vergeben.", "This name is not possible or already taken."));
        }
    }

    /// Fenster im 3D-Bereich unterhalb von Menü und Statusleiste.
    pub fn cad_layout(&mut self, ui: &mut Ui, busy: bool) {
        use crate::layout::area_frame;
        let k = tk();
        let g = k.gap as i8;
        let bar = Panel::top("cad-ribbon").resizable(false).show_separator_line(false).exact_size((App::ribbon_height(ui) + k.gap * 0.6).round()).frame(area_frame(k.bar2, Margin { left: g, right: g, top: g / 2, bottom: 0 })).show(ui, |ui| {
            if busy {
                ui.disable();
            }
            self.cad_ribbon(ui);
        });
        if k.lines {
            ui.painter().hline(bar.response.rect.x_range(), bar.response.rect.max.y, Stroke::new(1.0, k.border));
        }
        if !self.ui.panels_hidden && !matches!(self.m().map(|d| &d.mode), Some(Mode::Sheet(_))) {
            let sketching = matches!(self.m().map(|d| &d.mode), Some(Mode::Sketch(_)));
            Panel::bottom("cad-time").resizable(false).show_separator_line(k.lines).exact_size((44.0 * k.density + k.gap).round()).frame(area_frame(k.panel, Margin { left: g, right: g, top: 0, bottom: g })).show(ui, |ui| {
                if busy || sketching {
                    ui.disable();
                }
                self.cad_timeline(ui);
            });
        }
        CentralPanel::default().frame(Frame::new().outer_margin(Margin::same(g))).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_enabled_ui(!busy, |ui| self.tabs(ui));
            let r = ui.available_rect_before_wrap();
            self.cad_view(ui);
            self.cad_cards(ui, r, busy);
        });
    }

    /// Schwebende Boxen über der Ansicht: links der Browser, rechts unter dem Würfel Eigenschaften und Parameter.
    fn cad_cards(&mut self, ui: &mut Ui, r: Rect, busy: bool) {
        self.cad.cards.clear();
        if self.ui.panels_hidden {
            return;
        }
        let Some(d) = self.m() else { return };
        let sketching = matches!(d.mode, Mode::Sketch(_));
        if matches!(d.mode, Mode::Sheet(_)) {
            let (top, low) = (r.min.y + GAP, r.max.y - GAP);
            self.card(ui, r, Side::Left, top, low, t("Blätter", "Sheets"), busy, |a, ui| a.sheet_list(ui));
            self.card(ui, r, Side::Right, top, low, t("Eigenschaften", "Properties"), busy, |a, ui| {
                inset(ui, |ui| {
                    ScrollArea::vertical().id_salt("sheet-props").auto_shrink([false, true]).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 6.0;
                        a.sheet_props(ui);
                    });
                });
            });
            return;
        }
        let task = matches!(d.mode, Mode::Form(_) | Mode::Place | Mode::Sketch(_) | Mode::Join(_));
        let low = r.max.y - GAP;
        let shelf = (self.cad.shelf.open || self.cad.shelf.rooms) && !task;
        let under = if shelf { r.min.y + (r.height() * 0.42).max(120.0) } else { low };
        let end = self.card(ui, r, Side::Left, r.min.y + GAP, under, t("Browser", "Browser"), busy || sketching, |a, ui| a.cad_browser(ui));
        if shelf {
            let rooms = self.cad.shelf.rooms;
            self.card(ui, r, Side::Left, end + GAP, low, if rooms { t("Gebäude", "Building") } else { t("Oberflächen", "Surfaces") }, busy, |a, ui| inset(ui, |ui| if rooms { a.building_ui(ui) } else { a.coats_ui(ui) }));
        }
        if !shelf || self.cad.shelf.rooms {
            self.cad.shelf.drag = None;
        }
        let top = r.min.y + 128.0;
        let params = self.cad_shows(CadCmd::Params);
        // Die Kopfzeile der Parameter bleibt immer erreichbar, auch während eine Skizze oder ein Schritt offen ist.
        let rest = low - if params { 46.0 } else { 0.0 };
        let end = if task {
            self.card(ui, r, Side::Right, top, rest, "", busy, |a, ui| inset(ui, |ui| a.cad_task(ui)))
        } else {
            self.card(ui, r, Side::Right, top, rest, t("Eigenschaften", "Properties"), busy, |a, ui| {
                inset(ui, |ui| {
                    ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 6.0;
                        a.cad_props(ui);
                    });
                });
            })
        };
        if params {
            self.card(ui, r, Side::Right, end + GAP, low, t("Parameter", "Parameters"), busy, |a, ui| {
                inset(ui, |ui| {
                    ScrollArea::vertical().id_salt("cad-params").auto_shrink([false, true]).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 6.0;
                        a.cad_params(ui);
                    });
                });
            });
        }
    }
    /// Eine Box, so hoch wie ihr Inhalt. Die Kopfzeile klappt sie per Klick zu und verschiebt sie beim Ziehen; der Rand
    /// ändert die Breite. Reicht der Platz nach unten nicht, öffnet sie sich nach oben und die Kopfzeile bleibt, wo sie ist.
    #[allow(clippy::too_many_arguments)]
    fn card(&mut self, ui: &mut Ui, r: Rect, side: Side, top: f32, low: f32, title: &str, off: bool, f: impl FnOnce(&mut Self, &mut Ui)) -> f32 {
        let k = tk();
        let left = side == Side::Left;
        let wid = Id::unique(("cad-card-width", left));
        let id = Id::unique(("cad-card", left, title));
        // Ein offener Schritt erscheint dort, wo sonst die Eigenschaften stehen.
        let place = Id::unique(("cad-card-place", left, if title.is_empty() { t("Eigenschaften", "Properties") } else { title }));
        let (least, most) = if left { (170.0, 380.0) } else { (256.0, 480.0_f32) };
        let most = most.min((r.width() * 0.45).max(least));
        let mut w = ui.data_mut(|d| *d.get_persisted_mut_or(wid, if left { 216.0 } else { 272.0_f32 })).clamp(least, most);
        // Kopfzeile samt Rahmen
        let head = if title.is_empty() { 16.0 } else { 34.0 };
        let field = r.shrink(GAP);
        // Eigener Platz: Abstand der Kopfzeile zur näheren Ecke, damit er beim Ändern der Fenstergröße stimmt.
        let mut own: Option<[f32; 4]> = ui.data_mut(|d| *d.get_persisted_mut_or(place, None));
        let spot = |own: Option<[f32; 4]>, w: f32| -> (Pos2, bool) {
            let (p, right) = match own {
                Some([right, bottom, x, y]) => (pos2(if right > 0.5 { field.max.x - x - w } else { field.min.x + x }, if bottom > 0.5 { field.max.y - y - head } else { field.min.y + y }), right > 0.5),
                None => (pos2(if left { field.min.x } else { field.max.x - w }, top.min(field.max.y - head)), !left),
            };
            (pos2(p.x.min(field.max.x - w).max(field.min.x), p.y.min(field.max.y - head).max(field.min.y)), right)
        };
        let params = title == t("Parameter", "Parameters");
        let mut open = title.is_empty() || ui.data_mut(|d| *d.get_persisted_mut_or(id.with("open"), !params));
        let (was, tall) = ui.data(|d| d.get_temp::<(bool, f32)>(id.with("tall"))).unwrap_or((false, 0.0));
        // Die Parameter weichen den Eigenschaften aus, solange sie nicht selbst gezogen werden.
        let near = self.cad.cards.last().copied().filter(|_| params && !left && !ui.ctx().is_being_dragged(id.with("head")));
        let (mut at, right) = spot(own, w);
        let mut dodge = Dodge::No;
        if let Some(n) = near {
            (at, dodge) = aside(field, n, at, vec2(w, if open { tall.max(head) } else { head }), head, was);
        }
        let old = ui.data(|d| d.get_temp::<Rect>(id));
        if let Some(o) = old {
            // Fängt Klicks ab, die sonst in der Ansicht landen würden.
            ui.interact(o, id.with("back"), Sense::click_and_drag());
            let edge = if right { o.min.x } else { o.max.x };
            let x = ui.interact(Rect::from_x_y_ranges(edge - 4.0..=edge + 4.0, o.y_range()), id.with("edge"), Sense::drag());
            if x.hovered() || x.dragged() {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            }
            if x.dragged() {
                w = (w + x.drag_delta().x * if right { -1.0 } else { 1.0 }).clamp(least, most);
                ui.data_mut(|d| d.insert_persisted(wid, w));
                if dodge == Dodge::No {
                    at = spot(own, w).0;
                }
            }
        }
        // Ziehen zählt vom Griffpunkt aus, damit die Box am Rand nicht hängen bleibt.
        let bar = Rect::from_min_size(at, vec2(w, head));
        let grip = ui.interact(bar, id.with("head"), Sense::click_and_drag());
        if grip.drag_started() {
            let from = ui.input(|i| i.pointer.press_origin()).unwrap_or(at);
            ui.data_mut(|d| d.insert_temp(id.with("grip"), from - at));
        }
        if let (true, Some(p)) = (grip.dragged(), grip.interact_pointer_pos()) {
            let g = ui.data(|d| d.get_temp::<Vec2>(id.with("grip"))).unwrap_or_default();
            let q = p - g;
            let q = pos2(q.x.min(field.max.x - w).max(field.min.x), q.y.min(field.max.y - head).max(field.min.y));
            let (right, bottom) = (q.x + w / 2.0 > field.center().x, q.y + head / 2.0 > field.center().y);
            own = Some([f32::from(u8::from(right)), f32::from(u8::from(bottom)), if right { field.max.x - q.x - w } else { q.x - field.min.x }, if bottom { field.max.y - q.y - head } else { q.y - field.min.y }]);
            at = q;
            dodge = Dodge::No;
            ui.data_mut(|d| d.insert_persisted(place, own));
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }
        if grip.double_clicked() {
            own = None;
            at = spot(None, w).0;
            dodge = Dodge::No;
            ui.data_mut(|d| d.insert_persisted(place, own));
        }
        if grip.clicked() && !title.is_empty() {
            open = !open;
            ui.data_mut(|d| d.insert_persisted(id.with("open"), open));
        }
        if !left && !title.is_empty() && self.cad.unfold == Some(usize::from(params)) {
            self.cad.unfold = None;
            open = true;
            ui.data_mut(|d| d.insert_persisted(id.with("open"), true));
        }
        // Nach unten, solange es passt; in der unteren Hälfte sonst nach oben.
        let low = if own.is_some() || dodge != Dodge::No { field.max.y } else { low.max(at.y + head) };
        // Der Ansichtswürfel bleibt frei, solange darunter genug Platz ist.
        let cube = r.min.y + 122.0;
        let roof = if at.x + w > r.max.x - 116.0 && at.y + head - cube > 260.0 { cube } else { field.min.y };
        let (down, up) = (low - at.y, at.y + head - roof);
        let above = open && dodge != Dodge::Below && (dodge == Dodge::Above || at.y + head / 2.0 > field.center().y && tall > down - if was { 8.0 } else { 1.0 });
        let room = if above { up } else { down };
        let area = Rect::from_min_size(pos2(at.x, if above { at.y + head - tall.clamp(head, up) } else { at.y }), vec2(w, room));
        let mut c = ui.new_child(UiBuilder::new().id_salt(id).max_rect(area).layout(Layout::top_down(Align::Min)));
        c.set_clip_rect(area.expand(12.0).intersect(ui.clip_rect()));
        let shadow = Shadow { offset: [0, 3], blur: 12, spread: 0, color: Color32::from_black_alpha(if k.dark { 90 } else { 36 }) };
        let frame = Frame::new().fill(k.panel).stroke(Stroke::new(1.0, k.border)).corner_radius(k.rad(1.2)).shadow(shadow);
        grip.widget_info(|| if title.is_empty() { WidgetInfo::labeled(Role::Button, true, t("Box verschieben", "Move panel")) } else { WidgetInfo::selected(Role::Button, true, open, title) });
        let hot = grip.hovered() || grip.dragged();
        let caption = |ui: &mut Ui| {
            let (h, _) = ui.allocate_exact_size(vec2(ui.available_width(), head - 2.0), Sense::hover());
            let col = if hot { k.text } else { k.muted };
            if title.is_empty() {
                for i in -2..=2 {
                    ui.painter().circle_filled(h.center() + vec2(i as f32 * 6.0, 0.0), 1.4, col);
                }
                return;
            }
            ui.painter().text(h.left_center() + vec2(12.0, 0.0), Align2::LEFT_CENTER, title, semibold(12.5), k.text);
            let c = h.right_center() - vec2(16.0, 0.0);
            if above {
                ui.painter().add(Shape::convex_polygon([vec2(-3.5, 2.0), vec2(0.0, -2.5), vec2(3.5, 2.0)].map(|v| c + v).to_vec(), col, Stroke::NONE));
            } else {
                fold(ui.painter(), c, open, col);
            }
        };
        let done = frame.show(&mut c, |ui| {
            ui.set_width(w - 2.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            if !above {
                caption(ui);
            }
            if open {
                ui.scope(|ui| {
                    if above {
                        // Platz für die Kopfzeile darunter freihalten.
                        ui.set_max_height((up - head - 8.0).max(0.0));
                    }
                    if off {
                        ui.disable();
                    }
                    f(self, ui);
                });
                ui.add_space(6.0);
            }
            if above {
                caption(ui);
            }
        });
        grip.on_hover_text_at_pointer(t("Ziehen verschiebt die Box, ein Doppelklick stellt sie an ihren Platz zurück.", "Drag to move the panel, double-click to put it back in place."));
        let b = done.response.rect;
        ui.data_mut(|d| d.insert_temp(id, b));
        if open {
            ui.data_mut(|d| d.insert_temp(id.with("tall"), (above, b.height())));
            if above && (b.max.y - at.y - head).abs() > 1.0 {
                ui.ctx().request_discard("Box nach oben");
            }
        }
        if old != Some(b) {
            ui.ctx().request_repaint();
        }
        self.cad.cards.push(b);
        // Eine verschobene Box macht der nächsten ihren Platz frei.
        if own.is_some() { top - GAP } else { at.y + if above { head } else { b.height() } }
    }
    /// Teil der Ansicht zwischen den Boxen.
    pub fn free_rect(&self, r: Rect) -> Rect {
        let mut f = r;
        // Nur Boxen am Rand engen die Ansicht ein, frei schwebende nicht.
        for c in self.cad.cards.iter().filter(|c| c.min.x < r.min.x + GAP + 2.0 || c.max.x > r.max.x - GAP - 2.0) {
            if c.center().x < r.center().x { f.min.x = f.min.x.max(c.max.x) } else { f.max.x = f.max.x.min(c.min.x) }
        }
        if f.width() < 290.0 { r } else { f }
    }
    /// Text der Statusleiste.
    pub fn cad_status(&self) -> Option<String> {
        let d = self.m()?;
        let st = d.here();
        let tris: usize = st.bodies.iter().map(|b| b.solid.tris.len()).sum();
        Some(t("{a} Körper · {b} Schritte · {c} Dreiecke · mm", "{a} bodies · {b} steps · {c} triangles · mm").replace("{a}", &st.bodies.len().to_string()).replace("{b}", &d.design.model.steps.len().to_string()).replace("{c}", &tris.to_string()))
    }
    /// Alle 3D-Befehle für die Befehlssuche.
    pub fn cad_found(&self) -> Vec<CadCmd> {
        CadCmd::ALL.iter().copied().filter(|c| c.group() != Group::Rule || matches!(self.m().map(|d| &d.mode), Some(Mode::Sketch(_)))).collect()
    }
}

fn eye(ui: &Ui, r: Rect, on: bool, id: Id) -> bool {
    let k = tk();
    let x = ui.interact(r, id.with("eye"), Sense::click());
    let name = if on { t("Ausblenden", "Hide") } else { t("Einblenden", "Show") };
    x.widget_info(|| WidgetInfo::selected(Role::Button, true, on, name));
    icons::paint(ui.painter(), r.shrink(3.5), if on { Icon::Eye } else { Icon::EyeOff }, if x.hovered() { k.text } else if on { k.muted } else { k.muted.gamma_multiply(0.6) });
    x.on_hover_text(name).clicked()
}
/// Kleines Dreieck zum Auf- und Zuklappen.
pub fn fold(p: &Painter, c: Pos2, open: bool, col: Color32) {
    let v = if open { [vec2(-3.5, -2.0), vec2(3.5, -2.0), vec2(0.0, 2.5)] } else { [vec2(-2.0, -3.5), vec2(2.5, 0.0), vec2(-2.0, 3.5)] };
    p.add(Shape::convex_polygon(v.map(|v| c + v).to_vec(), col, Stroke::NONE));
}
/// Wohin eine Box vor ihrer Nachbarin ausweicht.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Dodge {
    No,
    Above,
    Below,
}
/// Platz für eine Box, die sonst die Nachbarin `n` verdecken würde: darüber, darunter oder daneben.
/// `at` ist die Ecke der Kopfzeile, `size` die ganze Box; `up` heißt, dass sie zuletzt nach oben offen war.
fn aside(field: Rect, n: Rect, at: Pos2, size: Vec2, head: f32, up: bool) -> (Pos2, Dodge) {
    let grows = up && size.y > head;
    let whole = Rect::from_min_size(pos2(at.x, if grows { at.y + head - size.y } else { at.y }), size);
    if !whole.intersects(n.expand(GAP - 2.0)) {
        return (at, Dodge::No);
    }
    let (over, under) = (n.min.y - GAP - field.min.y, field.max.y - n.max.y - GAP);
    let most = size.y.min(head + 120.0);
    let above = (pos2(at.x, n.min.y - GAP - head), Dodge::Above);
    let below = (pos2(at.x, n.max.y + GAP), Dodge::Below);
    if over >= size.y {
        above
    } else if under >= size.y {
        below
    } else if over.max(under) >= most {
        if over >= under { above } else { below }
    } else {
        // Die Nachbarin füllt die ganze Höhe.
        let x = if n.min.x - GAP - size.x >= field.min.x { n.min.x - GAP - size.x } else { (n.max.x + GAP).min(field.max.x - size.x) };
        (pos2(x, at.y), Dodge::No)
    }
}
/// Abstand der Boxen zum Rand der Ansicht.
const GAP: f32 = 10.0;
#[derive(Clone, Copy, PartialEq)]
enum Side {
    Left,
    Right,
}
fn inset(ui: &mut Ui, f: impl FnOnce(&mut Ui)) {
    Frame::new().inner_margin(Margin { left: 12, right: 12, top: 6, bottom: 4 }).show(ui, f);
}
/// Runde Taste zum Abspielen und Anhalten, deutlich anders als die Tasten für einzelne Schritte.
pub fn play_button(ui: &mut Ui, playing: bool) -> bool {
    let k = tk();
    let (r, x) = ui.allocate_exact_size(vec2(34.0, 30.0), Sense::click());
    let name = if playing { t("Anhalten", "Stop") } else { CadCmd::Play.name() };
    let able = ui.is_enabled();
    x.widget_info(|| WidgetInfo::labeled(Role::Button, able, name));
    let c = r.center();
    let fill = if able { k.accent } else { k.panel3 };
    ui.painter().circle_filled(c, if x.hovered() && able { 14.5 } else { 13.5 }, fill);
    let light = k.accent.r() as u32 + k.accent.g() as u32 + k.accent.b() as u32 > 600;
    let ink = if !able { k.muted } else if light { k.bg } else { Color32::WHITE };
    if playing {
        for o in [-3.2, 3.2] {
            ui.painter().rect_filled(Rect::from_center_size(c + vec2(o, 0.0), vec2(3.2, 11.0)), 0.8, ink);
        }
    } else {
        ui.painter().add(Shape::convex_polygon([vec2(-3.8, -6.0), vec2(6.2, 0.0), vec2(-3.8, 6.0)].map(|v| c + v).to_vec(), ink, Stroke::NONE));
    }
    x.on_hover_text(name).clicked()
}
fn marker(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(7.0, 34.0), Sense::hover());
    let k = tk();
    ui.painter().vline(r.center().x, r.y_range(), Stroke::new(2.0, k.accent));
    ui.painter().circle_filled(r.center_top() + vec2(0.0, 2.0), 3.0, k.accent);
}
