//! Aktionen: Arbeitsschritte aufzeichnen, abspielen, sichern und auf ganze Ordner anwenden.
//!
//! Alles läuft auf dem Thread der Oberfläche. Beim Abspielen führt `tick` je Bild höchstens einen Schritt aus
//! und wartet, bis dessen Hintergrundarbeit fertig ist. So nutzt eine Aktion genau dieselben Wege wie die Hand.

use crate::app::App;
use crate::commands::{Cmd, Modify};
use crate::dialogs::{Dialog, Op, ProfileUse, SizeEdit};
use crate::files::with_ext;
use crate::icons::{self, Icon};
use crate::lang::{de, loc, msg, t};
use crate::serial::Cond;
use crate::settings::dirs;
use crate::theme::{semibold, tk};
use crate::tools::PaintSet;
use crate::widgets::*;
use eframe::egui::*;
use pixelflop_core::adjust::Adjustment;
use pixelflop_core::blend::BlendMode;
use pixelflop_core::buffer::IRect;
use pixelflop_core::color::Intent;
use pixelflop_core::color::DuoInk;
use pixelflop_core::document::{Document, Layer, LayerKind, LayerStyle, Tonemap};
use pixelflop_core::io::{self, flat, project, psd, write_atomic};
use pixelflop_core::meta::FileInfo;
use pixelflop_core::paint::Brush;
use pixelflop_core::palette::{Dither, Screen, Source};
use pixelflop_core::selection::{self, Combine};
use pixelflop_core::transform::{self, Homography, Resample};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Step {
    /// Befehl ohne weitere Angaben, benannt nach seiner Schreibweise im Programm.
    Cmd(String),
    Op(Op),
    /// Vorder- und Hintergrundfarbe für die folgenden Schritte.
    Colors { fg: [u8; 4], bg: [u8; 4] },
    Fill { color: [u8; 4], opacity: f32 },
    Stroke { width: f32, color: [u8; 4], pos: usize },
    /// Mit `fit` zählt nur die längere Seite, damit Hoch- und Querformat gleich gut passen.
    ImageSize { w: u32, h: u32, dpi: f32, how: Resample, fit: bool },
    CanvasSize { w: u32, h: u32, anchor: usize },
    Rotate(f32),
    Crop { rect: [i32; 4], delete: bool },
    Style(Option<Box<LayerStyle>>),
    Modify { kind: Modify, px: f32 },
    Select { ellipse: bool, rect: [f32; 4], mode: Combine },
    /// Ebene über ihren Namen auswählen.
    Layer(String),
    /// Deckkraft, Fläche, Mischmodus und Sichtbarkeit der aktiven Ebene.
    Look { opacity: f32, fill: f32, blend: BlendMode, visible: bool },
    /// Neue Werte für Korrektur, Füllung, Text oder Form der aktiven Ebene.
    Kind(LayerKind),
    Add { name: String, kind: LayerKind },
    Paste,
    Move(i32, i32),
    Transform(Homography),
    Profile { assign: bool, name: String, intent: Intent },
    /// Von 32 Bit auf eine kleinere Farbtiefe.
    Tone { depth: u8, how: Tonemap },
    Duotone(Vec<DuoInk>),
    Spot { name: String, color: [u8; 3], solidity: f32 },
    Paint(Box<Stroke>),
    Indexed { src: Source, count: usize, how: Dither, amount: f32 },
    Bitmap { dpi: f32, how: Screen },
    Trap(u32),
    /// Trägt Angaben zur Datei ein; Leeres lässt stehen, was da ist.
    Info(Box<FileInfo>),
    Fit { w: u32, h: u32, grow: bool },
    /// Führt je nach Bild eine von zwei anderen Aktionen aus.
    If { cond: Cond, yes: Option<String>, no: Option<String> },
}
/// Ein Pinselstrich mit allem, was sein Aussehen bestimmt. Die Farben stehen im Schritt davor.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stroke {
    pub tool: String,
    #[serde(default)]
    pub brush: Brush,
    #[serde(default)]
    pub set: PaintSet,
    /// Auf die Ebenenmaske statt auf die Ebene.
    #[serde(default)]
    pub mask: bool,
    /// Abstand der Quelle beim Stempeln und Reparieren.
    #[serde(default)]
    pub offset: Option<[f32; 2]>,
    /// Lage im Bild und Druck des Stifts.
    pub points: Vec<[f32; 3]>,
    /// Neigung nach rechts und unten und Drehung des Stifts je Punkt, wenn der Pinsel sie nutzt.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pens: Vec<[f32; 3]>,
}

fn kind_name(k: &LayerKind) -> String {
    match k {
        LayerKind::Adjustment(a) => loc(a.name(de())).into(),
        LayerKind::Fill(_) => t("Füllebene", "Fill Layer").into(),
        LayerKind::Text(s) => format!("{} „{}“", t("Text", "Text"), s.text.lines().next().unwrap_or_default()),
        LayerKind::Shape(_) => t("Form", "Shape").into(),
        _ => t("Ebene", "Layer").into(),
    }
}
impl Step {
    pub fn name(&self) -> String {
        match self {
            Step::Cmd(k) => Cmd::from_key(k).map_or_else(|| k.clone(), |c| c.name().trim_end_matches(['…', ' ']).to_string()),
            Step::Op(o) => o.name(),
            Step::Colors { fg, .. } => format!("{} #{:02x}{:02x}{:02x}", t("Farben setzen", "Set Colors"), fg[0], fg[1], fg[2]),
            Step::Fill { color: c, .. } => format!("{} #{:02x}{:02x}{:02x}", t("Fläche füllen", "Fill"), c[0], c[1], c[2]),
            Step::Stroke { width, .. } => format!("{} {width:.0} px", t("Kontur füllen", "Stroke")),
            Step::ImageSize { w, h, fit: true, .. } => format!("{} {} px", t("Bildgröße: lange Seite", "Image Size: long edge"), w.max(h)),
            Step::ImageSize { w, h, .. } => format!("{} {w} × {h} px", t("Bildgröße", "Image Size")),
            Step::CanvasSize { w, h, .. } => format!("{} {w} × {h} px", t("Arbeitsfläche", "Canvas Size")),
            Step::Rotate(d) => format!("{} {d:.1}°", t("Bild drehen", "Rotate Image")),
            Step::Crop { rect: r, .. } => format!("{} {} × {} px", t("Freistellen", "Crop"), r[2] - r[0], r[3] - r[1]),
            Step::Style(_) => t("Ebenenstil", "Layer Style").into(),
            Step::Modify { kind, px } => format!("{} {px:.0} px", Cmd::SelMod(*kind).name().trim_end_matches(['…', ' '])),
            Step::Select { ellipse: true, .. } => t("Auswahlellipse", "Elliptical Selection").into(),
            Step::Select { .. } => t("Auswahlrechteck", "Rectangular Selection").into(),
            Step::Layer(n) => format!("{} „{n}“", t("Ebene auswählen:", "Select Layer:")),
            Step::Look { opacity, .. } => format!("{} ({:.0} %)", t("Ebeneneigenschaften", "Layer Properties"), opacity * 100.0),
            Step::Kind(k) => format!("{} {}", t("Werte:", "Values:"), kind_name(k)),
            Step::Add { kind, .. } => format!("{} {}", t("Neu:", "New:"), kind_name(kind)),
            Step::Paste => t("Einfügen", "Paste").into(),
            Step::Paint(s) => crate::tools::Tool::ALL.iter().find(|t| format!("{t:?}") == s.tool).map_or(s.tool.as_str(), |t| t.name()).into(),
            Step::Move(x, y) => format!("{} {x}, {y} px", t("Verschieben", "Move")),
            Step::Transform(_) => t("Transformieren", "Transform").into(),
            Step::Tone { depth, .. } => format!("{} {depth} Bit", t("HDR-Tonung:", "HDR Toning:")),
            Step::Duotone(i) => format!("{} ({})", t("Duplex", "Duotone"), i.iter().map(|i| i.name.as_str()).collect::<Vec<_>>().join(", ")),
            Step::Spot { name, .. } => format!("{} {name}", t("Volltonfarbe:", "Spot Color:")),
            Step::Indexed { count, .. } => format!("{} ({count})", t("Indizierte Farben", "Indexed Color")),
            Step::Bitmap { .. } => "Bitmap".into(),
            Step::Trap(px) => format!("{} {px} px", t("Überfüllung", "Trapping")),
            Step::Info(_) => t("Datei-Informationen", "File Info").into(),
            Step::Fit { w, h, .. } => format!("{} {w} × {h} px", t("Bild einpassen", "Fit Image")),
            Step::If { cond, yes, no } => {
                let mut s = format!("{} {}", t("Wenn", "If"), cond.name());
                for (w, n) in [(t("dann", "then"), yes), (t("sonst", "else"), no)] {
                    if let Some(n) = n {
                        s += &format!(", {w} „{n}“");
                    }
                }
                s
            }
            Step::Profile { assign, name, .. } => format!("{} {name}", if *assign { t("Profil zuweisen:", "Assign Profile:") } else { t("In Profil umwandeln:", "Convert to Profile:") }),
        }
    }
    /// Ob der Schritt einen gleichartigen direkt davor ablöst, wie beim Ziehen eines Reglers.
    fn replaces(&self, last: &Step) -> bool {
        matches!((self, last), (Step::Look { .. }, Step::Look { .. }) | (Step::Kind(_), Step::Kind(_)) | (Step::Colors { .. }, Step::Colors { .. }) | (Step::Layer(_), Step::Layer(_)))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub step: Step,
    pub on: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Action {
    pub name: String,
    pub items: Vec<Item>,
}
impl Action {
    pub fn new(name: &str, steps: Vec<Step>) -> Self {
        Self { name: name.into(), items: steps.into_iter().map(|step| Item { step, on: true }).collect() }
    }
    pub fn steps(&self) -> Vec<Step> {
        self.items.iter().filter(|i| i.on).map(|i| i.step.clone()).collect()
    }
}

fn presets() -> Vec<Action> {
    let sharpen = Op::Filter { id: "unsharp".into(), v: vec![60.0, 0.8, 2.0] };
    let bw = Adjustment::BlackWhite { weights: [55.0, 65.0, 35.0, 45.0, 10.0, 70.0], tint: None };
    let contrast = Adjustment::BrightnessContrast { brightness: 0.0, contrast: 25.0 };
    let add = |a: &Adjustment| Step::Add { name: loc(a.name(de())).into(), kind: LayerKind::Adjustment(a.clone()) };
    let convert = |p: &pixelflop_core::color::Profile| Step::Profile { assign: false, name: p.name.clone(), intent: Intent::Perceptual };
    vec![
        Action::new(
            t("Für das Web, 1920 px", "For the Web, 1920 px"),
            vec![
                Step::Cmd(Cmd::Flatten.key()),
                convert(&pixelflop_core::color::srgb()),
                Step::ImageSize { w: 1920, h: 1920, dpi: 72.0, how: Resample::Lanczos, fit: true },
                Step::Op(sharpen),
                Step::Cmd(Cmd::Depth8.key()),
            ],
        ),
        Action::new(t("Schwarzweiß mit Kontrast", "Black & White with Contrast"), vec![add(&bw), add(&contrast)]),
        Action::new(t("Druckdaten in CMYK", "Print-Ready CMYK"), vec![Step::Cmd(Cmd::Flatten.key()), convert(&pixelflop_core::color::coated())]),
    ]
}

// ---------------------------------------------------------------- Aufzeichnen

thread_local! {
    /// Gesammelte Schritte, solange eine Aufnahme läuft.
    static TAPE: RefCell<Option<Vec<Step>>> = const { RefCell::new(None) };
}
/// Merkt einen Schritt, sofern gerade aufgezeichnet wird.
pub fn note(s: Step) {
    TAPE.with_borrow_mut(|t| {
        let Some(v) = t else { return };
        match (v.last_mut(), s) {
            (Some(Step::Move(x, y)), Step::Move(dx, dy)) => (*x, *y) = (*x + dx, *y + dy),
            (Some(l), s) if s.replaces(l) => *l = s,
            (_, s) => v.push(s),
        }
    });
}
/// Führt etwas aus, ohne dass Teilschritte aufgezeichnet werden.
pub fn silent<R>(f: impl FnOnce() -> R) -> R {
    let tape = TAPE.take();
    let r = f();
    TAPE.set(tape);
    r
}
/// Leitet aus zwei Ständen ab, was sich an der aktiven Ebene geändert hat.
pub fn note_change(old: &Document, new: &Document) {
    if TAPE.with_borrow(Option::is_none) {
        return;
    }
    let (Some(a), Some(b)) = (old.active_layer(), new.active_layer()) else { return };
    if a.id != b.id {
        return;
    }
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    if (dx, dy) != (0, 0) {
        let mut m = a.clone();
        m.translate(dx, dy);
        if m.kind == b.kind {
            note(Step::Move(dx, dy));
            return;
        }
    }
    if a.kind != b.kind && matches!(b.kind, LayerKind::Adjustment(_) | LayerKind::Fill(_) | LayerKind::Text(_) | LayerKind::Shape(_)) {
        note(Step::Kind(b.kind.clone()));
    }
    if (a.opacity, a.fill, a.blend, a.visible) != (b.opacity, b.fill, b.blend, b.visible) {
        note(Step::Look { opacity: b.opacity, fill: b.fill, blend: b.blend, visible: b.visible });
    }
}

// ---------------------------------------------------------------- Abspielen

struct Player {
    name: String,
    steps: Vec<Step>,
    i: usize,
    uid: u64,
    /// Protokollschritt vor dem laufenden Schritt; daran zeigt sich, ob er etwas bewirkt hat.
    before: u64,
    /// Wie oft schon eine andere Aktion eingeschoben wurde.
    jumps: usize,
    colors: ([u8; 4], [u8; 4]),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum BatchFormat {
    Flat(flat::Format),
    Psd,
    Project,
}
impl BatchFormat {
    fn ext(self) -> &'static str {
        match self {
            BatchFormat::Flat(f) => f.ext(),
            BatchFormat::Psd => "psd",
            BatchFormat::Project => "pixelflop",
        }
    }
}
#[derive(Clone)]
pub struct BatchSetup {
    pub action: usize,
    pub from: Option<PathBuf>,
    pub to: Option<PathBuf>,
    /// Bei mehreren Formaten bekommt jedes einen eigenen Unterordner.
    pub formats: Vec<BatchFormat>,
    pub quality: f32,
    /// Die Aktion auch ausführen, nicht nur umwandeln.
    pub play: bool,
    pub fit: Option<[u32; 2]>,
    pub srgb: bool,
    pub copyright: String,
}
impl Default for BatchSetup {
    fn default() -> Self {
        Self { action: 0, from: None, to: None, formats: vec![BatchFormat::Flat(flat::Format::Jpeg)], quality: 90.0, play: true, fit: None, srgb: false, copyright: String::new() }
    }
}
enum Stage {
    Next,
    Loading,
    Play(u64),
    Playing(u64),
    Saving,
}
pub struct Batch {
    setup: BatchSetup,
    steps: Vec<Step>,
    files: Vec<PathBuf>,
    i: usize,
    stage: Stage,
    good: usize,
    failed: Vec<String>,
    stop: bool,
}

#[derive(Default)]
pub struct Actions {
    pub list: Vec<Action>,
    pub sel: usize,
    /// Platz der Aktion, in die gerade aufgezeichnet wird.
    pub recording: Option<usize>,
    colors: Option<([u8; 4], [u8; 4])>,
    play: Option<Player>,
    batch: Option<Batch>,
    /// Meldung des laufenden Schritts.
    said: Option<String>,
}
impl Actions {
    pub fn load() -> Self {
        let f = dirs().map(|d| d.config.join("actions.json"));
        let list = f.and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok());
        Self { list: list.unwrap_or_else(presets), ..Default::default() }
    }
    fn save(&self) {
        let Some(d) = dirs() else { return };
        let _ = std::fs::create_dir_all(&d.config);
        if let Ok(b) = serde_json::to_vec_pretty(&self.list) {
            let _ = write_atomic(&d.config.join("actions.json"), &b);
        }
    }
    /// Fügt einen Schritt in die gewählte Aktion ein.
    pub fn insert(&mut self, at: usize, step: Step) {
        if let Some(a) = self.list.get_mut(self.sel) {
            a.items.insert(at.min(a.items.len()), Item { step, on: true });
            self.save();
        }
    }
    pub fn playing(&self) -> bool {
        self.play.is_some()
    }
    pub fn batching(&self) -> bool {
        self.batch.is_some()
    }
    /// Fängt Meldungen ab, die beim Abspielen entstehen.
    pub fn hears(&mut self, text: &str) -> bool {
        if self.play.is_some() {
            self.said = Some(text.into());
        }
        self.play.is_some()
    }
}

/// Bilder eines Ordners in Namensfolge, ohne Unterordner.
pub fn images(dir: &Path) -> Vec<PathBuf> {
    let hidden = |p: &Path| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'));
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file() && !hidden(p) && io::OPEN_EXT.contains(&io::extension(p).as_str())).collect();
    v.sort();
    v
}
/// Freier Dateiname; vorhandene Dateien werden nie überschrieben.
pub fn free_name(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let first = with_ext(dir.join(stem), ext);
    if !first.exists() {
        return first;
    }
    (2..).map(|i| with_ext(dir.join(format!("{stem}-{i}")), ext)).find(|p| !p.exists()).unwrap_or(first)
}

impl App {
    pub fn record(&mut self) {
        if let Some(i) = self.actions.recording.take() {
            let steps = TAPE.take().unwrap_or_default();
            if let Some(a) = self.actions.list.get_mut(i) {
                a.items.extend(steps.into_iter().map(|step| Item { step, on: true }));
            }
            self.actions.save();
            return;
        }
        if self.actions.list.is_empty() {
            self.new_action();
        }
        self.finish_modes();
        self.actions.colors = None;
        self.actions.recording = Some(self.actions.sel);
        TAPE.set(Some(vec![]));
    }
    fn new_action(&mut self) {
        let n = self.actions.list.len() + 1;
        self.actions.list.push(Action::new(&format!("{} {n}", t("Aktion", "Action")), vec![]));
        self.actions.sel = n - 1;
        self.actions.save();
    }
    /// Hält die Farben fest, wenn der nächste Schritt sie braucht und sie sich geändert haben.
    pub fn note_colors(&mut self) {
        let now = (self.fg, self.bg);
        if self.actions.recording.is_some() && self.actions.colors != Some(now) {
            self.actions.colors = Some(now);
            note(Step::Colors { fg: now.0, bg: now.1 });
        }
    }

    pub fn play(&mut self, i: usize) {
        if self.actions.recording.is_some() || self.actions.play.is_some() || self.actions.batch.is_some() {
            return;
        }
        self.finish_modes();
        let Some(d) = self.d() else {
            self.toast(t("Zum Abspielen zuerst ein Bild öffnen.", "Open an image first to play an action."));
            return;
        };
        let uid = d.uid;
        if let Some(a) = self.actions.list.get(i) {
            let (name, steps) = (a.name.clone(), a.steps());
            self.start_play(name, steps, uid);
        }
    }
    pub fn start_play(&mut self, name: String, steps: Vec<Step>, uid: u64) {
        self.actions.said = None;
        self.actions.play = Some(Player { name, steps, i: 0, uid, before: u64::MAX, jumps: 0, colors: (self.fg, self.bg) });
        self.ctx.request_repaint();
    }
    /// Beendet das Abspielen; mit Grund, wenn ein Schritt nicht ging.
    fn end_play(&mut self, why: Option<String>) {
        let Some(p) = self.actions.play.take() else { return };
        (self.fg, self.bg) = p.colors;
        self.actions.said = None;
        if let Some(b) = &mut self.actions.batch {
            if let (Stage::Playing(uid), Some(w)) = (&b.stage, why) {
                let uid = *uid;
                b.fail(&w);
                self.discard(uid);
            }
            return;
        }
        match why {
            Some(w) => self.error(w),
            None => self.toast(format!("{} „{}“", t("Aktion ausgeführt:", "Action played:"), p.name)),
        }
    }

    /// Bringt Abspielen und Stapelverarbeitung einen Schritt weiter.
    pub fn actions_tick(&mut self) {
        if self.actions.play.is_none() && self.actions.batch.is_none() {
            return;
        }
        self.ctx.request_repaint();
        if !self.busy.is_empty() {
            return;
        }
        if self.actions.play.is_some() {
            self.play_tick();
        } else {
            self.batch_tick();
        }
    }
    fn play_tick(&mut self) {
        let Some(p) = &self.actions.play else { return };
        let (i, uid, before) = (p.i, p.uid, p.before);
        let Some(at) = self.docs.iter().position(|d| d.uid == uid) else {
            self.end_play(Some(t("Das Bild wurde geschlossen, die Aktion ist beendet.", "The image was closed, the action has ended.").into()));
            return;
        };
        self.cur = at;
        let now = self.docs[at].hist.current().id;
        if i > 0 {
            // Eine Meldung ohne Wirkung heißt, dass der Schritt nicht ging. Kopieren meldet sich immer.
            let last = &p.steps[i - 1];
            let talks = matches!(last, Step::Cmd(k) if matches!(Cmd::from_key(k), Some(Cmd::Copy | Cmd::CopyMerged)));
            if let (Some(s), false, true) = (self.actions.said.take(), talks, now == before) {
                let s = format!("{} {i} ({}): {s}", t("Aktion angehalten bei Schritt", "Action stopped at step"), last.name());
                self.end_play(Some(s));
                return;
            }
        }
        let Some(p) = &mut self.actions.play else { return };
        let Some(s) = p.steps.get(i).cloned() else {
            self.end_play(None);
            return;
        };
        (p.i, p.before) = (i + 1, now);
        self.step(s);
    }

    fn step(&mut self, s: Step) {
        let name = s.name();
        match s {
            Step::Cmd(k) => match Cmd::from_key(&k) {
                Some(c) => {
                    self.leave_float(c);
                    self.run(c);
                }
                None => self.toast(t("Diesen Befehl gibt es hier nicht.", "This command does not exist here.")),
            },
            Step::Op(o) => self.apply_live(o, name),
            Step::Colors { fg, bg } => (self.fg, self.bg) = (fg, bg),
            Step::Fill { color, opacity } => self.fill_target(t("Fläche füllen", "Fill"), color, opacity),
            Step::Stroke { width, color, pos } => self.dialog_ok(Dialog::Stroke { width, color, pos }),
            Step::ImageSize { w, h, dpi, how, fit } => {
                let Some(d) = self.d() else { return };
                let (ow, oh) = (d.doc.width as f32, d.doc.height as f32);
                let k = w.max(h) as f32 / ow.max(oh);
                let (w, h) = if fit { (ow * k, oh * k) } else { (w as f32, h as f32) };
                self.dialog_ok(Dialog::ImageSize(SizeEdit { w, h, old: [ow, oh], lock: fit, dpi, how, unit: 0, anchor: 9 }));
            }
            Step::CanvasSize { w, h, anchor } => {
                let Some(d) = self.d() else { return };
                let old = [d.doc.width as f32, d.doc.height as f32];
                self.dialog_ok(Dialog::CanvasSize(SizeEdit { w: w as f32, h: h as f32, old, lock: false, dpi: d.doc.dpi, how: Resample::Bicubic, unit: 0, anchor }));
            }
            Step::Rotate(deg) => self.dialog_ok(Dialog::Rotate { deg }),
            Step::Crop { rect: r, delete } => {
                self.edit(&name, |d, _| {
                    d.set_canvas(IRect::new(r[0], r[1], r[2], r[3]), delete);
                    d.selection = None;
                    true
                });
                self.refit(true);
            }
            Step::Style(s) => {
                self.edit(&name, |d, _| {
                    let Some(l) = d.active_mut() else { return false };
                    l.style = s;
                    true
                });
            }
            Step::Modify { kind, px } => {
                if self.need_selection() {
                    self.dialog_ok(Dialog::Modify { kind, px });
                }
            }
            Step::Select { ellipse, rect: r, mode } => {
                let ok = self.edit(&name, |d, _| {
                    let m = if ellipse {
                        selection::ellipse(d.width, d.height, r[0], r[1], r[2], r[3])
                    } else {
                        selection::rect(d.width, d.height, IRect::new(r[0].round() as i32, r[1].round() as i32, r[2].round() as i32, r[3].round() as i32))
                    };
                    d.selection = selection::combine(d.selection.as_deref(), m, mode).map(std::sync::Arc::new);
                    d.selection.is_some()
                });
                if !ok {
                    self.toast(t("Die Auswahl liegt außerhalb des Bildes.", "The selection lies outside the image."));
                }
            }
            Step::Layer(n) => {
                let id = self.d().and_then(|d| d.doc.all_layers().iter().rev().find(|l| l.name == n).map(|l| l.id));
                match (id, self.dm()) {
                    (Some(id), Some(d)) => d.select_layer(id),
                    _ => self.toast(format!("{} „{n}“.", t("Es gibt keine Ebene namens", "There is no layer named"))),
                }
            }
            Step::Look { opacity, fill, blend, visible } => {
                self.edit(&name, |d, _| {
                    let Some(l) = d.active_mut() else { return false };
                    (l.opacity, l.fill, l.blend, l.visible) = (opacity, fill, blend, visible);
                    true
                });
            }
            Step::Kind(k) => {
                let ok = self.edit(&name, |d, _| {
                    let Some(l) = d.active_mut() else { return false };
                    if std::mem::discriminant(&l.kind) != std::mem::discriminant(&k) {
                        return false;
                    }
                    l.kind = k;
                    l.rerender();
                    true
                });
                if !ok {
                    self.toast(t("Die aktive Ebene ist von anderer Art.", "The active layer is of a different type."));
                }
            }
            Step::Add { name: n, kind } => {
                self.edit(&name, |d, _| {
                    let mut l = Layer::new(&n, kind);
                    l.rerender();
                    d.insert_above_active(l);
                    true
                });
            }
            Step::Paste => self.paste(None),
            Step::Paint(s) => self.replay(*s),
            Step::Move(x, y) => {
                self.edit(&name, |d, _| {
                    for i in d.selected_roots() {
                        if let Some(l) = d.layer_mut(i).filter(|l| !l.lock_position) {
                            l.translate(x, y);
                        }
                    }
                    true
                });
            }
            Step::Transform(h) => {
                self.edit(&name, |d, _| {
                    for i in d.selected_roots() {
                        if let Some(l) = d.layer_mut(i) {
                            transform::transform_layer(l, &h);
                        }
                    }
                    true
                });
            }
            Step::Tone { depth, how } => self.apply_tone(depth, how, None),
            Step::Duotone(inks) => self.apply_duotone(inks),
            Step::Indexed { src, count, how, amount } => self.to_indexed(src, count, how, amount),
            Step::Bitmap { dpi, how } => self.to_bitmap(dpi, how),
            Step::Trap(px) => self.trap(px),
            Step::Info(i) => {
                self.edit(&name, |d, _| {
                    d.info.overwrite(&i);
                    true
                });
            }
            Step::Fit { w, h, grow } => self.fit_image(w, h, grow),
            Step::If { cond, yes, no } => self.branch(cond, yes, no),
            Step::Spot { name, color, solidity } => self.apply_spot(None, name, color, solidity),
            Step::Profile { assign, name, intent } => match self.profile_named(&name) {
                Some(p) => {
                    if !self.d().is_some_and(|d| d.doc.color.profile() == p) {
                        self.use_profile(if assign { ProfileUse::Assign } else { ProfileUse::Convert }, p, intent);
                    }
                }
                None => self.toast(format!("{} {name}", t("Farbprofil nicht gefunden:", "Color profile not found:"))),
            },
        }
    }

    /// Schiebt die passende Aktion vor die übrigen Schritte.
    fn branch(&mut self, cond: Cond, yes: Option<String>, no: Option<String>) {
        let Some(holds) = self.d().map(|d| cond.holds(&d.doc, &d.comp)) else { return };
        let Some(name) = (if holds { yes } else { no }) else { return };
        let Some(steps) = self.actions.list.iter().find(|a| a.name == name).map(Action::steps) else {
            self.toast(format!("{} „{name}“.", t("Es gibt keine Aktion namens", "There is no action named")));
            return;
        };
        let Some(p) = &mut self.actions.play else { return };
        p.jumps += 1;
        if p.jumps > 100 {
            self.toast(t("Die Aktionen rufen sich endlos gegenseitig auf.", "The actions call each other endlessly."));
            return;
        }
        p.steps.splice(p.i..p.i, steps);
    }

    // ---- Stapelverarbeitung ----

    fn discard(&mut self, uid: u64) {
        if let Some(i) = self.docs.iter().position(|d| d.uid == uid) {
            self.drop_doc(i);
        }
    }
    pub fn start_batch(&mut self, setup: BatchSetup) {
        let Some(from) = &setup.from else { return };
        let mut steps = vec![];
        if setup.play {
            let Some(a) = self.actions.list.get(setup.action) else { return };
            steps = a.steps();
        }
        if let Some([w, h]) = setup.fit {
            steps.push(Step::Fit { w, h, grow: false });
        }
        if !setup.copyright.trim().is_empty() {
            steps.push(Step::Info(Box::new(FileInfo { copyright: setup.copyright.trim().into(), ..Default::default() })));
        }
        let files = images(from);
        self.actions.batch = Some(Batch { setup, steps, files, i: 0, stage: Stage::Next, good: 0, failed: vec![], stop: false });
        self.dialog = Some(Dialog::BatchRun);
        self.ctx.request_repaint();
    }
    pub fn stop_batch(&mut self) {
        if let Some(b) = &mut self.actions.batch {
            b.stop = true;
        }
    }
    fn batch_tick(&mut self) {
        let Some(b) = &mut self.actions.batch else { return };
        match b.stage {
            Stage::Next => {
                let Some(f) = b.files.get(b.i).filter(|_| !b.stop).cloned() else {
                    self.end_batch();
                    return;
                };
                b.stage = Stage::Loading;
                self.spawn(t("Öffne", "Opening"), move || {
                    let r = io::open(&f);
                    Box::new(move |a: &mut App| match r {
                        Ok(o) => {
                            let n = f.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                            a.add_doc(o.doc, n, None, t("Öffnen", "Open"));
                            let uid = a.d().map_or(0, |d| d.uid);
                            if let Some(b) = &mut a.actions.batch {
                                b.stage = Stage::Play(uid);
                            }
                        }
                        Err(e) => {
                            if let Some(b) = &mut a.actions.batch {
                                b.fail(&msg(e.message(de())));
                            }
                        }
                    })
                });
            }
            Stage::Play(uid) => {
                b.stage = Stage::Playing(uid);
                let steps = b.steps.clone();
                self.start_play(String::new(), steps, uid);
            }
            Stage::Playing(uid) => {
                b.stage = Stage::Saving;
                let stem = b.files[b.i].file_stem().map_or_else(String::new, |s| s.to_string_lossy().into_owned());
                let (formats, quality, srgb) = (b.setup.formats.clone(), b.setup.quality as u8, b.setup.srgb);
                let to = b.setup.to.clone().unwrap_or_default();
                let Some((doc, comp)) = self.by_uid(uid).map(|d| (d.doc.clone(), d.comp.clone())) else { return };
                self.spawn(t("Speichere", "Saving"), move || {
                    let r = formats.iter().try_for_each(|format| {
                        let data = match *format {
                            BatchFormat::Psd => psd::encode(&doc, &comp, false).map(|r| r.0),
                            BatchFormat::Project => project::encode(&doc),
                            BatchFormat::Flat(f) => {
                                let (p, color) = comp.output(&doc);
                                flat::encode(&p, &color, &flat::ExportOptions { format: f, quality, dpi: doc.dpi, srgb, info: doc.info.clone(), ..Default::default() })
                            }
                        }?;
                        let dir = if formats.len() > 1 { to.join(format.ext().to_uppercase()) } else { to.clone() };
                        std::fs::create_dir_all(&dir)?;
                        write_atomic(&free_name(&dir, &stem, format.ext()), &data)
                    });
                    Box::new(move |a: &mut App| {
                        a.discard(uid);
                        if let Some(b) = &mut a.actions.batch {
                            match r {
                                Ok(()) => {
                                    b.good += 1;
                                    (b.i, b.stage) = (b.i + 1, Stage::Next);
                                }
                                Err(e) => b.fail(&msg(e.message(de()))),
                            }
                        }
                    })
                });
            }
            // Hierher kommt es nur, wenn eine Berechnung abgebrochen ist.
            Stage::Loading | Stage::Saving => b.fail(t("Die Berechnung ist fehlgeschlagen.", "The calculation failed.")),
        }
    }
    fn end_batch(&mut self) {
        let Some(b) = self.actions.batch.take() else { return };
        if matches!(self.dialog, Some(Dialog::BatchRun)) {
            self.dialog = None;
        }
        let head = format!("{} {} {} {}.", b.good, t("von", "of"), b.files.len(), t("Bildern gespeichert", "images saved"));
        if b.failed.is_empty() {
            self.toast(head);
        } else {
            let more = b.failed.len().saturating_sub(4);
            let mut s = format!("{head}\n{}", b.failed.iter().take(4).cloned().collect::<Vec<_>>().join("\n"));
            if more > 0 {
                s += &format!("\n{} {more}", t("und weitere:", "and more:"));
            }
            self.error(s);
        }
    }
    /// Fortschritt; `false`, sobald nichts mehr läuft.
    pub fn batch_ui(&mut self, ui: &mut Ui) -> bool {
        let Some(b) = &mut self.actions.batch else { return false };
        let n = b.files.len();
        ui.add(ProgressBar::new(b.i as f32 / n.max(1) as f32).desired_height(8.0));
        let f = b.files.get(b.i).and_then(|f| f.file_name()).map_or_else(String::new, |f| f.to_string_lossy().into_owned());
        hint(ui, &format!("{} {} {n}   {f}", (b.i + 1).min(n), t("von", "of")));
        if !b.failed.is_empty() {
            ui.label(RichText::new(format!("{} {}", b.failed.len(), t("fehlgeschlagen", "failed"))).size(11.5).color(tk().danger));
        }
        ui.add_space(8.0);
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            if ui.add_enabled(!b.stop, Button::new(t("Nach diesem Bild anhalten", "Stop After This Image"))).clicked() {
                b.stop = true;
            }
        });
        true
    }
    /// Einstellungen der Stapelverarbeitung. Liefert, ob sie vollständig sind.
    pub fn batch_setup_ui(&mut self, ui: &mut Ui, s: &mut BatchSetup) -> bool {
        let row = |ui: &mut Ui, n: &str, f: &mut dyn FnMut(&mut Ui)| {
            ui.horizontal(|ui| {
                let (r, x) = ui.allocate_exact_size(vec2(90.0, 24.0), Sense::hover());
                x.widget_info(|| WidgetInfo::labeled(Role::Label, true, n));
                ui.painter().text(r.left_center(), Align2::LEFT_CENTER, n, FontId::proportional(12.5), tk().muted);
                f(ui);
            });
        };
        let names: Vec<(usize, &str)> = self.actions.list.iter().enumerate().map(|(i, a)| (i, a.name.as_str())).collect();
        row(ui, t("Aktion", "Action"), &mut |ui| _ = choice(ui, "batch-action", &mut s.action, &names, 240.0));
        for (n, title, dir) in [(t("Quelle", "Source"), t("Ordner mit Bildern", "Folder with Images"), &mut s.from), (t("Ziel", "Destination"), t("Zielordner", "Destination Folder"), &mut s.to)] {
            row(ui, n, &mut |ui| {
                let label = dir.as_ref().map_or_else(|| t("Ordner wählen …", "Choose Folder…").into(), |d| d.file_name().map_or_else(|| d.display().to_string(), |n| n.to_string_lossy().into_owned()));
                let b = ui.add_sized(vec2(248.0, 24.0), Button::new(label).truncate());
                let b = match dir {
                    Some(d) => b.on_hover_text(d.display().to_string()),
                    None => b,
                };
                if b.clicked() {
                    if let Some(d) = rfd::FileDialog::new().set_title(title).pick_folder() {
                        *dir = Some(d);
                    }
                }
            });
        }
        let mut formats: Vec<(BatchFormat, &str)> = flat::Format::here().filter(|f| *f != flat::Format::Ico).map(|f| (BatchFormat::Flat(f), f.name())).collect();
        formats.extend([(BatchFormat::Psd, "PSD"), (BatchFormat::Project, "PixelFlop")]);
        let mut format = s.formats.first().copied().unwrap_or(BatchFormat::Flat(flat::Format::Jpeg));
        row(ui, "Format", &mut |ui| _ = choice(ui, "batch-format", &mut format, &formats, 160.0));
        s.formats = vec![format];
        if matches!(format, BatchFormat::Flat(flat::Format::Jpeg | flat::Format::Heic)) {
            slider(ui, t("Qualität", "Quality"), &mut s.quality, 1.0..=100.0, "");
        }
        let n = s.from.as_ref().map(|d| images(d).len());
        hint(
            ui,
            &match n {
                Some(n) => format!("{n} {}", t("Bilder. Vorhandene Dateien werden nicht überschrieben.", "images. Existing files are not overwritten.")),
                None => t("Wendet die Aktion auf alle Bilder eines Ordners an. Die Originale bleiben unverändert.", "Applies the action to all images in a folder. The originals stay unchanged.").into(),
            },
        );
        n.is_some_and(|n| n > 0) && s.to.is_some() && s.action < self.actions.list.len()
    }

    // ---- Paneel ----

    pub fn actions_panel(&mut self, ui: &mut Ui) {
        let k = tk();
        let rec = self.actions.recording;
        let busy = self.actions.playing();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            // Rot heißt Aufnahme, wie überall.
            let (r, s) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
            let tip = if rec.is_some() { t("Aufnahme beenden", "Stop Recording") } else { t("In die gewählte Aktion aufzeichnen", "Record into Selected Action") };
            s.widget_info(|| WidgetInfo::selected(Role::Button, true, rec.is_some(), tip));
            if s.hovered() {
                ui.painter().rect_filled(r, k.rad(0.6), k.panel3);
            }
            if rec.is_some() {
                ui.painter().rect_filled(Rect::from_center_size(r.center(), Vec2::splat(10.0)), 1.5, k.danger);
            } else {
                ui.painter().circle_filled(r.center(), 5.5, k.danger);
            }
            if s.on_hover_text(tip).clicked() && !busy {
                self.record();
            }
            ui.add_enabled_ui(rec.is_none() && !busy, |ui| {
                if icon_button(ui, Icon::Right, 24.0, false, t("Gewählte Aktion abspielen", "Play Selected Action")).clicked() {
                    self.play(self.actions.sel);
                }
                vline(ui);
                if icon_button(ui, Icon::Plus, 24.0, false, t("Neue Aktion", "New Action")).clicked() {
                    self.new_action();
                }
                if icon_button(ui, Icon::Folder, 24.0, false, t("Aktion auf einen Ordner anwenden", "Apply Action to a Folder")).clicked() {
                    self.run(Cmd::Batch);
                }
                if icon_button(ui, Icon::CadSplit, 24.0, false, t("Bedingten Schritt einfügen", "Insert Conditional Step")).clicked() {
                    self.run(Cmd::X(crate::more::Extra::Condition));
                }
                if icon_button(ui, Icon::Open, 24.0, false, t("Aktionen laden", "Load Actions")).clicked() {
                    self.load_actions();
                }
                if icon_button(ui, Icon::Save, 24.0, false, t("Gewählte Aktion als Datei sichern", "Save Selected Action to a File")).clicked() {
                    self.save_action();
                }
                if icon_button(ui, Icon::Trash, 24.0, false, t("Gewählte Aktion löschen", "Delete Selected Action")).clicked() && self.actions.sel < self.actions.list.len() {
                    let a = self.actions.list.remove(self.actions.sel);
                    self.actions.sel = self.actions.sel.min(self.actions.list.len().saturating_sub(1));
                    self.actions.save();
                    self.toast(format!("{} „{}“", t("Aktion gelöscht:", "Action deleted:"), a.name));
                }
            });
        });
        ui.add_space(4.0);
        ui.spacing_mut().item_spacing.y = 1.0;
        let (mut pick, mut play, mut dirty, mut del) = (None, None, false, None);
        let sel = self.actions.sel;
        for (i, a) in self.actions.list.iter_mut().enumerate() {
            let on = i == sel;
            let (r, s) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0 * k.density), Sense::click());
            s.widget_info(|| WidgetInfo::selected(Role::Button, true, on, &a.name));
            if on || s.hovered() {
                ui.painter().rect_filled(r, k.rad(0.6), if on { k.soft } else { k.panel3 });
            }
            icons::paint(ui.painter(), Rect::from_center_size(r.left_center() + vec2(11.0, 0.0), Vec2::splat(13.0)), if on { Icon::Down } else { Icon::Right }, k.muted);
            let rename = Id::unique("action-rename");
            let editing = ui.data(|d| d.get_temp::<usize>(rename)) == Some(i);
            let body = Rect::from_min_max(r.min + vec2(22.0, 2.0), r.max - vec2(4.0, 2.0));
            if editing {
                let e = ui.put(body, TextEdit::singleline(&mut a.name).margin(Margin::symmetric(5, 2)));
                if ui.data(|d| d.get_temp::<bool>(rename.with("new"))).is_none() {
                    e.request_focus();
                    ui.data_mut(|d| d.insert_temp(rename.with("new"), true));
                } else if !e.has_focus() {
                    ui.data_mut(|d| {
                        d.remove::<usize>(rename);
                        d.remove::<bool>(rename.with("new"));
                    });
                    dirty = true;
                }
            } else {
                let p = ui.painter().with_clip_rect(body.intersect(ui.clip_rect()));
                p.text(body.left_center(), Align2::LEFT_CENTER, &a.name, if on { semibold(12.5) } else { FontId::proportional(12.5) }, if rec == Some(i) { k.danger } else { k.text });
            }
            if s.double_clicked() {
                ui.data_mut(|d| d.insert_temp(rename, i));
            } else if s.clicked() {
                pick = Some(i);
            }
            s.context_menu(|ui| {
                if ui.button(t("Abspielen", "Play")).clicked() {
                    play = Some(i);
                    ui.close();
                }
                if ui.button(t("Umbenennen", "Rename")).clicked() {
                    ui.data_mut(|d| d.insert_temp(rename, i));
                    ui.close();
                }
            });
            if !on {
                continue;
            }
            let live: Vec<String> = if rec == Some(i) { TAPE.with_borrow(|t| t.iter().flatten().map(Step::name).collect()) } else { vec![] };
            for (j, it) in a.items.iter_mut().enumerate() {
                ui.push_id(j, |ui| {
                    let (r, s) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0 * k.density), Sense::hover());
                    dirty |= ui.put(Rect::from_min_size(r.min + vec2(20.0, 0.0), vec2(20.0, r.height())), Checkbox::without_text(&mut it.on)).changed();
                    let n = it.step.name();
                    let p = ui.painter().with_clip_rect(r.with_max_x(r.max.x - 24.0).intersect(ui.clip_rect()));
                    p.text(r.left_center() + vec2(44.0, 0.0), Align2::LEFT_CENTER, &n, FontId::proportional(11.5), if it.on { k.text } else { k.muted });
                    let br = Rect::from_center_size(r.right_center() - vec2(12.0, 0.0), Vec2::splat(18.0));
                    let b = ui.interact(br, s.id.with("del"), Sense::click()).on_hover_text(t("Schritt entfernen", "Remove step"));
                    if s.hovered() || b.hovered() {
                        paint_icon_button(ui, br, &b, Icon::Close, false);
                    }
                    if b.clicked() {
                        del = Some(j);
                    }
                    s.on_hover_text(n);
                });
            }
            for n in live {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0 * k.density), Sense::hover());
                ui.painter().circle_filled(r.left_center() + vec2(30.0, 0.0), 3.0, k.danger);
                ui.painter().with_clip_rect(r.intersect(ui.clip_rect())).text(r.left_center() + vec2(44.0, 0.0), Align2::LEFT_CENTER, n, FontId::proportional(11.5), k.text);
            }
            if a.items.is_empty() && rec != Some(i) {
                hint(ui, t("Noch leer. Mit dem roten Punkt aufzeichnen.", "Still empty. Record with the red dot."));
            }
        }
        if rec.is_some() {
            ui.add_space(4.0);
            hint(ui, t("Aufnahme läuft. Pinselstriche werden nicht aufgezeichnet.", "Recording. Brush strokes are not recorded."));
        }
        if let (Some(j), Some(a)) = (del, self.actions.list.get_mut(sel)) {
            a.items.remove(j);
            dirty = true;
        }
        if dirty {
            self.actions.save();
        }
        if let (Some(i), None) = (pick, rec) {
            self.actions.sel = i;
        }
        if let Some(i) = play {
            self.play(i);
        }
    }

    fn save_action(&mut self) {
        let Some(a) = self.actions.list.get(self.actions.sel).cloned() else { return };
        let f = rfd::FileDialog::new().set_title(t("Aktion sichern", "Save Action")).add_filter(t("PixelFlop-Aktionen", "PixelFlop Actions"), &["pfactions"]).set_file_name(format!("{}.pfactions", a.name));
        let Some(p) = f.save_file().map(|p| with_ext(p, "pfactions")) else { return };
        match serde_json::to_vec_pretty(&[a]).map_err(|_| ()).and_then(|b| write_atomic(&p, &b).map_err(|_| ())) {
            Ok(()) => self.toast(t("Aktion gesichert.", "Action saved.")),
            Err(()) => self.error(t("Speichern fehlgeschlagen.", "Saving failed.")),
        }
    }
    fn load_actions(&mut self) {
        let f = rfd::FileDialog::new().set_title(t("Aktionen laden", "Load Actions")).add_filter(t("PixelFlop-Aktionen", "PixelFlop Actions"), &["pfactions"]);
        for p in f.pick_files().into_iter().flatten() {
            match std::fs::read(p).ok().and_then(|b| serde_json::from_slice::<Vec<Action>>(&b).ok()) {
                Some(v) => {
                    self.actions.list.extend(v);
                    self.actions.sel = self.actions.list.len() - 1;
                    self.actions.save();
                }
                None => self.error(t("Das ist keine lesbare Aktionsdatei.", "This is not a readable actions file.")),
            }
        }
    }
}
impl Batch {
    fn fail(&mut self, why: &str) {
        let f = self.files.get(self.i).and_then(|f| f.file_name()).map_or_else(String::new, |f| f.to_string_lossy().into_owned());
        self.failed.push(format!("{f}: {why}"));
        (self.i, self.stage) = (self.i + 1, Stage::Next);
    }
}

/// Startwerte für den Dialog, der zuletzt gewählte Ordner bleibt je Sitzung erhalten.
pub fn batch_dialog(a: &App) -> Dialog {
    let last = a.ctx.data(|d| d.get_temp::<BatchSetup>(Id::unique("last-batch")));
    let mut s = last.unwrap_or_default();
    s.action = a.actions.sel;
    Dialog::Batch(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn presets_survive_a_file() {
        let v = presets();
        let b = serde_json::to_vec(&v).unwrap();
        assert_eq!(serde_json::from_slice::<Vec<Action>>(&b).unwrap(), v);
    }
    #[test]
    fn every_recordable_command_can_be_found_again() {
        for c in Cmd::all().into_iter().filter(|c| c.records()) {
            assert_eq!(Cmd::from_key(&c.key()), Some(c));
        }
        assert_eq!(Cmd::from_key("AdjLayer(7)"), Some(Cmd::AdjLayer(7)));
        assert_eq!(Cmd::from_key("Quit"), None);
    }
}
