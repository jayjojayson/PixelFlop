//! Bereiche der Entwicklung im Fotobereich: auf dem Foto ziehen und malen, in der rechten Spalte einstellen.

use super::{Change, Drag, View, parts};
use crate::app::App;
use crate::commands::Cmd;
use crate::icons::{self, Icon};
use crate::lang::t;
use crate::more::Extra;
use crate::theme::tk;
use crate::widgets::*;
use eframe::egui::*;
use pixelflop_core::area::{Area, Form, Recipe, Stroke as Dab};
use pixelflop_core::filters;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Line,
    Round,
    Brush,
}
impl Tool {
    const ALL: [Tool; 3] = [Tool::Line, Tool::Round, Tool::Brush];
    fn of(f: &Form) -> Tool {
        match f {
            Form::Line { .. } => Tool::Line,
            Form::Round { .. } => Tool::Round,
            Form::Brush { .. } => Tool::Brush,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Tool::Line => t("Verlauf", "Gradient"),
            Tool::Round => t("Kreis", "Circle"),
            Tool::Brush => t("Pinsel", "Brush"),
        }
    }
    fn tip(self) -> &'static str {
        match self {
            Tool::Line => t("Auf dem Foto von der vollen Wirkung dorthin ziehen, wo sie enden soll. Umschalt hält die Richtung gerade.", "Drag on the photo from full effect to where it should end. Shift keeps the direction straight."),
            Tool::Round => t("Auf dem Foto von der Mitte nach außen ziehen. Umschalt ergibt einen runden Kreis.", "Drag on the photo from the center outwards. Shift makes a perfect circle."),
            Tool::Brush => t("Über die gewünschte Stelle malen. Alt radiert.", "Paint over the spot you want. Alt erases."),
        }
    }
    fn icon(self) -> Icon {
        match self {
            Tool::Line => Icon::Gradient,
            Tool::Round => Icon::Ellipse,
            Tool::Brush => Icon::Brush,
        }
    }
}
/// Griff, der gerade gezogen wird.
#[derive(Clone, Copy, PartialEq)]
enum Hold {
    New,
    From,
    To,
    Whole,
    Side(usize),
    Turn,
    Paint,
}
struct Grab {
    hold: Hold,
    area: Area,
    /// Ort beim Anfassen und zuletzt
    start: [f32; 2],
    at: [f32; 2],
}
/// Zustand der Bereiche: Werkzeug, Auswahl und Pinsel.
pub struct Local {
    pub tool: Option<Tool>,
    pub sel: Option<u32>,
    /// Wirkung rot zeigen
    pub show: bool,
    /// Durchmesser in Prozent der langen Seite, weicher Rand und Deckkraft in Prozent
    pub size: f32,
    pub soft: f32,
    pub flow: f32,
    pub erase: bool,
    /// Lage des Fotos auf dem Bildschirm
    pub place: Rect,
    grab: Option<Grab>,
}
impl Default for Local {
    fn default() -> Self {
        Local { tool: None, sel: None, show: false, size: 10.0, soft: 60.0, flow: 100.0, erase: false, place: Rect::NOTHING, grab: None }
    }
}
impl Local {
    /// Bereich, der rot erscheint. Solange er nichts verändert, wäre er sonst unsichtbar.
    pub(super) fn tint(&self, r: &Recipe) -> Option<u32> {
        let id = self.grab.as_ref().map(|g| g.area.id).or(self.sel)?;
        r.area(id).filter(|a| self.show || a.v.iter().all(|v| *v == 0.0)).map(|a| a.id)
    }
    pub(super) fn busy(&self) -> bool {
        self.grab.is_some()
    }
    fn paints(&self, a: Option<&Area>) -> bool {
        self.tool == Some(Tool::Brush) || self.tool.is_none() && a.is_some_and(|a| Tool::of(&a.form) == Tool::Brush)
    }
    fn dab(&self, at: [f32; 2], erase: bool) -> Dab {
        Dab { size: self.size / 200.0, soft: self.soft / 100.0, flow: self.flow / 100.0, erase, at: vec![at] }
    }
}
/// Name mit laufender Nummer unter seinesgleichen.
fn title(r: &Recipe, i: usize) -> String {
    let t = Tool::of(&r.areas[i].form);
    format!("{} {}", t.name(), r.areas[..=i].iter().filter(|a| Tool::of(&a.form) == t).count())
}
fn round(p: [f32; 2]) -> [f32; 2] {
    p.map(|v| (v * 1e4).round() / 1e4)
}
/// Punkte eines Ovals auf dem Bildschirm.
fn oval(c: Pos2, r: [f32; 2], turn: f32) -> Vec<Pos2> {
    let rot = emath::Rot2::from_angle(turn.to_radians());
    (0..=72).map(|i| c + rot * (Vec2::angled(i as f32 * std::f32::consts::TAU / 72.0) * vec2(r[0], r[1]))).collect()
}

impl App {
    fn area_targets(&self, path: &Path) -> Vec<PathBuf> {
        let sel = self.pics.chosen();
        if sel.len() > 1 && !self.pics.alone && sel.iter().any(|p| p == path) { sel } else { vec![path.into()] }
    }
    fn area_change(&mut self, path: &Path, c: Change) {
        if let Some(v) = self.photo_values(path) {
            self.photo_change(self.area_targets(path), Drag { v, which: vec![], from: None, areas: c });
        }
    }
    pub fn area_tool(&mut self, tool: Option<Tool>) {
        self.pics.local.tool = tool;
        if tool.is_some() {
            if self.pics.view != View::Single {
                self.run(Cmd::X(Extra::PicsSingle));
            }
            if self.pics.half == super::Half::Before {
                self.pics.half = super::Half::After;
            }
            self.pics.local.sel = None;
        }
    }
    /// Tasten, die nur den Bereichen gelten.
    pub fn area_key(&mut self, k: Key) -> bool {
        if self.pics.view != View::Single {
            return false;
        }
        let Some(path) = self.pics.cur.clone() else { return false };
        let r = self.photo_recipe(&path).unwrap_or_default();
        let l = &mut self.pics.local;
        let sel = l.sel.filter(|s| r.area(*s).is_some());
        match k {
            Key::Escape if l.tool.is_some() => l.tool = None,
            Key::Escape if sel.is_some() => l.sel = None,
            Key::Delete | Key::Backspace if sel.is_some() => {
                l.sel = None;
                self.area_change(&path, Change::Drop(sel.unwrap_or(0)));
            }
            Key::M if sel.is_some() => l.show = !l.show,
            Key::Plus | Key::Equals | Key::CloseBracket if l.paints(sel.and_then(|s| r.area(s))) => l.size = (l.size * 1.2).min(100.0),
            Key::Minus | Key::OpenBracket if l.paints(sel.and_then(|s| r.area(s))) => l.size = (l.size / 1.2).max(0.5),
            _ => return false,
        }
        true
    }

    /// Griffe und Werkzeuge auf dem Foto; `q` ist seine Lage auf dem Bildschirm. Gibt an, ob die linke Taste schon vergeben ist.
    pub(super) fn area_canvas(&mut self, ui: &Ui, s: &Response, q: Rect, clip: Rect, path: &Path) -> bool {
        let Some(r) = self.photo_recipe(path) else { return false };
        self.pics.local.place = q;
        let k = tk();
        let long = q.width().max(q.height()).max(1.0);
        let to = |p: [f32; 2]| q.min + vec2(p[0], p[1]) * q.size();
        let of = |p: Pos2| [(p.x - q.min.x) / q.width().max(1.0), (p.y - q.min.y) / q.height().max(1.0)];
        let (pos, down, pressed, m) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down(), i.pointer.primary_pressed(), i.modifiers));
        let chosen = self.pics.local.sel.and_then(|id| r.area(id)).cloned();
        let paints = self.pics.local.paints(chosen.as_ref());
        // Griffe des gewählten Bereichs
        let handles = |a: &Area| -> Vec<(Hold, Pos2)> {
            match &a.form {
                Form::Line { from, to: end } => vec![(Hold::From, to(*from)), (Hold::To, to(*end)), (Hold::Whole, to(*from) + (to(*end) - to(*from)) / 2.0)],
                Form::Round { mid, size, turn, .. } => {
                    let (c, rot) = (to(*mid), emath::Rot2::from_angle(turn.to_radians()));
                    let [x, y] = size.map(|v| v * long);
                    let mut v = vec![(Hold::Whole, c), (Hold::Turn, c + rot * vec2(0.0, -y - 26.0))];
                    v.extend([(0, vec2(x, 0.0)), (0, vec2(-x, 0.0)), (1, vec2(0.0, y)), (1, vec2(0.0, -y))].map(|(i, d)| (Hold::Side(i), c + rot * d)));
                    v
                }
                Form::Brush { .. } => vec![],
            }
        };
        let near = |a: &Area, p: Pos2| handles(a).into_iter().map(|h| (h.0, h.1.distance(p))).filter(|h| h.1 < 13.0).min_by(|a, b| a.1.total_cmp(&b.1)).map(|h| h.0);
        let over = pos.filter(|p| s.contains_pointer() && clip.contains(*p));
        let l = &mut self.pics.local;
        let mut taken = l.tool.is_some() || paints || l.grab.is_some();
        if let (None, Some(p), true, true) = (&l.grab, over, pressed && !crate::mouse::taken(ui.ctx(), crate::mouse::Place::Photos), s.is_pointer_button_down_on()) {
            let at = round(of(p));
            let grab = |hold, area| Some(Grab { hold, area, start: at, at });
            match l.tool {
                Some(Tool::Line) => l.grab = grab(Hold::New, Area::new(Form::Line { from: at, to: at })),
                Some(Tool::Round) => l.grab = grab(Hold::New, Area::new(Form::Round { mid: at, size: [0.0; 2], turn: 0.0, soft: 0.5 })),
                Some(Tool::Brush) => l.grab = grab(Hold::Paint, Area::new(Form::Brush { strokes: vec![l.dab(at, false)] })),
                None => {
                    if let (true, Some(mut a)) = (paints, chosen.clone()) {
                        let dab = l.dab(at, l.erase != m.alt);
                        if let Form::Brush { strokes } = &mut a.form {
                            strokes.push(dab);
                        }
                        l.grab = grab(Hold::Paint, a);
                    } else if let Some((h, a)) = chosen.as_ref().and_then(|a| Some((near(a, p)?, a.clone()))) {
                        l.grab = grab(h, a);
                    } else if let Some(a) = r.areas.iter().find(|a| a.pin().is_some_and(|q| to(q).distance(p) < 13.0)) {
                        l.sel = Some(a.id);
                        taken = true;
                    }
                }
            }
        }
        let mut done = None;
        if let (Some(g), Some(p)) = (&mut l.grab, pos) {
            taken = true;
            let at = round(of(p));
            let step = [at[0] - g.at[0], at[1] - g.at[1]];
            let from = to(g.start);
            match (g.hold, &mut g.area.form) {
                (Hold::New | Hold::To, Form::Line { from: a, to: b }) => {
                    let d = p - to(*a);
                    *b = if !m.shift { at } else { round(of(to(*a) + if d.x.abs() > d.y.abs() { vec2(d.x, 0.0) } else { vec2(0.0, d.y) })) };
                }
                (Hold::From, Form::Line { from: a, .. }) => *a = at,
                (Hold::New, Form::Round { size, .. }) => {
                    let d = (p - from).abs() / long;
                    *size = round(if m.shift { [d.length(); 2] } else { [d.x, d.y] }.map(|v| v.max(0.004)));
                }
                (Hold::Side(i), Form::Round { mid, size, turn, .. }) => {
                    let d = emath::Rot2::from_angle(-turn.to_radians()) * (p - to(*mid)) / long;
                    let new = (if i == 0 { d.x } else { d.y }).abs().max(0.004);
                    let old = size[i];
                    size[i] = new;
                    if m.shift {
                        size[1 - i] *= new / old;
                    }
                    *size = round(*size);
                }
                (Hold::Turn, Form::Round { mid, turn, .. }) => {
                    let a = (p - to(*mid)).angle().to_degrees() + 90.0;
                    *turn = if m.shift { (a / 15.0).round() * 15.0 } else { a.round() };
                }
                (Hold::Whole, _) => g.area.shift(step),
                (Hold::Paint, Form::Brush { strokes }) => {
                    if let Some(s) = strokes.last_mut() {
                        let far = s.at.last().is_none_or(|b| to(*b).distance(p) > (s.size * long * 0.15).max(1.5));
                        if far {
                            s.at.push(at);
                        }
                    }
                }
                _ => {}
            }
            g.at = at;
            if !down {
                done = l.grab.take();
            }
        }
        if let Some(mut g) = done {
            self.pics.drag = None;
            let moved = to(g.start).distance(to(g.at)) > 4.0;
            if g.hold == Hold::New && !moved {
                // Ein bloßer Klick setzt einen Kreis in brauchbarer Größe, ein Verlauf braucht eine Richtung.
                match &mut g.area.form {
                    Form::Round { size, .. } => *size = [0.15; 2],
                    _ => return true,
                }
            }
            self.pics.local.tool = None;
            self.pics.local.sel = Some(g.area.id);
            if r.area(g.area.id) != Some(&g.area) {
                self.area_change(path, Change::Put(g.area));
            }
            return true;
        }
        if let (Some(g), Some(v)) = (&self.pics.local.grab, self.photo_values(path)) {
            self.pics.drag = Some(Drag { v, which: vec![], from: None, areas: Change::Put(g.area.clone()) });
        }

        // ---- Zeichnen ----
        let l = &self.pics.local;
        let p = ui.painter().with_clip_rect(clip);
        let (dark, white) = (Color32::from_black_alpha(140), Color32::WHITE);
        let line = |v: &[Pos2], dash: bool| {
            if dash {
                p.extend(Shape::dashed_line(v, Stroke::new(3.0, dark), 6.0, 5.0));
                p.extend(Shape::dashed_line(v, Stroke::new(1.4, white), 6.0, 5.0));
            } else {
                p.add(Shape::line(v.to_vec(), Stroke::new(3.2, dark)));
                p.add(Shape::line(v.to_vec(), Stroke::new(1.5, white)));
            }
        };
        let live = l.grab.as_ref().map(|g| &g.area).or(chosen.as_ref());
        if let Some(a) = live {
            match &a.form {
                Form::Line { from, to: end } => {
                    let (a, b) = (to(*from), to(*end));
                    let side = (b - a).normalized().rot90() * (q.width() + q.height());
                    line(&[a - side, a + side], false);
                    line(&[b - side, b + side], true);
                    line(&[a, b], false);
                }
                Form::Round { mid, size, turn, soft } => {
                    let (c, r) = (to(*mid), size.map(|v| v * long));
                    line(&oval(c, r, *turn), false);
                    if *soft > 0.02 {
                        line(&oval(c, r.map(|v| v * (1.0 - soft)), *turn), true);
                    }
                    line(&[c + emath::Rot2::from_angle(turn.to_radians()) * vec2(0.0, -r[1]), c + emath::Rot2::from_angle(turn.to_radians()) * vec2(0.0, -r[1] - 26.0)], false);
                }
                Form::Brush { .. } => {}
            }
            let hot = l.grab.as_ref().map(|g| g.hold).or_else(|| over.and_then(|p| near(a, p)));
            for (h, c) in handles(a) {
                p.circle(c, if h == Hold::Whole { 7.0 } else { 5.5 }, if hot == Some(h) || h == Hold::Whole { k.accent } else { white }, Stroke::new(1.8, if h == Hold::Whole { white } else { dark }));
            }
        }
        // Die übrigen Bereiche zeigen sich als Punkt zum Anklicken.
        let quiet = l.tool.is_none() && l.grab.is_none() && !paints;
        if quiet && (over.is_some() || chosen.is_some()) {
            for a in r.areas.iter().filter(|a| Some(a.id) != chosen.as_ref().map(|c| c.id)) {
                if let Some(c) = a.pin().map(to) {
                    let hot = over.is_some_and(|p| p.distance(c) < 13.0);
                    p.circle(c, 11.0, if hot { k.accent } else { Color32::from_black_alpha(150) }, Stroke::new(1.5, white));
                    icons::paint(&p, Rect::from_center_size(c, Vec2::splat(13.0)), Tool::of(&a.form).icon(), white);
                }
            }
        }
        if let Some(c) = over.filter(|_| s.hovered() || taken) {
            if paints {
                let r = l.size / 200.0 * long;
                p.circle_stroke(c, r, Stroke::new(2.8, dark));
                p.circle_stroke(c, r, Stroke::new(1.3, white));
                if l.soft > 2.0 {
                    p.circle_stroke(c, r * (1.0 - l.soft / 100.0), Stroke::new(1.0, Color32::from_white_alpha(110)));
                }
                if l.tool.is_none() && l.erase != m.alt {
                    p.line_segment([c - vec2(5.0, 0.0), c + vec2(5.0, 0.0)], Stroke::new(1.6, white));
                }
                ui.set_cursor_icon(CursorIcon::Crosshair);
            } else if l.tool.is_some() {
                ui.set_cursor_icon(CursorIcon::Crosshair);
            } else if l.grab.is_some() {
                ui.set_cursor_icon(CursorIcon::Grabbing);
            } else if chosen.as_ref().is_some_and(|a| near(a, c).is_some()) {
                ui.set_cursor_icon(CursorIcon::Grab);
                taken = true;
            }
        }
        taken
    }

    /// Werkzeuge und Liste der Bereiche in der rechten Spalte.
    pub(super) fn area_list(&mut self, ui: &mut Ui, path: &Path, r: &Recipe) {
        let k = tk();
        section(ui, t("Bereiche", "Areas"));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let w = (ui.available_width() - 8.0) / 3.0;
            for x in Tool::ALL {
                let on = self.pics.local.tool == Some(x);
                let (q, s) = ui.allocate_exact_size(vec2(w, 30.0), Sense::click());
                s.widget_info(|| WidgetInfo::selected(Role::Button, true, on, format!("{}: {}", t("Neuer Bereich", "New Area"), x.name())));
                let c = if on || s.hovered() { k.text } else { k.muted };
                ui.painter().rect(q, k.rad(0.8), if on { k.soft } else { k.panel3 }, Stroke::new(1.0, if on { k.accent } else { k.border }), StrokeKind::Inside);
                let g = ui.painter().layout_no_wrap(x.name().into(), FontId::proportional(12.0), c);
                let left = q.center().x - (g.size().x + 20.0) / 2.0;
                icons::paint(ui.painter(), Rect::from_center_size(pos2(left + 7.5, q.center().y), Vec2::splat(15.0)), x.icon(), if on { k.accent2 } else { c });
                ui.painter().galley(pos2(left + 20.0, q.center().y - g.size().y / 2.0), g, c);
                if s.on_hover_text(x.tip()).clicked() {
                    self.area_tool((!on).then_some(x));
                }
            }
        });
        if let Some(x) = self.pics.local.tool {
            hint(ui, x.tip());
        }
        if r.areas.is_empty() {
            if self.pics.local.tool.is_none() {
                hint(ui, t("Ein Bereich bekommt eigene Regler, etwa für einen dunkleren Himmel oder ein helleres Gesicht.", "An area gets its own sliders, for example for a darker sky or a brighter face."));
            }
            return;
        }
        let mut change = None;
        let sel = self.pics.local.sel.filter(|s| r.area(*s).is_some());
        let mut row = |ui: &mut Ui, icon: Icon, name: &str, on: bool, a: Option<&Area>| {
            let (q, s) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
            s.widget_info(|| WidgetInfo::selected(Role::Button, true, on, name));
            if on || s.hovered() {
                ui.painter().rect_filled(q, k.rad(0.7), if on { k.soft } else { k.panel3 });
            }
            let c = if a.is_some_and(|a| !a.on) { k.muted.gamma_multiply(0.6) } else if on { k.accent2 } else { k.text };
            icons::paint(ui.painter(), Rect::from_center_size(q.left_center() + vec2(15.0, 0.0), Vec2::splat(15.0)), icon, c);
            ui.painter().text(q.left_center() + vec2(30.0, 0.0), Align2::LEFT_CENTER, name, FontId::proportional(12.5), c);
            if let Some(a) = a {
                let mut b = ui.new_child(UiBuilder::new().max_rect(q.shrink2(vec2(3.0, 0.0))).layout(Layout::right_to_left(Align::Center)));
                b.spacing_mut().item_spacing.x = 2.0;
                if icon_button(&mut b, Icon::Trash, 22.0, false, &format!("{} {name}", t("Entfernen:", "Remove:"))).clicked() {
                    change = Some(Change::Drop(a.id));
                }
                if icon_button(&mut b, if a.on { Icon::Eye } else { Icon::EyeOff }, 22.0, false, &format!("{} {name}", if a.on { t("Ausschalten:", "Turn off:") } else { t("Einschalten:", "Turn on:") })).clicked() {
                    change = Some(Change::Put(Area { on: !a.on, ..a.clone() }));
                }
            }
            s.clicked()
        };
        ui.spacing_mut().item_spacing.y = 2.0;
        let mut pick = None;
        if row(ui, Icon::Image, t("Ganzes Foto", "Whole Photo"), sel.is_none(), None) {
            pick = Some(None);
        }
        for (i, a) in r.areas.iter().enumerate() {
            if row(ui, Tool::of(&a.form).icon(), &title(r, i), sel == Some(a.id), Some(a)) {
                pick = Some(Some(a.id));
            }
        }
        if let Some(p) = pick {
            (self.pics.local.sel, self.pics.local.tool) = (p, None);
        }
        if let Some(c) = change {
            self.area_change(path, c);
        }
        ui.add_space(4.0);
    }
    /// Einstellungen und Regler eines Bereichs. Gibt an, ob gerade einer gezogen wird.
    pub(super) fn area_sliders(&mut self, ui: &mut Ui, a: &mut Area) -> bool {
        let mut held = false;
        let mut slide = |ui: &mut Ui, n: &str, v: &mut f32, lo: f32, hi: f32, unit: &str| {
            let s = slider(ui, n, v, lo..=hi, unit);
            held |= s.dragged() || s.has_focus() && s.changed();
        };
        let l = &mut self.pics.local;
        ui.checkbox(&mut l.show, t("Bereich rot zeigen", "Show area in red")).on_hover_text("M");
        ui.checkbox(&mut a.invert, t("Umkehren", "Invert")).on_hover_text(t("Wirkt überall außer im Bereich.", "Applies everywhere except in the area."));
        ui.checkbox(&mut a.edges, t("Rand an Kanten anpassen", "Fit border to edges")).on_hover_text(t("Der Rand folgt den Kanten im Foto, etwa einem Dach vor dem Himmel.", "The border follows the edges in the photo, such as a roof against the sky."));
        let mut v = a.amount * 100.0;
        slide(ui, t("Stärke", "Amount"), &mut v, 0.0, 100.0, "%");
        a.amount = v / 100.0;
        match &mut a.form {
            Form::Round { soft, .. } => {
                let mut v = *soft * 100.0;
                slide(ui, t("Weiche Kante", "Feather"), &mut v, 0.0, 100.0, "%");
                *soft = v / 100.0;
            }
            Form::Brush { .. } => {
                section(ui, t("Pinsel", "Brush"));
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut l.erase, false, t("Auftragen", "Paint"));
                    ui.selectable_value(&mut l.erase, true, t("Radieren", "Erase")).on_hover_text(t("Geht auch mit gedrückter Alt-Taste.", "Also works while holding Alt."));
                });
                slider(ui, t("Größe", "Size"), &mut l.size, 0.5..=60.0, "%");
                slider(ui, t("Weiche Kante", "Feather"), &mut l.soft, 0.0..=100.0, "%");
                slider(ui, t("Deckkraft", "Opacity"), &mut l.flow, 5.0..=100.0, "%");
            }
            Form::Line { .. } => {}
        }
        let Some(f) = filters::find("develop") else { return held };
        for (title, r) in parts().into_iter().take(4) {
            section(ui, title);
            for i in r {
                let p = &f.params[i];
                // Ein Bereich darf auch weniger schärfen oder glätten als das übrige Foto.
                slide(ui, t(p.de, p.en), &mut a.v[i], -p.max, p.max, p.unit);
            }
        }
        held
    }
}
