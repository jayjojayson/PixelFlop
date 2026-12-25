//! Oberfläche anpassen: eigene Tastenkürzel, ausgeblendete Menüpunkte und eine eigene Werkzeugleiste.

use crate::app::App;
use crate::commands::{Cmd, keys_text};
use crate::icons;
use crate::lang::t;
use crate::more::Extra;
use crate::settings::Settings;
use crate::theme::tk;
use crate::tools::{GROUPS, Tool};
use crate::widgets::*;
use eframe::egui::*;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
struct Own {
    keys: HashMap<String, Option<(Modifiers, Key)>>,
    tools: HashMap<Tool, Option<Key>>,
    hidden: HashSet<String>,
}
thread_local! {
    /// Gilt für die Oberfläche; sie läuft in genau einem Thread.
    static OWN: RefCell<Own> = RefCell::default();
}

/// Übernimmt die Anpassungen aus den Einstellungen.
pub fn apply(s: &Settings) {
    let mut o = Own { hidden: s.hidden.iter().cloned().collect(), ..Default::default() };
    for (id, k) in &s.keys {
        match id.strip_prefix("Tool.") {
            Some(n) => {
                if let Some(x) = Tool::ALL.iter().find(|x| format!("{x:?}") == n) {
                    o.tools.insert(*x, Key::from_name(k));
                }
            }
            None => _ = o.keys.insert(id.clone(), parse(k)),
        }
    }
    OWN.with(|c| *c.borrow_mut() = o);
}
fn parse(s: &str) -> Option<(Modifiers, Key)> {
    let mut m = Modifiers::NONE;
    let mut p = s;
    while let Some((a, rest)) = p.split_once('+').filter(|x| !x.1.is_empty()) {
        match a {
            "Cmd" => m |= Modifiers::COMMAND,
            "Alt" => m.alt = true,
            "Shift" => m.shift = true,
            _ => return None,
        }
        p = rest;
    }
    Some((m, Key::from_name(p)?))
}
fn text((m, k): (Modifiers, Key)) -> String {
    let mut s = String::new();
    for (on, n) in [(m.command, "Cmd+"), (m.alt, "Alt+"), (m.shift, "Shift+")] {
        if on {
            s += n;
        }
    }
    s + k.name()
}
/// Eigenes Kürzel eines Befehls: `None` ohne Anpassung, `Some(None)` abgeschaltet.
pub fn own_key(c: Cmd) -> Option<Option<(Modifiers, Key)>> {
    OWN.with(|o| {
        let o = o.borrow();
        if o.keys.is_empty() { None } else { o.keys.get(&c.key()).copied() }
    })
}
pub fn own_tool_key(x: Tool) -> Option<&'static str> {
    OWN.with(|o| o.borrow().tools.get(&x).map(|k| k.map_or("", Key::name)))
}
pub fn hidden(c: Cmd) -> bool {
    OWN.with(|o| {
        let o = o.borrow();
        !o.hidden.is_empty() && o.hidden.contains(&c.key())
    })
}
/// Trennlinie, die weder doppelt noch ganz oben steht, wenn Menüpunkte fehlen.
pub fn line(ui: &mut Ui) {
    if crate::system::recording() {
        return crate::system::note_line();
    }
    let id = Id::unique("menu-line");
    let y = ui.cursor().top();
    let last: Option<(LayerId, f32)> = ui.data(|d| d.get_temp(id));
    if ui.min_rect().height() < 2.0 || last == Some((ui.layer_id(), y)) {
        return;
    }
    ui.separator();
    let at = (ui.layer_id(), ui.cursor().top());
    ui.data_mut(|d| d.insert_temp(id, at));
}

/// Befehle, die sich nicht umbelegen lassen: Das System fängt ihre Tasten vorher ab.
fn fixed(c: Cmd) -> bool {
    matches!(c, Cmd::Cut | Cmd::Copy | Cmd::Paste)
}
/// Ohne diese Punkte käme man nicht mehr zurück.
fn needed(c: Cmd) -> bool {
    matches!(c, Cmd::Quit | Cmd::Prefs | Cmd::X(Extra::Customize))
}

#[derive(Default)]
pub struct Custom {
    pub tab: usize,
    q: String,
    /// Kennung des Befehls, dessen Kürzel gerade eingegeben wird.
    pub rec: Option<String>,
    note: String,
}

/// Name in Listen, wo der Zusammenhang des Menüs fehlt.
pub fn full_name(c: Cmd) -> String {
    match c {
        Cmd::SetTheme(x) => format!("Theme {}", x.name()),
        Cmd::X(Extra::Pane(_)) => format!("{}: {}", t("Paneel", "Panel"), c.name()),
        Cmd::X(Extra::Workspace(_)) => format!("{}: {}", t("Arbeitsbereich", "Workspace"), c.name()),
        _ => c.name(),
    }
}

impl App {
    /// Werkzeuggruppen der Leiste, wie eingestellt.
    pub fn toolbar(&self) -> Vec<Vec<Tool>> {
        self.set.toolbar.clone().unwrap_or_else(|| GROUPS.iter().map(|g| g.to_vec()).collect())
    }
    pub fn customize(&mut self, tab: usize) {
        self.cust = Custom { tab, ..Default::default() };
        self.dialog = Some(crate::dialogs::Dialog::Customize);
    }

    /// Belegt eine Taste neu und nimmt sie einem anderen Befehl notfalls weg.
    pub fn assign(&mut self, id: &str, k: Option<(Modifiers, Key)>) {
        self.cust.note.clear();
        if let Some(x) = id.strip_prefix("Tool.") {
            let Some(tool) = Tool::ALL.iter().find(|t| format!("{t:?}") == x) else { return };
            // Werkzeuge hören auf einzelne Buchstaben; dieselbe Taste wechselt zwischen ihnen.
            let n = k.map_or("", |k| k.1.name());
            if !(n.is_empty() || n.len() == 1 && n.bytes().all(|b| b.is_ascii_uppercase())) || k.is_some_and(|k| k.0.any()) {
                self.cust.note = t("Werkzeuge bekommen einen einzelnen Buchstaben ohne Zusatztaste.", "Tools take a single letter without modifiers.").into();
                return;
            }
            if let Some(c) = k.and_then(|k| self.key_owner(k)) {
                self.cust.note = format!("{} „{}“ {}", n, full_name(c), t("gehört schon diesem Befehl und hat dort Vorrang.", "already belongs to this command, which takes precedence."));
            }
            self.set.keys.insert(format!("Tool.{tool:?}"), n.into());
        } else {
            if let Some(o) = k.and_then(|k| self.key_owner(k)).filter(|c| c.key() != id) {
                if fixed(o) {
                    self.cust.note = format!("„{}“: {}", o.name(), t("Diese Taste gehört dem System.", "This key belongs to the system."));
                    return;
                }
                self.set.keys.insert(o.key(), String::new());
                self.cust.note = format!("„{}“ {}", full_name(o), t("hat diese Taste abgegeben.", "has given up this key."));
            }
            self.set.keys.insert(id.into(), k.map(text).unwrap_or_default());
        }
        apply(&self.set);
        self.set.save();
    }
    fn key_owner(&self, (m, k): (Modifiers, Key)) -> Option<Cmd> {
        Cmd::all().into_iter().find(|c| c.shortcut().is_some_and(|(n, q)| q == k && n.command == m.command && n.alt == m.alt && n.shift == m.shift))
    }
    pub fn hide_command(&mut self, c: Cmd, off: bool) {
        if off && !needed(c) { self.set.hidden.insert(c.key()) } else { self.set.hidden.remove(&c.key()) };
        apply(&self.set);
        self.set.save();
    }
    pub fn set_toolbar(&mut self, v: Option<Vec<Vec<Tool>>>) {
        self.set.toolbar = v.map(|v| v.into_iter().filter(|g| !g.is_empty()).collect());
        // Gemerkte Plätze gelten für die alte Leiste.
        self.group.clear();
        self.set.save();
    }

    pub fn customize_ui(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            for (i, n) in [t("Tastenkürzel", "Keyboard Shortcuts"), t("Menüs", "Menus"), t("Werkzeugleiste", "Toolbar")].into_iter().enumerate() {
                if ui.selectable_label(self.cust.tab == i, n).clicked() {
                    (self.cust.tab, self.cust.rec) = (i, None);
                }
            }
        });
        ui.add_space(2.0);
        match self.cust.tab {
            0 => self.custom_keys(ui),
            1 => self.custom_menus(ui),
            _ => self.custom_toolbar(ui),
        }
    }
    fn custom_search(&mut self, ui: &mut Ui) -> String {
        ui.add(TextEdit::singleline(&mut self.cust.q).hint_text(t("Befehl oder Werkzeug suchen", "Search commands or tools")).desired_width(f32::INFINITY));
        self.cust.q.trim().to_lowercase()
    }

    fn custom_keys(&mut self, ui: &mut Ui) {
        let k = tk();
        hint(ui, t("Auf ein Kürzel klicken und die neue Tastenkombination drücken. Rücktaste nimmt es weg, Esc bricht ab.", "Click a shortcut and press the new key combination. Backspace removes it, Esc cancels."));
        if let Some(id) = self.cust.rec.clone() {
            // Die Eingabe gehört allein dem neuen Kürzel.
            let hit = ui.input_mut(|i| {
                let hit = i.events.iter().find_map(|e| if let Event::Key { key, pressed: true, modifiers, .. } = e { Some((*key, *modifiers)) } else { None });
                i.events.retain(|e| !matches!(e, Event::Key { .. } | Event::Text(_)));
                hit
            });
            if let Some((key, m)) = hit {
                self.cust.rec = None;
                let key = if key == Key::Equals { Key::Plus } else { key };
                match key {
                    Key::Escape => {}
                    Key::Backspace if !m.any() => self.assign(&id, None),
                    _ => self.assign(&id, Some((Modifiers { alt: m.alt, shift: m.shift, ..if m.command { Modifiers::COMMAND } else { Modifiers::NONE } }, key))),
                }
            }
        }
        let q = self.custom_search(ui);
        let mut rows: Vec<(String, String, String)> = Tool::ALL.iter().map(|x| (format!("Tool.{x:?}"), x.name().to_string(), x.key().to_string())).collect();
        rows.extend(Cmd::all().into_iter().filter(|c| !fixed(*c)).map(|c| (c.key(), full_name(c), c.shortcut_text())));
        rows.retain(|r| q.is_empty() || r.1.to_lowercase().contains(&q));
        let (mut set, mut back) = (None, None);
        ScrollArea::vertical().id_salt("keys").max_height(330.0).min_scrolled_height(330.0).auto_shrink(false).show_rows(ui, 24.0, rows.len(), |ui, range| {
            for (id, name, key) in &rows[range] {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
                let own = self.set.keys.contains_key(id);
                let rec = self.cust.rec.as_ref() == Some(id);
                ui.painter().with_clip_rect(r.with_max_x(r.max.x - 190.0).intersect(ui.clip_rect())).text(r.left_center(), Align2::LEFT_CENTER, name, FontId::proportional(12.5), k.text);
                let b = Rect::from_min_max(pos2(r.max.x - 150.0, r.min.y + 1.0), pos2(r.max.x - 30.0, r.max.y - 1.0));
                let s = ui.interact(b, Id::unique(("key", id)), Sense::click());
                s.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{name}: {key}")));
                ui.painter().rect(b, 4.0, if rec { k.soft } else { k.panel2 }, Stroke::new(1.0, if rec || s.hovered() { k.accent } else { k.border }), StrokeKind::Inside);
                let label = if rec { t("Taste drücken …", "Press keys…") } else if key.is_empty() { "–" } else { key };
                ui.painter().text(b.center(), Align2::CENTER_CENTER, label, FontId::proportional(12.0), if own { k.accent2 } else if key.is_empty() { k.muted } else { k.text });
                if s.clicked() {
                    set = Some(id.clone());
                }
                if own {
                    let c = Rect::from_center_size(pos2(r.max.x - 14.0, r.center().y), Vec2::splat(20.0));
                    let s = ui.interact(c, Id::unique(("key-back", id)), Sense::click()).on_hover_text(t("Standard wiederherstellen", "Restore default"));
                    icons::paint(ui.painter(), c.shrink(3.0), icons::Icon::Undo, if s.hovered() { k.accent2 } else { k.muted });
                    if s.clicked() {
                        back = Some(id.clone());
                    }
                }
            }
        });
        if let Some(id) = set {
            self.cust.rec = Some(id);
            // Das Suchfeld darf die Tasten nicht mehr bekommen.
            ui.memory_mut(|m| if let Some(f) = m.focused() { m.surrender_focus(f) });
        }
        if let Some(id) = back {
            self.set.keys.remove(&id);
            apply(&self.set);
        }
        if !self.cust.note.is_empty() {
            ui.label(RichText::new(&self.cust.note).size(11.5).color(k.accent2));
        }
        if ui.add_enabled(!self.set.keys.is_empty(), Button::new(t("Alle Kürzel zurücksetzen", "Reset All Shortcuts"))).clicked() {
            self.set.keys.clear();
            apply(&self.set);
        }
    }

    fn custom_menus(&mut self, ui: &mut Ui) {
        hint(ui, t("Abgewählte Punkte fehlen in den Menüs. Kürzel und Befehlssuche finden sie weiterhin.", "Unchecked items are missing from the menus. Shortcuts and command search still find them."));
        let q = self.custom_search(ui);
        let rows: Vec<(Cmd, String)> = Cmd::all().into_iter().filter(|c| !needed(*c)).map(|c| (c, full_name(c))).filter(|r| q.is_empty() || r.1.to_lowercase().contains(&q)).collect();
        let mut flip = None;
        ScrollArea::vertical().id_salt("menus").max_height(330.0).min_scrolled_height(330.0).auto_shrink(false).show_rows(ui, 22.0, rows.len(), |ui, range| {
            for (c, n) in &rows[range] {
                let mut on = !hidden(*c);
                if ui.checkbox(&mut on, n).changed() {
                    flip = Some((*c, !on));
                }
            }
        });
        if let Some((c, off)) = flip {
            self.hide_command(c, off);
        }
        if ui.add_enabled(!self.set.hidden.is_empty(), Button::new(t("Alle Menüpunkte zeigen", "Show All Menu Items"))).clicked() {
            self.set.hidden.clear();
            apply(&self.set);
        }
    }

    fn custom_toolbar(&mut self, ui: &mut Ui) {
        let k = tk();
        hint(ui, t("Werkzeuge in andere Gruppen ziehen. Jede Zeile ist ein Knopf der Leiste, das erste Werkzeug liegt oben.", "Drag tools into other groups. Each row is one button of the toolbar, the first tool is on top."));
        let bar = self.toolbar();
        let rest: Vec<Tool> = Tool::ALL.iter().copied().filter(|x| !bar.iter().any(|g| g.contains(x))).collect();
        let n = bar.len();
        // Zeile, Stelle und Werkzeug; Zeile n + 1 heißt: nicht in der Leiste.
        let mut drop: Option<(usize, usize, Tool)> = None;
        ScrollArea::vertical().id_salt("bar").max_height(350.0).min_scrolled_height(350.0).auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            let empty = vec![];
            for row in 0..n + 2 {
                let g = if row < n { &bar[row] } else if row == n { &empty } else { &rest };
                if row == n + 1 {
                    section(ui, t("Nicht in der Leiste", "Not in the Toolbar"));
                }
                let w = ui.available_width();
                let per = ((w - 8.0) / 32.0).floor().max(1.0) as usize;
                let lines = g.len().div_ceil(per).max(1);
                let (r, zone) = ui.allocate_exact_size(vec2(w, 32.0 * lines as f32), Sense::hover());
                let over = zone.dnd_hover_payload::<Tool>().is_some();
                ui.painter().rect(r, 5.0, if over { k.soft } else { k.panel2 }, Stroke::new(1.0, if over { k.accent } else { k.border }), StrokeKind::Inside);
                if row == n {
                    ui.painter().text(r.center(), Align2::CENTER_CENTER, t("Neue Gruppe", "New group"), FontId::proportional(11.5), k.muted);
                }
                for (i, x) in g.iter().enumerate() {
                    let c = Rect::from_min_size(r.min + vec2(4.0 + (i % per) as f32 * 32.0, 2.0 + (i / per) as f32 * 32.0), Vec2::splat(28.0));
                    let s = ui.interact(c, Id::unique(("bar", *x)), Sense::click_and_drag());
                    s.widget_info(|| WidgetInfo::labeled(Role::Button, true, x.name()));
                    s.dnd_set_drag_payload(*x);
                    paint_icon_button(ui, c, &s, x.icon(), s.dragged());
                    s.context_menu(|ui| {
                        let mut item = |ui: &mut Ui, n: &str, to: usize, at: usize| {
                            if ui.add(Button::new(n).wrap_mode(TextWrapMode::Extend)).clicked() {
                                drop = Some((to, at, *x));
                                ui.close();
                            }
                        };
                        if row > 0 && row < n {
                            item(ui, t("In die Gruppe darüber", "To the Group Above"), row - 1, usize::MAX);
                        }
                        if row + 1 < n {
                            item(ui, t("In die Gruppe darunter", "To the Group Below"), row + 1, usize::MAX);
                        }
                        item(ui, t("Eigene Gruppe", "Own Group"), n, 0);
                        if row < n {
                            item(ui, t("Aus der Leiste nehmen", "Remove from Toolbar"), n + 1, 0);
                        }
                    });
                    s.on_hover_text(x.name());
                }
                if let (Some(x), Some(p)) = (zone.dnd_release_payload::<Tool>(), ui.input(|i| i.pointer.latest_pos())) {
                    let line = ((p.y - r.min.y) / 32.0).floor().max(0.0) as usize;
                    drop = Some((row, line * per + ((p.x - r.min.x - 4.0) / 32.0).round().max(0.0) as usize, *x));
                }
            }
        });
        if let Some((row, at, x)) = drop {
            let mut v = bar;
            v.push(vec![]);
            let mut at = at;
            for (i, g) in v.iter_mut().enumerate() {
                if let Some(p) = g.iter().position(|q| *q == x) {
                    g.remove(p);
                    at -= usize::from(i == row && p < at && at != usize::MAX);
                }
            }
            if let Some(g) = v.get_mut(row) {
                g.insert(at.min(g.len()), x);
            }
            // Ohne ein einziges Werkzeug wäre die Leiste nutzlos.
            if v.iter().any(|g| !g.is_empty()) {
                self.set_toolbar(Some(v));
            }
        }
        if ui.add_enabled(self.set.toolbar.is_some(), Button::new(t("Leiste zurücksetzen", "Reset Toolbar"))).clicked() {
            self.set_toolbar(None);
        }
    }
}

/// Text eines Kürzels, wie ihn Menüs zeigen.
pub fn shown((m, k): (Modifiers, Key)) -> String {
    keys_text(m, k)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_survive_as_text() {
        for k in [(Modifiers::COMMAND | Modifiers::SHIFT, Key::K), (Modifiers::NONE, Key::F9), (Modifiers::ALT, Key::Plus), (Modifiers::COMMAND, Key::OpenBracket)] {
            assert_eq!(parse(&text(k)), Some(k), "{}", text(k));
        }
        assert_eq!((parse(""), parse("Quatsch+K")), (None, None));
    }
}
