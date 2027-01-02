//! Zustand der Anwendung und der Ablauf eines Bildes.

use crate::actions::{self, Actions};
use crate::canvas::{Act, Crop, Transform};
use crate::commands::Cmd;
use crate::dialogs::Dialog;
use crate::doc::Doc;
use crate::files::Session;
use crate::icons::{self, Icon};
use crate::lang::{self, t};
use crate::settings::Settings;
use crate::theme::{self, tk};
use crate::tools::{Tool, ToolOpts};
use crate::update::Updater;
use eframe::egui::*;
use pixelflop_core::buffer::{PixelBuf, Rgba};
use pixelflop_core::color::Profile;
use pixelflop_core::compose::Compositor;
use pixelflop_core::document::{Document, LayerId, LayerStyle};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

pub type Done = Box<dyn FnOnce(&mut App) + Send>;

pub struct Toast {
    pub text: String,
    pub until: f64,
    pub bad: bool,
}

pub struct Clip {
    pub buf: PixelBuf,
    /// Profil, in dem `buf` rechnet.
    pub profile: Arc<Profile>,
    /// Dasselbe Bild, wie es an andere Programme ging.
    pub seen: PixelBuf,
    pub x: i32,
    pub y: i32,
}

/// Zustand der Paneele, der nicht gespeichert wird.
#[derive(Default)]
pub struct UiState {
    pub rename: Option<(LayerId, String, bool)>,
    /// Suche im Ebenenpaneel.
    pub find: Option<crate::panels::layers::Find>,
    pub curve_channel: usize,
    pub hue_range: usize,
    pub tone: usize,
    pub selective: usize,
    pub hist: Option<(u64, Box<[[u32; 256]; 4]>)>,
    /// Umriss der aktiven Ebene samt dem Stand, zu dem er gehört.
    pub bounds: Option<(u64, pixelflop_core::buffer::IRect)>,
    pub panels_hidden: bool,
    pub canvas: Option<Rect>,
    pub cursor: Option<[f32; 2]>,
    /// Kachel der Mustervorschau, in der gerade gearbeitet wird.
    pub fold: [f32; 2],
    /// Neben dem Bild gedrückt und noch nicht gezogen.
    pub aside: Option<Pos2>,
    /// Lage des Stifts.
    pub pen: pixelflop_core::paint::Pen,
    /// Laufende Geste mit mehreren Fingern.
    pub fingers: Option<crate::views::Fingers>,
    pub twist: crate::views::Twist,
    /// Offenes Rechtsklick-Menü im Bild.
    pub quick: Option<crate::quick::Quick>,
    pub quick_n: u64,
}

pub struct App {
    pub ctx: Context,
    pub set: Settings,
    pub docs: Vec<Doc>,
    pub cur: usize,
    pub tool: Tool,
    /// Zuletzt benutztes Werkzeug je Gruppe.
    pub group: HashMap<usize, Tool>,
    pub opt: ToolOpts,
    pub fg: Rgba,
    pub bg: Rgba,
    pub act: Act,
    /// Der 3D-Bereich mit seinen offenen Modellen.
    pub cad: crate::cad::Cad,
    /// Fotos verwalten
    pub pics: crate::photos::Photos,
    pub start: crate::start::Start,
    pub sys: crate::system::System,
    pub xf: Option<Transform>,
    pub crop: Option<Crop>,
    pub warp: Option<crate::forms::WarpMode>,
    pub x: crate::extras::Extras,
    pub text: Option<LayerId>,
    pub text_focus: bool,
    /// Im Eingabefeld markierte Zeichen; Formate gelten dann nur dort.
    pub text_sel: Option<(usize, usize)>,
    /// Quelle für Kopierstempel und Reparaturpinsel, dazu der Versatz des ersten Strichs.
    pub clone_from: Option<[f32; 2]>,
    pub clone_off: Option<[f32; 2]>,
    /// Versatz des Stempels in den Koordinaten der Fluchtpunktfläche.
    pub plane_off: Option<[f32; 2]>,
    /// Ebene, die der Korrekturpinsel gerade bemalt: Dokument, Ebene, Korrektur.
    pub corr: Option<(u64, u64, usize)>,
    pub last_paint: Option<(u64, [f32; 2])>,
    pub ruler: Option<([f32; 2], [f32; 2])>,
    pub dialog: Option<Dialog>,
    pub toasts: Vec<Toast>,
    pub clip: Option<Clip>,
    /// Mit der Pipette aufgenommene Druckfarbe, für die Hintergrundfarbe oder nicht.
    pub picked: Option<(bool, [f32; 4])>,
    /// Die Farbe vom Bildschirm wird zur Hintergrundfarbe.
    pub pick_back: bool,
    /// Bekannte Farbprofile, gefüllt beim ersten Bedarf.
    pub profiles: Vec<crate::profiles::Entry>,
    pub actions: Actions,
    /// Wie tief `run` gerade in sich selbst steckt; aufgezeichnet wird nur die oberste Ebene.
    pub nested: usize,
    pub style_clip: Option<Box<LayerStyle>>,
    pub last_filter: Option<(String, Vec<f32>)>,
    pub last_xf: Option<pixelflop_core::transform::Homography>,
    pub paste_how: crate::more::PasteHow,
    pub ui: UiState,
    pub upd: Updater,
    /// Grafikkarte zum Zusammenrechnen der Ebenen, falls sie sich eignet.
    pub gpu: Option<Arc<crate::gpu::Gpu>>,
    pub busy: Vec<String>,
    /// Darf das Fenster ohne weitere Rückfrage schließen?
    pub quit: bool,
    pub last_autosave: f64,
    pub session: Session,
    /// Alte Sicherungen, die erst verschwinden, wenn neue geschrieben sind.
    pub old_backups: Vec<PathBuf>,
    /// Schwebt der offene Dialog über dem Bild?
    pub floating: bool,
    pub next: Option<crate::dialogs::After>,
    /// Aufrufe von Assistent, Skripten und MCP-Clients.
    pub calls: std::collections::VecDeque<crate::bridge::Call>,
    /// Aufruf, der auf eine Erlaubnis wartet.
    pub asked: Option<crate::bridge::Call>,
    calling: bool,
    pub live: Option<crate::bridge::Live>,
    pub net: Option<crate::net::Net>,
    pub net_error: Option<String>,
    pub keys: crate::ai::Keys,
    pub help: crate::assist::Assist,
    pub guide: crate::guide::Guide,
    pub typo: crate::typeset::Typeset,
    pub links: crate::smart::Links,
    pub docks: crate::dock::Docks,
    pub cust: crate::custom::Custom,
    pub prefs: crate::prefs::Prefs,
    pub lib: crate::library::Library,
    pub clones: crate::panels::info::Clones,
    pub wins: crate::views::Windows,
    pub tl: crate::timeline::Strip,
    pub mo: crate::motion::Stage,
    /// Bild, das gerade erzeugt wird.
    pub making: Option<crate::bridge::Stop>,
    pub tx: Sender<(String, Done)>,
    rx: Receiver<(String, Done)>,
}

impl App {
    pub fn new(ctx: &Context, mut set: Settings) -> Self {
        crate::film::start();
        let lib = crate::library::Library::load(&mut set);
        crate::custom::apply(&set);
        lang::set_lang(set.lang.unwrap_or_else(lang::Lang::system));
        theme::fonts(ctx, &set.look);
        theme::apply(ctx, set.theme, &set.look);
        ctx.set_zoom_factor(set.ui_scale);
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let (tx, rx) = channel();
        let (fg, bg) = (set.fg, set.bg);
        crate::ext::load(&set.ext_off);
        App {
            ctx: ctx.clone(),
            set,
            docs: vec![],
            cur: 0,
            tool: Tool::Move,
            group: HashMap::new(),
            opt: ToolOpts::default(),
            fg,
            bg,
            act: Act::None,
            cad: crate::cad::Cad { air: 0.5, ..Default::default() },
            pics: Default::default(),
            start: Default::default(),
            sys: Default::default(),
            xf: None,
            crop: None,
            warp: None,
            x: Default::default(),
            text: None,
            text_focus: false,
            text_sel: None,
            clone_from: None,
            clone_off: None,
            plane_off: None,
            corr: None,
            last_paint: None,
            ruler: None,
            dialog: None,
            toasts: vec![],
            clip: None,
            picked: None,
            pick_back: false,
            profiles: vec![],
            actions: Actions::load(),
            nested: 0,
            style_clip: None,
            last_filter: None,
            last_xf: None,
            paste_how: Default::default(),
            ui: UiState::default(),
            upd: Updater::default(),
            gpu: None,
            busy: vec![],
            quit: false,
            last_autosave: 0.0,
            session: Session::default(),
            old_backups: vec![],
            floating: false,
            next: None,
            calls: Default::default(),
            asked: None,
            calling: false,
            live: None,
            net: None,
            net_error: None,
            keys: crate::ai::Keys::load(),
            help: Default::default(),
            guide: Default::default(),
            typo: Default::default(),
            links: Default::default(),
            docks: Default::default(),
            cust: Default::default(),
            prefs: Default::default(),
            lib,
            clones: Default::default(),
            wins: Default::default(),
            tl: Default::default(),
            mo: Default::default(),
            making: None,
            tx,
            rx,
        }
    }

    /// Nutzt die Grafikkarte des Fensters auch zum Rechnen.
    pub fn use_gpu(&mut self, r: Option<&eframe::egui_wgpu::RenderState>) {
        self.gpu = r.and_then(crate::gpu::Gpu::new);
        self.cad.card = r.and_then(crate::cad::card::Card::new);
        self.cad.beam = r.and_then(crate::cad::beam::Beam::new);
        self.sync_engine();
    }
    /// Filter und Pinsel rechnen auf der Grafikkarte mit, wenn die Einstellungen es erlauben.
    pub fn sync_engine(&self) {
        pixelflop_core::kernel::use_engine(self.gpu.clone().filter(|_| self.set.gpu).map(|g| g as Arc<dyn pixelflop_core::kernel::Engine>));
    }
    /// Der Rechenweg für neue Dokumente nach den Einstellungen.
    pub fn compositor(&self) -> Arc<Compositor> {
        let fast = self.gpu.clone().filter(|_| self.set.gpu).map(|g| g as Arc<dyn pixelflop_core::compose::Accelerator>);
        Arc::new(Compositor::with(fast))
    }
    /// Start mit Dateien von der Befehlszeile, Wiederherstellung und Updateprüfung.
    pub fn start(&mut self, files: Vec<PathBuf>) {
        self.set.memory.apply();
        self.offer_recovery();
        for f in std::mem::take(&mut self.set.reopen).into_iter().chain(files) {
            self.open_path(f);
        }
        self.update_startup();
        self.sync_live();
        self.sync_net();
        if self.net_error.is_some() {
            self.error(self.net_problem());
        }
    }

    pub fn d(&self) -> Option<&Doc> {
        self.docs.get(self.cur)
    }
    pub fn dm(&mut self) -> Option<&mut Doc> {
        self.docs.get_mut(self.cur)
    }
    pub fn by_uid(&mut self, uid: u64) -> Option<&mut Doc> {
        self.docs.iter_mut().find(|d| d.uid == uid)
    }

    pub fn toast(&mut self, text: impl Into<String>) {
        self.push_toast(text.into(), false);
    }
    pub fn error(&mut self, text: impl Into<String>) {
        self.push_toast(text.into(), true);
    }
    fn push_toast(&mut self, text: String, bad: bool) {
        if self.actions.hears(&text) {
            return;
        }
        self.toasts.retain(|t| t.text != text);
        let until = self.ctx.time() + if bad { 7.0 } else { 3.5 };
        self.toasts.push(Toast { text, until, bad });
        self.ctx.request_repaint();
    }

    /// Führt eine Änderung aus und legt einen Protokollschritt an, wenn sie gelungen ist.
    pub fn edit(&mut self, name: &str, f: impl FnOnce(&mut Document, &Compositor) -> bool) -> bool {
        self.finish_modes();
        let Some(d) = self.dm() else { return false };
        let c = d.comp.clone();
        if !f(&mut d.doc, &c) {
            // Ein abgebrochener Versuch darf keine Spuren hinterlassen.
            d.doc = d.hist.now().clone();
            return false;
        }
        d.commit(name);
        d.touch_all();
        true
    }
    /// Wie `edit`, erklärt aber, warum nichts passiert ist.
    pub fn edit_pixels(&mut self, name: &str, f: impl FnOnce(&mut Document, &Compositor) -> bool) -> bool {
        let ok = self.edit(name, f);
        if !ok && self.d().is_some() {
            self.explain_pixels();
        }
        ok
    }
    /// Sagt, warum die aktive Ebene nicht bemalt werden kann.
    pub fn explain_pixels(&mut self) {
        let Some(l) = self.d().and_then(|d| d.doc.active_layer()) else {
            self.toast(t("Keine Ebene ausgewählt.", "No layer selected."));
            return;
        };
        let m = if l.lock_pixels {
            t("Die Pixel dieser Ebene sind gesperrt.", "The pixels of this layer are locked.")
        } else if !l.visible {
            t("Die Ebene ist ausgeblendet.", "The layer is hidden.")
        } else if !l.is_raster() {
            t("Diese Ebene enthält keine Pixel. Zuerst rastern (Ebene › Rastern) oder eine leere Ebene anlegen.", "This layer has no pixels. Rasterize it first (Layer › Rasterize) or add an empty layer.")
        } else {
            t("Hier gibt es nichts zu bearbeiten.", "There is nothing to edit here.")
        };
        self.toast(m);
    }
    /// Kleine Änderung an der aktiven Ebene; gleiche Schritte hintereinander werden zusammengefasst.
    pub fn tweak(&mut self, name: &str, f: impl FnOnce(&mut Document)) {
        let Some(d) = self.dm() else { return };
        f(&mut d.doc);
        actions::note_change(d.hist.now(), &d.doc);
        d.commit_merged(name);
        d.touch_all();
    }

    /// Schließt laufende Modi ab, bevor etwas anderes das Dokument ändert.
    pub fn finish_modes(&mut self) {
        if self.xf.is_some() {
            self.commit_transform();
        }
        if self.warp.is_some() {
            self.commit_warp();
        }
        if self.text.is_some() {
            self.end_text();
        }
        self.crop = None;
        self.x.persp = None;
    }

    pub fn set_tool(&mut self, tool: Tool) {
        if self.tool != tool {
            self.finish_modes();
            self.act = Act::None;
        }
        self.tool = tool;
        if let Some(g) = self.toolbar().iter().position(|g| g.contains(&tool)) {
            self.group.insert(g, tool);
        }
        if tool == Tool::Crop {
            self.start_crop();
        }
    }

    /// Rechnet im Hintergrund und meldet das Ergebnis im nächsten Bild zurück.
    pub fn spawn(&mut self, label: &str, f: impl FnOnce() -> Done + Send + 'static) {
        let (tx, ctx, label) = (self.tx.clone(), self.ctx.clone(), label.to_string());
        self.busy.push(label.clone());
        std::thread::spawn(move || {
            // Ein Fehler in einer Berechnung soll nicht die Arbeit mitreißen.
            let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| {
                Box::new(|a: &mut App| {
                    a.dialog = None;
                    if let Some(d) = a.dm() {
                        d.preview = None;
                        d.touch_all();
                    }
                    a.error(t("Die Berechnung ist fehlgeschlagen. Dein Bild ist unverändert.", "The calculation failed. Your image is unchanged."));
                }) as Done
            });
            let _ = tx.send((label, done));
            ctx.request_repaint();
        });
    }

    pub fn set_theme(&mut self, th: theme::Theme) {
        self.set.follow_system = false;
        self.set.theme = th;
        self.sync_theme();
        self.set.save();
    }

    fn drain(&mut self) {
        while let Ok((label, f)) = self.rx.try_recv() {
            if let Some(i) = self.busy.iter().position(|b| *b == label) {
                self.busy.remove(i);
            }
            f(self);
        }
    }

    /// Bringt Hintergrundarbeit und Aktionen voran, auch ohne Fenster.
    pub fn pump(&mut self) {
        self.drain();
        self.actions_tick();
        // `Remote::wait` ruft diese Stelle auch mitten in einem Aufruf auf.
        if !self.calling {
            self.calling = true;
            self.asked_tick();
            self.calls_tick();
            self.calling = false;
        }
    }

    fn window_title(&self) -> String {
        if self.pics.on {
            return match &self.pics.place {
                crate::photos::Place::Folder(d) => format!("{} – PixelFlop", crate::files::file_name(d)),
                _ => format!("{} – PixelFlop", t("Fotos", "Photos")),
            };
        }
        if let Some(d) = self.m() {
            return format!("{}{} – PixelFlop", if d.dirty() { "• " } else { "" }, d.title);
        }
        match self.d() {
            Some(d) => format!("{}{} – PixelFlop", if d.dirty() { "• " } else { "" }, d.title),
            None => "PixelFlop".into(),
        }
    }

    fn drops(&mut self) {
        let files = self.ctx.input(|i| i.raw.dropped_files.clone());
        // Ein einzelnes Bild fällt in den ausgewählten Rahmen.
        let frame = self.dialog.is_none() && self.m().is_none() && !self.pics.on && self.d().is_some_and(|d| d.doc.frame_of(d.doc.active).is_some());
        if let (true, [f]) = (frame, &files[..]) {
            let p = f.path().to_path_buf();
            if pixelflop_core::io::OPEN_EXT.contains(&pixelflop_core::io::extension(&p).as_str()) {
                self.place_file(p, false);
                return;
            }
        }
        // Bei offener Bewegung werden Videos und Töne zu neuen Spuren.
        let moving = self.dialog.is_none() && self.tl.open && self.d().is_some_and(|d| d.doc.motion.is_some());
        for f in files {
            let p = f.path().to_path_buf();
            let e = pixelflop_core::io::extension(&p);
            if moving && crate::film::EXT.contains(&e.as_str()) {
                self.add_video(p);
            } else if moving && pixelflop_core::audio::OPEN_EXT.contains(&e.as_str()) {
                self.add_sound(p);
            } else {
                self.open_path(p);
            }
        }
    }
    fn drop_hint(&self, ctx: &Context) {
        if !ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            return;
        }
        let k = tk();
        let r = ctx.content_rect();
        let p = ctx.layer_painter(LayerId32::new(Order::Foreground, Id::unique("drop")));
        p.rect_filled(r, 0.0, k.bg.gamma_multiply(0.75));
        p.rect_stroke(r.shrink(24.0), 18.0, Stroke::new(2.0, k.accent), StrokeKind::Inside);
        icons::paint(&p, Rect::from_center_size(r.center() - vec2(0.0, 26.0), Vec2::splat(46.0)), Icon::Image, k.accent2);
        p.text(r.center() + vec2(0.0, 18.0), Align2::CENTER_CENTER, t("Zum Öffnen loslassen", "Drop to open"), theme::semibold(17.0), k.text);
    }

    fn toasts_ui(&mut self, ctx: &Context) {
        let now = ctx.time();
        self.toasts.retain(|t| t.until > now);
        let Some(first) = self.toasts.iter().map(|t| t.until).reduce(f64::min) else { return };
        ctx.request_repaint_after_secs((first - now) as f32 + 0.02);
        let k = tk();
        Area::new(Id::unique("toasts")).order(Order::Tooltip).anchor(Align2::CENTER_BOTTOM, vec2(0.0, -48.0)).interactable(false).show(ctx, |ui| {
            for m in &self.toasts {
                Frame::new().fill(k.panel2).stroke(Stroke::new(1.0, if m.bad { k.danger } else { k.border2 })).corner_radius(k.rad(1.1)).inner_margin(Margin::symmetric(14, 9)).shadow(ui.visuals().popup_shadow).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.set_max_width(520.0);
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                        icons::paint(ui.painter(), r, if m.bad { Icon::Warn } else { Icon::Info }, if m.bad { k.danger } else { k.accent2 });
                        ui.add(Label::new(&m.text).wrap());
                    });
                });
            }
        });
    }
}

use eframe::egui::LayerId as LayerId32;

impl eframe::App for App {
    /// Läuft auch bei verdecktem oder ausgeblendetem Fenster, damit andere Programme dort weiterarbeiten können.
    fn logic(&mut self, _ctx: &Context, _frame: &mut eframe::Frame) {
        self.pump();
    }
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.sync_theme();
        self.drops();
        if ctx.input(|i| i.viewport().close_requested()) && !self.quit {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.run(Cmd::Quit);
        }
        self.autosave_tick();
        self.check_history();
        self.links_tick();
        self.library_tick();
        crate::panels::color::begin(self.d().map(|d| &d.doc.color));
        self.shortcuts(&ctx);
        self.layout(ui);
        self.system_tick(ui);
        self.assist_ui(&ctx);
        self.guide_ui(&ctx);
        self.typeset_ui(&ctx);
        self.dialogs(&ctx);
        if let (Some(inks), Some(d)) = (crate::panels::color::changed(), self.dm()) {
            d.doc.color.inks = inks;
            d.touch_all();
        }
        self.toasts_ui(&ctx);
        self.drop_hint(&ctx);
        let title = self.window_title();
        let id = Id::unique("window-title");
        if ctx.data(|d| d.get_temp::<String>(id)).as_deref() != Some(&title) {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            ctx.data_mut(|d| d.insert_temp(id, title));
        }
    }
    fn on_exit(&mut self) {
        (self.set.fg, self.set.bg) = (self.fg, self.bg);
        self.set.save();
        self.live = None;
        self.net = None;
        self.leave();
    }
    fn clear_color(&self, _v: &Visuals) -> [f32; 4] {
        tk().bg.to_normalized_gamma_f32()
    }
}
