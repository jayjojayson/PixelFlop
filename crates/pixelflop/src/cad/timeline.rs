//! Zeitleiste in drei Ansichten mit derselben Bedienung: Leiste, große Ansicht mit einer Zeile je Bauteil und Liste am Rand.

use super::cmd::CadCmd;
use super::form;
use super::menu::{self, PALETTE, color_name};
use super::panels::{Act, commit, fold, kind_cmd, play_button, step_pick};
use super::{CadDoc, Mode, Pick};
use crate::app::App;
use crate::icons::{self, Icon, ORANGE, VIOLET};
use crate::lang::{de, msg, t};
use crate::theme::tk;
use crate::widgets::{hint, icon_button, rgb, section};
use eframe::egui::*;
use pixelflop_cad::course::{Group, Kin, Stuck, turned};
use pixelflop_cad::model::{Kind, Step};
use pixelflop_cad::refs::{AxisRef, PlaneRef};
use pixelflop_cad::sketch::{Gauge, Rule};
use std::ops::Range;
use std::sync::Arc;

/// Was einen Namen bekommt.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum What {
    Step(u32),
    Group(u32),
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Touch {
    One,
    Add,
    /// Alles vom zuletzt gewählten bis hierher.
    Span,
}
/// Änderungen an der Zeitleiste.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Pick(u32, Touch),
    Choose(Vec<u32>),
    /// Schritte an eine Lücke; ohne Angabe zum Ordner bleibt jeder in seinem.
    Order(Vec<u32>, usize, Option<Option<u32>>),
    Leave(Vec<u32>),
    Off(Vec<u32>, bool),
    Del(Vec<u32>),
    Group(Vec<u32>),
    Ungroup(u32),
    Fold(u32),
    Rename(What),
    Named(What, String),
    Tag(Vec<u32>, Option<[u8; 3]>),
    Copy(Vec<u32>),
    Cut(Vec<u32>),
    Find(u32),
    Swap(u32),
    Sizes(u32),
    AllOn,
}
/// Name, der gerade eingegeben wird.
pub struct Naming {
    pub what: What,
    text: String,
    fresh: bool,
}
/// Zusammenhänge der Auswahl und Bauteile je Schritt, solange sich nichts ändert.
#[derive(Default)]
pub struct Memo {
    key: (u64, u64),
    kin: Arc<Kin>,
    homes: Option<Arc<Vec<Vec<u32>>>>,
}
/// Schritt in den Eigenschaften. Eine Eingabe, die nicht gelingt, bleibt stehen.
pub struct Card {
    uid: u64,
    form: form::Form,
    /// Zuletzt gelungener Stand.
    good: Kind,
    bad: Option<pixelflop_cad::Error>,
}

enum Cell {
    Head(usize, Range<usize>),
    Step(usize),
    Foot(usize, usize),
    Mark,
}
/// Lücke, in die sich etwas legen lässt.
struct Gap {
    index: usize,
    group: Option<u32>,
    at: Pos2,
}
#[derive(Clone)]
enum Lift {
    Steps(Vec<u32>),
    Group(u32),
    Mark,
}
#[derive(Clone, Copy, PartialEq)]
enum View {
    Bar,
    Rows,
    List,
}

struct Line<'a> {
    d: &'a CadDoc,
    view: View,
    kin: &'a Kin,
    picked: Vec<u32>,
    /// Schritt, aus dem die gewählte Fläche stammt.
    root: Option<u32>,
    simple: bool,
    clip: bool,
    idle: bool,
    upto: usize,
    seek: Option<u32>,
    naming: Option<What>,
    field: Option<Rect>,
    acts: Vec<Act>,
    gaps: Vec<Gap>,
    lift: Option<(Lift, bool)>,
}

impl CadDoc {
    /// Gewählte Schritte in der Reihenfolge der Zeitleiste.
    pub fn picked_steps(&self) -> Vec<u32> {
        let own: Vec<u32> = self.sel.iter().filter_map(|p| match p.0 {
            Pick::Step(i) | Pick::Sketch(i) | Pick::Plane(PlaneRef::Made(i)) | Pick::Axis(AxisRef::Made(i)) => Some(i),
            _ => None,
        }).collect();
        self.design.model.steps.iter().map(|s| s.id).filter(|i| own.contains(i)).collect()
    }
    /// Schritt, der die gewählte Fläche gemacht hat.
    pub fn source_step(&self) -> Option<u32> {
        self.sel.iter().find_map(|p| if let Pick::Face(b, f) = p.0 { Some((b, f)) } else { None }).and_then(|(b, f)| {
            let st = self.here();
            let s = st.body(b).ok()?.solid.faces.get(f as usize)?.name.feat;
            self.design.model.step(s).map(|s| s.id)
        })
    }
    pub fn group_name(&self, g: &Group) -> String {
        if !g.name.is_empty() {
            return g.name.clone();
        }
        let n = self.design.model.groups.iter().position(|x| x.id == g.id).unwrap_or(0) + 1;
        format!("{} {n}", t("Ordner", "Folder"))
    }
    fn named(&self, id: u32) -> String {
        self.design.model.step(id).map_or_else(String::new, |s| self.step_name(s))
    }
    fn choose_steps(&mut self, ids: &[u32]) {
        self.sel = self.design.model.steps.iter().filter(|s| ids.contains(&s.id)).map(|s| (step_pick(s.id, &s.kind), [0.0; 3])).collect();
        self.note = None;
        self.rev += 1;
    }
}

/// Zellen von links nach rechts oder von oben nach unten.
fn cells(d: &CadDoc, upto: usize) -> Vec<Cell> {
    let m = &d.design.model;
    let n = m.steps.len();
    let (mut v, mut i) = (vec![], 0);
    while i < n {
        if i == upto {
            v.push(Cell::Mark);
        }
        let Some(g) = m.steps[i].group.and_then(|g| m.groups.iter().position(|x| x.id == g)) else {
            v.push(Cell::Step(i));
            i += 1;
            continue;
        };
        let end = i + m.steps[i..].iter().take_while(|s| s.group == Some(m.groups[g].id)).count();
        v.push(Cell::Head(g, i..end));
        if m.groups[g].shut {
            if (i + 1..end).contains(&upto) {
                v.push(Cell::Mark);
            }
        } else {
            for j in i..end {
                if j == upto && j > i {
                    v.push(Cell::Mark);
                }
                v.push(Cell::Step(j));
            }
        }
        v.push(Cell::Foot(g, end));
        i = end;
    }
    if upto >= n && n > 0 {
        v.push(Cell::Mark);
    }
    v
}
/// Text auf eine Zeile dieser Breite gekürzt.
fn short(ui: &Ui, s: &str, size: f32, width: f32, center: bool) -> Arc<Galley> {
    let mut job = text::LayoutJob::simple_singleline(s.into(), FontId::proportional(size), Color32::PLACEHOLDER);
    job.wrap = text::TextWrapping::truncate_at_width(width.max(8.0));
    if center {
        job.halign = Align::Center;
    }
    ui.painter().layout_job(job)
}

impl Line<'_> {
    fn id(&self, what: impl std::hash::Hash + std::fmt::Debug) -> Id {
        Id::unique(("cad-course", self.view as u8, what))
    }
    /// Ein Schritt: Zeichnung und alles, was die Maus damit macht.
    fn step(&mut self, ui: &mut Ui, i: usize, r: Rect, dim: bool) {
        let k = tk();
        let d = self.d;
        let s = &d.design.model.steps[i];
        let x = ui.interact(r, self.id(("step", s.id)), Sense::click_and_drag());
        let name = d.step_name(s);
        let open = matches!(&d.mode, Mode::Form(f) if f.id == s.id) || matches!(&d.mode, Mode::Sketch(e) if e.id == Some(s.id));
        let on = open || self.picked.contains(&s.id) || d.sel.iter().any(|x| x.0 == Pick::Step(s.id));
        let err = d.design.error(s.id);
        x.widget_info(|| WidgetInfo::selected(Role::Button, true, on, &name));
        let late = dim || i >= self.upto || s.off;
        let root = self.root == Some(s.id) && !on;
        let line = if err.is_some() { k.danger } else if on || root { k.accent } else if x.hovered() { k.border2 } else { k.border };
        let p = ui.painter().clone();
        let icon = match self.view {
            View::List => Rect::from_center_size(r.left_center() + vec2(46.0, 0.0), Vec2::splat(18.0)),
            View::Rows => Rect::from_center_size(pos2(r.center().x, r.min.y + 17.0), Vec2::splat(32.0)),
            View::Bar => r,
        };
        // Kennfarbe als Streifen, darunter oder davor Grundlagen und Abhängige.
        let kin = if self.kin.bases.contains(&s.id) { Some(ORANGE) } else if self.kin.heirs.contains(&s.id) { Some(VIOLET) } else { None };
        if self.view == View::List {
            if on || x.hovered() {
                p.rect_filled(r.shrink2(vec2(6.0, 0.5)), k.rad(0.6), if on { k.soft } else { k.panel3 });
            } else if root {
                p.rect_stroke(r.shrink2(vec2(6.5, 1.0)), k.rad(0.6), Stroke::new(1.0, k.accent), StrokeKind::Inside);
            }
            p.text(pos2(r.min.x + 30.0, r.center().y), Align2::RIGHT_CENTER, (i + 1).to_string(), FontId::proportional(10.5), k.muted);
            kind_cmd(&s.kind).paint(&p, icon, if late { 0.35 } else { 1.0 });
            let col = if err.is_some() { k.danger } else if late { k.muted } else { k.text };
            let end = if kin.is_some() { 22.0 } else { 12.0 };
            let g = short(ui, &name, 12.5, r.width() - 60.0 - end, false);
            let at = pos2(r.min.x + 60.0, r.center().y - g.size().y / 2.0);
            if s.off {
                p.hline(at.x..=at.x + g.size().x, r.center().y, Stroke::new(1.0, k.muted));
            }
            p.galley_with_override_text_color(at, g, col);
            if let Some(c) = s.tag {
                p.rect_filled(Rect::from_center_size(pos2(r.min.x + 9.0, r.center().y), vec2(4.0, 17.0)), 2.0, rgb(c));
            }
            if let Some(c) = kin {
                p.circle_filled(pos2(r.max.x - 15.0, r.center().y), 3.5, c);
            }
        } else {
            let edge = if let (Some(c), None, false) = (kin, err, on) { c } else { line };
            p.rect(icon, k.rad(0.7), if on { k.soft } else { k.panel3 }, Stroke::new(if err.is_some() || kin.is_some() || root { 1.6 } else { 1.0 }, edge), StrokeKind::Inside);
            kind_cmd(&s.kind).paint(&p, icon.shrink(5.5), if late { 0.35 } else { 1.0 });
            if s.off {
                p.line_segment([icon.left_bottom() + vec2(6.0, -6.0), icon.right_top() + vec2(-6.0, 6.0)], Stroke::new(1.4, k.muted));
            }
            if let Some(c) = s.tag {
                p.rect_filled(Rect::from_center_size(pos2(icon.center().x, icon.min.y + 2.5), vec2(18.0, 3.0)), 1.5, rgb(c));
            }
            if self.view == View::Rows {
                let g = short(ui, &name, 10.5, r.width() - 4.0, true);
                p.galley_with_override_text_color(pos2(r.center().x, icon.max.y + 2.0), g, if err.is_some() { k.danger } else if late { k.muted } else { k.text });
            }
        }
        if self.naming == Some(What::Step(s.id)) {
            self.field = Some(r);
        }
        if (x.dragged() || x.drag_stopped()) && self.idle {
            let all = if self.picked.contains(&s.id) { self.picked.clone() } else { vec![s.id] };
            self.lift = Some((Lift::Steps(all), x.drag_stopped()));
        }
        let m = ui.input(|i| i.modifiers);
        if x.double_clicked() {
            self.acts.push(Act::Open(Pick::Step(s.id)));
        } else if x.clicked() {
            self.acts.push(Act::Course(Do::Pick(s.id, if m.shift { Touch::Span } else if m.command { Touch::Add } else { Touch::One })));
        }
        if x.secondary_clicked() && self.idle && !self.picked.contains(&s.id) {
            self.acts.push(Act::Course(Do::Pick(s.id, Touch::One)));
        }
        if self.seek == Some(s.id) {
            ui.scroll_to_rect(r, Some(Align::Center));
        }
        let (simple, clip) = (self.simple, self.clip);
        let x = x.on_hover_ui(|ui| {
            ui.label(RichText::new(&name).strong());
            let kind = form::kind_name(&s.kind);
            if name != kind {
                ui.label(RichText::new(kind).size(11.5).color(k.muted));
            }
            if let Some(e) = err {
                ui.label(RichText::new(msg(e.message(de()))).size(11.5).color(k.danger));
            }
        });
        let acts = &mut self.acts;
        Popup::context_menu(&x).show(|ui| {
            let mut jobs = vec![];
            menu::show(ui, &menu::step(d, i, clip), simple, &mut jobs);
            acts.extend(jobs.into_iter().map(|j| Act::Menu(None, j)));
        });
    }
    /// Name und Pfeil eines Ordners. Ein Klick auf den Pfeil klappt, sonst wählt er alle Schritte darin.
    fn head(&mut self, ui: &mut Ui, g: usize, span: &Range<usize>, r: Rect) {
        let k = tk();
        let d = self.d;
        let g = &d.design.model.groups[g];
        let name = d.group_name(g);
        let x = ui.interact(r, self.id(("group", g.id)), Sense::click_and_drag());
        let ids = d.design.model.inside(g.id);
        let on = ids.iter().all(|i| self.picked.contains(i));
        x.widget_info(|| WidgetInfo::selected(Role::Button, true, on, &name));
        let p = ui.painter().clone();
        if on || x.hovered() || self.view != View::List {
            let fill = if on { k.soft } else if x.hovered() { k.panel3 } else { k.panel2 };
            p.rect_filled(if self.view == View::List { r.shrink2(vec2(6.0, 0.5)) } else { r.shrink(1.0) }, k.rad(0.6), fill);
        }
        let y = r.center().y;
        let r = if self.view == View::List { r.shrink2(vec2(5.0, 0.0)) } else { r };
        let arrow = Rect::from_center_size(pos2(r.min.x + 11.0, y), vec2(20.0, r.height()));
        let over = ui.input(|i| i.pointer.latest_pos()).is_some_and(|q| arrow.contains(q));
        fold(&p, arrow.center(), !g.shut, if over && x.hovered() { k.text } else { k.muted });
        icons::paint(&p, Rect::from_center_size(pos2(r.min.x + 28.0, y), Vec2::splat(14.0)), Icon::Folder, if on { k.accent2 } else { ORANGE });
        let bad = d.design.model.steps[span.clone()].iter().any(|s| d.design.error(s.id).is_some());
        let count = if (span.start + 1..span.end).contains(&self.upto) { format!("{}/{}", self.upto - span.start, span.len()) } else { span.len().to_string() };
        let c = p.layout_no_wrap(count, FontId::proportional(10.5), k.muted);
        let w = c.size().x;
        p.galley(pos2(r.max.x - w - 8.0, y - c.size().y / 2.0), c, k.muted);
        let text = short(ui, &name, 12.0, r.width() - 40.0 - w - 12.0, false);
        p.galley_with_override_text_color(pos2(r.min.x + 38.0, y - text.size().y / 2.0), text, if bad { k.danger } else if span.start >= self.upto { k.muted } else { k.text });
        if self.naming == Some(What::Group(g.id)) {
            self.field = Some(r);
        }
        if (x.dragged() || x.drag_stopped()) && self.idle {
            self.lift = Some((Lift::Group(g.id), x.drag_stopped()));
        }
        if x.clicked() && over {
            self.acts.push(Act::Course(Do::Fold(g.id)));
        } else if x.double_clicked() {
            self.acts.push(Act::Course(Do::Rename(What::Group(g.id))));
        } else if x.clicked() || x.secondary_clicked() && self.idle {
            self.acts.push(Act::Course(Do::Choose(ids)));
        }
        if self.seek.is_some_and(|s| g.shut && d.design.model.step(s).is_some_and(|s| s.group == Some(g.id))) {
            ui.scroll_to_rect(r, Some(Align::Center));
        }
        let x = x.on_hover_text(format!("{name}\n{}", t("Klick wählt alle Schritte, Doppelklick benennt um, Ziehen verschiebt den Ordner.", "Click selects all steps, double-click renames, drag moves the folder.")));
        let (simple, clip, acts) = (self.simple, self.clip, &mut self.acts);
        Popup::context_menu(&x).show(|ui| {
            let mut jobs = vec![];
            menu::show(ui, &menu::folder(d, g, clip), simple, &mut jobs);
            acts.extend(jobs.into_iter().map(|j| Act::Menu(None, j)));
        });
    }
    /// Zeitmarke zum Ziehen.
    fn mark(&mut self, ui: &mut Ui, r: Rect) {
        let k = tk();
        let x = ui.interact(r.expand2(if self.view == View::List { vec2(0.0, 3.0) } else { vec2(3.0, 0.0) }), self.id("mark"), Sense::drag());
        x.widget_info(|| WidgetInfo::labeled(Role::Slider, true, t("Zeitmarke", "Time marker")));
        let hot = x.hovered() || x.dragged();
        let line = Stroke::new(if hot { 3.0 } else { 2.0 }, k.accent);
        let dot = if hot { 4.5 } else { 3.5 };
        if self.view == View::List {
            ui.painter().hline(r.x_range().shrink(8.0), r.center().y, line);
            ui.painter().circle_filled(r.left_center() + vec2(10.0, 0.0), dot, k.accent);
        } else {
            ui.painter().vline(r.center().x, r.y_range(), line);
            ui.painter().circle_filled(r.center_top() + vec2(0.0, 3.0), dot, k.accent);
        }
        if (x.dragged() || x.drag_stopped()) && self.idle {
            self.lift = Some((Lift::Mark, x.drag_stopped()));
        }
        if hot {
            ui.ctx().set_cursor_icon(if self.view == View::List { CursorIcon::ResizeVertical } else { CursorIcon::ResizeHorizontal });
        }
        x.on_hover_text(t("Ziehen stellt das Modell auf einen früheren Stand. Neue Schritte kommen an diese Stelle.", "Drag to take the model back to an earlier state. New steps are added here."));
    }
    fn gap(&mut self, index: usize, group: Option<u32>, at: Pos2) {
        self.gaps.push(Gap { index, group, at });
    }
    /// Zeigt beim Ziehen die Einfügestelle und legt beim Loslassen ab. `area` ist der sichtbare Teil.
    fn drop(&mut self, ui: &mut Ui, area: Rect) {
        let Some((lift, done)) = self.lift.take() else { return };
        let k = tk();
        let Some(p) = ui.input(|i| i.pointer.latest_pos()) else { return };
        let list = self.view == View::List;
        let far = |g: &Gap| if list { (g.at.y - p.y).abs() } else { (g.at.x - p.x).abs() };
        let free = |g: &&Gap| !matches!(lift, Lift::Group(_)) || g.group.is_none();
        let Some(g) = self.gaps.iter().filter(free).min_by(|a, b| far(a).total_cmp(&far(b))) else { return };
        let clip = ui.painter().with_clip_rect(area);
        let line = Stroke::new(2.5, if matches!(lift, Lift::Mark) { k.accent2 } else { k.accent });
        if list {
            // In einem Ordner beginnt die Linie weiter rechts.
            clip.hline(area.min.x + if g.group.is_some() { 24.0 } else { 8.0 }..=area.max.x - 8.0, g.at.y, line);
        } else {
            clip.vline(g.at.x, area.y_range().shrink(if g.group.is_some() { 5.0 } else { 1.0 }), line);
        }
        if let Lift::Steps(v) = &lift {
            if v.len() > 1 {
                let p2 = ui.ctx().layer_painter(LayerId::new(Order::Tooltip, self.id("lift")));
                let g = p2.layout_no_wrap(t("{} Schritte", "{} steps").replace("{}", &v.len().to_string()), FontId::proportional(11.5), k.text);
                let r = Rect::from_min_size(p + vec2(12.0, -26.0), g.size() + vec2(14.0, 8.0));
                p2.rect(r, k.rad(0.6), k.panel2, Stroke::new(1.0, k.border2), StrokeKind::Inside);
                p2.galley(r.min + vec2(7.0, 4.0), g, k.text);
            }
        }
        if done {
            self.acts.push(match lift {
                Lift::Mark if g.index == self.upto => return,
                Lift::Mark => Act::To(g.index),
                Lift::Steps(v) => Act::Course(Do::Order(v, g.index, Some(g.group))),
                Lift::Group(i) => Act::Course(Do::Order(self.d.design.model.inside(i), g.index, None)),
            });
            return;
        }
        // Am Rand läuft die Zeitleiste mit.
        let (a, b, q) = if list { (area.min.y, area.max.y, p.y) } else { (area.min.x, area.max.x, p.x) };
        let v = if q < a + 24.0 { 7.0 } else if q > b - 24.0 { -7.0 } else { 0.0 };
        if v != 0.0 {
            ui.scroll_with_delta(if list { vec2(0.0, v) } else { vec2(v, 0.0) });
            ui.ctx().request_repaint();
        }
    }

    /// Eine Zeile mit Symbolen.
    fn bar(&mut self, ui: &mut Ui) {
        let k = tk();
        let d = self.d;
        let m = &d.design.model;
        let all = cells(d, self.upto);
        let wide = |c: &Cell| match c {
            Cell::Head(g, span) => (ui.painter().layout_no_wrap(d.group_name(&m.groups[*g]), FontId::proportional(12.0), Color32::PLACEHOLDER).size().x.min(150.0) + 74.0 + if span.len() > 9 { 6.0 } else { 0.0 }).ceil(),
            Cell::Step(_) => 32.0,
            Cell::Foot(g, _) => if m.groups[*g].shut { 0.0 } else { 2.0 },
            Cell::Mark => 7.0,
        };
        let w: Vec<f32> = all.iter().map(wide).collect();
        let (r, _) = ui.allocate_exact_size(vec2(w.iter().map(|w| w + 3.0).sum::<f32>() + 4.0, 34.0), Sense::hover());
        let y = Rangef::new(r.min.y + 1.0, r.max.y - 1.0);
        let mut x = r.min.x + 2.0;
        // Erst die Rahmen der Ordner, damit alles andere darüber liegt.
        let mut from = x;
        for (c, w) in all.iter().zip(&w) {
            match c {
                Cell::Head(..) => from = x,
                Cell::Foot(..) => _ = ui.painter().rect(Rect::from_x_y_ranges(from - 1.0..=x + w, r.y_range()), k.rad(0.8), k.panel2, Stroke::new(1.0, k.border), StrokeKind::Inside),
                _ => {}
            }
            x += w + 3.0;
        }
        x = r.min.x + 2.0;
        for (c, w) in all.iter().zip(&w) {
            let cell = Rect::from_x_y_ranges(x..=x + w, y);
            let before = pos2(x - 1.5, r.center().y);
            match c {
                Cell::Head(g, span) => {
                    self.gap(span.start, None, before);
                    if m.groups[*g].shut {
                        self.gap(span.end, Some(m.groups[*g].id), cell.center());
                    }
                    self.head(ui, *g, span, cell);
                }
                Cell::Step(i) => {
                    self.gap(*i, m.steps[*i].group, before);
                    self.step(ui, *i, cell, false);
                }
                Cell::Foot(g, end) if !m.groups[*g].shut => self.gap(*end, Some(m.groups[*g].id), before),
                Cell::Foot(..) => {}
                Cell::Mark => self.mark(ui, cell),
            }
            x += w + 3.0;
        }
        self.gap(m.steps.len(), None, pos2(x - 1.5, r.center().y));
        let area = Rect::from_x_y_ranges(ui.clip_rect().x_range(), r.y_range());
        self.drop(ui, area);
    }

    /// Spalten mit Nummer und Name, je Bauteil eine Zeile, darunter die Gelenke.
    fn rows(&mut self, ui: &mut Ui, homes: &[Vec<u32>]) {
        let k = tk();
        let d = self.d;
        let m = &d.design.model;
        let asm = &m.asm;
        let all = cells(d, self.upto);
        // Nur Bauteile, an denen gearbeitet wird; was zu keinem gehört, steht oben.
        let mut rows: Vec<Option<u32>> = vec![];
        if homes.iter().any(|h| h.is_empty()) || asm.comps.is_empty() {
            rows.push(None);
        }
        rows.extend(asm.comps.iter().map(|c| c.id).filter(|c| homes.iter().any(|h| h.contains(c))).map(Some));
        let side = if asm.comps.is_empty() && asm.joints.is_empty() { 0.0 } else { 128.0 };
        let strip = if m.groups.is_empty() { 0.0 } else { 24.0 };
        let (head, tall, foot) = (strip + 18.0, 54.0, if asm.joints.is_empty() { 0.0 } else { 34.0 });
        let wide = |c: &Cell| match c {
            Cell::Head(g, _) => if m.groups[*g].shut { 132.0 } else { 4.0 },
            Cell::Step(_) => 78.0,
            Cell::Foot(g, _) => if m.groups[*g].shut { 0.0 } else { 4.0 },
            Cell::Mark => 10.0,
        };
        let w: Vec<f32> = all.iter().map(wide).collect();
        let view = ui.clip_rect();
        let need = vec2(side + w.iter().sum::<f32>() + 12.0, head + tall * rows.len() as f32 + foot);
        let (r, _) = ui.allocate_exact_size(need.max(vec2(0.0, ui.available_height())), Sense::hover());
        let y = |row: usize| r.min.y + head + tall * row as f32;
        for i in 0..rows.len() {
            if i % 2 == 1 {
                ui.painter().rect_filled(Rect::from_x_y_ranges(view.x_range(), y(i)..=y(i + 1)), 0.0, k.panel2);
            }
        }
        let low = y(rows.len());
        let mut x = r.min.x + side + 4.0;
        let mut from = x;
        let mut heads: Vec<(usize, Range<usize>, Rect)> = vec![];
        let mut numbers: Vec<(f32, usize)> = vec![];
        let mut mark = None;
        for (c, w) in all.iter().zip(&w) {
            let col = Rangef::new(x, x + w);
            let before = pos2(x, r.center().y);
            match c {
                Cell::Head(g, span) => {
                    from = x;
                    self.gap(span.start, None, before);
                    if m.groups[*g].shut {
                        self.gap(span.end, Some(m.groups[*g].id), pos2(col.center(), r.center().y));
                        // Der zugeklappte Ordner steht für seine Schritte.
                        for (i, row) in rows.iter().enumerate() {
                            let n = span.clone().filter(|s| homes[*s].first() == row.as_ref()).count();
                            if n > 0 {
                                ui.painter().text(pos2(col.center(), y(i) + tall / 2.0), Align2::CENTER_CENTER, t("{} Schritte", "{} steps").replace("{}", &n.to_string()), FontId::proportional(11.0), k.muted);
                            }
                        }
                    }
                    heads.push((*g, span.clone(), Rect::NOTHING));
                }
                Cell::Step(i) => {
                    self.gap(*i, m.steps[*i].group, before);
                    let home = &homes[*i];
                    let own = rows.iter().position(|x| x.as_ref() == home.first()).unwrap_or(0);
                    // Weitere Bauteile, die derselbe Schritt verändert.
                    for c in home.iter().skip(1) {
                        if let Some(o) = rows.iter().position(|x| *x == Some(*c)) {
                            ui.painter().vline(col.center(), y(own) + 17.0..=y(o) + tall / 2.0, Stroke::new(1.2, k.border2));
                            ui.painter().circle_filled(pos2(col.center(), y(o) + tall / 2.0), 3.5, k.accent2);
                        }
                    }
                    numbers.push((col.center(), *i));
                    self.step(ui, *i, Rect::from_x_y_ranges(col, y(own) + 2.0..=y(own) + tall - 2.0), false);
                }
                Cell::Foot(g, end) => {
                    if !m.groups[*g].shut {
                        self.gap(*end, Some(m.groups[*g].id), before);
                    }
                    if let Some(h) = heads.last_mut() {
                        h.2 = Rect::from_x_y_ranges(from..=x + w, 0.0..=1.0);
                    }
                }
                Cell::Mark => mark = Some(col),
            }
            x += w;
        }
        self.gap(m.steps.len(), None, pos2(x, r.center().y));
        for (_, _, h) in &heads {
            for e in [h.min.x, h.max.x] {
                ui.painter().vline(e, r.min.y + head..=low, Stroke::new(1.0, k.border));
            }
        }
        // Nummern, Ordner und Bauteile bleiben beim Rollen stehen.
        let top = view.min.y;
        ui.painter().rect_filled(Rect::from_x_y_ranges(view.x_range(), top..=top + head), 0.0, k.panel);
        ui.painter().hline(view.x_range(), top + head - 0.5, Stroke::new(1.0, k.border));
        for (x, i) in numbers {
            ui.painter().text(pos2(x, top + head - 9.0), Align2::CENTER_CENTER, (i + 1).to_string(), FontId::proportional(10.5), if i < self.upto { k.text } else { k.muted });
        }
        for (g, span, h) in heads {
            self.head(ui, g, &span, Rect::from_x_y_ranges(h.x_range(), top + 1.0..=top + strip - 1.0));
        }
        if let Some(c) = mark {
            self.mark(ui, Rect::from_x_y_ranges(c, top + strip..=low.max(top + head + 20.0)));
        }
        if foot > 0.0 {
            ui.painter().hline(view.x_range(), low, Stroke::new(1.0, k.border));
            self.joints(ui, pos2(r.min.x + side + 8.0, low + 5.0));
        }
        if side > 0.0 {
            let left = Rect::from_min_max(view.min, pos2(view.min.x + side, view.max.y));
            ui.painter().rect_filled(left, 0.0, k.panel);
            ui.painter().vline(left.max.x - 0.5, left.y_range(), Stroke::new(1.0, k.border));
            let p = ui.painter().with_clip_rect(left);
            for (i, row) in rows.iter().enumerate() {
                let c = Rect::from_x_y_ranges(left.x_range(), y(i)..=y(i) + tall);
                if c.max.y > top + head {
                    self.label(ui, &p, c, *row);
                }
            }
            if foot > 0.0 {
                p.text(pos2(left.min.x + 12.0, low + foot / 2.0), Align2::LEFT_CENTER, t("Gelenke", "Joints"), FontId::proportional(12.0), k.muted);
            }
            ui.painter().rect_filled(Rect::from_min_size(left.min, vec2(side - 1.0, head - 1.0)), 0.0, k.panel);
        }
        self.drop(ui, Rect::from_x_y_ranges(view.min.x + side..=view.max.x, top + strip..=low.min(view.max.y)));
    }
    /// Name eines Bauteils mit Auge vor seiner Zeile.
    fn label(&mut self, ui: &mut Ui, p: &Painter, r: Rect, c: Option<u32>) {
        let k = tk();
        let Some(c) = c else {
            p.text(pos2(r.min.x + 12.0, r.center().y), Align2::LEFT_CENTER, t("Modell", "Model"), FontId::proportional(12.0), k.muted);
            return;
        };
        let pick = Pick::Comp(c);
        let name = self.d.comp_name(c);
        let seen = self.d.design.model.asm.comp(c).is_some_and(|c| !c.hidden);
        let on = self.d.sel.iter().any(|s| s.0 == pick);
        let x = ui.interact(r, self.id(("comp", c)), Sense::click());
        x.widget_info(|| WidgetInfo::selected(Role::Button, true, on, &name));
        if on || x.hovered() {
            p.rect_filled(r.shrink(3.0), k.rad(0.6), if on { k.soft } else { k.panel3 });
        }
        CadCmd::Component.paint(p, Rect::from_center_size(pos2(r.min.x + 18.0, r.center().y), Vec2::splat(16.0)), if seen { 1.0 } else { 0.45 });
        let g = short(ui, &name, 12.0, r.width() - 60.0, false);
        p.galley_with_override_text_color(pos2(r.min.x + 31.0, r.center().y - g.size().y / 2.0), g, if seen { k.text } else { k.muted });
        if super::panels::eye(ui, Rect::from_center_size(pos2(r.max.x - 15.0, r.center().y), Vec2::splat(20.0)), seen, x.id) {
            self.acts.push(Act::Seen(pick.clone()));
        } else if x.clicked() {
            self.acts.push(Act::Pick(pick, ui.input(|i| i.modifiers.command || i.modifiers.shift)));
        }
    }
    fn joints(&mut self, ui: &mut Ui, mut at: Pos2) {
        let k = tk();
        for j in &self.d.design.model.asm.joints {
            let (pick, name) = (Pick::Joint(j.id), self.d.joint_name(j.id));
            let g = short(ui, &name, 11.5, 140.0, false);
            let r = Rect::from_min_size(at, vec2(g.size().x + 34.0, 24.0));
            let on = self.d.sel.iter().any(|s| s.0 == pick);
            let x = ui.interact(r, self.id(("joint", j.id)), Sense::click());
            x.widget_info(|| WidgetInfo::selected(Role::Button, true, on, &name));
            let bad = self.d.world.pose.errors.contains_key(&j.id);
            ui.painter().rect(r, k.rad(0.6), if on { k.soft } else { k.panel3 }, Stroke::new(1.0, if bad { k.danger } else if on { k.accent } else if x.hovered() { k.border2 } else { k.border }), StrokeKind::Inside);
            CadCmd::Joint.paint(ui.painter(), Rect::from_center_size(r.left_center() + vec2(14.0, 0.0), Vec2::splat(16.0)), if j.off { 0.4 } else { 1.0 });
            ui.painter().galley_with_override_text_color(pos2(r.min.x + 26.0, r.center().y - g.size().y / 2.0), g, if j.off { k.muted } else { k.text });
            if x.clicked() {
                self.acts.push(Act::Pick(pick.clone(), ui.input(|i| i.modifiers.command || i.modifiers.shift)));
            }
            if x.secondary_clicked() && self.idle {
                self.acts.push(Act::Aim(pick.clone()));
            }
            let (d, simple, clip, acts) = (self.d, self.simple, self.clip, &mut self.acts);
            Popup::context_menu(&x).show(|ui| {
                let mut jobs = vec![];
                menu::show(ui, &menu::list(d, Some(&pick), clip), simple, &mut jobs);
                acts.extend(jobs.into_iter().map(|j| Act::Menu(Some(pick.clone()), j)));
            });
            at.x += r.width() + 6.0;
        }
    }

    /// Untereinander mit Nummer und Name.
    fn list(&mut self, ui: &mut Ui) {
        let k = tk();
        let d = self.d;
        let m = &d.design.model;
        let all = cells(d, self.upto);
        let tall = |c: &Cell| match c {
            Cell::Head(..) | Cell::Step(_) => 25.0,
            Cell::Foot(g, _) => if m.groups[*g].shut { 0.0 } else { 4.0 },
            Cell::Mark => 9.0,
        };
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), all.iter().map(tall).sum::<f32>() + 4.0), Sense::hover());
        let mut y = r.min.y;
        let mut from = y;
        for c in &all {
            let h = tall(c);
            let cell = Rect::from_x_y_ranges(r.x_range(), y..=y + h);
            let before = pos2(r.center().x, y);
            match c {
                Cell::Head(g, span) => {
                    self.gap(span.start, None, before);
                    if m.groups[*g].shut {
                        self.gap(span.end, Some(m.groups[*g].id), cell.center());
                    }
                    self.head(ui, *g, span, cell);
                    from = y + h;
                }
                Cell::Step(i) => {
                    let g = m.steps[*i].group;
                    self.gap(*i, g, before);
                    self.step(ui, *i, if g.is_some() { cell.with_min_x(cell.min.x + 12.0) } else { cell }, false);
                }
                Cell::Foot(g, end) if !m.groups[*g].shut => {
                    self.gap(*end, Some(m.groups[*g].id), before);
                    ui.painter().vline(r.min.x + 12.0, from..=y, Stroke::new(1.0, k.border2));
                }
                Cell::Foot(..) => {}
                Cell::Mark => self.mark(ui, cell),
            }
            y += h;
        }
        self.gap(m.steps.len(), None, pos2(r.center().x, y));
        self.drop(ui, ui.clip_rect().intersect(r));
    }
}

/// Ungefähre Höhe, in der die große Ansicht alles zeigt.
fn full_height(d: &CadDoc) -> f32 {
    let a = &d.design.model.asm;
    40.0 + 42.0 + 54.0 * a.comps.len().clamp(1, 5) as f32 + if a.joints.is_empty() { 0.0 } else { 34.0 } + 16.0
}

impl App {
    /// Zeitleiste am unteren Rand, schmal oder groß.
    pub fn course_panel(&mut self, ui: &mut Ui, off: bool) {
        use crate::layout::area_frame;
        let k = tk();
        let g = k.gap as i8;
        let frame = area_frame(k.panel, Margin { left: g, right: g, top: 0, bottom: g });
        let p = if self.set.steps_large {
            let high = (ui.available_height() * 0.6).max(160.0);
            let want = self.m().map_or(160.0, full_height).min(high);
            Panel::bottom("cad-time-large").resizable(true).show_separator_line(k.lines).default_size(want).size_range(130.0..=high)
        } else {
            Panel::bottom("cad-time").resizable(false).show_separator_line(k.lines).exact_size((44.0 * k.density + k.gap).round())
        };
        p.frame(frame).show(ui, |ui| {
            if off {
                ui.disable();
            }
            self.cad_timeline(ui);
        });
    }
    /// Führt `f` mit allem aus, was eine der Ansichten braucht, und danach, was dabei herauskam.
    fn course_show<R>(&mut self, ui: &mut Ui, view: View, f: impl FnOnce(&mut Line, &mut Ui) -> R) -> Option<R> {
        let list = self.cad.listed;
        let d = self.m()?;
        let picked = d.picked_steps();
        let kin = self.memo()?.kin.clone();
        // Den Namen nimmt die Liste entgegen, wenn sie offen ist.
        let mine = (view == View::List) == list;
        let mut naming = self.cad.naming.take_if(|_| mine);
        let seek = self.cad.seek;
        if mine {
            self.cad.seek = None;
        }
        let d = self.m()?;
        let mut l = Line {
            d,
            view,
            kin: &kin,
            root: if picked.is_empty() { d.source_step() } else { None },
            picked,
            simple: self.set.simple,
            clip: self.clip_full(),
            idle: matches!(d.mode, Mode::Idle),
            upto: d.marker(),
            seek: seek.filter(|_| mine),
            naming: naming.as_ref().map(|n| n.what),
            field: None,
            acts: vec![],
            gaps: vec![],
            lift: None,
        };
        let out = f(&mut l, ui);
        let (field, mut acts) = (l.field, l.acts);
        if let Some(n) = &mut naming {
            let (end, done) = field.map_or((false, None), |r| name_field(ui, n, r, view));
            if let Some(s) = done {
                acts.push(Act::Course(Do::Named(n.what, s)));
            }
            if end {
                naming = None;
            }
        }
        if self.cad.naming.is_none() {
            self.cad.naming = naming;
        }
        acts.into_iter().for_each(|a| self.cad_do(a));
        Some(out)
    }
    pub fn cad_timeline(&mut self, ui: &mut Ui) {
        let Some(d) = self.m() else { return };
        let (n, upto, playing, idle) = (d.design.model.steps.len(), d.marker(), d.play.is_some(), matches!(d.mode, Mode::Idle));
        let (large, list) = (self.set.steps_large, self.set.steps_list);
        let mut acts = vec![];
        let k = tk();
        let mut tools = |ui: &mut Ui| {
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
        };
        let mut flip = vec![];
        let mut views = |ui: &mut Ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.add_space(6.0);
            for (c, on) in [(CadCmd::StepsWide, large), (CadCmd::StepsList, list)] {
                if icon_button(ui, c.icon(), 26.0, on, c.name()).clicked() {
                    flip.push(Act::Cmd(c));
                }
            }
        };
        let empty = |ui: &mut Ui| hint(ui, t("Hier erscheint jeder Arbeitsschritt. Doppelklick öffnet ihn wieder.", "Every step appears here. Double-click opens it again."));
        if large {
            ui.allocate_ui_with_layout(vec2(ui.available_width(), 38.0), Layout::left_to_right(Align::Center), |ui| {
                tools(ui);
                if n > 0 {
                    ui.add_space(4.0);
                    ui.label(RichText::new(t("{a} von {b} Schritten aktiv", "{a} of {b} steps active").replace("{a}", &upto.to_string()).replace("{b}", &n.to_string())).size(11.5).color(k.muted));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), &mut views);
            });
            ui.painter().hline(ui.max_rect().x_range(), ui.cursor().min.y, Stroke::new(1.0, k.border));
            if n == 0 {
                ui.horizontal(|ui| {
                    ui.add_space(12.0);
                    empty(ui);
                });
            } else {
                let homes = self.course_homes();
                ScrollArea::both().id_salt("cad-rows").auto_shrink(false).show(ui, |ui| self.course_show(ui, View::Rows, |l, ui| l.rows(ui, &homes)));
            }
        } else {
            ui.horizontal_centered(|ui| {
                tools(ui);
                let room = ui.available_width() - 70.0;
                if n == 0 {
                    empty(ui);
                } else {
                    ScrollArea::horizontal().id_salt("cad-bar").auto_shrink(false).max_width(room).stick_to_right(true).show(ui, |ui| {
                        ui.horizontal_centered(|ui| self.course_show(ui, View::Bar, |l, ui| l.bar(ui)));
                    });
                }
                ui.with_layout(Layout::right_to_left(Align::Center), &mut views);
            });
        }
        acts.into_iter().chain(flip).for_each(|a| self.cad_do(a));
    }
    fn memo(&mut self) -> Option<&mut Memo> {
        let d = self.m()?;
        let key = (d.uid, d.rev);
        if self.cad.memo.key != key {
            let picked = d.picked_steps();
            let kin = if picked.is_empty() { Kin::default() } else { d.design.kin(&picked) };
            self.cad.memo = Memo { key, kin: Arc::new(kin), homes: None };
        }
        Some(&mut self.cad.memo)
    }
    fn course_homes(&mut self) -> Arc<Vec<Vec<u32>>> {
        if let Some(v) = self.memo().and_then(|m| m.homes.clone()) {
            return v;
        }
        let v = self.m().map(|d| Arc::new(d.design.homes())).unwrap_or_default();
        self.cad.memo.homes = Some(v.clone());
        v
    }
    /// Box „Verlauf“ unter dem Browser.
    pub fn course_list(&mut self, ui: &mut Ui) {
        self.cad.listed = true;
        if self.m().is_none_or(|d| d.design.model.steps.is_empty()) {
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                hint(ui, t("Noch keine Schritte.", "No steps yet."));
            });
            return;
        }
        ScrollArea::vertical().id_salt("cad-list").auto_shrink([false, true]).show(ui, |ui| self.course_show(ui, View::List, |l, ui| l.list(ui)));
    }
    /// Liegen Körper oder Schritte zum Einfügen bereit?
    pub fn clip_full(&self) -> bool {
        self.cad.clip.is_some() || self.cad.steps.is_some()
    }

    pub fn course(&mut self, a: Do) {
        let naming = |d: &CadDoc, what| {
            let text = match what {
                What::Step(i) => d.named(i),
                What::Group(g) => d.design.model.group(g).map_or_else(String::new, |g| d.group_name(g)),
            };
            Some(Naming { what, text, fresh: true })
        };
        let anchor = self.cad.anchor;
        let Some(d) = self.mm() else { return };
        if let Do::Pick(id, how) = a {
            let Some(at) = d.design.model.steps.iter().position(|s| s.id == id) else { return };
            let pick = step_pick(id, &d.design.model.steps[at].kind);
            let from = anchor.and_then(|a| d.design.model.steps.iter().position(|s| s.id == a));
            match (how, from) {
                (Touch::Span, Some(f)) if matches!(d.mode, Mode::Idle) => {
                    let ids: Vec<u32> = d.design.model.steps[f.min(at)..=f.max(at)].iter().map(|s| s.id).collect();
                    d.choose_steps(&ids);
                }
                _ => {
                    self.cad.anchor = Some(id);
                    self.cad_choose(pick, how != Touch::One);
                }
            }
            return;
        }
        if !matches!(d.mode, Mode::Idle) {
            return;
        }
        match a {
            Do::Pick(..) => {}
            Do::Choose(ids) => {
                d.choose_steps(&ids);
                self.cad.anchor = ids.first().copied();
                self.cad.seek = ids.first().copied();
            }
            Do::Order(ids, to, group) => {
                let r = d.design.shift(t("Schritt verschoben", "Step moved"), &ids, to, group);
                d.touch();
                let say = match r {
                    Ok(_) => return,
                    Err(Stuck::Needs(a, b)) => t("„{a}“ braucht „{b}“ und kann nicht davor liegen.", "“{a}” needs “{b}” and cannot come before it.").replace("{a}", &d.named(a)).replace("{b}", &d.named(b)),
                    Err(Stuck::Fails(a)) => t("Dort würde „{a}“ nicht mehr gelingen. Alles bleibt an seinem Platz.", "“{a}” would fail there, so everything stays in place.").replace("{a}", &d.named(a)),
                };
                self.toast(say);
            }
            Do::Leave(ids) => {
                let m = &d.design.model;
                let at: Vec<usize> = m.steps.iter().enumerate().filter(|(_, s)| ids.contains(&s.id)).map(|(i, _)| i).collect();
                let Some(g) = at.first().and_then(|i| m.steps[*i].group) else { return };
                let first = m.steps.iter().position(|s| s.group == Some(g)).unwrap_or(0);
                let last = m.steps.iter().rposition(|s| s.group == Some(g)).unwrap_or(0);
                let label = t("Aus dem Ordner genommen", "Taken out of the folder");
                let ok = d.design.shift(label, &ids, last + 1, Some(None)).is_ok() || d.design.shift(label, &ids, first, Some(None)).is_ok();
                d.touch();
                if !ok {
                    self.toast(t("Davor und danach liegen Schritte, die damit zusammenhängen. Löse stattdessen den Ordner auf.", "Steps before and after depend on it. Dissolve the folder instead."));
                }
            }
            Do::Off(ids, off) => {
                d.design.edit(t("Schritt ein- oder ausschalten", "Turn step on or off"), |m| m.steps.iter_mut().filter(|s| ids.contains(&s.id)).for_each(|s| s.off = off));
                d.touch();
            }
            Do::AllOn => {
                d.design.edit(t("Schritt ein- oder ausschalten", "Turn step on or off"), |m| m.steps.iter_mut().for_each(|s| s.off = false));
                d.touch();
            }
            Do::Del(ids) => self.cad_delete_steps(&ids),
            Do::Group(ids) => {
                let Some(g) = d.design.bundle(t("Ordner angelegt", "Folder created"), &ids, "") else { return };
                d.touch();
                self.cad.naming = naming(self.m().expect("eben noch da"), What::Group(g));
            }
            Do::Ungroup(g) => {
                d.design.unbundle(t("Ordner aufgelöst", "Folder dissolved"), g);
                d.touch();
            }
            Do::Fold(g) => {
                // Auf- und Zuklappen gehört zur Ansicht und lässt sich nicht zurücknehmen.
                if let Some(g) = d.design.model.groups.iter_mut().find(|x| x.id == g) {
                    g.shut = !g.shut;
                }
                d.touch();
            }
            Do::Rename(w) => {
                // Im zugeklappten Ordner wäre das Feld nicht zu sehen.
                if let What::Step(i) = w {
                    let g = d.design.model.step(i).and_then(|s| s.group);
                    d.design.model.groups.iter_mut().filter(|x| Some(x.id) == g).for_each(|x| x.shut = false);
                    self.cad.seek = Some(i);
                }
                self.cad.naming = naming(self.m().expect("eben noch da"), w);
            }
            Do::Named(w, n) => {
                let n = n.trim().to_string();
                let same = match w {
                    What::Step(i) => d.named(i) == n,
                    What::Group(g) => d.design.model.group(g).is_none_or(|g| d.group_name(g) == n),
                };
                if same {
                    return;
                }
                d.design.edit(t("Umbenennen", "Rename"), |m| match w {
                    What::Step(i) => _ = m.step_mut(i).map(|s| s.name = n),
                    What::Group(g) => _ = m.groups.iter_mut().find(|x| x.id == g).map(|g| g.name = n),
                });
                d.touch();
            }
            Do::Tag(ids, c) => {
                d.design.edit(t("Kennfarbe", "Color Label"), |m| m.steps.iter_mut().filter(|s| ids.contains(&s.id)).for_each(|s| s.tag = c));
                d.touch();
            }
            Do::Copy(ids) => self.steps_copy(&ids),
            Do::Cut(ids) => {
                self.steps_copy(&ids);
                self.cad_delete_steps(&ids);
            }
            Do::Find(i) => self.step_find(i),
            Do::Swap(i) => {
                let Some(k) = d.design.model.step(i).and_then(|s| turned(&s.kind)) else { return };
                let label = form::kind_name(&k);
                let r = d.design.replace(label, i, k);
                d.touch();
                if let Err(e) = r {
                    self.cad_fail(&e);
                }
            }
            Do::Sizes(i) => {
                d.choose_steps(&[i]);
                self.cad.step = None;
                self.cad.unfold = Some(0);
                self.ui.panels_hidden = false;
                self.cad.anchor = Some(i);
                self.cad.sizes = true;
            }
        }
    }
    /// Rechnet jeden Schritt neu und sagt, wie lange das dauert.
    pub fn steps_refresh(&mut self) {
        let Some(d) = self.mm() else { return };
        d.design.refresh();
        d.touch();
        let all: f32 = d.design.spent.iter().sum();
        let slow = d.design.spent.iter().zip(&d.design.model.steps).max_by(|a, b| a.0.total_cmp(b.0)).map(|(t, s)| (*t, d.step_name(s)));
        let bad = d.design.errors.iter().flatten().count();
        let mut s = t("Alle Schritte neu berechnet in {}.", "All steps recalculated in {}.").replace("{}", &spent(all));
        if let Some((v, n)) = slow.filter(|x| x.0 > 20.0) {
            s += &format!(" {}", t("Am längsten braucht „{a}“ mit {b}.", "“{a}” takes longest with {b}.").replace("{a}", &n).replace("{b}", &spent(v)));
        }
        if bad > 0 {
            s += &format!(" {}", t("{} Schritte haben einen Fehler, siehe Zeitleiste.", "{} steps have an error, see the timeline.").replace("{}", &bad.to_string()));
        }
        self.toast(s);
    }
    fn steps_copy(&mut self, ids: &[u32]) {
        let Some(d) = self.m() else { return };
        let b = d.design.pick_up(ids);
        if b.is_empty() {
            return;
        }
        // Mit den Namen in der Zwischenablage des Systems meldet sich beim Einfügen auch das Fenster.
        self.ctx.copy_text(ids.iter().map(|i| d.named(*i)).collect::<Vec<_>>().join("\n"));
        (self.cad.steps, self.cad.clip) = (Some((d.uid, b)), None);
        self.toast(t("Kopiert.", "Copied."));
    }
    pub fn steps_paste(&mut self) {
        let Some((uid, b)) = self.cad.steps.clone() else { return };
        let Some(d) = self.mm() else { return };
        let home = uid == d.uid && b.fits(&d.design.model);
        let new = d.design.put_down(t("Einfügen", "Paste"), &b, home);
        d.touch();
        d.choose_steps(&new);
        let bad = new.iter().filter(|i| d.design.error(**i).is_some()).count();
        let s = if bad > 0 { t("Eingefügt. {} Schritte finden hier ihre Flächen oder Kanten nicht und brauchen eine neue Auswahl.", "Pasted. {} steps cannot find their faces or edges here and need a new selection.").replace("{}", &bad.to_string()) } else { t("An der Zeitmarke eingefügt.", "Pasted at the time marker.").into() };
        self.cad.seek = new.first().copied();
        self.toast(s);
    }
    /// Zeigt im Browser, was ein Schritt beiträgt: ihn selbst oder seine Körper.
    fn step_find(&mut self, id: u32) {
        let Some(d) = self.mm() else { return };
        let Some(s) = d.design.model.step(id) else { return };
        let (group, picks) = match s.kind {
            Kind::Sketch { .. } => (t("Skizzen", "Sketches"), vec![step_pick(id, &s.kind)]),
            Kind::Plane { .. } | Kind::Axis { .. } | Kind::Point { .. } => (t("Hilfsgeometrie", "Construction"), vec![step_pick(id, &s.kind)]),
            Kind::Canvas { .. } => (t("Vorlagen", "References"), vec![step_pick(id, &s.kind)]),
            _ => {
                let st = d.design.state();
                (t("Körper", "Bodies"), d.design.changed(id).into_iter().filter(|b| st.body(*b).is_ok()).map(Pick::Body).collect())
            }
        };
        let Some(first) = picks.first().cloned() else {
            return self.toast(t("Von diesem Schritt ist im fertigen Modell kein Körper übrig.", "No body of this step is left in the finished model."));
        };
        d.sel = picks.into_iter().map(|p| (p, [0.0; 3])).collect();
        d.rev += 1;
        self.cad.search.clear();
        self.cad.find = Some(first);
        self.ui.panels_hidden = false;
        self.ctx.data_mut(|d| {
            d.insert_persisted(Id::unique(("cad-group", group)), true);
            d.insert_persisted(Id::unique(("cad-card", true, t("Browser", "Browser"))).with("open"), true);
        });
    }
    /// Tasten für gewählte Schritte. Gibt an, ob die Eingabe damit erledigt ist.
    pub fn step_key(&mut self, e: &Event) -> bool {
        let Some(d) = self.m() else { return false };
        let ids = d.picked_steps();
        if ids.is_empty() || !d.picked_bodies().is_empty() {
            return false;
        }
        let go = match e {
            Event::Copy => Do::Copy(ids),
            Event::Cut => Do::Cut(ids),
            Event::Key { key, pressed: true, modifiers: m, repeat, .. } if !m.alt => match (m.command, m.shift, key) {
                (true, false, Key::G) if !repeat => Do::Group(ids),
                (true, true, Key::G) if !repeat => match d.design.model.step(ids[0]).and_then(|s| s.group) {
                    Some(g) => Do::Ungroup(g),
                    None => return true,
                },
                (false, false, Key::F2) => Do::Rename(What::Step(ids[0])),
                (false, false, Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown) => {
                    let steps = &d.design.model.steps;
                    let back = matches!(key, Key::ArrowLeft | Key::ArrowUp);
                    let end = if back { ids.first() } else { ids.last() };
                    let at = steps.iter().position(|s| Some(&s.id) == end).unwrap_or(0);
                    let to = if back { at.saturating_sub(1) } else { (at + 1).min(steps.len() - 1) };
                    Do::Choose(vec![steps[to].id])
                }
                _ => return false,
            },
            _ => return false,
        };
        self.course(go);
        true
    }

    /// Ein gewählter Schritt in den Eigenschaften: Name, Kennfarbe, Maße und Zusammenhänge.
    pub fn step_props(&mut self, ui: &mut Ui, id: u32) {
        let k = tk();
        let mut acts = vec![];
        let focus = std::mem::take(&mut self.cad.sizes);
        let card = self.cad.step.take();
        let Some(d) = self.mm() else { return };
        let Some(s) = d.design.model.step(id).cloned() else { return };
        let uid = d.uid;
        let fact = |ui: &mut Ui, n: &str, v: &str| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(n).color(k.muted));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.add(Label::new(v).truncate()));
            });
        };
        section(ui, t("Schritt", "Step"));
        let name = d.step_name(&s);
        if let Some(n) = commit(ui, Id::unique(("step-name", id)), &name, ui.available_width() - 14.0, t("Name", "Name"), false) {
            acts.push(Do::Named(What::Step(id), n));
        }
        fact(ui, t("Art", "Kind"), form::kind_name(&s.kind));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label(RichText::new(t("Kennfarbe", "Color Label")).color(k.muted));
            let (r, x) = ui.allocate_exact_size(Vec2::splat(13.0), Sense::click());
            x.widget_info(|| WidgetInfo::labeled(Role::Button, true, t("Ohne Kennfarbe", "No Color Label")));
            ui.painter().circle_stroke(r.center(), 5.5, Stroke::new(if s.tag.is_none() { 1.8 } else { 1.0 }, if s.tag.is_none() { k.accent } else { k.muted }));
            if x.on_hover_text(t("Ohne Kennfarbe", "No Color Label")).clicked() {
                acts.push(Do::Tag(vec![id], None));
            }
            for (i, c) in PALETTE.iter().enumerate().skip(3) {
                if crate::widgets::swatch(ui, rgb(*c), Vec2::splat(13.0), color_name(i)).clicked() {
                    acts.push(Do::Tag(vec![id], Some(*c)));
                }
            }
        });
        if let Some(e) = d.design.error(id) {
            ui.add(Label::new(RichText::new(msg(e.message(de()))).size(12.0).color(k.danger)).wrap());
        }
        // Maße: dieselben Felder wie beim Bearbeiten, aber ohne das Modell zurückzustellen.
        let vars = d.design.vars.clone();
        let before = d.design.before(id);
        let weld = d.design.state().welds.get(&id).copied();
        let mut c = card.filter(|c| c.uid == uid && c.form.id == id && c.good == s.kind).unwrap_or_else(|| Card { uid, form: form::Form::new(id, false, s.kind.clone(), form::Part::Main, false, Default::default()), good: s.kind.clone(), bad: None });
        c.form.focus = focus;
        let was = c.form.kind.clone();
        section(ui, t("Maße", "Dimensions"));
        let top = ui.cursor().min.y;
        if let Kind::Sketch { sketch } = &mut c.form.kind {
            let mut first = focus;
            let mut n = [0; 4];
            for r in sketch.rules.values_mut() {
                let Rule::Dim { gauge, value, driven: false, quiet: false, .. } = r else { continue };
                let (i, name, unit) = match gauge {
                    Gauge::Angle(..) => (0, t("Winkel", "Angle"), "°"),
                    Gauge::Radius(_) => (1, t("Radius", "Radius"), "mm"),
                    Gauge::Diameter(_) => (2, t("Durchmesser", "Diameter"), "mm"),
                    _ => (3, t("Maß", "Dimension"), "mm"),
                };
                n[i] += 1;
                form::num_field(ui, &format!("{name} {}", n[i]), value, &vars, unit, &mut first);
            }
        } else {
            form::kind_ui(ui, &mut c.form, &vars, &before, weld);
        }
        if ui.cursor().min.y - top < 4.0 {
            hint(ui, t("Dieser Schritt hat keine Maße. Ein Doppelklick in der Zeitleiste öffnet ihn.", "This step has no dimensions. Double-click it in the timeline to open it."));
        }
        if c.form.kind != was {
            match d.design.adjust(form::kind_name(&c.form.kind), id, c.form.kind.clone()) {
                Ok(()) => {
                    (c.good, c.bad) = (c.form.kind.clone(), None);
                    d.touch();
                }
                Err(e) => {
                    c.bad = Some(e);
                    d.touch();
                }
            }
        }
        if let Some(e) = &c.bad {
            ui.add(Label::new(RichText::new(msg(e.message(de()))).size(12.0).color(k.danger)).wrap());
        }
        ui.add_space(2.0);
        if crate::widgets::primary(ui, t("Bearbeiten", "Edit")).clicked() {
            self.cad_do(Act::Open(Pick::Step(id)));
            return;
        }
        // Zusammenhänge: was er braucht und was ihn braucht.
        let bases: Vec<u32> = d.design.needs(id);
        let heirs: Vec<u32> = d.design.model.steps.iter().filter(|x| x.id != id && d.design.needs(x.id).contains(&id)).map(|x| x.id).collect();
        for (title, ids, tone) in [(t("Baut auf", "Based on"), bases, ORANGE), (t("Gebraucht von", "Needed by"), heirs, VIOLET)] {
            let list: Vec<&Step> = d.design.model.steps.iter().filter(|s| ids.contains(&s.id) && s.id != id).collect();
            if list.is_empty() {
                continue;
            }
            section(ui, title);
            for s in list {
                let name = d.step_name(s);
                let (r, x) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
                x.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
                if x.hovered() {
                    ui.painter().rect_filled(r, k.rad(0.6), k.panel3);
                }
                ui.painter().circle_filled(r.left_center() + vec2(6.0, 0.0), 3.5, tone);
                kind_cmd(&s.kind).paint(ui.painter(), Rect::from_center_size(r.left_center() + vec2(22.0, 0.0), Vec2::splat(16.0)), 1.0);
                let g = short(ui, &name, 12.5, r.width() - 40.0, false);
                ui.painter().galley_with_override_text_color(pos2(r.min.x + 35.0, r.center().y - g.size().y / 2.0), g, k.text);
                if x.clicked() {
                    acts.push(Do::Choose(vec![s.id]));
                }
            }
        }
        if let Some(v) = d.design.model.steps.iter().position(|s| s.id == id).and_then(|i| d.design.spent.get(i)).filter(|v| **v >= 1.0) {
            fact(ui, t("Rechenzeit", "Calculation time"), &spent(*v));
        }
        self.cad.step = Some(c);
        acts.into_iter().for_each(|a| self.course(a));
    }
    /// Was vom Löschen dieser Schritte betroffen ist.
    pub fn steps_ask_ui(&mut self, ui: &mut Ui, ids: &[u32], more: &[u32], all: &mut bool) -> crate::dialogs::End {
        let k = tk();
        let Some(d) = self.m() else { return crate::dialogs::End::Cancel };
        let s = if more.len() == 1 { t("Ein späterer Schritt braucht, was hier gelöscht wird:", "One later step needs what is being deleted:").to_string() } else { t("{} spätere Schritte brauchen, was hier gelöscht wird:", "{} later steps need what is being deleted:").replace("{}", &more.len().to_string()) };
        ui.add(Label::new(s).wrap());
        ui.add_space(4.0);
        ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
            for s in more.iter().filter_map(|i| d.design.model.step(*i)) {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                    kind_cmd(&s.kind).paint(ui.painter(), r, 1.0);
                    ui.label(RichText::new(d.step_name(s)).color(k.text));
                });
            }
        });
        ui.add_space(6.0);
        crate::widgets::dot_value(ui, all, true, t("Auch diese Schritte löschen", "Delete these steps too"));
        let text = if ids.len() == 1 { t("Nur den gewählten löschen, die anderen zeigen dann einen Fehler", "Delete only the selected one; the others will show an error") } else { t("Nur die gewählten löschen, die anderen zeigen dann einen Fehler", "Delete only the selected ones; the others will show an error") };
        crate::widgets::dot_value(ui, all, false, text);
        crate::dialogs::footer(ui, t("Löschen", "Delete"), true)
    }
    pub fn steps_remove(&mut self, ids: &[u32]) {
        let Some(d) = self.mm() else { return };
        d.design.edit(t("Schritt gelöscht", "Step deleted"), |m| m.take_out(ids));
        d.touch();
    }
}
/// Rechenzeit in Worten.
fn spent(ms: f32) -> String {
    if ms >= 1000.0 { format!("{} s", super::num(f64::from(ms) / 1000.0)) } else { format!("{} ms", ms.round()) }
}
/// Textfeld über einem Schritt oder Ordner: fertig, und der neue Name.
fn name_field(ui: &mut Ui, n: &mut Naming, r: Rect, view: View) -> (bool, Option<String>) {
    let k = tk();
    let seen = ui.clip_rect();
    let wide = if view == View::List { (r.width() - 44.0).max(120.0) } else { 170.0 };
    let at = match view {
        View::List => pos2(r.min.x + 36.0, r.min.y - 2.0),
        View::Rows => pos2(r.center().x - wide / 2.0, r.max.y - 26.0),
        View::Bar => pos2(r.min.x, r.min.y - 36.0),
    };
    let at = pos2(at.x.min(seen.max.x - wide - 14.0).max(seen.min.x), at.y);
    let (mut end, mut done) = (false, None);
    Area::new(Id::unique("cad-naming")).order(Order::Foreground).fixed_pos(at).show(ui.ctx(), |ui| {
        Frame::new().fill(k.panel2).stroke(Stroke::new(1.0, k.accent)).corner_radius(k.rad(0.7)).inner_margin(Margin::same(3)).show(ui, |ui| {
            let e = ui.add(TextEdit::singleline(&mut n.text).desired_width(wide - 14.0).margin(Margin::symmetric(5, 3)));
            e.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, t("Name", "Name")));
            if std::mem::take(&mut n.fresh) {
                e.request_focus();
                form::mark_all(ui, &e, &n.text);
            } else if e.lost_focus() || !e.has_focus() {
                end = true;
                if !ui.input(|i| i.key_pressed(Key::Escape)) {
                    done = Some(n.text.clone());
                }
            }
        });
    });
    (end, done)
}
