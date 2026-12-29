//! Paneele in Gruppen: rechts, links oder schwebend, frei anzuordnen und als Arbeitsbereich zu sichern.

use crate::app::App;
use crate::icons::{self, Icon};
use crate::lang::t;
use crate::theme::{semibold, tk};
use eframe::egui::*;
use serde::{Deserialize, Serialize};

macro_rules! panels {
    ($($name:ident, $icon:ident, $de:literal, $en:literal;)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum Pane { $($name),* }
        impl Pane {
            pub const ALL: &'static [Pane] = &[$(Pane::$name),*];
            pub fn name(self) -> &'static str { match self { $(Pane::$name => t($de, $en)),* } }
            pub fn icon(self) -> Icon { match self { $(Pane::$name => Icon::$icon),* } }
        }
    };
}
panels! {
    Color, Drop, "Farbe", "Color";
    Swatches, Grid, "Felder", "Swatches";
    Gradients, Gradient, "Verläufe", "Gradients";
    Patterns, PatternStamp, "Muster", "Patterns";
    Navigator, Zoom, "Navigator", "Navigator";
    Histogram, Levels, "Histogramm", "Histogram";
    Info, Info, "Info", "Info";
    Properties, Settings, "Eigenschaften", "Properties";
    Adjustments, Adjust, "Korrekturen", "Adjustments";
    Brushes, Brush, "Pinsel", "Brushes";
    ToolPresets, Star, "Werkzeugvorgaben", "Tool Presets";
    CloneSource, Stamp, "Kopierquelle", "Clone Source";
    Shapes, ShapeOwn, "Formen", "Shapes";
    Styles, Fx, "Stile", "Styles";
    Layers, Folder, "Ebenen", "Layers";
    Channels, Mask, "Kanäle", "Channels";
    Paths, Pen, "Pfade", "Paths";
    History, Undo, "Protokoll", "History";
    Actions, Right, "Aktionen", "Actions";
    Pages, Pages, "Seiten", "Pages";
}

/// Paneele, die sich einen Platz teilen.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Group {
    pub tabs: Vec<Pane>,
    pub cur: usize,
    /// Anteil an der Höhe der Spalte.
    pub share: f32,
    /// Nur die Reiter zeigen.
    pub folded: bool,
}
impl Group {
    fn of(share: f32, tabs: &[Pane]) -> Group {
        Group { tabs: tabs.to_vec(), share, ..Default::default() }
    }
    pub fn shown(&self) -> Option<Pane> {
        self.tabs.get(self.cur).or(self.tabs.first()).copied()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Arrange {
    pub left: Vec<Group>,
    pub right: Vec<Group>,
    /// Schwebende Gruppen mit Lage und Größe.
    pub float: Vec<(Group, [f32; 4])>,
    pub left_width: f32,
}
impl Default for Arrange {
    fn default() -> Self {
        Arrange::preset(0)
    }
}

/// Platz einer Gruppe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Left(usize),
    Right(usize),
    Float(usize),
}
/// Wohin ein gezogener Reiter fällt.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Target {
    /// In die Gruppe, vor den Reiter an dieser Stelle.
    Tab(Place, usize),
    /// Als eigene Gruppe an dieser Stelle der Spalte.
    Left(usize),
    Right(usize),
    Float(Pos2),
    Close,
}

/// Mitgelieferte Arbeitsbereiche.
pub fn workspaces() -> [&'static str; 4] {
    [t("Standard", "Standard"), t("Malen", "Painting"), t("Fotografie", "Photography"), t("Grafik und Text", "Graphics and Type")]
}

impl Arrange {
    pub fn preset(i: usize) -> Arrange {
        use Pane::*;
        let g = Group::of;
        let right = match i {
            1 => vec![g(0.3, &[Color, Swatches]), g(0.38, &[Brushes, ToolPresets, Patterns, Gradients]), g(0.32, &[Layers, Channels, Paths, History])],
            2 => vec![g(0.24, &[Histogram, Navigator, Info]), g(0.38, &[Adjustments, Properties, CloneSource]), g(0.38, &[Layers, Channels, History, Actions])],
            3 => vec![g(0.28, &[Color, Swatches, Gradients]), g(0.36, &[Properties, Shapes, Styles, Patterns]), g(0.36, &[Layers, Paths, History])],
            _ => vec![g(0.27, &[Color, Swatches, Navigator, Histogram]), g(0.27, &[Properties, Adjustments, Brushes, Shapes]), g(0.46, &[Layers, Channels, Paths, History, Actions])],
        };
        Arrange { left: vec![], right, float: vec![], left_width: 260.0 }
    }
    /// Einfach heißt: Farbe wählen und Ebenen, sonst nichts.
    pub fn simple() -> Arrange {
        Arrange { right: vec![Group::of(0.34, &[Pane::Color, Pane::Swatches]), Group::of(0.66, &[Pane::Layers])], ..Arrange::preset(0) }
    }
    pub fn groups(&self) -> Vec<(Place, &Group)> {
        let l = self.left.iter().enumerate().map(|(i, g)| (Place::Left(i), g));
        l.chain(self.right.iter().enumerate().map(|(i, g)| (Place::Right(i), g))).chain(self.float.iter().enumerate().map(|(i, g)| (Place::Float(i), &g.0))).collect()
    }
    pub fn group(&mut self, p: Place) -> Option<&mut Group> {
        match p {
            Place::Left(i) => self.left.get_mut(i),
            Place::Right(i) => self.right.get_mut(i),
            Place::Float(i) => self.float.get_mut(i).map(|g| &mut g.0),
        }
    }
    pub fn find(&self, x: Pane) -> Option<(Place, usize)> {
        self.groups().into_iter().find_map(|(p, g)| Some((p, g.tabs.iter().position(|t| *t == x)?)))
    }
    /// Liegt das Paneel gerade offen da?
    pub fn is_shown(&self, x: Pane) -> bool {
        self.groups().iter().any(|(_, g)| !g.folded && g.shown() == Some(x))
    }
    fn tidy(&mut self) {
        for v in [&mut self.left, &mut self.right] {
            v.retain(|g| !g.tabs.is_empty());
        }
        self.float.retain(|g| !g.0.tabs.is_empty());
        for g in self.left.iter_mut().chain(&mut self.right).chain(self.float.iter_mut().map(|g| &mut g.0)) {
            g.cur = g.cur.min(g.tabs.len() - 1);
        }
    }
    /// Räumt auf, was eine von Hand geänderte Datei durcheinanderbringen kann.
    pub fn clean(&mut self) {
        let mut seen = vec![];
        for g in self.left.iter_mut().chain(&mut self.right).chain(self.float.iter_mut().map(|g| &mut g.0)) {
            g.tabs.retain(|x| !seen.contains(x) && { seen.push(*x); true });
            g.share = if g.share.is_finite() { g.share.clamp(0.05, 10.0) } else { 0.3 };
        }
        for f in &mut self.float {
            f.1 = [f.1[0].max(0.0), f.1[1].max(0.0), f.1[2].clamp(200.0, 900.0), f.1[3].clamp(80.0, 1400.0)].map(|v| if v.is_finite() { v } else { 200.0 });
        }
        self.left_width = if self.left_width.is_finite() { self.left_width.clamp(200.0, 520.0) } else { 260.0 };
        self.tidy();
    }
    /// Legt ein Paneel an einen neuen Platz.
    pub fn put(&mut self, x: Pane, to: Target) {
        let from = self.find(x);
        let mut to = to;
        if let Some((p, i)) = from {
            let Some(g) = self.group(p) else { return };
            // Innerhalb einer Gruppe rückt der Platz nach dem Herausnehmen auf.
            if let Target::Tab(q, at) = &mut to {
                if *q == p && *at > i {
                    *at -= 1;
                }
            }
            g.tabs.remove(i);
            if g.cur > i || g.cur >= g.tabs.len() {
                g.cur = g.cur.saturating_sub(1);
            }
        }
        // Leere Gruppen erst danach entfernen, damit die Plätze stimmen.
        match to {
            Target::Tab(p, at) => {
                if let Some(g) = self.group(p) {
                    let at = at.min(g.tabs.len());
                    g.tabs.insert(at, x);
                    (g.cur, g.folded) = (at, false);
                }
            }
            Target::Left(at) | Target::Right(at) => {
                let v = if matches!(to, Target::Left(_)) { &mut self.left } else { &mut self.right };
                let sum: f32 = v.iter().map(|g| g.share).sum();
                let g = Group::of(if v.is_empty() { 1.0 } else { sum / v.len() as f32 }, &[x]);
                v.insert(at.min(v.len()), g);
            }
            Target::Float(at) => self.float.push((Group::of(1.0, &[x]), [at.x.max(0.0), at.y.max(0.0), 280.0, 320.0])),
            Target::Close => {}
        }
        self.tidy();
    }
    /// Holt ein Paneel nach vorn und legt es dafür notfalls zu verwandten.
    pub fn show(&mut self, x: Pane) {
        if let Some((p, i)) = self.find(x) {
            if let Some(g) = self.group(p) {
                (g.cur, g.folded) = (i, false);
            }
            return;
        }
        use Pane::*;
        let kin: &[Pane] = match x {
            Color | Swatches | Navigator | Histogram | Info => &[Color, Swatches, Navigator, Histogram, Info],
            Layers | Channels | Paths | History | Actions => &[Layers, Channels, Paths, History, Actions],
            _ => &[Properties, Adjustments, Brushes, Shapes, Styles, Patterns, Gradients, ToolPresets, CloneSource],
        };
        let near = kin.iter().find_map(|k| self.find(*k)).map(|(p, _)| p);
        let near = near.or_else(|| (!self.right.is_empty()).then(|| Place::Right(self.right.len() - 1)));
        self.put(x, near.map_or(Target::Right(0), |p| Target::Tab(p, usize::MAX)));
    }
}

/// Was ein Reiter gerade erlebt; ausgeführt nach dem Zeichnen aller Gruppen.
enum Event {
    Select(Place, usize),
    Fold(Place),
    Move(Pane, Target),
    CloseGroup(Place),
}

/// Beim Ziehen gemerkte Lage der Gruppen.
#[derive(Default)]
pub struct Docks {
    pub drag: Option<Pane>,
    zones: Vec<(Place, Rect, Vec<f32>)>,
    events: Vec<Event>,
    pub simple: Option<Arrange>,
}

impl App {
    pub fn panes(&mut self) -> &mut Arrange {
        if self.set.simple { self.docks.simple.get_or_insert_with(Arrange::simple) } else { &mut self.set.panels }
    }
    pub fn show_pane(&mut self, x: Pane) {
        // Die einfache Anzeige kennt nur ihre eigenen Paneele.
        if !self.set.simple || self.panes().find(x).is_some() {
            self.panes().show(x);
        }
    }
    pub fn pane_shown(&self, x: Pane) -> bool {
        if self.set.simple { x == Pane::Color || x == Pane::Layers } else { self.set.panels.is_shown(x) }
    }
    pub fn toggle_pane(&mut self, x: Pane) {
        if self.set.panels.is_shown(x) && !self.ui.panels_hidden {
            self.set.panels.put(x, Target::Close);
        } else {
            self.ui.panels_hidden = false;
            self.show_pane(x);
        }
    }

    /// Eine Spalte am linken oder rechten Rand.
    pub fn dock_column(&mut self, ui: &mut Ui, left: bool) {
        let k = tk();
        let full = ui.available_rect_before_wrap();
        let gap = if k.gap > 0.0 { k.gap } else { 1.0 };
        let groups = if left { self.panes().left.clone() } else { self.panes().right.clone() };
        let bar = tab_height();
        let n = groups.len();
        let folded = groups.iter().filter(|g| g.folded).count() as f32;
        let room = full.height() - (n.max(1) - 1) as f32 * gap - folded * bar;
        let sum: f32 = groups.iter().filter(|g| !g.folded).map(|g| g.share).sum::<f32>().max(1e-3);
        let least = (room / (n as f32 - folded).max(1.0)).min(110.0);
        let mut hs: Vec<f32> = groups.iter().map(|g| if g.folded { bar } else { (room * g.share / sum).max(least).round() }).collect();
        // Mindesthöhen gehen zulasten der größten Gruppe.
        let over = hs.iter().sum::<f32>() - folded * bar - room;
        if let Some(i) = (0..n).filter(|i| !groups[*i].folded).max_by(|a, b| hs[*a].total_cmp(&hs[*b])) {
            hs[i] = (hs[i] - over).max(bar);
        }
        let mut y = full.min.y;
        for (i, g) in groups.iter().enumerate() {
            let place = if left { Place::Left(i) } else { Place::Right(i) };
            let r = Rect::from_min_size(pos2(full.min.x, y), vec2(full.width(), hs[i]));
            if i > 0 {
                // Griff zum Ändern der Höhe.
                let grip = Rect::from_center_size(pos2(full.center().x, y - gap / 2.0), vec2(full.width(), 7.0));
                let s = ui.interact(grip, ui.scope_id().with(("split", i)), Sense::drag()).on_hover_cursor(CursorIcon::ResizeVertical);
                let above = (0..i).rev().find(|j| !groups[*j].folded);
                if let (true, Some(j), false) = (s.dragged(), above, g.folded) {
                    let d = (s.drag_delta().y).clamp(110.0 - hs[j], hs[i] - 110.0);
                    let v = self.panes();
                    let v = if left { &mut v.left } else { &mut v.right };
                    if hs[j] + hs[i] > 220.0 && v.len() == n {
                        // Alle Anteile auf den sichtbaren Stand bringen, dann verschieben.
                        v.iter_mut().zip(&hs).filter(|(g, _)| !g.folded).for_each(|(g, h)| g.share = h / room.max(1.0));
                        v[j].share += d / room.max(1.0);
                        v[i].share -= d / room.max(1.0);
                    }
                }
                if k.lines {
                    ui.painter().hline(full.x_range(), y - 0.5, Stroke::new(1.0, if s.hovered() || s.dragged() { k.accent } else { k.border }));
                }
            }
            let mut child = ui.new_child(UiBuilder::new().id_salt(("group", left, i)).max_rect(r));
            child.set_clip_rect(r.intersect(ui.clip_rect()));
            let f = crate::layout::area_frame(k.panel, Margin::ZERO);
            child.painter().rect_filled(r, f.corner_radius, k.panel);
            self.dock_group(&mut child, place, g, r);
            y += hs[i] + gap;
        }
    }

    fn dock_group(&mut self, ui: &mut Ui, place: Place, g: &Group, r: Rect) {
        self.tab_row(ui, place, g);
        let Some(x) = g.shown().filter(|_| !g.folded) else { return };
        let body = ui.available_rect_before_wrap().shrink2(vec2(10.0, 0.0));
        let mut inner = ui.new_child(UiBuilder::new().id_salt(("body", x)).max_rect(body.with_max_y(r.max.y - 4.0)));
        inner.set_clip_rect(Rect::from_min_max(pos2(r.min.x, body.min.y), pos2(r.max.x, r.max.y - 2.0)).intersect(ui.clip_rect()));
        self.pane_ui(&mut inner, x);
    }

    fn tab_row(&mut self, ui: &mut Ui, place: Place, g: &Group) {
        let k = tk();
        let h = tab_height();
        let (r, back) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
        let simple = self.set.simple;
        let names: Vec<&str> = g.tabs.iter().map(|x| x.name()).collect();
        // Passt die Schrift nicht, wird sie etwas enger gesetzt.
        let widths = |s: f32| -> Vec<f32> { names.iter().map(|n| ui.painter().layout_no_wrap((*n).into(), semibold(s), k.text).size().x).collect() };
        let (mut size, mut pad) = (11.5, 8.0);
        let mut w = widths(size);
        let total = |w: &[f32], pad: f32| w.iter().sum::<f32>() + w.len() as f32 * 2.0 * pad;
        while total(&w, pad) > r.width() - 8.0 && size > 9.5 {
            size -= 0.5;
            pad = (pad - 1.0f32).max(4.0);
            w = widths(size);
        }
        // Was dann noch übersteht, steht im Aufklappmenü; der gewählte Reiter bleibt sichtbar.
        let cur = g.cur.min(g.tabs.len().saturating_sub(1));
        let mut show: Vec<usize> = (0..names.len()).collect();
        let mut rest = vec![];
        if total(&w, pad) > r.width() - 8.0 {
            let room = r.width() - 34.0;
            let used = |v: &[usize]| v.iter().map(|i| w[*i] + 2.0 * pad).sum::<f32>();
            while used(&show) > room && show.len() > 1 {
                let at = show.iter().rposition(|i| *i != cur).unwrap_or(0);
                rest.insert(0, show.remove(at));
            }
        }
        let mut x = r.min.x + 6.0;
        let mut edges = vec![];
        for i in show {
            let pane = g.tabs[i];
            let tr = Rect::from_min_size(pos2(x, r.min.y), vec2(w[i] + 2.0 * pad, h));
            x = tr.max.x;
            edges.push(tr.center().x);
            let on = cur == i;
            let s = ui.interact(tr, ui.scope_id().with(("tab", pane)), if simple { Sense::click() } else { Sense::click_and_drag() });
            s.widget_info(|| WidgetInfo::selected(Role::Button, true, on, names[i]));
            let lifted = self.docks.drag == Some(pane);
            let col = if lifted { k.accent } else if on { k.text } else if s.hovered() { k.accent2 } else { k.muted };
            ui.painter().text(tr.center(), Align2::CENTER_CENTER, names[i], semibold(size), col);
            if on && !g.folded {
                ui.painter().hline(tr.shrink2(vec2(pad, 0.0)).x_range(), tr.max.y - 1.0, Stroke::new(2.0, k.accent));
            }
            if s.clicked() {
                self.docks.events.push(Event::Select(place, i));
            }
            if s.double_clicked() && !simple {
                self.docks.events.push(Event::Fold(place));
            }
            if s.drag_started() {
                self.docks.drag = Some(pane);
            }
            if !simple {
                s.context_menu(|ui| crate::system::tall(ui, |ui| self.tab_menu(ui, place, pane)));
            }
        }
        if !rest.is_empty() {
            let b = Rect::from_min_size(pos2(r.max.x - 26.0, r.min.y), vec2(22.0, h));
            let s = ui.interact(b, ui.scope_id().with("more"), Sense::click());
            s.widget_info(|| WidgetInfo::labeled(Role::Button, true, t("Weitere Paneele", "More panels")));
            ui.painter().text(b.center(), Align2::CENTER_CENTER, "»", semibold(13.0), if s.hovered() { k.accent2 } else { k.muted });
            Popup::menu(&s).show(|ui| {
                for i in rest {
                    if ui.add(Button::new(names[i]).wrap_mode(TextWrapMode::Extend)).clicked() {
                        self.docks.events.push(Event::Select(place, i));
                    }
                }
            });
        }
        if k.lines {
            ui.painter().hline(r.x_range(), r.max.y, Stroke::new(1.0, k.border));
        }
        self.docks.zones.push((place, ui.max_rect(), edges));
        drop(back);
        ui.add_space(8.0);
    }

    fn tab_menu(&mut self, ui: &mut Ui, place: Place, x: Pane) {
        let far = Pos2::new(120.0, 140.0) + Vec2::splat(self.set.panels.float.len() as f32 * 24.0);
        let mut item = |ui: &mut Ui, n: &str, e: Event| {
            if ui.add(Button::new(n).wrap_mode(TextWrapMode::Extend)).clicked() {
                self.docks.events.push(e);
                ui.close();
            }
        };
        item(ui, t("Paneel schließen", "Close Panel"), Event::Move(x, Target::Close));
        item(ui, t("Gruppe schließen", "Close Group"), Event::CloseGroup(place));
        ui.separator();
        item(ui, t("Schweben lassen", "Float"), Event::Move(x, Target::Float(far)));
        item(ui, t("Links andocken", "Dock Left"), Event::Move(x, Target::Left(usize::MAX)));
        item(ui, t("Rechts andocken", "Dock Right"), Event::Move(x, Target::Right(usize::MAX)));
        ui.separator();
        item(ui, t("Einklappen oder ausklappen", "Collapse or Expand"), Event::Fold(place));
    }

    /// Schwebende Gruppen, dazu Ziehen und alles, was dabei zu tun ist.
    pub fn docks_ui(&mut self, ctx: &Context, area: Rect, busy: bool) {
        let k = tk();
        let floats = if self.set.simple { vec![] } else { self.set.panels.float.clone() };
        for (i, (g, r)) in floats.iter().enumerate() {
            let key = g.tabs.first().copied();
            let size = vec2(r[2], if g.folded { tab_height() + 4.0 } else { r[3] });
            // Kleinere Fenster holen verirrte Paneele zurück ins Bild.
            let pos = pos2(r[0].min(area.max.x - 80.0).max(area.min.x), r[1].min(area.max.y - 60.0).max(area.min.y));
            let w = Window::new("pane").id(Id::unique(("pane", key))).title_bar(false).resizable(!g.folded).min_size(vec2(200.0, 60.0)).default_pos(pos).default_size(size).constrain_to(area);
            let w = w.frame(Frame::new().fill(k.panel).stroke(Stroke::new(1.0, k.border2)).corner_radius(k.rad(1.0)).shadow(ctx.style_of(ctx.theme()).visuals.popup_shadow));
            let w = if g.folded { w.fixed_size(size) } else { w };
            let out = w.show(ctx, |ui| {
                if busy {
                    ui.disable();
                }
                let r = ui.max_rect();
                ui.set_min_size(r.size());
                self.dock_group(ui, Place::Float(i), g, r);
            });
            if let (Some(o), Some(f)) = (out, self.set.panels.float.get_mut(i)) {
                let q = o.response.rect;
                f.1 = [q.min.x, q.min.y, if g.folded { r[2] } else { q.width() }, if g.folded { r[3] } else { q.height() }];
            }
        }
        if let Some(x) = self.docks.drag {
            let (at, up) = ctx.input(|i| (i.pointer.latest_pos(), !i.pointer.any_down()));
            if ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.docks.drag = None;
            } else if let Some(at) = at {
                let (to, mark) = self.drop_target(at, area);
                let p = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::unique("pane-drop")));
                p.rect(mark, k.rad(0.6), k.accent.gamma_multiply(0.18), Stroke::new(1.5, k.accent), StrokeKind::Inside);
                let g = p.layout_no_wrap(x.name().into(), semibold(12.0), k.text);
                let tag = Rect::from_min_size(at + vec2(12.0, 8.0), g.size() + vec2(36.0, 12.0));
                p.rect(tag, k.rad(0.6), k.panel2, Stroke::new(1.0, k.border2), StrokeKind::Inside);
                icons::paint(&p, Rect::from_center_size(tag.left_center() + vec2(14.0, 0.0), Vec2::splat(14.0)), x.icon(), k.accent2);
                p.galley(tag.min + vec2(27.0, 6.0), g, k.text);
                ctx.set_cursor_icon(CursorIcon::Grabbing);
                if up {
                    self.docks.drag = None;
                    self.docks.events.push(Event::Move(x, to));
                }
            }
            if up {
                self.docks.drag = None;
            }
            ctx.request_repaint();
        }
        self.docks.zones.clear();
        for e in std::mem::take(&mut self.docks.events) {
            let a = self.panes();
            match e {
                Event::Select(p, i) => {
                    if let Some(g) = a.group(p) {
                        g.folded &= g.cur == i;
                        g.cur = i;
                    }
                }
                Event::Fold(p) => {
                    if let Some(g) = a.group(p) {
                        g.folded = !g.folded;
                    }
                }
                Event::Move(x, to) => a.put(x, to),
                Event::CloseGroup(p) => {
                    if let Some(g) = a.group(p) {
                        g.tabs.clear();
                    }
                    a.tidy();
                }
            }
        }
    }

    /// Ziel unter dem Mauszeiger und seine Hervorhebung.
    fn drop_target(&self, at: Pos2, area: Rect) -> (Target, Rect) {
        // Schwebende Gruppen liegen oben und zählen deshalb zuerst.
        if let Some((p, r, edges)) = self.docks.zones.iter().rev().find(|z| z.1.contains(at)) {
            let (p, r) = (*p, *r);
            let bar = r.with_max_y(r.min.y + tab_height());
            if bar.contains(at) {
                let n = edges.iter().filter(|x| **x < at.x).count();
                let x = if n == 0 { r.min.x + 4.0 } else { edges[n - 1] };
                return (Target::Tab(p, n), bar.with_min_x(x));
            }
            let f = (at.y - r.min.y) / r.height();
            let half = |low: bool| if low { r.with_min_y(r.center().y) } else { r.with_max_y(r.center().y) };
            let new = |i: usize| if matches!(p, Place::Left(_)) { Target::Left(i) } else { Target::Right(i) };
            return match p {
                Place::Left(i) | Place::Right(i) if f < 0.3 => (new(i), half(false)),
                Place::Left(i) | Place::Right(i) if f > 0.7 => (new(i + 1), half(true)),
                _ => (Target::Tab(p, usize::MAX), r),
            };
        }
        let edge = 36.0;
        if at.x < area.min.x + edge && self.set.panels.left.is_empty() {
            return (Target::Left(0), area.with_max_x(area.min.x + 90.0));
        }
        if at.x > area.max.x - edge && self.set.panels.right.is_empty() {
            return (Target::Right(0), area.with_min_x(area.max.x - 90.0));
        }
        let at = at - vec2(30.0, 12.0);
        (Target::Float(at), Rect::from_min_size(at, vec2(280.0, 320.0)))
    }

    // ---- Arbeitsbereiche ----

    pub fn use_workspace(&mut self, i: usize) {
        let n = workspaces().len();
        let a = if i < n { Some(Arrange::preset(i)) } else { self.set.workspaces.get(i - n).map(|w| w.1.clone()) };
        if let Some(mut a) = a {
            a.clean();
            self.set.panels = a;
            self.ui.panels_hidden = false;
            self.set.save();
        }
    }
    pub fn save_workspace(&mut self, name: &str) {
        let (name, a) = (name.trim().to_string(), self.set.panels.clone());
        match self.set.workspaces.iter_mut().find(|w| w.0 == name) {
            Some(w) => w.1 = a,
            None => self.set.workspaces.push((name, a)),
        }
        self.set.save();
    }
}

pub fn tab_height() -> f32 {
    (29.0 * tk().density).round()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(a: &Arrange) -> usize {
        a.groups().iter().map(|g| g.1.tabs.len()).sum()
    }

    #[test]
    fn panes_move_without_getting_lost() {
        let mut a = Arrange::default();
        let n = all(&a);
        a.put(Pane::Histogram, Target::Tab(Place::Right(0), 0));
        assert_eq!(a.right[0].tabs, [Pane::Histogram, Pane::Color, Pane::Swatches, Pane::Navigator]);
        a.put(Pane::Histogram, Target::Tab(Place::Right(0), 3));
        assert_eq!(a.right[0].tabs[2], Pane::Histogram, "in derselben Gruppe rückt der Platz auf");
        a.put(Pane::Layers, Target::Left(0));
        a.put(Pane::Color, Target::Float(pos2(10.0, 20.0)));
        assert_eq!((all(&a), a.left.len(), a.float.len()), (n, 1, 1));
        // Die letzte Karteikarte einer Gruppe nimmt die Gruppe mit.
        a.put(Pane::Layers, Target::Tab(Place::Right(2), 0));
        assert!(a.left.is_empty() && a.find(Pane::Layers) == Some((Place::Right(2), 0)));
        a.put(Pane::Color, Target::Close);
        assert!(a.float.is_empty() && a.find(Pane::Color).is_none());
        a.show(Pane::Color);
        assert_eq!(a.find(Pane::Color).unwrap().0, Place::Right(0));
        assert!(a.is_shown(Pane::Color));
    }

    #[test]
    fn everything_closed_can_come_back() {
        let mut a = Arrange::default();
        Pane::ALL.iter().for_each(|x| a.put(*x, Target::Close));
        assert_eq!(a.groups().len(), 0);
        Pane::ALL.iter().for_each(|x| a.show(*x));
        assert_eq!(all(&a), Pane::ALL.len());
        let s = serde_json::to_string(&a).unwrap();
        let mut b: Arrange = serde_json::from_str(&s).unwrap();
        b.right.push(Group::of(f32::NAN, &[Pane::Color]));
        b.clean();
        assert_eq!(all(&b), Pane::ALL.len(), "doppelte Paneele verschwinden");
    }
}
