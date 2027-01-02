//! Einstellungen: links die Bereiche in Gruppen, oben die Suche, rechts klappbare Abschnitte. Alles gilt sofort.

use crate::app::App;
use crate::commands::{Cmd, keys_text};
use crate::dialogs::{Dialog, End, field, label_w};
use crate::icons::{self, Icon};
use crate::lang::{Lang, lang, t};
use crate::mouse::{self, Btn, Grip, Job, Mouse, Place, Tap, Wheel};
use crate::settings::Settings;
use crate::theme::{Theme, Tokens, semibold, tk};
use crate::widgets::*;
use eframe::egui::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Page {
    #[default]
    General,
    Design,
    Menus,
    Toolbar,
    Mouse,
    Keys,
    Power,
    Ai,
}
impl Page {
    pub const ALL: [Page; 8] = [Page::General, Page::Design, Page::Menus, Page::Toolbar, Page::Mouse, Page::Keys, Page::Power, Page::Ai];
    pub fn name(self) -> &'static str {
        match self {
            Page::General => t("Allgemein", "General"),
            Page::Design => t("Design", "Design"),
            Page::Menus => t("Menüs", "Menus"),
            Page::Toolbar => t("Werkzeugleiste", "Toolbar"),
            Page::Mouse => t("Steuerung", "Controls"),
            Page::Keys => t("Tastenkürzel", "Keyboard Shortcuts"),
            Page::Power => t("Speicher und Grafik", "Memory and Graphics"),
            Page::Ai => t("KI Assistent", "AI Assistant"),
        }
    }
    fn icon(self) -> Icon {
        match self {
            Page::General => Icon::Settings,
            Page::Design => Icon::Drop,
            Page::Menus => Icon::AlignJustify,
            Page::Toolbar => Icon::Pages,
            Page::Mouse => Icon::Mouse,
            Page::Keys => Icon::Keys,
            Page::Power => Icon::Levels,
            Page::Ai => Icon::Magic,
        }
    }
    /// Überschrift, die vor diesem Bereich steht.
    fn group(self) -> Option<&'static str> {
        match self {
            Page::Design => Some(t("Aussehen", "Appearance")),
            Page::Mouse => Some(t("Eingabe", "Input")),
            Page::Power => Some(t("System", "System")),
            _ => None,
        }
    }
    /// Namen der Einstellungen für die Suche.
    fn finds(self) -> Vec<&'static str> {
        match self {
            Page::General => vec![t("Anzeige", "View Mode"), t("Sprache", "Language"), t("Größe", "Scale"), t("Startseite", "Start Page"), t("Zuletzt verwendet", "Recent"), t("Rasterweite", "Grid size"), t("Sicherung", "Backup"), t("Automatisch nach Updates suchen", "Check for updates automatically")],
            Page::Design => vec![t("Theme", "Theme"), t("Hell und dunkel wie im System", "Light and dark like the system"), t("Akzentfarbe", "Accent color"), t("Kontrast", "Contrast"), t("Schriftart", "Font"), t("Schriftgröße", "Font size"), t("Ecken", "Corners"), t("Abstände", "Spacing"), t("Trennlinien", "Dividers"), t("Bewegungen verringern", "Reduce motion"), t("Eigene Designs", "My Designs")],
            Page::Menus if pixelflop_sys::MATCHES_COLORS => vec![t("Menüs auch im Fenster zeigen", "Show menus in the window as well")],
            Page::Toolbar => vec![t("Farbige Symbole auch in Werkzeugleiste Bildeditor", "Colored icons in the image editor toolbar as well")],
            Page::Menus | Page::Keys => vec![],
            Page::Mouse => {
                let mut v = vec![t("Vorlage", "Preset"), t("Mausrad", "Mouse wheel"), t("Zoomrichtung umkehren", "Reverse zoom direction"), t("Zoomtempo", "Zoom speed"), t("Drehtempo", "Rotation speed"), t("Ansicht mit zwei Fingern drehen", "Rotate the view with two fingers"), t("Einfacher Klick", "Single Click")];
                v.extend([Job::Turn, Job::Pan, Job::Zoom, Job::Box].map(Job::name));
                v
            }
            Page::Power => vec![t("Grafikkarte", "Graphics Card"), t("Farbprofil", "Color profile"), t("Speicher", "Memory"), t("Auslagern nach", "Scratch Folder"), t("Protokoll", "History")],
            Page::Ai => vec![t("Assistent", "Assistant"), t("So verbindest du deine KI-App", "How to Connect Your AI App"), t("Bilder erzeugen", "Generate Images"), t("Andere Programme (MCP) und Kommandozeile", "Other Apps (MCP) and Command Line"), t("Zugang über das Netzwerk (MCP über HTTP)", "Network access (MCP over HTTP)")],
        }
    }
}

#[derive(Default)]
pub struct Prefs {
    pub page: Page,
    pub q: String,
    /// Aufgabe, für die gerade eine Maustaste gedrückt werden soll.
    pub grab: Option<(Place, Job)>,
    note: String,
    /// Der Knopf zum Zurücksetzen wartet auf die Bestätigung.
    sure: bool,
}

/// Klappbarer Abschnitt mit Linie.
pub fn part(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui)) {
    let k = tk();
    let id = Id::unique(("part", title));
    let mut open = ui.data(|d| d.get_temp(id)).unwrap_or(true);
    let (r, s) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
    s.widget_info(|| WidgetInfo::selected(Role::Button, true, open, title));
    if s.clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_temp(id, open));
    }
    let tone = if s.hovered() { k.accent2 } else { k.muted };
    let p = ui.painter();
    icons::paint(p, Rect::from_center_size(r.left_center() + vec2(7.0, 0.0), Vec2::splat(13.0)), if open { Icon::Down } else { Icon::Right }, tone);
    let e = p.text(r.left_center() + vec2(19.0, 0.0), Align2::LEFT_CENTER, title, semibold(12.0), k.text);
    p.hline(e.max.x + 10.0..=r.max.x, r.center().y, Stroke::new(1.0, k.border));
    if open {
        ui.scope(|ui| add(ui));
        ui.add_space(8.0);
    }
}
/// Kacheln zur Wahl des Themes; gibt das angeklickte zurück.
pub fn theme_tiles(ui: &mut Ui, now: Theme) -> Option<Theme> {
    let k = tk();
    let mut hit = None;
    ui.horizontal(|ui| {
        for th in Theme::ALL {
            let c = Tokens::of(th);
            let (r, s) = ui.allocate_exact_size(vec2(114.0, 92.0), Sense::click());
            let on = now == th;
            s.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, th.name()));
            // Kleine Vorschau des Fensters in den Farben des Themes.
            let p = ui.painter();
            let v = Rect::from_min_size(r.min, vec2(114.0, 68.0));
            p.rect(v, k.rad(0.8), c.bg, Stroke::new(if on { 2.0 } else { 1.0 }, if on || s.hovered() { k.accent } else { k.border2 }), StrokeKind::Outside);
            let g = if c.gap > 0.0 { 3.0 } else { 0.0 };
            let q = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(v.min + vec2(x0 + g, y0 + g), v.min + vec2(x1 - g, y1 - g));
            let cr = if g > 0.0 { 3.0 } else { 1.0 };
            p.rect_filled(q(1.0, 1.0, 113.0, 12.0), cr, c.bar1);
            p.rect_filled(q(1.0, 13.0, 12.0, 67.0), cr, c.panel);
            p.rect_filled(q(80.0, 13.0, 113.0, 67.0), cr, c.panel);
            p.rect_filled(Rect::from_min_size(v.min + vec2(28.0, 26.0), vec2(38.0, 26.0)), 1.0, c.panel3);
            let bar = Rect::from_min_size(v.min + vec2(88.0, 24.0), vec2(18.0, 4.0));
            if c.gradient { brand_rect(p, bar, CornerRadius::same(2), 1.0) } else { p.rect_filled(bar, 2.0, c.accent); }
            p.rect_filled(Rect::from_min_size(v.min + vec2(88.0, 32.0), vec2(16.0, 2.5)), 1.0, c.muted);
            p.rect_filled(Rect::from_min_size(v.min + vec2(88.0, 37.0), vec2(12.0, 2.5)), 1.0, c.muted);
            p.text(r.center_bottom() - vec2(0.0, 3.0), Align2::CENTER_BOTTOM, th.name(), if on { semibold(12.0) } else { FontId::proportional(12.0) }, k.text);
            if s.clicked() {
                hit = Some(th);
            }
        }
    });
    hit
}
/// Zeile mit breiterer Beschriftung.
fn row(ui: &mut Ui, name: &str, add: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        label_w(ui, name, 150.0);
        add(ui);
    });
}

impl App {
    pub fn open_prefs(&mut self, page: Page) {
        self.prefs = Prefs { page, ..Default::default() };
        self.cust = Default::default();
        self.dialog = Some(Dialog::Prefs);
    }

    pub fn prefs_ui(&mut self, ui: &mut Ui) -> End {
        let k = tk();
        let mut e = End::Open;
        let find = Id::unique("prefs-find");
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
            icons::paint(ui.painter(), r, Icon::Settings, k.accent2);
            ui.label(RichText::new(t("Einstellungen", "Preferences")).font(semibold(15.5)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_button(ui, Icon::Close, 24.0, false, t("Schließen", "Close")).clicked() {
                    e = End::Cancel;
                }
                ui.add_space(4.0);
                let s = ui.add(TextEdit::singleline(&mut self.prefs.q).id(find).hint_text(t("Einstellungen suchen", "Search preferences")).desired_width((ui.available_width() - 20.0).clamp(90.0, 260.0)).margin(Margin { left: 26, right: 52, top: 5, bottom: 5 }));
                icons::paint(ui.painter(), Rect::from_center_size(s.rect.left_center() + vec2(14.0, 0.0), Vec2::splat(13.0)), Icon::Search, k.muted);
                if self.prefs.q.is_empty() {
                    ui.painter().text(s.rect.right_center() - vec2(9.0, 0.0), Align2::RIGHT_CENTER, keys_text(Modifiers::COMMAND, Key::F), FontId::proportional(11.0), k.muted);
                }
            });
        });
        if self.cust.rec.is_none() && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
            ui.memory_mut(|m| m.request_focus(find));
        }
        ui.add_space(4.0);

        // Fester Rahmen, damit das Fenster beim Wechseln der Bereiche nicht springt.
        let h = (ui.ctx().content_rect().height() - 220.0).clamp(150.0, 560.0);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
        let small = r.width() < 700.0;
        let side = r.with_max_x(r.min.x + if small { 46.0 } else { 186.0 });
        ui.painter().rect(side, k.rad(1.0), k.panel2, Stroke::new(1.0, k.border), StrokeKind::Inside);
        let mut nav = ui.new_child(UiBuilder::new().id_salt("prefs-nav").max_rect(side.shrink(7.0)));
        ScrollArea::vertical().id_salt("nav").auto_shrink(false).show(&mut nav, |ui| self.prefs_nav(ui, small));
        let mut body = ui.new_child(UiBuilder::new().id_salt("prefs-body").max_rect(r.with_min_x(side.max.x + 16.0)));
        body.spacing_mut().item_spacing.y = 7.0;
        let page = self.prefs.page;
        let q = self.prefs.q.trim().to_lowercase();
        if !q.is_empty() {
            self.prefs_hits(&mut body, &q);
        } else if matches!(page, Page::Menus | Page::Toolbar | Page::Keys) {
            // Diese Bereiche haben eine eigene lange Liste.
            match page {
                Page::Menus => {
                    if pixelflop_sys::MATCHES_COLORS {
                        crate::widgets::tick(&mut body, &mut self.set.window_menu, t("Menüs auch im Fenster zeigen", "Show menus in the window as well"));
                    }
                    self.custom_menus(&mut body);
                }
                Page::Toolbar => self.custom_toolbar(&mut body),
                _ => self.custom_keys(&mut body),
            }
        } else {
            ScrollArea::vertical().id_salt(("page", page as usize)).auto_shrink(false).show(&mut body, |ui| {
                ui.set_width(ui.available_width() - 8.0);
                match page {
                    Page::General => self.prefs_general(ui),
                    Page::Design => self.prefs_design(ui),
                    Page::Mouse => self.prefs_mouse(ui),
                    Page::Power => self.prefs_power(ui),
                    _ => self.prefs_ai(ui),
                }
            });
        }

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if page != Page::Ai && q.is_empty() {
                let n = if self.prefs.sure { t("Wirklich zurücksetzen?", "Really reset?") } else { t("Standard dieser Seite wiederherstellen", "Restore Defaults for This Page") };
                let s = ui.add(Button::new(RichText::new(n).size(12.5).color(if self.prefs.sure { k.danger } else { k.text })));
                if s.clicked() {
                    if self.prefs.sure {
                        self.prefs_reset(page);
                    }
                    self.prefs.sure = !self.prefs.sure;
                } else if s.clicked_elsewhere() {
                    self.prefs.sure = false;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if primary(ui, t("Fertig", "Done")).clicked() {
                    e = End::Cancel;
                }
                if !small {
                    hint(ui, t("Änderungen gelten sofort.", "Changes apply immediately."));
                }
            });
        });
        mouse::apply(&self.set.mouse);
        if e != End::Open || ui.input(|i| i.pointer.any_released()) {
            self.set.save();
        }
        e
    }

    fn prefs_nav(&mut self, ui: &mut Ui, small: bool) {
        let k = tk();
        ui.spacing_mut().item_spacing.y = 2.0;
        for p in Page::ALL {
            if let (Some(g), false) = (p.group(), small) {
                ui.add_space(9.0);
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui.label(RichText::new(g.to_uppercase()).font(semibold(10.0)).color(k.muted));
                });
            }
            let (r, s) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
            let on = self.prefs.page == p && self.prefs.q.trim().is_empty();
            s.widget_info(|| WidgetInfo::selected(Role::Button, true, on, p.name()));
            let c = ui.painter();
            if on || s.hovered() {
                c.rect_filled(r, k.rad(0.7), if on { k.soft } else { k.panel3 });
            }
            icons::paint(c, Rect::from_center_size(pos2(r.min.x + if small { r.width() / 2.0 } else { 17.0 }, r.center().y), Vec2::splat(16.0)), p.icon(), if on { k.accent2 } else { k.muted });
            if !small {
                c.with_clip_rect(r.intersect(ui.clip_rect())).text(r.left_center() + vec2(34.0, 0.0), Align2::LEFT_CENTER, p.name(), if on { semibold(12.5) } else { FontId::proportional(12.5) }, k.text);
            }
            let s = if small { s.on_hover_text(p.name()) } else { s };
            if s.clicked() {
                self.prefs_go(p);
            }
        }
    }
    fn prefs_go(&mut self, page: Page) {
        self.prefs = Prefs { page, ..Default::default() };
        self.cust = Default::default();
    }
    /// Treffer der Suche: Einstellungen, danach Befehle mit ihrem Kürzel.
    fn prefs_hits(&mut self, ui: &mut Ui, q: &str) {
        let k = tk();
        let words: Vec<&str> = q.split_whitespace().collect();
        let good = |s: &str| {
            let s = s.to_lowercase();
            words.iter().all(|w| s.contains(w))
        };
        let mut hits: Vec<(Page, String, bool)> = vec![];
        for p in Page::ALL {
            if good(p.name()) {
                hits.push((p, p.name().into(), false));
            }
            hits.extend(p.finds().into_iter().filter(|n| good(n) && *n != p.name()).map(|n| (p, n.into(), false)));
        }
        hits.extend(Cmd::all().into_iter().map(crate::custom::full_name).filter(|n| good(n)).take(12).map(|n| (Page::Keys, n, true)));
        if hits.is_empty() {
            return hint(ui, t("Dazu gibt es keine Einstellung.", "No preference matches."));
        }
        let mut go = ui.input(|i| i.key_pressed(Key::Enter)).then_some(0);
        ScrollArea::vertical().id_salt("hits").auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for (i, (p, n, _)) in hits.iter().enumerate() {
                let (r, s) = ui.allocate_exact_size(vec2(ui.available_width() - 8.0, 30.0), Sense::click());
                s.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{}: {n}", p.name())));
                let c = ui.painter();
                if s.hovered() {
                    c.rect_filled(r, k.rad(0.7), k.soft);
                }
                icons::paint(c, Rect::from_center_size(r.left_center() + vec2(17.0, 0.0), Vec2::splat(15.0)), p.icon(), k.muted);
                c.text(r.left_center() + vec2(34.0, 0.0), Align2::LEFT_CENTER, n, FontId::proportional(12.5), k.text);
                c.text(r.right_center() - vec2(10.0, 0.0), Align2::RIGHT_CENTER, p.name(), FontId::proportional(11.5), k.muted);
                if s.clicked() {
                    go = Some(i);
                }
            }
        });
        if let Some((p, n, cmd)) = go.and_then(|i| hits.get(i)) {
            self.prefs_go(*p);
            if *cmd {
                self.cust.q = n.clone();
            }
            ui.memory_mut(|m| if let Some(f) = m.focused() { m.surrender_focus(f) });
        }
    }

    /// Setzt einen Bereich zurück. Sprache, Anzeige, Theme und gesicherte Designs bleiben.
    pub fn prefs_reset(&mut self, page: Page) {
        let d = Settings::default();
        let s = &mut self.set;
        match page {
            Page::General => {
                (s.ui_scale, s.grid_size, s.autosave_minutes, s.check_updates, s.recent_shown) = (d.ui_scale, d.grid_size, d.autosave_minutes, d.check_updates, d.recent_shown);
                self.ctx.set_zoom_factor(d.ui_scale);
            }
            Page::Design => {
                (s.look, s.follow_system, s.day, s.night) = (d.look, d.follow_system, d.day, d.night);
                crate::theme::fonts(&self.ctx, &s.look);
            }
            Page::Menus => {
                s.hidden.clear();
                s.window_menu = d.window_menu;
            }
            Page::Toolbar => {
                s.color_tools = d.color_tools;
                self.set_toolbar(None);
            }
            Page::Mouse => (s.mouse, s.turn_gesture) = (d.mouse, d.turn_gesture),
            Page::Keys => s.keys.clear(),
            Page::Power => {
                (s.memory, s.history_steps, s.monitor) = (d.memory, d.history_steps, d.monitor);
                s.memory.apply();
                let n = s.history_steps;
                self.docs.iter_mut().for_each(|x| x.hist.max_steps = n);
                self.sync_screen();
                self.gpu_on(d.gpu);
            }
            Page::Ai => {}
        }
        crate::custom::apply(&self.set);
        self.set.save();
    }
    fn gpu_on(&mut self, on: bool) {
        self.set.gpu = on;
        self.sync_engine();
        for i in 0..self.docs.len() {
            self.docs[i].comp = self.compositor();
            self.docs[i].touch_all();
        }
    }

    fn prefs_general(&mut self, ui: &mut Ui) {
        part(ui, t("Oberfläche", "Interface"), |ui| {
            field(ui, t("Anzeige", "View Mode"), |ui| self.view_choice(ui));
            field(ui, t("Sprache", "Language"), |ui| {
                let mut l = lang();
                if choice(ui, "lang", &mut l, &Lang::ALL.map(|l| (l, l.name())), 120.0) {
                    self.run(Cmd::Language(l));
                    self.dialog = None;
                }
            });
            field(ui, t("Größe", "Scale"), |ui| {
                let mut z = (self.set.ui_scale * 100.0).round() as i32;
                if choice(ui, "scale", &mut z, &[(80, "80 %"), (90, "90 %"), (100, "100 %"), (110, "110 %"), (125, "125 %"), (150, "150 %"), (175, "175 %"), (200, "200 %")], 120.0) {
                    self.set.ui_scale = z as f32 / 100.0;
                    ui.ctx().set_zoom_factor(self.set.ui_scale);
                }
            });
        });
        part(ui, t("Startseite", "Start Page"), |ui| {
            field(ui, t("Zuletzt verwendet", "Recent"), |ui| {
                let n = |i: usize| format!("{i} {}", t("Dateien", "files"));
                let v: Vec<(usize, String)> = [0, 3, 5, 8, 10].map(|i| (i, if i == 0 { t("Nicht zeigen", "Hidden").into() } else { n(i) })).into();
                let v: Vec<(usize, &str)> = v.iter().map(|v| (v.0, v.1.as_str())).collect();
                choice(ui, "recent", &mut self.set.recent_shown, &v, 120.0);
            });
        });
        part(ui, t("Arbeit und Sicherheit", "Work and Safety"), |ui| {
            field(ui, t("Sicherung", "Backup"), |ui| {
                choice(ui, "autosave", &mut self.set.autosave_minutes, &[(0, t("Aus", "Off")), (1, t("Jede Minute", "Every minute")), (5, t("Alle 5 Minuten", "Every 5 minutes")), (10, t("Alle 10 Minuten", "Every 10 minutes")), (30, t("Alle 30 Minuten", "Every 30 minutes"))], 150.0);
            });
            field(ui, t("Rasterweite", "Grid size"), |ui| {
                ui.add(DragValue::new(&mut self.set.grid_size).range(2..=2000).suffix(" px"));
            });
        });
        part(ui, t("Updates", "Updates"), |ui| {
            crate::widgets::tick(ui, &mut self.set.check_updates, t("Automatisch nach Updates suchen", "Check for updates automatically")).on_hover_text(t("Fragt bei GitHub nach der neuesten Version. Installiert wird nur nach deiner Bestätigung.", "Asks GitHub for the latest version. Nothing installs without your confirmation."));
        });
    }
    fn prefs_design(&mut self, ui: &mut Ui) {
        part(ui, t("Theme", "Theme"), |ui| {
            if let Some(th) = theme_tiles(ui, self.set.theme) {
                self.set_theme(th);
            }
            ui.horizontal(|ui| {
                crate::widgets::tick(ui, &mut self.set.follow_system, t("Hell und dunkel wie im System", "Light and dark like the system"));
                if self.set.follow_system {
                    let list = Theme::ALL.map(|t| (t, t.name()));
                    ui.label(t("Tag", "Day"));
                    choice(ui, "day", &mut self.set.day, &list, 100.0);
                    ui.label(t("Nacht", "Night"));
                    choice(ui, "night", &mut self.set.night, &list, 100.0);
                }
            });
        });
        part(ui, t("Farben, Schrift und Form", "Colors, Type and Shape"), |ui| self.design_ui(ui));
        part(ui, t("Eigene Designs", "My Designs"), |ui| self.designs_ui(ui));
    }
    fn prefs_power(&mut self, ui: &mut Ui) {
        part(ui, t("Grafikkarte", "Graphics Card"), |ui| {
            let name = self.gpu.as_ref().map(|g| g.name.clone());
            ui.add_enabled_ui(name.is_some(), |ui| {
                let tip = match &name {
                    Some(n) => format!("{n}. {}", t("Ebenen fasst beim Speichern immer der Prozessor zusammen. Aufwendige Filter und große Pinsel weichen auf der Grafikkarte in der Regel höchstens um eine Tonstufe ab.", "Layers are always merged by the processor when saving. Heavy filters and large brushes usually differ by one tonal level at most on the graphics card.")),
                    None => t("Diese Grafikkarte eignet sich nicht dafür.", "This graphics card is not suitable.").into(),
                };
                let mut on = self.set.gpu && name.is_some();
                if crate::widgets::tick(ui, &mut on, t("Bild, Filter, Pinsel und 3D-Ansicht auf der Grafikkarte berechnen", "Use the graphics card for images, filters, brushes and the 3D view")).on_hover_text(&tip).on_disabled_hover_text(&tip).changed() {
                    self.gpu_on(on);
                }
            });
        });
        part(ui, t("Monitor", "Monitor"), |ui| self.prefs_system(ui));
        self.prefs_memory(ui);
    }

    // ---- Steuerung ----

    fn prefs_mouse(&mut self, ui: &mut Ui) {
        part(ui, t("Vorlage", "Preset"), |ui| {
            row(ui, t("Belegung", "Assignment"), |ui| {
                let was = self.set.mouse.which();
                let mut i = was;
                let list: Vec<(usize, &str)> = (0..Mouse::PRESETS + usize::from(was == Mouse::PRESETS)).map(|i| (i, Mouse::preset_name(i))).collect();
                if choice(ui, "mouse-preset", &mut i, &list, 270.0) && i < Mouse::PRESETS {
                    self.set.mouse.use_preset(i);
                    self.prefs.grab = None;
                    self.prefs.note.clear();
                }
            });
            hint(ui, t("Auf das Plus klicken und dann mit der gewünschten Maustaste in das Feld. Zusatztasten dabei gedrückt halten. Gezogen wird immer mit gedrückter Taste.", "Click the plus, then press the desired mouse button inside the field while holding any modifier keys. Dragging always means moving with the button held."));
            if !self.prefs.note.is_empty() {
                ui.label(RichText::new(&self.prefs.note).size(11.5).color(tk().accent2));
            }
        });
        for p in Place::ALL {
            part(ui, p.name(), |ui| {
                for j in p.jobs() {
                    row(ui, j.name(), |ui| self.grips_ui(ui, p, *j));
                }
                row(ui, t("Mausrad", "Mouse wheel"), |ui| {
                    choice(ui, ["wheel-3d", "wheel-image", "wheel-photos", "wheel-sheet"][p as usize], &mut self.set.mouse.wheel[p as usize], &[(Wheel::Zoom, t("Zoomt", "Zooms")), (Wheel::Pan, t("Verschiebt, mit Alt zoomt es", "Pans, zooms with Alt"))], 220.0);
                });
            });
        }
        part(ui, t("Einfacher Klick", "Single Click"), |ui| {
            row(ui, Btn::Left.name(), |ui| hint(ui, t("Auswählen und mit dem Werkzeug arbeiten", "Select and use the tool")));
            for (i, b) in Btn::ALL[1..].iter().enumerate() {
                row(ui, b.name(), |ui| _ = choice(ui, ["tap-0", "tap-1", "tap-2", "tap-3"][i], &mut self.set.mouse.taps[i], &Tap::ALL.map(|x| (x, x.name())), 220.0));
            }
        });
        part(ui, t("Rad, Trackpad und Tempo", "Wheel, Trackpad and Speed"), |ui| {
            crate::widgets::tick(ui, &mut self.set.mouse.flip, t("Zoomrichtung umkehren", "Reverse zoom direction"));
            crate::widgets::tick(ui, &mut self.set.turn_gesture, t("Ansicht mit zwei Fingern drehen", "Rotate the view with two fingers")).on_hover_text(t("Gilt für Trackpad und Touchbildschirm. Gerade Lagen rasten ein.", "For trackpads and touch screens. Straight angles snap."));
            for (n, v) in [(t("Zoomtempo", "Zoom speed"), &mut self.set.mouse.zoom), (t("Drehtempo", "Rotation speed"), &mut self.set.mouse.turn)] {
                row(ui, n, |ui| {
                    ui.spacing_mut().slider_width = 180.0;
                    let s = ui.add(Slider::new(v, 20..=400).logarithmic(true).suffix(" %"));
                    s.widget_info(|| WidgetInfo::slider(true, f64::from(*v), n));
                });
            }
        });
    }
    /// Belegungen einer Aufgabe als Marken, dazu das Plus oder das Feld für die neue Taste.
    fn grips_ui(&mut self, ui: &mut Ui, p: Place, j: Job) {
        let k = tk();
        if self.prefs.grab == Some((p, j)) {
            let (r, s) = ui.allocate_exact_size(vec2(ui.available_width().min(400.0), 28.0), Sense::click_and_drag());
            s.widget_info(|| WidgetInfo::labeled(Role::Button, true, t("Feld für die neue Maustaste", "Field for the new mouse button")));
            ui.painter().rect(r, k.rad(0.7), k.soft, Stroke::new(1.5, k.accent), StrokeKind::Inside);
            ui.painter().text(r.center(), Align2::CENTER_CENTER, t("Hier mit der gewünschten Taste drücken, Esc bricht ab", "Press the desired button here, Esc cancels"), FontId::proportional(12.0), k.text);
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                self.prefs.grab = None;
            }
            let hit = ui.input(|i| Some((Btn::ALL.into_iter().find(|b| i.pointer.button_pressed(b.egui()))?, mouse::mods(i), i.pointer.latest_pos()?)));
            if let Some((btn, mods, at)) = hit {
                if r.contains(at) {
                    let g = Grip::new(btn, mods);
                    match mouse::reserved(p, g) {
                        Some(why) => self.prefs.note = why.into(),
                        None => {
                            self.prefs.note = self.set.mouse.assign(p, j, g).map_or(String::new(), |old| t("„{}“ gehörte bisher zu „{}“ und ist dort jetzt frei.", "“{}” belonged to “{}” and was removed there.").replacen("{}", &g.name(), 1).replacen("{}", old.name(), 1));
                            self.prefs.grab = None;
                        }
                    }
                } else {
                    self.prefs.grab = None;
                }
            }
            return;
        }
        let mut drop = None;
        let list: Vec<Grip> = self.set.mouse.grips(p, j).collect();
        if list.is_empty() {
            hint(ui, t("Nicht belegt", "Not assigned"));
        }
        ui.spacing_mut().item_spacing.x = 5.0;
        for g in list {
            let n = g.name();
            let text = ui.painter().layout_no_wrap(n.clone(), FontId::proportional(12.0), k.text);
            let (r, s) = ui.allocate_exact_size(vec2(text.size().x + 32.0, 24.0), Sense::click());
            s.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{}: {n}", j.name())));
            ui.painter().rect(r, k.rad(0.6), k.panel3, Stroke::new(1.0, if s.hovered() { k.accent } else { k.border2 }), StrokeKind::Inside);
            ui.painter().galley(r.left_center() + vec2(9.0, -text.size().y / 2.0), text, k.text);
            icons::paint(ui.painter(), Rect::from_center_size(r.right_center() - vec2(12.0, 0.0), Vec2::splat(10.0)), Icon::Close, if s.hovered() { k.accent2 } else { k.muted });
            if s.on_hover_text(t("Klick entfernt diese Belegung", "Click to remove this assignment")).clicked() {
                drop = Some(g);
            }
        }
        if let Some(g) = drop {
            self.set.mouse.binds.retain(|b| *b != (p, j, g));
            self.prefs.note.clear();
        }
        let s = icon_button(ui, Icon::Plus, 24.0, false, &format!("{}: {}", j.name(), t("Maustaste hinzufügen", "Add mouse button")));
        if s.clicked() {
            self.prefs.grab = Some((p, j));
            self.prefs.note.clear();
            // Die Leertaste soll danach eine Zusatztaste sein und nicht den Knopf drücken.
            s.surrender_focus();
        }
    }
}
