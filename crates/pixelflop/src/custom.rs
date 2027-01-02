//! Oberfläche anpassen: eigene Tastenkürzel, ausgeblendete Menüpunkte und eine eigene Werkzeugleiste.

use crate::app::App;
use crate::cad::cmd::CadCmd;
use crate::commands::{Cmd, keys_text};
use crate::icons;
use crate::lang::t;
use crate::more::Extra;
use crate::settings::Settings;
use crate::system::Node;
use crate::theme::{semibold, tk};
use crate::tools::{GROUPS, Tool, chapter, chapter_name, group_name};
use crate::widgets::*;
use eframe::egui::*;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
struct Own {
    keys: HashMap<String, Option<(Modifiers, Key)>>,
    tools: HashMap<Tool, Option<Key>>,
    cad: HashMap<CadCmd, Option<Key>>,
    hidden: HashSet<String>,
    /// Menüs, in denen kein Punkt mehr übrig ist, mit der Sprache ihrer Namen. Ohne Wert noch nicht bestimmt.
    gone: Option<(crate::lang::Lang, HashSet<String>)>,
    /// Gelten sie gerade? Nur die Menüs der Bilder sind so aufgebaut wie in den Einstellungen.
    skip: bool,
}
thread_local! {
    /// Gilt für die Oberfläche; sie läuft in genau einem Thread.
    static OWN: RefCell<Own> = RefCell::default();
}

/// Übernimmt die Anpassungen aus den Einstellungen.
pub fn apply(s: &Settings) {
    crate::mouse::apply(&s.mouse);
    let mut o = Own { hidden: s.hidden.iter().cloned().collect(), ..Default::default() };
    for (id, k) in &s.keys {
        match id.strip_prefix("Tool.") {
            Some(n) => {
                if let Some(x) = Tool::ALL.iter().find(|x| format!("{x:?}") == n) {
                    o.tools.insert(*x, Key::from_name(k));
                }
            }
            None if id.starts_with(CAD) => {
                if let Some(x) = cad_tool(id) {
                    o.cad.insert(x, Key::from_name(k));
                }
            }
            None => _ = o.keys.insert(id.clone(), parse(k)),
        }
    }
    OWN.with(|c| *c.borrow_mut() = o);
}
/// So beginnen die Kennungen der 3D-Werkzeuge.
const CAD: &str = "Cad.";
pub fn cad_id(c: CadCmd) -> String {
    format!("{CAD}{c:?}")
}
fn cad_tool(id: &str) -> Option<CadCmd> {
    let n = id.strip_prefix(CAD)?;
    CadCmd::ALL.iter().copied().find(|c| format!("{c:?}") == n)
}
/// Name eines 3D-Werkzeugs in der Liste der Kürzel.
pub fn cad_title(c: CadCmd) -> String {
    format!("3D › {} › {}", c.group().name(), c.name())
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
pub fn own_cad_key(c: CadCmd) -> Option<&'static str> {
    OWN.with(|o| o.borrow().cad.get(&c).map(|k| k.map_or("", Key::name)))
}
pub fn hidden(c: Cmd) -> bool {
    OWN.with(|o| {
        let o = o.borrow();
        !o.hidden.is_empty() && o.hidden.contains(&c.key())
    })
}
/// Fehlt dieses Menü ganz, weil alle seine Punkte ausgeblendet sind?
pub fn gone(name: &str) -> bool {
    OWN.with(|o| {
        let o = o.borrow();
        o.skip && o.gone.as_ref().is_some_and(|g| g.1.contains(name))
    })
}
/// Hebt das Weglassen leerer Menüs am Ende wieder auf.
pub struct Skip;
impl Drop for Skip {
    fn drop(&mut self) {
        OWN.with(|o| o.borrow_mut().skip = false);
    }
}
/// Alle Befehle unter einem Eintrag, die sich ausblenden lassen.
fn under(l: &[Node], out: &mut Vec<Cmd>) {
    for n in l {
        match n {
            Node::Item(c) if !needed(*c) => out.push(*c),
            Node::Menu(_, l) => under(l, out),
            _ => {}
        }
    }
}
/// Bleibt in diesem Menü etwas stehen?
fn left(l: &[Node]) -> bool {
    l.iter().any(|n| match n {
        Node::Line => false,
        Node::Item(c) => !hidden(*c),
        Node::Menu(_, l) => left(l),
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
    pub q: String,
    /// Kennung des Befehls, dessen Kürzel gerade eingegeben wird.
    pub rec: Option<String>,
    pub note: String,
    /// Aufbau der Menüs, einmal beim Öffnen der Seite gelesen.
    tree: Option<Vec<Node>>,
    /// Aufgeklappte Menüs.
    open: Option<HashSet<String>>,
}
/// Platz je Werkzeug auf der Seite „Werkzeugleiste“.
const CELL: f32 = 36.0;
/// Zeile der Seite „Menüs“.
struct Line {
    depth: usize,
    name: String,
    /// Schlüssel zum Auf- und Zuklappen, nur bei Überschriften.
    head: Option<String>,
    cmds: Vec<Cmd>,
    rule: bool,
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
        } else if let Some(c) = cad_tool(id) {
            let n = k.map_or("", |k| k.1.name());
            if !(n.is_empty() || n.len() == 1) || k.is_some_and(|k| k.0.any()) {
                self.cust.note = t("3D-Werkzeuge bekommen einen Buchstaben oder eine Ziffer ohne Zusatztaste.", "3D tools take a letter or digit without modifiers.").into();
                return;
            }
            // Dieselbe Taste darf beim Skizzieren und auf Blättern etwas anderes bedeuten.
            let other = CadCmd::ALL.iter().copied().find(|o| *o != c && !n.is_empty() && o.key() == n && o.draws() == c.draws() && o.paper() == c.paper());
            if let Some(o) = other {
                self.set.keys.insert(cad_id(o), String::new());
                self.cust.note = format!("„{}“ {}", o.name(), t("hat diese Taste abgegeben.", "has given up this key."));
            }
            self.set.keys.insert(cad_id(c), n.into());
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
        self.hide_commands(&[c], off);
    }
    pub fn hide_commands(&mut self, l: &[Cmd], off: bool) {
        for c in l {
            if off && !needed(*c) { self.set.hidden.insert(c.key()) } else { self.set.hidden.remove(&c.key()) };
        }
        apply(&self.set);
        self.set.save();
    }
    /// Lässt Menüs ohne Punkte weg, solange der Rückgabewert lebt.
    pub fn without_gone(&mut self, ui: &mut Ui) -> Skip {
        let now = crate::lang::lang();
        if !self.set.hidden.is_empty() && OWN.with(|o| o.borrow().gone.as_ref().is_none_or(|g| g.0 != now)) {
            fn walk(l: &[Node], stay: &mut HashSet<String>, all: &mut HashSet<String>) {
                for n in l {
                    if let Node::Menu(name, l) = n {
                        all.insert(name.clone());
                        if left(l) {
                            stay.insert(name.clone());
                        }
                        walk(l, stay, all);
                    }
                }
            }
            // `menu_bar` schreibt hier den vollen Aufbau mit und ruft diese Stelle dabei nicht noch einmal auf.
            let busy = crate::system::pause();
            let tree = self.menu_tree(ui);
            crate::system::resume(busy);
            let (mut stay, mut all) = (HashSet::new(), HashSet::new());
            walk(&tree, &mut stay, &mut all);
            all.retain(|n| !stay.contains(n));
            OWN.with(|o| o.borrow_mut().gone = Some((now, all)));
        }
        OWN.with(|o| o.borrow_mut().skip = true);
        Skip
    }
    pub fn set_toolbar(&mut self, v: Option<Vec<Vec<Tool>>>) {
        self.set.toolbar = v.map(|v| v.into_iter().filter(|g| !g.is_empty()).collect());
        // Gemerkte Plätze gelten für die alte Leiste.
        self.group.clear();
        self.set.save();
    }

    fn custom_search(&mut self, ui: &mut Ui) -> String {
        ui.add(TextEdit::singleline(&mut self.cust.q).hint_text(t("Befehl oder Werkzeug suchen", "Search commands or tools")).desired_width(f32::INFINITY));
        self.cust.q.trim().to_lowercase()
    }

    pub fn custom_keys(&mut self, ui: &mut Ui) {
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
        rows.extend(CadCmd::ALL.iter().map(|c| (cad_id(*c), cad_title(*c), c.key().to_string())));
        rows.retain(|r| q.is_empty() || r.1.to_lowercase().contains(&q));
        let (mut set, mut back) = (None, None);
        let h = (ui.available_height() - 26.0).max(80.0);
        ScrollArea::vertical().id_salt("keys").max_height(h).min_scrolled_height(h).auto_shrink(false).show_rows(ui, 24.0, rows.len(), |ui, range| {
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
    }

    pub fn custom_menus(&mut self, ui: &mut Ui) {
        let k = tk();
        hint(ui, t("Abgewählte Punkte fehlen in den Menüs. Das Kästchen einer Überschrift schaltet alles darunter. Kürzel und Befehlssuche finden die Punkte weiterhin.", "Unchecked items are missing from the menus. The box of a heading switches everything below it. Shortcuts and command search still find the items."));
        let q = self.custom_search(ui);
        let words: Vec<&str> = q.split_whitespace().collect();
        let mut tree = self.cust.tree.take().unwrap_or_default();
        if tree.is_empty() {
            tree = self.menu_tree(ui);
            // Was in keinem Menü der Bilder steht, etwa Befehle der anderen Bereiche, folgt am Ende.
            let mut seen = vec![];
            under(&tree, &mut seen);
            let rest: Vec<Node> = Cmd::all().into_iter().filter(|c| !seen.contains(c) && !needed(*c)).map(Node::Item).collect();
            if !rest.is_empty() {
                tree.push(Node::Menu(t("Weitere Befehle", "More Commands").into(), rest));
            }
        }
        let mut open = self.cust.open.take().unwrap_or_default();

        fn lines(l: &[Node], depth: usize, path: &str, open: &HashSet<String>, words: &[&str], out: &mut Vec<Line>) {
            let mut rule = false;
            for n in l {
                match n {
                    Node::Line => rule = true,
                    Node::Item(c) if needed(*c) => {}
                    Node::Item(c) => {
                        let name = if path.contains('\u{1}') { c.name() } else { full_name(*c) };
                        if words.is_empty() || { let s = format!("{path} {name} {}", full_name(*c)).to_lowercase(); words.iter().all(|w| s.contains(w)) } {
                            out.push(Line { depth, name, head: None, cmds: vec![*c], rule: std::mem::take(&mut rule) && words.is_empty() });
                        }
                    }
                    Node::Menu(name, l) => {
                        let id = if path.is_empty() { name.clone() } else { format!("{path}\u{1}{name}") };
                        let mut cmds = vec![];
                        under(l, &mut cmds);
                        if cmds.is_empty() {
                            continue;
                        }
                        let at = out.len();
                        out.push(Line { depth, name: name.clone(), head: Some(id.clone()), cmds, rule: std::mem::take(&mut rule) && words.is_empty() });
                        if !words.is_empty() || open.contains(&id) {
                            lines(l, depth + 1, &id, open, words, out);
                        }
                        if !words.is_empty() && out.len() == at + 1 {
                            out.pop();
                        } else if !words.is_empty() {
                            // Bei der Suche gilt das Kästchen nur für die Treffer.
                            let hits = out[at + 1..].iter().filter(|l| l.head.is_none()).flat_map(|l| l.cmds.clone()).collect();
                            out[at].cmds = hits;
                        }
                    }
                }
            }
        }
        let mut rows = vec![];
        lines(&tree, 0, "", &open, &words, &mut rows);
        ui.horizontal(|ui| {
            let mut heads = HashSet::new();
            fn all(l: &[Node], path: &str, out: &mut HashSet<String>) {
                for n in l {
                    if let Node::Menu(n, l) = n {
                        let id = if path.is_empty() { n.clone() } else { format!("{path}\u{1}{n}") };
                        all(l, &id, out);
                        out.insert(id);
                    }
                }
            }
            all(&tree, "", &mut heads);
            if ui.add_enabled(words.is_empty() && open.len() < heads.len(), Button::new(t("Alle aufklappen", "Expand All")).small()).clicked() {
                open = heads;
            }
            if ui.add_enabled(words.is_empty() && !open.is_empty(), Button::new(t("Alle zuklappen", "Collapse All")).small()).clicked() {
                open.clear();
            }
        });
        if rows.is_empty() {
            hint(ui, t("Dazu gibt es keinen Befehl.", "No command matches."));
        }
        let mut flip = None;
        let h = (ui.available_height() - 4.0).max(80.0);
        let mut list = ScrollArea::vertical().id_salt(("menus", words.is_empty())).max_height(h).min_scrolled_height(h).auto_shrink(false);
        if !words.is_empty() && ui.input(|i| i.events.iter().any(|e| matches!(e, Event::Text(_)))) {
            list = list.vertical_scroll_offset(0.0);
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        list.show_rows(ui, 26.0, rows.len(), |ui, range| {
            for l in &rows[range] {
                let (r, zone) = ui.allocate_exact_size(vec2(ui.available_width() - 10.0, 26.0), if l.head.is_some() { Sense::click() } else { Sense::hover() });
                let x = r.min.x + 8.0 + l.depth as f32 * 22.0;
                let shown = l.cmds.iter().filter(|c| !hidden(**c)).count();
                let mut on = shown > 0;
                if let Some(id) = &l.head {
                    let is = !words.is_empty() || open.contains(id);
                    zone.widget_info(|| WidgetInfo::selected(Role::Button, true, is, &l.name));
                    let box_r = r.with_min_x(x - 6.0).shrink2(vec2(0.0, 1.0));
                    if l.depth == 0 || zone.hovered() {
                        ui.painter().rect_filled(box_r, k.rad(0.6), if zone.hovered() { k.panel3 } else { k.panel2 });
                    }
                    let tone = if zone.hovered() { k.accent2 } else { k.muted };
                    icons::paint(ui.painter(), Rect::from_center_size(pos2(x + 6.0, r.center().y), Vec2::splat(12.0)), if is { icons::Icon::Down } else { icons::Icon::Right }, tone);
                    ui.painter().text(pos2(x + 42.0, r.center().y), Align2::LEFT_CENTER, &l.name, if l.depth == 0 { semibold(12.5) } else { FontId::proportional(12.5) }, if on { k.text } else { k.muted });
                    let n = if shown == l.cmds.len() { shown.to_string() } else { format!("{shown}/{}", l.cmds.len()) };
                    ui.painter().text(r.right_center() - vec2(10.0, 0.0), Align2::RIGHT_CENTER, n, FontId::proportional(11.5), if shown == l.cmds.len() { k.muted } else { k.accent2 });
                    if zone.clicked() && words.is_empty() && !open.remove(id) {
                        open.insert(id.clone());
                    }
                }
                if l.rule {
                    ui.painter().hline(x..=r.max.x - 10.0, r.min.y, Stroke::new(1.0, k.border));
                }
                let some = l.head.is_some() && on && shown < l.cmds.len();
                let label = if l.head.is_some() { "" } else { &l.name };
                let at = Rect::from_min_max(pos2(x + 18.0, r.min.y), if l.head.is_some() { pos2(x + 40.0, r.max.y) } else { r.max });
                let mut u = ui.new_child(UiBuilder::new().max_rect(at).layout(Layout::left_to_right(Align::Center)));
                let c = crate::widgets::tick_some(&mut u, &mut on, some, label);
                if l.head.is_some() {
                    c.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, format!("{} {}", l.name, t("ganz zeigen", "show all"))));
                } else {
                    let key = l.cmds[0].shortcut_text();
                    ui.painter().text(r.right_center() - vec2(10.0, 0.0), Align2::RIGHT_CENTER, key, FontId::proportional(11.5), k.muted);
                }
                if c.changed() {
                    // Ein halb gesetztes Kästchen zeigt zuerst wieder alles.
                    flip = Some((l.cmds.clone(), !on && !some));
                }
            }
        });
        if let Some((c, off)) = flip {
            self.hide_commands(&c, off);
        }
        (self.cust.tree, self.cust.open) = (Some(tree), Some(open));
    }

    pub fn custom_toolbar(&mut self, ui: &mut Ui) {
        let k = tk();
        hint(ui, t("Werkzeuge in andere Gruppen ziehen. Jede Zeile ist ein Knopf der Leiste, das erste Werkzeug liegt oben.", "Drag tools into other groups. Each row is one button of the toolbar, the first tool is on top."));
        crate::widgets::tick(ui, &mut self.set.color_tools, t("Farbige Symbole auch in Werkzeugleiste Bildeditor", "Colored icons in the image editor toolbar as well"));
        let bar = self.toolbar();
        let rest: Vec<Tool> = Tool::ALL.iter().copied().filter(|x| !bar.iter().any(|g| g.contains(x))).collect();
        let n = bar.len();
        // Zeile, Stelle und Werkzeug; Zeile n + 1 heißt: nicht in der Leiste.
        let mut drop: Option<(usize, usize, Tool)> = None;
        let h = (ui.available_height() - 4.0).max(80.0);
        ScrollArea::vertical().id_salt("bar").max_height(h).min_scrolled_height(h).auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            let empty = vec![];
            let mut head = None;
            for row in 0..n + 2 {
                let g = if row < n { &bar[row] } else if row == n { &empty } else { &rest };
                if row == n + 1 {
                    section(ui, t("Nicht in der Leiste", "Not in the Toolbar"));
                }
                let c = g.first().filter(|_| row < n).map(|x| chapter(*x));
                if c.is_some() && c != head {
                    section(ui, chapter_name(c.unwrap_or(0)));
                    head = c;
                }
                let w = ui.available_width() - 8.0;
                // Links der Name der Gruppe, daneben ihre Werkzeuge.
                let start = if row >= n { 6.0 } else if w > 420.0 { 168.0 } else { 118.0 };
                let per = ((w - start - 4.0) / CELL).floor().max(1.0) as usize;
                let lines = g.len().div_ceil(per).max(1);
                let (r, zone) = ui.allocate_exact_size(vec2(w, if row == n { 32.0 } else { CELL * lines as f32 }), Sense::hover());
                let over = zone.dnd_hover_payload::<Tool>().is_some();
                ui.painter().rect(r, 5.0, if over { k.soft } else { k.panel2 }, Stroke::new(1.0, if over { k.accent } else { k.border }), StrokeKind::Inside);
                if row == n {
                    ui.painter().text(r.center(), Align2::CENTER_CENTER, t("Neue Gruppe", "New group"), FontId::proportional(11.5), k.muted);
                }
                if let Some(x) = g.first().filter(|_| row < n) {
                    let clip = r.with_max_x(r.min.x + start - 6.0).intersect(ui.clip_rect());
                    ui.painter().with_clip_rect(clip).text(pos2(r.min.x + 12.0, r.min.y + CELL / 2.0), Align2::LEFT_CENTER, group_name(*x), FontId::proportional(12.5), k.text);
                }
                for (i, x) in g.iter().enumerate() {
                    let c = Rect::from_min_size(r.min + vec2(start + (i % per) as f32 * CELL, 2.0 + (i / per) as f32 * CELL), Vec2::splat(CELL - 4.0));
                    let s = ui.interact(c, Id::unique(("bar", *x)), Sense::click_and_drag());
                    s.widget_info(|| WidgetInfo::labeled(Role::Button, true, x.name()));
                    s.dnd_set_drag_payload(*x);
                    if s.dragged() || s.hovered() {
                        ui.painter().rect_filled(c, k.rad(0.8), if s.dragged() { k.soft } else { k.panel3 });
                    }
                    icons::paint_color(ui.painter(), c.shrink(6.0), x.icon(), icons::BLUE, 1.0);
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
                    let line = ((p.y - r.min.y) / CELL).floor().max(0.0) as usize;
                    drop = Some((row, line * per + ((p.x - r.min.x - start) / CELL).round().max(0.0) as usize, *x));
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
