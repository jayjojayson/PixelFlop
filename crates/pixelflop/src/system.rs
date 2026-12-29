//! Anschluss an das Betriebssystem: Menüleiste auf dem Mac, Dateien aus dem Finder und Farbprofil des Monitors.

use crate::app::App;
use crate::cad::cmd::CadCmd;
use crate::commands::Cmd;
use crate::lang::t;
use crate::dialogs::field;
use eframe::egui::*;
use pixelflop_core::color::{Mode, Profile};
use pixelflop_sys::{Home, Item, Keys};
use std::cell::RefCell;
use std::sync::{Arc, RwLock};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pick {
    Main(Cmd),
    Model(CadCmd),
}
#[derive(Default)]
pub struct Rec {
    stack: Vec<Vec<Item>>,
    picks: Vec<Pick>,
}
thread_local!(static REC: RefCell<Option<Rec>> = const { RefCell::new(None) });

/// Werden die Menüs gerade für die Menüleiste des Systems mitgeschrieben statt gezeichnet?
pub fn recording() -> bool {
    REC.with_borrow(|r| r.is_some())
}
thread_local!(static ALL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
/// Sollen beim Mitschreiben auch ausgeblendete Punkte und alle Menüs der Bilder dabei sein? So liest sie die Seite „Menüs“.
pub fn complete() -> bool {
    ALL.get()
}
fn push(i: Item) {
    REC.with_borrow_mut(|r| {
        if let Some(l) = r.as_mut().and_then(|r| r.stack.last_mut()) {
            // Keine Linie am Anfang und keine zwei hintereinander.
            if i != Item::Line || !matches!(l.last(), None | Some(Item::Line)) {
                l.push(i);
            }
        }
    });
}
/// Legt eine laufende Mitschrift beiseite, damit eine zweite dazwischen passt.
pub struct Paused(Option<Rec>);
pub fn pause() -> Paused {
    Paused(REC.take())
}
pub fn resume(p: Paused) {
    REC.set(p.0);
}
/// Menü, das in niedrigen Fenstern rollt, statt unten abgeschnitten zu werden.
pub fn tall(ui: &mut Ui, f: impl FnOnce(&mut Ui)) {
    tall_from(ui, 0.0, f);
}
fn tall_from(ui: &mut Ui, top: f32, f: impl FnOnce(&mut Ui)) {
    let high = (ui.ctx().content_rect().bottom() - top - 28.0).max(80.0);
    let id = ui.scope_id().with("tall");
    let old = ui.data(|d| d.get_temp::<Vec2>(id)).unwrap_or_default();
    let size = if old.y > high {
        // Der Balken bleibt sichtbar, sonst sieht niemand, dass es weitergeht.
        let s = &mut ui.spacing_mut().scroll;
        (s.dormant_handle_opacity, s.floating_allocated_width) = (0.6, 8.0);
        let r = ScrollArea::vertical().max_height(high).min_scrolled_height(high).scroll_bar_visibility(scroll_area::ScrollBarVisibility::AlwaysVisible).show(ui, |ui| {
            ui.set_width(old.x);
            f(ui);
        });
        vec2(old.x, r.content_size.y)
    } else {
        f(ui);
        ui.min_size()
    };
    if size != old {
        ui.data_mut(|d| d.insert_temp(id, size));
    }
}
/// Untermenü, gezeichnet oder mitgeschrieben.
pub fn sub(ui: &mut Ui, name: impl Into<String>, f: impl FnOnce(&mut Ui)) {
    let name = name.into();
    if crate::custom::gone(&name) {
        return;
    }
    if !recording() {
        // Menüs aus der Leiste reichen bis zum unteren Rand, Untermenüs dürfen auch nach oben ausweichen.
        let top = if containers::menu::is_in_menu(ui) { 0.0 } else { ui.max_rect().bottom() };
        ui.menu_button(name, |ui| tall_from(ui, top, f));
        return;
    }
    REC.with_borrow_mut(|r| r.iter_mut().for_each(|r| r.stack.push(vec![])));
    f(ui);
    let mut items = REC.with_borrow_mut(|r| r.as_mut().and_then(|r| r.stack.pop())).unwrap_or_default();
    if items.last() == Some(&Item::Line) {
        items.pop();
    }
    push(Item::Menu { name, on: ui.is_enabled(), items });
}
pub fn note_line() {
    push(Item::Line);
}
pub fn note(ui: &Ui, pick: Pick, name: &str, on: bool, mark: bool, key: Option<Keys>) {
    let id = REC.with_borrow_mut(|r| r.as_mut().map(|r| (r.picks.push(pick), r.picks.len() as u32 - 1).1));
    if let Some(id) = id {
        push(Item::Entry { name: name.into(), on: on && ui.is_enabled(), mark, key, id });
    }
}
/// Zuletzt verwendete Dateien im Menü.
pub fn recent(ui: &mut Ui, app: &App, go: &mut Option<Cmd>) {
    for (i, p) in app.set.recent.iter().enumerate() {
        let n = crate::files::file_name(p);
        if recording() {
            note(ui, Pick::Main(Cmd::Recent(i)), &n, true, false, None);
        } else if ui.add(Button::new(n).wrap_mode(TextWrapMode::Extend)).clicked() {
            *go = Some(Cmd::Recent(i));
            ui.close();
        }
    }
}
/// Kürzel in der Schreibweise des Systems.
pub fn keys(m: Modifiers, k: Key) -> Option<Keys> {
    let special = |n: u32| char::from_u32(0xf700 + n);
    let n = k.name();
    let key = match k {
        Key::Plus => '+',
        Key::Minus => '-',
        Key::Equals => '=',
        Key::Comma => ',',
        Key::Period => '.',
        Key::Slash => '/',
        Key::Backslash => '\\',
        Key::Semicolon => ';',
        Key::Quote => '\'',
        Key::OpenBracket => '[',
        Key::CloseBracket => ']',
        Key::Space => ' ',
        Key::Tab => '\t',
        Key::Enter => '\r',
        Key::Escape => '\u{1b}',
        Key::Delete | Key::Backspace => '\u{8}',
        Key::ArrowUp => special(0)?,
        Key::ArrowDown => special(1)?,
        Key::ArrowLeft => special(2)?,
        Key::ArrowRight => special(3)?,
        _ if n.len() == 1 => n.chars().next()?.to_ascii_lowercase(),
        _ => special(3 + n.strip_prefix('F')?.parse::<u32>().ok()?)?,
    };
    Some(Keys { key, command: m.command, shift: m.shift, alt: m.alt, ctrl: m.ctrl && !m.command })
}

/// Profil, in das die Anzeige umgerechnet wird. Ohne Wert gilt sRGB.
static SCREEN: RwLock<Option<Arc<Profile>>> = RwLock::new(None);
pub fn screen() -> Option<Arc<Profile>> {
    SCREEN.read().ok()?.clone()
}

#[derive(Default)]
pub struct System {
    seen: Option<(Home, Vec<Item>)>,
    picks: Vec<Pick>,
    menu_at: f64,
    screen_at: f64,
    /// Rohdaten des zuletzt gelesenen Profils, damit sich nur bei einem Wechsel etwas tut.
    raw: Option<Vec<u8>>,
    monitor: Option<Arc<Profile>>,
}

/// Eintrag der Menüs, wie ihn die Einstellungen zeigen.
#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Line,
    Item(Cmd),
    Menu(String, Vec<Node>),
}
impl App {
    /// Aufbau der Menüs für Bilder in der vollen Anzeige, mit allen ausgeblendeten Punkten.
    pub fn menu_tree(&mut self, ui: &mut Ui) -> Vec<Node> {
        ALL.set(true);
        let (items, picks) = self.record_menus(ui);
        ALL.set(false);
        let known = Cmd::all();
        fn tree(v: Vec<Item>, picks: &[Pick], known: &[Cmd]) -> Vec<Node> {
            v.into_iter()
                .filter_map(|i| match i {
                    Item::Line => Some(Node::Line),
                    Item::Entry { id, .. } => match picks.get(id as usize)? {
                        Pick::Main(c) if known.contains(c) => Some(Node::Item(*c)),
                        _ => None,
                    },
                    Item::Menu { name, items, .. } => Some(Node::Menu(name, tree(items, picks, known))).filter(|n| !matches!(n, Node::Menu(_, l) if l.iter().all(|x| *x == Node::Line))),
                })
                .collect()
        }
        tree(items, &picks, &known)
    }
    /// Schreibt alle Menüs mit, so wie sie gerade im Fenster stünden.
    pub fn record_menus(&mut self, ui: &mut Ui) -> (Vec<Item>, Vec<Pick>) {
        let picks = [Cmd::About, Cmd::Prefs, Cmd::Quit].map(Pick::Main).to_vec();
        REC.set(Some(Rec { stack: vec![vec![]], picks }));
        let mut u = ui.new_child(UiBuilder::new().id_salt("menu-record").max_rect(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 40.0))));
        self.menu_bar(&mut u);
        let mut r = REC.take().unwrap_or_default();
        (r.stack.pop().unwrap_or_default(), r.picks)
    }
    /// Einmal je Bild: Was das System meldet, und was es von uns wissen muss.
    pub fn system_tick(&mut self, ui: &mut Ui) {
        for f in pixelflop_sys::files() {
            self.open_path(f);
        }
        self.screen_pick_tick(ui.ctx());
        let now = ui.input(|i| i.time);
        if pixelflop_sys::HAS_MENU {
            // Bei offenem Dialog darf nur er etwas ändern.
            let busy = self.dialog.is_some();
            for p in pixelflop_sys::picks() {
                match self.sys.picks.get(p as usize) {
                    Some(Pick::Main(c)) if !busy => self.run(*c),
                    Some(Pick::Model(c)) if !busy => self.cad_run(*c),
                    _ => {}
                }
            }
            if now >= self.sys.menu_at {
                self.sys.menu_at = now + 0.25;
                self.sync_menu(ui, busy);
            }
        }
        if now >= self.sys.screen_at {
            // Das Fenster kann auf einen anderen Monitor gewandert sein. Unter Linux kostet das Nachfragen mehr.
            self.sys.screen_at = now + if cfg!(target_os = "linux") { 30.0 } else { 2.0 };
            self.sync_screen();
        }
    }
    fn sync_menu(&mut self, ui: &mut Ui, busy: bool) {
        let (mut items, picks) = self.record_menus(ui);
        if self.at_start() && items.len() > 2 {
            // Zum Öffnen und für Hilfe reichen das erste und das letzte Menü.
            items.drain(1..items.len() - 1);
        }
        if busy {
            fn off(v: &mut [Item]) {
                for i in v {
                    match i {
                        Item::Entry { on, .. } => *on = false,
                        Item::Menu { items, .. } => off(items),
                        Item::Line => {}
                    }
                }
            }
            off(&mut items);
        }
        let home = Home {
            about: (t("Über PixelFlop", "About PixelFlop").into(), 0),
            prefs: (Cmd::Prefs.name(), 1),
            hide: t("PixelFlop ausblenden", "Hide PixelFlop").into(),
            others: t("Andere ausblenden", "Hide Others").into(),
            all: t("Alle einblenden", "Show All").into(),
            quit: (Cmd::Quit.name(), 2),
        };
        self.sys.picks = picks;
        let new = Some((home, items));
        if new != self.sys.seen {
            if let Some((h, i)) = &new {
                pixelflop_sys::set_menu(h, i);
            }
            self.sys.seen = new;
        }
    }
    /// Liest das Profil des Monitors neu und rechnet die Anzeige um, wenn es sich geändert hat.
    pub fn sync_screen(&mut self) {
        let raw = pixelflop_sys::screen_profile();
        if raw != self.sys.raw {
            self.sys.monitor = raw.as_deref().and_then(Profile::parse).filter(|p| p.mode == Mode::Rgb);
            self.sys.raw = raw;
        }
        let want = match self.set.monitor.clone().as_str() {
            _ if pixelflop_sys::MATCHES_COLORS => None,
            "" => self.sys.monitor.clone(),
            "-" => None,
            n => screen().filter(|p| p.name == n).or_else(|| self.profile_named(n)),
        };
        if want != screen() {
            if let Ok(mut s) = SCREEN.write() {
                *s = want;
            }
            self.docs.iter_mut().for_each(|d| d.touch_all());
        }
    }
    pub fn prefs_system(&mut self, ui: &mut Ui) {
        let name = self.sys.monitor.as_ref().map_or(t("Kein Profil gefunden", "No profile found").to_string(), |p| p.name.clone());
        if pixelflop_sys::MATCHES_COLORS {
            field(ui, t("Farbprofil", "Color profile"), |ui| {
                ui.label(name).on_hover_text(t("macOS rechnet die Farben selbst für diesen Monitor um.", "macOS converts the colors for this monitor by itself."));
            });
            return;
        }
        field(ui, t("Farbprofil", "Color profile"), |ui| {
            let auto = t("Vom System: {}", "From system: {}").replace("{}", &name);
            let mut list = vec![(String::new(), auto), ("-".into(), t("Aus, der Monitor zeigt sRGB", "Off, the monitor shows sRGB").into())];
            list.extend(self.profile_names(Mode::Rgb).into_iter().map(|n| (n.clone(), n)));
            let cur = list.iter().find(|x| x.0 == self.set.monitor).unwrap_or(&list[0]).1.clone();
            let old = self.set.monitor.clone();
            ComboBox::from_id_salt("monitor").width(230.0).selected_text(cur).truncate().height(320.0).show_ui(ui, |ui| {
                for (v, n) in list {
                    ui.selectable_value(&mut self.set.monitor, v, n);
                }
            });
            if old != self.set.monitor {
                self.sync_screen();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(v: &[Item]) -> (usize, usize) {
        v.iter().fold((0, 0), |(e, l), i| match i {
            Item::Entry { on, .. } => (e + 1, l + usize::from(*on)),
            Item::Menu { items, .. } => {
                let c = count(items);
                assert!(!matches!(items.first(), Some(Item::Line)) && !matches!(items.last(), Some(Item::Line)));
                (e + c.0, l + c.1)
            }
            Item::Line => (e, l),
        })
    }
    #[test]
    fn menus_are_written_down() {
        crate::settings::use_home(std::env::temp_dir().join(format!("pixelflop-menu-{}", std::process::id())));
        __run_test_ui(|ui| {
            let set = crate::settings::Settings { monitor: "-".into(), recent: vec!["a/b.png".into()], ..Default::default() };
            let mut a = App::new(ui.ctx(), set);
            let (m, p) = a.record_menus(ui);
            assert!(!recording() && m.len() == 11);
            let (all, on) = count(&m);
            // Drei Punkte stehen im Menü mit dem Programmnamen.
            assert!(all + 3 == p.len() && all > 400 && on > 20 && on < all / 2, "{all} {on}");
            assert!(p.contains(&Pick::Main(Cmd::Recent(0))));
            let Item::Menu { items, .. } = &m[1] else { panic!() };
            let Item::Entry { key, id, on, .. } = &items[0] else { panic!() };
            assert_eq!((*key, p[*id as usize], *on), (Some(Keys { key: 'z', command: true, shift: false, alt: false, ctrl: false }), Pick::Main(Cmd::Undo), false));
            a.run(Cmd::X(crate::more::Extra::NewModel));
            let (m, p) = a.record_menus(ui);
            assert!(count(&m).0 + 3 == p.len() && p.iter().any(|p| matches!(p, Pick::Model(_))));
        });
    }
}
