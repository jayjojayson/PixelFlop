//! Alle Dialoge. Filter und Korrekturen rechnen ihre Vorschau im Hintergrund.

use crate::actions::{BatchSetup, Step, note, silent};
use crate::app::App;
use crate::cad::cmd::CadCmd;
use crate::commands::{Cmd, Modify};
use crate::doc::Grey;
use crate::files::Backup;
use crate::icons::{self, Icon};
use crate::lang::{Lang, de, lang, loc, msg, t};
use crate::modes::{DuoEdit, ToneEdit};
use crate::more::Ask;
use crate::optbar::stroke_positions;
use crate::panels::adjust::{Hist, adjust_ui};
use crate::panels::props::{fill_ui, filter_params};
use crate::theme::{Theme, Tokens, semibold, tk};
use crate::tools::Tool;
use crate::update::VERSION;
use crate::widgets::*;
use eframe::egui::*;
use pixelflop_core::adjust::{self, Adjustment};
use pixelflop_core::buffer::{IRect, Mask, PixelBuf};
use pixelflop_core::color::{ColorSetup, Intent, Mode};
use pixelflop_core::document::{Bevel, Document, Glow, LayerId, LayerStyle, Overlay, Satin, Shadow, StrokeFx, StrokePos, size_ok};
use pixelflop_core::io::flat::{self, ExportOptions, Format};
use pixelflop_core::meta::FileInfo;
use pixelflop_core::selection;
use pixelflop_core::transform::{Resample, resample};
use pixelflop_core::{filters, style};
use std::path::PathBuf;
use std::sync::Arc;

/// Was nach der Frage nach ungesicherten Änderungen passiert.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum After {
    One,
    All,
    Quit,
    Update,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Op {
    Filter { id: String, v: Vec<f32> },
    Adjust(Adjustment),
    /// Tiefen, Lichter, Radius.
    ShadowsHighlights([f32; 3]),
    /// Foto entwickeln, bei Kameradateien aus den Rohdaten.
    Develop { v: Vec<f32>, #[serde(skip)] areas: Vec<pixelflop_core::area::Area>, #[serde(skip)] raw: Shared },
    Gallery(Vec<crate::photo::Stage>),
    Carve(crate::photo::Carve),
    Calc(crate::photo::CalcSet),
}
use crate::photo::Shared;
impl Op {
    pub fn name(&self) -> String {
        match self {
            Op::Filter { id, .. } => filters::find(id).map_or(id.as_str(), |f| t(f.de, f.en)).into(),
            Op::Adjust(a) => loc(a.name(de())).into(),
            Op::ShadowsHighlights(_) => t("Tiefen/Lichter", "Shadows/Highlights").into(),
            Op::Develop { .. } => t("Foto entwickeln", "Develop Photo").into(),
            Op::Gallery(_) => t("Filtergalerie", "Filter Gallery").into(),
            Op::Carve(_) => t("Inhaltsbasiert skalieren", "Content-Aware Scale").into(),
            Op::Calc(_) => t("Bildberechnungen", "Apply Image").into(),
        }
    }
    /// Rechnet auf der aktiven Ebene oder ihrer Maske.
    fn run(&self, mut d: Document, fg: [u8; 4], bg: [u8; 4], mask: Option<Grey>) -> Option<Document> {
        if let Some(g) = mask {
            let (m, ..) = g.get(&d)?;

            let p = m.to_pixels();
            let o = match self {
                Op::Filter { id, v } => filters::apply(id, &p, v, fg, bg),
                Op::Adjust(a) => adjust::apply_to_pixels(&p, a),
                Op::ShadowsHighlights([s, h, r]) => adjust::shadows_highlights(&p, *s, *h, *r),
                Op::Develop { v, .. } => filters::apply("develop", &p, v, fg, bg),
                Op::Gallery(s) => s.iter().filter(|s| s.on).fold(p, |p, s| filters::apply(&s.id, &p, &s.v, fg, bg)),
                Op::Carve(_) | Op::Calc(_) => return None,
            };
            return g.set(&mut d, Mask::from_luma(&o)).then_some(d);
        }
        let ok = match self {
            Op::Filter { id, v } => d.filter_active(id, v, fg, bg),
            Op::Adjust(a) => d.adjust_active(a),
            Op::ShadowsHighlights([s, h, r]) => d.map_active(|p| adjust::shadows_highlights(p, *s, *h, *r)),
            Op::Develop { v, areas, raw } => crate::photo::develop(&mut d, v, areas, raw, fg, bg),
            Op::Gallery(s) => s.iter().filter(|s| s.on).fold(false, |ok, s| d.filter_active(&s.id, &s.v, fg, bg) | ok),
            Op::Carve(c) => c.run(&mut d),
            Op::Calc(c) => c.run(&mut d),
        };
        ok.then_some(d)
    }
}
/// Läuft gerade eine Berechnung, und ist ihr Ergebnis schon wieder überholt?
#[derive(Default)]
pub struct Job {
    pub running: bool,
    pub stale: bool,
}

pub struct LiveOp {
    pub op: Op,
    uid: u64,
    step: u64,
    show: bool,
    job: Job,
    target: Option<Grey>,
    hist: Box<Hist>,
}
impl LiveOp {
    /// Die Werte haben sich von außen geändert, die Vorschau rechnet neu.
    pub fn touch(&mut self) {
        self.job.stale = true;
    }
    pub fn busy(&self) -> bool {
        self.job.running || self.job.stale
    }
    pub fn new(op: Op, a: &App) -> Self {
        let d = a.d();
        // Diese beiden brauchen die Ebene selbst, auch wenn gerade ihre Maske gewählt ist.
        let target = d.and_then(|d| d.grey()).filter(|_| !matches!(&op, Op::Carve(_) | Op::Calc(_)) && !matches!(&op, Op::Develop { raw, .. } if raw.0.is_some()));
        let hist = d.and_then(|d| d.doc.active_layer().map(|l| adjust::histogram(&l.pixels, d.doc.selection.as_ref().map(|s| s.crop(l.rect(), 0)).as_ref())));
        Self { op, uid: d.map_or(0, |d| d.uid), step: d.map_or(0, |d| d.hist.current().id), show: true, job: Job { running: false, stale: true }, target, hist: Box::new(hist.unwrap_or([[0; 256]; 4])) }
    }
}

pub struct StyleEdit {
    id: LayerId,
    style: Box<LayerStyle>,
    tab: usize,
    show: bool,
    fresh: bool,
}

/// Auswahl nach Farbe oder Kantenverfeinerung.
pub struct MaskEdit {
    img: Arc<PixelBuf>,
    base: Option<Arc<Mask>>,
    pub color: [u8; 4],
    fuzz: f32,
    invert: bool,
    radius: f32,
    smooth: f32,
    feather: f32,
    contrast: f32,
    shift: f32,
    out: usize,
    show: usize,
    job: Job,
    result: Option<Arc<Mask>>,
    quick_before: bool,
}
impl MaskEdit {
    fn new(a: &App, base: Option<Arc<Mask>>) -> Option<Self> {
        let d = a.d()?;
        Some(Self {
            img: Arc::new(d.comp.view(&d.doc, d.doc.rect(), &Default::default())),
            base,
            color: a.fg,
            fuzz: 40.0,
            invert: false,
            radius: 6.0,
            smooth: 0.0,
            feather: 0.0,
            contrast: 0.0,
            shift: 0.0,
            out: 0,
            show: 0,
            job: Job { running: false, stale: true },
            result: None,
            quick_before: d.quick,
        })
    }
    fn job(&self) -> impl FnOnce() -> Mask + Send + 'static {
        let (img, base, color, fuzz, invert) = (self.img.clone(), self.base.clone(), self.color, self.fuzz, self.invert);
        let (radius, smooth, feather, contrast, shift) = (self.radius, self.smooth, self.feather, self.contrast, self.shift);
        move || {
            let Some(b) = base else {
                let mut m = selection::color_range(&img, color, fuzz);
                if invert {
                    m.invert();
                }
                return m;
            };
            let mut m = if radius > 0.0 { selection::refine_edge(&b, &img, radius) } else { (*b).clone() };
            if smooth > 0.0 {
                m = selection::smooth(&m, smooth);
            }
            if feather > 0.0 {
                m = m.blur(feather);
            }
            if contrast > 0.0 || shift != 0.0 {
                let k = 1.0 / (1.0 - contrast / 101.0);
                m.data.iter_mut().for_each(|v| *v = ((*v as f32 - 127.5) * k + 127.5 + shift * 1.27).clamp(0.0, 255.0) as u8);
            }
            m
        }
    }
}

pub struct ExportState {
    format: Format,
    quality: f32,
    transparency: bool,
    matte: [u8; 4],
    scale: f32,
    job: Job,
    size: Option<usize>,
    flat: Arc<PixelBuf>,
    color: ColorSetup,
    dpi: f32,
    depth: u8,
    srgb: bool,
    embed: bool,
    info: FileInfo,
    /// Titel und Urheber, Aufnahmedaten mitschreiben
    keep: [bool; 2],
}
impl ExportState {
    fn options(&self) -> ExportOptions {
        ExportOptions { format: self.format, quality: self.quality as u8, transparency: self.transparency, matte: self.matte, dpi: self.dpi, depth: self.depth, srgb: self.srgb, embed: self.embed, info: self.told() }
    }
    fn told(&self) -> FileInfo {
        let i = if self.keep[0] { self.info.clone() } else { FileInfo::default() };
        FileInfo { shot: self.info.shot.clone().filter(|_| self.keep[1]), ..i }
    }
    fn dims(&self) -> (u32, u32) {
        let k = self.scale / 100.0;
        (((self.flat.w as f32 * k).round() as u32).max(1), ((self.flat.h as f32 * k).round() as u32).max(1))
    }
    fn encode(&self) -> impl FnOnce() -> pixelflop_core::io::Result<Vec<u8>> + Send + 'static {
        let (o, f, color, (w, h)) = (self.options(), self.flat.clone(), self.color.clone(), self.dims());
        move || {
            if !size_ok(w, h) {
                return Err(pixelflop_core::io::Error::TooLarge);
            }
            let r;
            let p = if (w, h) == (f.w, f.h) {
                &*f
            } else {
                r = resample(&f, w, h, Resample::Lanczos);
                &r
            };
            flat::encode(p, &color, &o)
        }
    }
}

pub struct SizeEdit {
    pub w: f32,
    pub h: f32,
    pub old: [f32; 2],
    pub lock: bool,
    pub dpi: f32,
    pub how: Resample,
    pub unit: usize,
    pub anchor: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ProfileUse {
    Assign,
    Convert,
    Proof,
}

pub enum Dialog {
    New { name: String, w: f32, h: f32, unit: usize, dpi: f32, bg: usize, color: [u8; 4], mode: Mode, depth: u8, profile: usize },
    /// Farbprofil zuweisen, umwandeln oder für den Proof wählen.
    Profile { what: ProfileUse, sel: usize, intent: Intent },
    Export(Box<ExportState>),
    Fill { what: usize, color: [u8; 4], opacity: f32 },
    Stroke { width: f32, color: [u8; 4], pos: usize },
    Prefs,
    ImageSize(SizeEdit),
    CanvasSize(SizeEdit),
    Rotate { deg: f32 },
    Style(StyleEdit),
    Modify { kind: Modify, px: f32 },
    ColorRange(Box<MaskEdit>),
    Refine(Box<MaskEdit>),
    Guide { horizontal: bool, pos: f32 },
    Palette { q: String, sel: usize },
    Shortcuts,
    Customize,
    About,
    Live(Box<LiveOp>),
    Batch(BatchSetup),
    Print(Box<crate::print::PrintSetup>),
    BatchRun,
    Unsaved { uid: u64, after: After },
    Recovery { files: Vec<Backup>, dirs: Vec<PathBuf> },
    Update,
    /// 32 Bit verlassen: helle Stellen anpassen.
    Tone(Box<ToneEdit>),
    Duotone(Box<DuoEdit>),
    Spot { index: Option<usize>, name: String, color: [u8; 3], solidity: f32 },
    Ask(Ask),
}

/// Millimeter, Zentimeter und Zoll in Pixel.
const UNITS: [&str; 4] = ["px", "mm", "cm", "in"];
fn per_unit(u: usize, dpi: f32) -> f32 {
    match u {
        1 => dpi / 25.4,
        2 => dpi / 2.54,
        3 => dpi,
        _ => 1.0,
    }
}

impl Dialog {
    pub fn new_doc(a: &App) -> Dialog {
        // Liegt ein Bild in der eigenen Zwischenablage, passt dessen Größe am besten.
        let (w, h) = a.clip.as_ref().map_or((1920.0, 1080.0), |c| (c.buf.w as f32, c.buf.h as f32));
        Dialog::New { name: format!("{} {}", t("Unbenannt", "Untitled"), a.docs.len() + 1), w, h, unit: 0, dpi: 72.0, bg: 0, color: a.bg, mode: Mode::Rgb, depth: 8, profile: usize::MAX }
    }
    pub fn export(a: &App) -> Dialog {
        let (flat, color, dpi) = a.d().map_or((PixelBuf::new(1, 1), ColorSetup::default(), 72.0), |d| {
            let (p, c) = d.comp.output(&d.doc);
            (p, c, d.doc.dpi)
        });
        // Bildschirmbilder am besten in sRGB, Druckbilder in ihren eigenen Farben.
        let srgb = !color.is_cmyk();
        let last = a.ctx.data(|d| d.get_temp::<(Format, f32)>(Id::unique("last-export"))).unwrap_or((Format::Png, 90.0));
        Dialog::Export(Box::new(ExportState { format: last.0, quality: last.1, transparency: true, matte: [255; 4], scale: 100.0, job: Job { running: false, stale: true }, size: None, flat: Arc::new(flat), color, dpi, depth: 32, srgb, embed: true, info: a.d().map(|d| d.doc.info.clone()).unwrap_or_default(), keep: [true; 2] }))
    }
    fn size(a: &App, anchor: usize) -> Option<SizeEdit> {
        let d = &a.d()?.doc;
        let (w, h) = (d.width as f32, d.height as f32);
        Some(SizeEdit { w, h, old: [w, h], lock: anchor == 9, dpi: d.dpi, how: Resample::Bicubic, unit: 0, anchor })
    }
    pub fn image_size(a: &App) -> Option<Dialog> {
        Self::size(a, 9).map(Dialog::ImageSize)
    }
    pub fn canvas_size(a: &App) -> Option<Dialog> {
        Self::size(a, 4).map(Dialog::CanvasSize)
    }
    pub fn style(a: &App) -> Option<Dialog> {
        let l = a.d()?.doc.active_layer()?;
        let style = l.style.clone().unwrap_or_default();
        let on = [style.drop_shadow.on, style.inner_shadow.on, style.outer_glow.on, style.inner_glow.on, style.bevel.on, style.satin.on, style.color.on, style.gradient.on, style.pattern.on, style.stroke.on];
        Some(Dialog::Style(StyleEdit { id: l.id, tab: on.iter().position(|o| *o).unwrap_or(0), style, show: true, fresh: false }))
    }
    pub fn color_range(a: &App) -> Option<Dialog> {
        MaskEdit::new(a, None).map(|m| Dialog::ColorRange(Box::new(m)))
    }
    pub fn refine(a: &App) -> Option<Dialog> {
        let s = a.d()?.doc.selection.clone()?;
        MaskEdit::new(a, Some(s)).map(|m| Dialog::Refine(Box::new(m)))
    }
    fn title(&self) -> String {
        match self {
            Dialog::New { .. } => t("Neues Bild", "New Image").into(),
            Dialog::Export(_) => t("Exportieren", "Export").into(),
            Dialog::Print(_) => t("Drucken", "Print").into(),
            Dialog::Profile { what, .. } => match what {
                ProfileUse::Assign => t("Profil zuweisen", "Assign Profile"),
                ProfileUse::Convert => t("In Profil umwandeln", "Convert to Profile"),
                ProfileUse::Proof => t("Farbproof einrichten", "Proof Setup"),
            }
            .into(),
            Dialog::Fill { .. } => t("Fläche füllen", "Fill").into(),
            Dialog::Stroke { .. } => t("Kontur füllen", "Stroke").into(),
            Dialog::Prefs => t("Einstellungen", "Preferences").into(),
            Dialog::ImageSize(_) => t("Bildgröße", "Image Size").into(),
            Dialog::CanvasSize(_) => t("Arbeitsfläche", "Canvas Size").into(),
            Dialog::Rotate { .. } => t("Bild drehen", "Rotate Image").into(),
            Dialog::Style(_) => t("Ebenenstil", "Layer Style").into(),
            Dialog::Modify { kind, .. } => Cmd::SelMod(*kind).name().trim_end_matches(['…', ' ']).into(),
            Dialog::ColorRange(_) => t("Farbbereich auswählen", "Color Range").into(),
            Dialog::Refine(_) => t("Kante verfeinern", "Refine Edge").into(),
            Dialog::Guide { .. } => t("Neue Hilfslinie", "New Guide").into(),
            Dialog::Shortcuts => t("Tastenkürzel", "Keyboard Shortcuts").into(),
            Dialog::Customize => t("Oberfläche anpassen", "Customize Interface").into(),
            Dialog::Live(l) => l.op.name(),
            Dialog::Batch(_) | Dialog::BatchRun => t("Stapelverarbeitung", "Batch").into(),
            Dialog::Unsaved { .. } => t("Änderungen sichern?", "Save changes?").into(),
            Dialog::Recovery { .. } => t("Arbeit wiederherstellen", "Recover Work").into(),
            Dialog::Tone(_) => t("HDR-Tonung", "HDR Toning").into(),
            Dialog::Duotone(_) => t("Duplex", "Duotone").into(),
            Dialog::Spot { index: None, .. } => t("Neuer Volltonfarbkanal", "New Spot Channel").into(),
            Dialog::Spot { .. } => t("Volltonfarbkanal", "Spot Channel").into(),
            Dialog::Ask(a) => a.title().into(),
            Dialog::Palette { .. } | Dialog::About | Dialog::Update => String::new(),
        }
    }
    /// Diese Dialoge zeigen ihre Wirkung im Bild und lassen es deshalb sichtbar.
    fn floating(&self) -> bool {
        matches!(self, Dialog::Ask(Ask::Plus(p)) if p.floats()) || matches!(self, Dialog::Style(_) | Dialog::ColorRange(_) | Dialog::Refine(_) | Dialog::Live(_) | Dialog::Tone(_) | Dialog::Duotone(_))
    }
    fn width(&self) -> f32 {
        match self {
            Dialog::New { .. } | Dialog::Shortcuts | Dialog::Customize => 560.0,
            Dialog::Print(_) => 590.0,
            Dialog::Style(_) => 500.0,
            Dialog::Live(l) if matches!(l.op, Op::Develop { .. } | Op::Gallery(_)) => 520.0,
            Dialog::Palette { .. } | Dialog::Update => 480.0,
            Dialog::Prefs => 602.0,
            Dialog::Ask(a) => a.width(),
            Dialog::Export(_) | Dialog::Profile { .. } | Dialog::Batch(_) | Dialog::BatchRun | Dialog::Unsaved { .. } | Dialog::Recovery { .. } | Dialog::About => 400.0,
            _ => 320.0,
        }
    }
}

#[derive(PartialEq, Clone, Copy)]
pub enum End {
    Open,
    Ok,
    Cancel,
}
pub fn footer(ui: &mut Ui, ok: &str, enabled: bool) -> End {
    let mut e = End::Open;
    ui.add_space(12.0);
    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
        ui.add_enabled_ui(enabled, |ui| {
            if primary(ui, ok).clicked() {
                e = End::Ok;
            }
        });
        if second(ui, t("Abbrechen", "Cancel"), false).clicked() {
            e = End::Cancel;
        }
    });
    e
}
fn num(ui: &mut Ui, v: &mut f32, r: std::ops::RangeInclusive<f32>, unit: &str, dec: usize) -> Response {
    ui.add_sized(vec2(110.0, 24.0), DragValue::new(v).range(r).speed(1.0).max_decimals(dec).suffix(if unit.is_empty() { String::new() } else { format!(" {unit}") }).update_while_editing(false))
}
fn label(ui: &mut Ui, s: &str) {
    label_w(ui, s, 110.0);
}
/// Linksbündige Beschriftung fester Breite, damit die Felder untereinander stehen.
fn label_w(ui: &mut Ui, s: &str, w: f32) {
    let (r, x) = ui.allocate_exact_size(vec2(w, 24.0), Sense::hover());
    x.widget_info(|| WidgetInfo::labeled(Role::Label, true, s));
    ui.painter().text(r.left_center(), Align2::LEFT_CENTER, s, FontId::proportional(12.5), tk().muted);
}
/// Nebenknopf in der Fußzeile, gleich hoch wie der Hauptknopf.
fn second(ui: &mut Ui, s: &str, danger: bool) -> Response {
    let k = tk();
    let w = ui.painter().layout_no_wrap(s.into(), FontId::proportional(12.5), k.text).size().x;
    ui.add_sized(vec2((w + 26.0).max(84.0), 29.0 * k.density.max(0.9)), Button::new(RichText::new(s).size(12.5).color(if danger { k.danger } else { k.text })))
}
pub fn field(ui: &mut Ui, name: &str, f: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        label(ui, name);
        f(ui);
    });
}

impl App {
    pub fn dialogs(&mut self, ctx: &Context) {
        let Some(mut dlg) = self.dialog.take() else { return };
        self.poll(&mut dlg);
        let k = tk();
        let (title, width) = (dlg.title(), dlg.width());
        // Jede Dialogart merkt sich ihre eigene Größe.
        let kind = std::mem::discriminant(&dlg);
        let mut end = End::Open;
        // Eingabe- und Escapetaste, sofern nicht gerade ein Textfeld sie braucht.
        let popup = ctx.any_popup_open();
        let frame = Frame::popup(&ctx.style_of(ctx.theme())).inner_margin(Margin::same(18)).corner_radius(k.rad(1.5));
        let mut body = |app: &mut App, ui: &mut Ui| {
            ui.set_width(width);
            if !title.is_empty() {
                ui.label(RichText::new(&title).font(semibold(15.5)));
                ui.add_space(8.0);
            }
            ui.spacing_mut().item_spacing.y = 7.0;
            end = app.dialog_body(ui, &mut dlg);
        };
        if self.dialog_floats(&title, ctx) {
            let r = ctx.content_rect();
            let at = pos2((r.max.x - self.set.sidebar - width - 80.0).max(20.0), 110.0);
            Window::new("").id(Id::unique("live-dialog")).title_bar(false).resizable(false).default_pos(at).frame(frame).show(ctx, |ui| body(self, ui));
        } else {
            let m = Modal::new(Id::unique(("dialog", kind))).frame(frame).backdrop_color(Color32::from_black_alpha(if k.dark { 130 } else { 70 })).show(ctx, |ui| {
                let h = ctx.content_rect().height() - 90.0;
                ScrollArea::vertical().max_height(h).min_scrolled_height(h).show(ui, |ui| body(self, ui));
            });
            if m.should_close() && !matches!(dlg, Dialog::BatchRun | Dialog::Unsaved { .. } | Dialog::Recovery { .. }) {
                end = End::Cancel;
            }
        }
        if !popup && end == End::Open && self.dialog.is_none() {
            if ctx.input(|i| i.key_pressed(Key::Escape)) && !matches!(dlg, Dialog::Recovery { .. }) {
                end = End::Cancel;
            } else if ctx.input(|i| i.key_pressed(Key::Enter)) && !matches!(&dlg, Dialog::Ask(a) if a.typing()) && !matches!(dlg, Dialog::Shortcuts | Dialog::Customize | Dialog::About | Dialog::Prefs | Dialog::Update | Dialog::BatchRun | Dialog::Recovery { .. } | Dialog::Palette { .. }) {
                end = End::Ok;
            }
        }
        match end {
            End::Open => {
                // Der Dialog kann selbst einen anderen geöffnet haben.
                if self.dialog.is_none() {
                    self.dialog = Some(dlg);
                }
            }
            End::Cancel => self.dialog_cancel(dlg),
            End::Ok => self.dialog_ok(dlg),
        }
    }
    fn dialog_floats(&self, title: &str, _ctx: &Context) -> bool {
        self.floating && !title.is_empty()
    }

    /// Startet anstehende Berechnungen, höchstens eine gleichzeitig.
    fn poll(&mut self, dlg: &mut Dialog) {
        self.floating = dlg.floating();
        match dlg {
            Dialog::Live(l) if l.show && l.job.stale && !l.job.running => {
                let Some(d) = self.by_uid(l.uid) else { return };
                (l.job.running, l.job.stale) = (true, false);
                let (doc, op, target, uid, step) = (d.doc.clone(), l.op.clone(), l.target, l.uid, l.step);
                let (fg, bg) = (self.fg, self.bg);
                self.spawn(t("Vorschau", "Preview"), move || {
                    let r = op.run(doc, fg, bg, target);
                    Box::new(move |a: &mut App| {
                        let Some(Dialog::Live(l)) = &mut a.dialog else { return };
                        if (l.uid, l.step) != (uid, step) {
                            return;
                        }
                        l.job.running = false;
                        let show = l.show;
                        if let (Some(d), true) = (a.by_uid(uid), show) {
                            d.preview = r;
                            d.touch_all();
                        }
                    })
                });
            }
            Dialog::ColorRange(m) | Dialog::Refine(m) if m.job.stale && !m.job.running => {
                (m.job.running, m.job.stale) = (true, false);
                let f = m.job();
                self.spawn(t("Vorschau", "Preview"), move || {
                    let r = Arc::new(f());
                    Box::new(move |a: &mut App| {
                        let Some(Dialog::ColorRange(m) | Dialog::Refine(m)) = &mut a.dialog else { return };
                        m.job.running = false;
                        m.result = Some(r);
                        a.show_mask_preview();
                    })
                });
            }
            Dialog::Export(e) if e.job.stale && !e.job.running => {
                (e.job.running, e.job.stale) = (true, false);
                let f = e.encode();
                self.spawn(t("Berechne Dateigröße", "Calculating file size"), move || {
                    let n = f().ok().map(|b| b.len());
                    Box::new(move |a: &mut App| {
                        if let Some(Dialog::Export(e)) = &mut a.dialog {
                            e.job.running = false;
                            e.size = n;
                        }
                    })
                });
            }
            Dialog::Tone(e) => self.poll_tone(e),
            Dialog::Duotone(e) => self.poll_duotone(e),
            Dialog::Style(s) if !s.fresh => {
                s.fresh = true;
                let (id, st, show) = (s.id, s.style.clone(), s.show);
                if let Some(d) = self.dm() {
                    d.preview = show.then(|| {
                        let mut n = d.doc.clone();
                        if let Some(l) = n.layer_mut(id) {
                            l.style = Some(st);
                        }
                        n
                    });
                    d.touch_all();
                }
            }
            _ => {}
        }
    }
    fn show_mask_preview(&mut self) {
        let Some(Dialog::ColorRange(m) | Dialog::Refine(m)) = &self.dialog else { return };
        let (r, how) = (m.result.clone(), m.show);
        let Some(d) = self.docs.get_mut(self.cur) else { return };
        let mut n = d.doc.clone();
        if how == 1 {
            // Schwarzweiß: die Maske selbst als Bild.
            if let Some(r) = &r {
                n.layers = vec![pixelflop_core::document::Layer::raster("", r.to_pixels(), 0, 0)];
            }
        }
        n.selection = r.filter(|_| how != 1);
        d.preview = Some(n);
        d.quick = how == 0;
        d.touch_all();
    }
    /// Klick ins Bild, während „Farbbereich“ offen ist.
    pub fn pick_range(&mut self, p: [f32; 2]) {
        if let Some(Dialog::ColorRange(m)) = &mut self.dialog {
            let c = m.img.get(p[0].floor() as i32, p[1].floor() as i32);
            if c[3] > 0 {
                m.color = [c[0], c[1], c[2], 255];
                m.job.stale = true;
            }
        }
    }

    fn end_preview(&mut self, quick: Option<bool>) {
        if let Some(d) = self.dm() {
            d.preview = None;
            if let Some(q) = quick {
                d.quick = q;
            }
            d.touch_all();
        }
    }
    fn dialog_cancel(&mut self, dlg: Dialog) {
        match dlg {
            Dialog::Live(_) | Dialog::Style(_) | Dialog::Tone(_) | Dialog::Duotone(_) => self.end_preview(None),
            Dialog::ColorRange(m) | Dialog::Refine(m) => self.end_preview(Some(m.quick_before)),
            Dialog::Ask(Ask::Plus(p)) => self.plus_cancel(&p),
            Dialog::BatchRun => {
                // Läuft noch etwas, wird nach dem laufenden Bild angehalten.
                self.stop_batch();
                if self.actions.batching() {
                    self.dialog = Some(Dialog::BatchRun);
                }
            }
            _ => {}
        }
    }

    /// Was von einem bestätigten Dialog in eine Aktion gehört.
    fn note_dialog(&mut self, dlg: &Dialog) {
        let px = |s: &SizeEdit| {
            let k = per_unit(s.unit, s.dpi);
            ((s.w * k).round().max(1.0) as u32, (s.h * k).round().max(1.0) as u32)
        };
        let s = match dlg {
            Dialog::Fill { what, color, opacity } if *what < 6 => Step::Fill { color: self.fill_color(*what, *color), opacity: *opacity },
            Dialog::Fill { .. } => Step::Cmd(Cmd::ContentFill.key()),
            Dialog::Stroke { width, color, pos } => Step::Stroke { width: *width, color: *color, pos: *pos },
            Dialog::ImageSize(s) => Step::ImageSize { w: px(s).0, h: px(s).1, dpi: s.dpi, how: s.how, fit: s.lock },
            Dialog::CanvasSize(s) => Step::CanvasSize { w: px(s).0, h: px(s).1, anchor: s.anchor },
            Dialog::Rotate { deg } => Step::Rotate(*deg),
            Dialog::Tone(e) => e.step(),
            Dialog::Duotone(e) => Step::Duotone(e.inks.clone()),
            Dialog::Spot { index: None, name, color, solidity } => Step::Spot { name: name.clone(), color: *color, solidity: *solidity },
            Dialog::Style(s) => Step::Style(s.style.any().then(|| s.style.clone())),
            Dialog::Modify { kind, px } => Step::Modify { kind: *kind, px: *px },
            // Die Pixel eines anderen Bilds lassen sich nicht mit aufzeichnen.
            Dialog::Live(l) if matches!(&l.op, Op::Calc(c) if c.doc.is_some()) => return,
            Dialog::Live(l) => {
                self.note_colors();
                Step::Op(l.op.clone())
            }
            Dialog::Profile { what, sel, intent } if *what != ProfileUse::Proof => match self.profile_at(*sel) {
                Some(p) => Step::Profile { assign: *what == ProfileUse::Assign, name: p.name.clone(), intent: *intent },
                None => return,
            },
            Dialog::Ask(a) => match a.step() {
                Some(s) => s,
                None => return,
            },
            _ => return,
        };
        note(s);
    }
    fn fill_color(&self, what: usize, own: [u8; 4]) -> [u8; 4] {
        match what {
            0 => self.fg,
            1 => self.bg,
            2 => own,
            3 => [255; 4],
            4 => [128, 128, 128, 255],
            _ => [0, 0, 0, 255],
        }
    }

    pub fn dialog_ok(&mut self, dlg: Dialog) {
        if self.actions.recording.is_some() {
            self.note_dialog(&dlg);
            silent(|| self.confirm(dlg));
        } else {
            self.confirm(dlg);
        }
    }
    fn confirm(&mut self, dlg: Dialog) {
        match dlg {
            Dialog::Batch(s) => {
                self.ctx.data_mut(|d| d.insert_temp(Id::unique("last-batch"), s.clone()));
                self.start_batch(s);
            }
            Dialog::Print(s) => self.print_now(*s),
            Dialog::BatchRun => {}
            Dialog::Tone(e) => self.apply_tone(e.depth, e.how(), e.then),
            Dialog::Duotone(e) => self.apply_duotone(e.inks),
            Dialog::Spot { index, name, color, solidity } => self.apply_spot(index, name, color, solidity),
            Dialog::New { name, w, h, unit, dpi, bg, color, mode, depth, profile } => {
                let k = per_unit(unit, dpi);
                let (w, h) = ((w * k).round().max(1.0) as u32, (h * k).round().max(1.0) as u32);
                if !size_ok(w, h) {
                    self.error(t("Das Bild wäre zu groß.", "The image would be too large."));
                    return;
                }
                let fill = match bg {
                    0 => Some([255; 4]),
                    1 => None,
                    2 => Some([0, 0, 0, 255]),
                    _ => Some(color),
                };
                let layer = if fill.is_some() { t("Hintergrund", "Background") } else { t("Ebene 1", "Layer 1") };
                let mut doc = Document::new(w, h, dpi, None, layer);
                doc.set_depth(depth);
                doc.color.mode = mode;
                doc.color.profile = self.profile_at(profile).filter(|p| p.mode == mode);
                doc.settle();
                if let Some(c) = fill {
                    doc.fill_active(c, 1.0);
                }
                self.add_doc(doc, name.trim().to_string(), None, t("Neu", "New"));
            }
            Dialog::Profile { what, sel, intent } => {
                let Some(p) = self.profile_at(sel) else {
                    self.error(t("Dieses Farbprofil lässt sich nicht verwenden.", "This color profile cannot be used."));
                    return;
                };
                self.use_profile(what, p, intent);
            }
            Dialog::Export(e) => {
                let Some(p) = self.pick_export(e.format.ext(), e.format.name()) else {
                    self.dialog = Some(Dialog::Export(e));
                    return;
                };
                self.ctx.data_mut(|d| d.insert_temp(Id::unique("last-export"), (e.format, e.quality)));
                let f = e.encode();
                self.spawn(t("Exportiere", "Exporting"), move || {
                    let r = f().and_then(|b| pixelflop_core::io::write_atomic(&p, &b));
                    Box::new(move |a: &mut App| match r {
                        Ok(()) => a.toast(format!("{} {}", t("Exportiert:", "Exported:"), p.file_name().unwrap_or_default().to_string_lossy())),
                        Err(e) => a.error(msg(e.message(de()))),
                    })
                });
            }
            Dialog::Fill { what, color, opacity } => {
                if what > 5 {
                    self.run(Cmd::ContentFill);
                    return;
                }
                let c = self.fill_color(what, color);
                self.fill_target(t("Fläche füllen", "Fill"), c, opacity);
            }
            Dialog::Stroke { width, color, pos } => {
                let pos = [StrokePos::Outside, StrokePos::Center, StrokePos::Inside][pos.min(2)];
                self.edit_pixels(t("Kontur füllen", "Stroke"), |d, _| {
                    // Ohne Auswahl folgt die Kontur dem Umriss der Ebene.
                    let sel = d.selection.clone();
                    let base = match &sel {
                        Some(s) => (**s).clone(),
                        None => match crate::commands::layer_selection(d, d.active, false) {
                            Some(m) => m,
                            None => return false,
                        },
                    };
                    let m = style::stroke_mask(&base, width, pos);
                    d.selection = None;
                    let ok = d.fill_mask(&m, color, 1.0);
                    d.selection = sel;
                    ok
                });
            }
            Dialog::ImageSize(s) => {
                let k = per_unit(s.unit, s.dpi);
                let (w, h) = ((s.w * k).round().max(1.0) as u32, (s.h * k).round().max(1.0) as u32);
                if !size_ok(w, h) {
                    self.error(t("Das Bild wäre zu groß.", "The image would be too large."));
                    return;
                }
                let Some(d) = self.d() else { return };
                let (mut doc, uid, id) = (d.doc.clone(), d.uid, d.hist.current().id);
                let name = t("Bildgröße", "Image Size");
                self.spawn(name, move || {
                    if (w, h) != (doc.width, doc.height) {
                        doc.resize(w, h, s.how);
                    }
                    doc.dpi = s.dpi;
                    Box::new(move |a: &mut App| {
                        a.replace_doc(uid, id, doc, name);
                        a.refit(true);
                    })
                });
            }
            Dialog::CanvasSize(s) => {
                let k = per_unit(s.unit, s.dpi);
                let (w, h) = ((s.w * k).round().max(1.0) as i32, (s.h * k).round().max(1.0) as i32);
                if !size_ok(w as u32, h as u32) {
                    self.error(t("Das Bild wäre zu groß.", "The image would be too large."));
                    return;
                }
                let (ox, oy) = (s.old[0] as i32 - w, s.old[1] as i32 - h);
                let (ax, ay) = ((s.anchor % 3) as i32, (s.anchor / 3) as i32);
                let (x, y) = (ox * ax / 2, oy * ay / 2);
                self.edit(t("Arbeitsfläche", "Canvas Size"), |d, _| {
                    d.set_canvas(IRect::from_size(x, y, w as u32, h as u32), false);
                    d.selection = None;
                    true
                });
                self.refit(true);
            }
            Dialog::Rotate { deg } => {
                if deg != 0.0 {
                    self.edit(t("Bild drehen", "Rotate Image"), |d, _| {
                        d.rotate_any(deg);
                        true
                    });
                    self.refit(true);
                }
            }
            Dialog::Style(s) => {
                self.end_preview(None);
                self.edit(t("Ebenenstil", "Layer Style"), |d, _| {
                    let Some(l) = d.layer_mut(s.id) else { return false };
                    l.style = s.style.any().then_some(s.style);
                    true
                });
            }
            Dialog::Modify { kind, px } => {
                let name = Cmd::SelMod(kind).name().trim_end_matches(['…', ' ']).to_string();
                self.edit(&name, |d, _| {
                    let Some(s) = &d.selection else { return false };
                    let m = match kind {
                        Modify::Feather => s.blur(px),
                        Modify::Grow => selection::grow(s, px),
                        Modify::Shrink => selection::shrink(s, px),
                        Modify::Border => selection::border(s, px),
                        Modify::Smooth => selection::smooth(s, px),
                    };
                    d.selection = (!m.is_blank()).then(|| Arc::new(m));
                    true
                });
            }
            Dialog::ColorRange(m) | Dialog::Refine(m) => {
                self.end_preview(Some(m.quick_before));
                // Ist die Vorschau überholt, zählt der letzte Stand der Regler.
                let r = match &m.result {
                    Some(r) if !m.job.stale && !m.job.running => r.clone(),
                    _ => Arc::new(m.job()()),
                };
                let (refine, out) = (m.base.is_some(), m.out);
                let name = if refine { t("Kante verfeinern", "Refine Edge") } else { t("Farbbereich", "Color Range") };
                self.edit(name, |d, _| {
                    d.selection = (!r.is_blank()).then_some(r);
                    match out {
                        1 if refine => d.mask_from_selection(true),
                        2 if refine => {
                            let n = d.next_name(t("Ebene", "Layer"));
                            d.layer_via(false, &n)
                        }
                        _ => true,
                    }
                });
            }
            Dialog::Ask(a) => self.ask_done(a),
            Dialog::Guide { horizontal, pos } => {
                self.set.guides = true;
                self.edit(t("Neue Hilfslinie", "New Guide"), |d, _| {
                    if horizontal { d.guides_h.push(pos) } else { d.guides_v.push(pos) }
                    true
                });
            }
            Dialog::Live(l) => {
                let name = l.op.name();
                if let Op::Filter { id, v } = &l.op {
                    self.last_filter = Some((id.clone(), v.clone()));
                }
                if let Op::Develop { v, raw, .. } = &l.op {
                    let v = v.clone();
                    if raw.0.is_some() {
                        if let Some(r) = self.by_uid(l.uid).and_then(|d| d.raw.as_mut()) {
                            r.values = v;
                        }
                    }
                }
                let ready = l.show && !l.job.stale && !l.job.running;
                if let Some(p) = self.by_uid(l.uid).filter(|_| ready).and_then(|d| d.preview.take()) {
                    self.replace_doc(l.uid, l.step, p, &name);
                    return;
                }
                self.apply_live(l.op, name);
            }
            Dialog::Unsaved { uid, after } if self.cad.docs.iter().any(|d| d.uid == uid) => {
                let Some(i) = self.cad.docs.iter().position(|d| d.uid == uid) else { return };
                if self.cad_save(i, false) {
                    if matches!(after, After::One) {
                        self.cad_drop(i);
                    }
                    self.close_next(after);
                }
            }
            Dialog::Unsaved { uid, after } => {
                let Some(i) = self.docs.iter().position(|d| d.uid == uid) else { return };
                if self.save(i, false) {
                    // Beim Beenden bleiben die Tabs, damit ein Update sie wieder öffnen kann.
                    if matches!(after, After::One) {
                        self.drop_doc(i);
                    }
                    self.close_next(after);
                }
            }
            Dialog::Recovery { files, dirs } => self.recover(files, dirs),
            Dialog::Prefs | Dialog::Palette { .. } | Dialog::Shortcuts | Dialog::Customize | Dialog::About | Dialog::Update => {}
        }
    }

    /// Wendet einen Filter oder eine Korrektur ohne Dialog im Hintergrund an.
    pub fn apply_live(&mut self, op: Op, name: String) {
        let target = LiveOp::new(op.clone(), self).target;
        let (fg, bg) = (self.fg, self.bg);
        let Some(d) = self.d() else { return };
        let (doc, uid, id) = (d.doc.clone(), d.uid, d.hist.current().id);
        self.spawn(&name.clone(), move || {
            let r = op.run(doc, fg, bg, target);
            Box::new(move |a: &mut App| match r {
                Some(n) => a.replace_doc(uid, id, n, &name),
                None => {
                    if let Some(d) = a.by_uid(uid) {
                        d.preview = None;
                        d.touch_all();
                    }
                    a.explain_pixels();
                }
            })
        });
    }

    fn dialog_body(&mut self, ui: &mut Ui, dlg: &mut Dialog) -> End {
        let k = tk();
        match dlg {
            Dialog::New { name, w, h, unit, dpi, bg, color, mode, depth, profile } => {
                let presets: [(&str, f32, f32, usize, f32); 12] = [
                    ("Full HD", 1920.0, 1080.0, 0, 72.0),
                    ("4K UHD", 3840.0, 2160.0, 0, 72.0),
                    ("Web 1440", 1440.0, 900.0, 0, 72.0),
                    (t("Quadrat", "Square"), 1080.0, 1080.0, 0, 72.0),
                    (t("Story", "Story"), 1080.0, 1920.0, 0, 72.0),
                    ("Social 4:5", 1080.0, 1350.0, 0, 72.0),
                    ("A4", 210.0, 297.0, 1, 300.0),
                    ("A5", 148.0, 210.0, 1, 300.0),
                    ("A3", 297.0, 420.0, 1, 300.0),
                    (t("Foto 10×15", "Photo 4×6"), 152.4, 101.6, 1, 300.0),
                    (t("Visitenkarte", "Business Card"), 85.0, 55.0, 1, 300.0),
                    (t("Symbol", "Icon"), 1024.0, 1024.0, 0, 72.0),
                ];
                let mut ch = End::Open;
                ui.horizontal_top(|ui| {
                    ui.allocate_ui(vec2(250.0, 230.0), |ui| {
                        ui.set_width(250.0);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                            for row in presets.chunks(3) {
                                ui.horizontal(|ui| {
                                    for (n, pw, ph, pu, pd) in row {
                                        let on = (*w, *h, *unit) == (*pw, *ph, *pu);
                                        let (r, s) = ui.allocate_exact_size(vec2(79.0, 62.0), Sense::click());
                                        s.widget_info(|| WidgetInfo::selected(Role::Button, true, on, *n));
                                        ui.painter().rect(r, k.rad(0.8), if on { k.soft } else { k.panel3.gamma_multiply(if s.hovered() { 1.0 } else { 0.55 }) }, Stroke::new(1.0, if on { k.accent } else { k.border }), StrokeKind::Inside);
                                        let f = 26.0 / pw.max(*ph);
                                        ui.painter().rect_stroke(Rect::from_center_size(r.center() - vec2(0.0, 9.0), vec2(pw * f, ph * f)), 1.5, Stroke::new(1.3, if on { k.accent2 } else { k.muted }), StrokeKind::Middle);
                                        ui.painter().text(r.center_bottom() - vec2(0.0, 6.0), Align2::CENTER_BOTTOM, *n, FontId::proportional(10.5), k.text);
                                        if s.clicked() {
                                            (*w, *h, *unit, *dpi) = (*pw, *ph, *pu, *pd);
                                        }
                                    }
                                });
                            }
                        });
                    });
                    ui.add_space(10.0);
                    ui.vertical(|ui| {
                        let lab = |ui: &mut Ui, s: &str| label_w(ui, s, 84.0);
                        ui.horizontal(|ui| {
                            lab(ui, t("Name", "Name"));
                            ui.add(TextEdit::singleline(name).desired_width(160.0));
                        });
                        let mut before = *unit;
                        ui.horizontal(|ui| {
                            lab(ui, t("Breite", "Width"));
                            num(ui, w, 0.1..=30000.0, UNITS[*unit], 2);
                            let opts: Vec<(usize, &str)> = UNITS.iter().copied().enumerate().collect();
                            if choice(ui, "new-unit", unit, &opts, 52.0) {
                                let f = per_unit(before, *dpi) / per_unit(*unit, *dpi);
                                (*w, *h) = (*w * f, *h * f);
                                before = *unit;
                            }
                        });
                        let _ = before;
                        ui.horizontal(|ui| {
                            lab(ui, t("Höhe", "Height"));
                            num(ui, h, 0.1..=30000.0, UNITS[*unit], 2);
                            if icon_button(ui, Icon::Swap, 24.0, false, t("Hoch- und Querformat tauschen", "Swap orientation")).clicked() {
                                std::mem::swap(w, h);
                            }
                        });
                        ui.horizontal(|ui| {
                            lab(ui, t("Auflösung", "Resolution"));
                            num(ui, dpi, 1.0..=2400.0, "ppi", 0);
                        });
                        ui.horizontal(|ui| {
                            lab(ui, t("Hintergrund", "Background"));
                            choice(ui, "new-bg", bg, &[(0, t("Weiß", "White")), (1, t("Transparent", "Transparent")), (2, t("Schwarz", "Black")), (3, t("Eigene Farbe", "Custom"))], 118.0);
                            if *bg == 3 {
                                color_button(ui, color, false, t("Hintergrundfarbe", "Background color"));
                            }
                        });
                        ui.horizontal(|ui| {
                            lab(ui, t("Farbmodus", "Color Mode"));
                            if choice(ui, "new-mode", mode, &[(Mode::Rgb, "RGB"), (Mode::Cmyk, "CMYK"), (Mode::Lab, "Lab"), (Mode::Gray, t("Graustufen", "Grayscale"))], 92.0) {
                                *profile = usize::MAX;
                            }
                            let float = matches!(mode, Mode::Rgb | Mode::Gray);
                            if !float {
                                *depth = (*depth).min(16);
                            }
                            choice(ui, "new-depth", depth, &[(8, "8 Bit"), (16, "16 Bit"), (32, "32 Bit")][..if float { 3 } else { 2 }], 60.0);
                        });
                        ui.horizontal(|ui| {
                            lab(ui, t("Farbprofil", "Color Profile"));
                            self.profile_choice(ui, profile, Some(*mode), 150.0);
                        });
                        let f = per_unit(*unit, *dpi);
                        hint(ui, &format!("{:.0} × {:.0} px", *w * f, *h * f));
                        ch = footer(ui, t("Erstellen", "Create"), true);
                    });
                });
                ch
            }
            Dialog::Export(e) => {
                let mut ch = false;
                let opts: Vec<(Format, &str)> = Format::here().map(|f| (f, f.name())).collect();
                field(ui, t("Format", "Format"), |ui| ch |= choice(ui, "export-format", &mut e.format, &opts, 130.0));
                if matches!(e.format, Format::Jpeg | Format::Heic) {
                    ch |= slider(ui, t("Qualität", "Quality"), &mut e.quality, 1.0..=100.0, "").changed();
                }
                if e.format.has_alpha() {
                    ch |= ui.checkbox(&mut e.transparency, t("Transparenz erhalten", "Keep transparency")).changed();
                }
                if !e.format.has_alpha() || !e.transparency {
                    field(ui, t("Hintergrund", "Background"), |ui| ch |= color_button(ui, &mut e.matte, false, t("Hintergrundfarbe", "Background color")));
                }
                let most = e.flat.depth().min(e.format.max_depth());
                if e.format.only_float() {
                    hint(ui, t("Speichert Gleitkommazahlen, helle Stellen über Weiß bleiben erhalten.", "Stores floating point values, highlights beyond white are kept."));
                } else if most > 8 {
                    let opts: Vec<(u8, &str)> = [(8, "8 Bit"), (16, "16 Bit"), (32, "32 Bit")].into_iter().filter(|o| o.0 <= most).collect();
                    e.depth = e.depth.min(most);
                    field(ui, t("Farbtiefe", "Bit Depth"), |ui| ch |= choice(ui, "export-depth", &mut e.depth, &opts, 80.0));
                }
                if e.flat.fl.is_some() && !e.format.only_float() && e.depth.min(most) < 32 {
                    hint(ui, t("Werte über Weiß werden hier abgeschnitten. Über Bild > Modus > 16 Bit lassen sie sich vorher anpassen.", "Values beyond white are clipped here. Use Image > Mode > 16 Bits to adjust them first."));
                }
                let own = e.color.profile();
                if !own.is_srgb() && !e.color.is_gray() && !e.format.only_float() {
                    if e.color.is_lab() && e.format != Format::Tiff {
                        hint(ui, t("Lab lässt sich nur als TIFF speichern, die Farben werden nach sRGB umgerechnet.", "Lab can only be saved as TIFF, colors are converted to sRGB."));
                    } else if e.color.is_cmyk() && !e.format.has_cmyk() {
                        hint(ui, t("Dieses Format kennt kein CMYK, die Farben werden nach sRGB umgerechnet.", "This format has no CMYK, colors are converted to sRGB."));
                    } else {
                        ch |= ui.checkbox(&mut e.srgb, t("In sRGB umwandeln", "Convert to sRGB")).on_hover_text(format!("{} {}", t("Sonst bleibt es bei:", "Otherwise stays in:"), own.name)).changed();
                    }
                }
                if e.format.has_profile() {
                    ch |= ui.checkbox(&mut e.embed, t("Farbprofil einbetten", "Embed color profile")).changed();
                }
                if pixelflop_core::meta::holds(e.format) {
                    if (FileInfo { shot: None, ..e.info.clone() }) != FileInfo::default() {
                        ch |= ui.checkbox(&mut e.keep[0], t("Datei-Informationen mitschreiben", "Include file info")).on_hover_text(t("Titel, Urheber, Stichwörter und Copyright", "Title, author, keywords and copyright")).changed();
                    }
                    if e.info.shot.is_some() {
                        ch |= ui.checkbox(&mut e.keep[1], t("Aufnahmedaten mitschreiben", "Include shot data")).on_hover_text(t("Kamera, Zeitpunkt und Ort", "Camera, time and location")).changed();
                    }
                }
                ch |= slider_log(ui, t("Skalierung", "Scale"), &mut e.scale, 1.0..=400.0, "%").changed();
                let (w, h) = e.dims();
                ch |= {
                    let mut r = false;
                    ui.horizontal(|ui| {
                        for (n, s) in [("½×", 50.0), ("1×", 100.0), ("2×", 200.0)] {
                            if ui.add(Button::selectable(e.scale == s, n)).clicked() {
                                e.scale = s;
                                r = true;
                            }
                        }
                        let size = match e.size {
                            Some(n) if !e.job.running && !e.job.stale && !r => bytes(n),
                            _ => "…".into(),
                        };
                        hint(ui, &format!("{w} × {h} px · {size}"));
                    });
                    r
                };
                if e.format == Format::Ico && w.max(h) > 256 {
                    hint(ui, t("ICO-Dateien fassen höchstens 256 × 256 Pixel.", "ICO files hold at most 256 × 256 pixels."));
                }
                e.job.stale |= ch;
                let ok = e.format != Format::Ico || w.max(h) <= 256;
                footer(ui, t("Exportieren …", "Export…"), ok)
            }
            Dialog::Profile { what, sel, intent } => {
                let own = self.d().map(|d| d.doc.color.clone()).unwrap_or_default();
                hint(ui, &format!("{} {} · {}", t("Bild:", "Image:"), own.mode.name(), own.profile().name));
                hint(ui, match what {
                    ProfileUse::Assign => t("Die Farbwerte bleiben, das Bild sieht danach anders aus. Richtig, wenn ein Bild sein Profil verloren hat.", "Color values stay, the image will look different. Right when an image has lost its profile."),
                    ProfileUse::Convert => t("Rechnet die Farbwerte um, das Aussehen bleibt möglichst gleich.", "Recalculates color values, the look stays as close as possible."),
                    ProfileUse::Proof => t("Simuliert am Bildschirm, wie das Bild in diesem Profil ausgegeben wird. Das Bild selbst bleibt unverändert.", "Simulates on screen how the image will be output in this profile. The image itself stays unchanged."),
                });
                let only = (*what == ProfileUse::Assign).then_some(own.mode);
                field(ui, t("Profil", "Profile"), |ui| self.profile_choice(ui, sel, only, 230.0));
                if *what != ProfileUse::Assign {
                    let opts: Vec<(Intent, &str)> = Intent::ALL.iter().map(|i| (*i, loc(i.name(de())))).collect();
                    field(ui, t("Umrechnung", "Intent"), |ui| _ = choice(ui, "intent", intent, &opts, 170.0));
                }
                if ui.button(t("Profil aus Datei laden …", "Load Profile from File…")).clicked() {
                    if let Some(i) = self.load_profile() {
                        *sel = i;
                    }
                }
                footer(ui, "OK", true)
            }
            Dialog::Fill { what, color, opacity } => {
                field(ui, t("Inhalt", "Contents"), |ui| {
                    choice(ui, "fill-what", what, &[(0, t("Vordergrundfarbe", "Foreground")), (1, t("Hintergrundfarbe", "Background")), (2, t("Eigene Farbe", "Color")), (3, t("Weiß", "White")), (4, t("50 % Grau", "50% Gray")), (5, t("Schwarz", "Black")), (6, t("Inhaltsbasiert", "Content-Aware"))], 150.0);
                    if *what == 2 {
                        color_button(ui, color, false, t("Füllfarbe", "Fill color"));
                    }
                });
                if *what < 6 {
                    let mut p = *opacity * 100.0;
                    slider(ui, t("Deckkraft", "Opacity"), &mut p, 1.0..=100.0, "%");
                    *opacity = p / 100.0;
                }
                footer(ui, "OK", true)
            }
            Dialog::Stroke { width, color, pos } => {
                slider_log(ui, t("Breite", "Width"), width, 1.0..=250.0, "px");
                field(ui, t("Farbe", "Color"), |ui| _ = color_button(ui, color, false, t("Konturfarbe", "Stroke color")));
                let names: Vec<(usize, &str)> = stroke_positions().iter().enumerate().map(|(i, p)| (i, p.1)).collect();
                field(ui, t("Position", "Position"), |ui| _ = choice(ui, "stroke-dialog", pos, &names, 110.0));
                footer(ui, "OK", true)
            }
            Dialog::Prefs => self.prefs_ui(ui),
            Dialog::Tone(e) => {
                e.ui(ui);
                footer(ui, t("Umwandeln", "Convert"), true)
            }
            Dialog::Duotone(e) => {
                e.ui(ui);
                footer(ui, "OK", true)
            }
            Dialog::Spot { name, color, solidity, .. } => {
                field(ui, t("Name", "Name"), |ui| _ = ui.add_sized(vec2(180.0, 24.0), TextEdit::singleline(name)));
                field(ui, t("Farbe", "Color"), |ui| _ = color3_button(ui, color, t("Volltonfarbe", "Spot color")));
                slider(ui, t("Solidität", "Solidity"), solidity, 0.0..=100.0, "%");
                hint(ui, t("0 % ist lasierend wie eine normale Druckfarbe, 100 % deckt alles darunter ab.", "0% is translucent like a regular printing ink, 100% covers everything below."));
                footer(ui, "OK", !name.trim().is_empty())
            }
            Dialog::ImageSize(s) | Dialog::CanvasSize(s) => {
                let image = s.anchor == 9;
                let f = per_unit(s.unit, s.dpi);
                hint(ui, &format!("{} {:.0} × {:.0} px", t("Bisher:", "Current:"), s.old[0], s.old[1]));
                let ratio = s.old[0] / s.old[1];
                ui.horizontal(|ui| {
                    label(ui, t("Breite", "Width"));
                    if num(ui, &mut s.w, 0.01..=30000.0, UNITS[s.unit], 2).changed() && s.lock {
                        s.h = s.w / ratio;
                    }
                    let opts: Vec<(usize, &str)> = UNITS.iter().copied().enumerate().collect();
                    let old = s.unit;
                    if choice(ui, "size-unit", &mut s.unit, &opts, 52.0) {
                        let k = per_unit(old, s.dpi) / per_unit(s.unit, s.dpi);
                        (s.w, s.h) = (s.w * k, s.h * k);
                    }
                });
                ui.horizontal(|ui| {
                    label(ui, t("Höhe", "Height"));
                    if num(ui, &mut s.h, 0.01..=30000.0, UNITS[s.unit], 2).changed() && s.lock {
                        s.w = s.h * ratio;
                    }
                    if icon_button(ui, Icon::Link, 24.0, s.lock, t("Seitenverhältnis beibehalten", "Keep proportions")).clicked() {
                        s.lock = !s.lock;
                        if s.lock {
                            s.h = s.w / ratio;
                        }
                    }
                });
                if image {
                    ui.horizontal(|ui| {
                        for p in [25.0, 50.0, 75.0, 150.0, 200.0] {
                            if ui.button(format!("{p:.0} %")).clicked() {
                                (s.w, s.h) = (s.old[0] * p / 100.0 / f, s.old[1] * p / 100.0 / f);
                            }
                        }
                    });
                    field(ui, t("Auflösung", "Resolution"), |ui| _ = num(ui, &mut s.dpi, 1.0..=2400.0, "ppi", 0));
                    field(ui, t("Berechnung", "Resample"), |ui| {
                        choice(ui, "resample", &mut s.how, &[(Resample::Bicubic, t("Bikubisch", "Bicubic")), (Resample::Lanczos, t("Lanczos (scharf)", "Lanczos (sharp)")), (Resample::Bilinear, "Bilinear"), (Resample::Nearest, t("Pixelwiederholung", "Nearest neighbor"))], 150.0);
                    });
                } else {
                    ui.horizontal(|ui| {
                        label(ui, t("Position", "Anchor"));
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(78.0), Sense::hover());
                        for i in 0..9 {
                            let c = Rect::from_min_size(r.min + vec2((i % 3) as f32, (i / 3) as f32) * 26.0, Vec2::splat(24.0));
                            let x = ui.interact(c, ui.scope_id().with(("anchor", i)), Sense::click());
                            x.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, s.anchor == i, format!("{} {}", t("Position", "Anchor"), i + 1)));
                            ui.painter().rect(c, k.rad(0.5), if s.anchor == i { k.accent } else { k.panel3 }, Stroke::new(1.0, if x.hovered() { k.accent } else { k.border2 }), StrokeKind::Inside);
                            if x.clicked() {
                                s.anchor = i;
                            }
                        }
                    });
                }
                let f = per_unit(s.unit, s.dpi);
                let (w, h) = (s.w * f, s.h * f);
                hint(ui, &format!("{} {w:.0} × {h:.0} px", t("Neu:", "New:")));
                footer(ui, "OK", size_ok(w.round() as u32, h.round() as u32))
            }
            Dialog::Rotate { deg } => {
                slider(ui, t("Winkel im Uhrzeigersinn", "Clockwise angle"), deg, -180.0..=180.0, "°");
                footer(ui, "OK", true)
            }
            Dialog::Style(s) => {
                let before = s.style.clone();
                let mut show = s.show;
                ui.horizontal_top(|ui| {
                    ui.allocate_ui(vec2(172.0, 300.0), |ui| {
                        ui.set_width(172.0);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            let st = &mut s.style;
                            let list: [(&str, &mut bool); 10] = [
                                (t("Schlagschatten", "Drop Shadow"), &mut st.drop_shadow.on),
                                (t("Schatten nach innen", "Inner Shadow"), &mut st.inner_shadow.on),
                                (t("Schein nach außen", "Outer Glow"), &mut st.outer_glow.on),
                                (t("Schein nach innen", "Inner Glow"), &mut st.inner_glow.on),
                                (t("Abgeflachte Kante", "Bevel & Emboss"), &mut st.bevel.on),
                                (t("Glanz", "Satin"), &mut st.satin.on),
                                (t("Farbüberlagerung", "Color Overlay"), &mut st.color.on),
                                (t("Verlaufsüberlagerung", "Gradient Overlay"), &mut st.gradient.on),
                                (t("Musterüberlagerung", "Pattern Overlay"), &mut st.pattern.on),
                                (t("Kontur", "Stroke"), &mut st.stroke.on),
                            ];
                            for (i, (n, on)) in list.into_iter().enumerate() {
                                let (r, x) = ui.allocate_exact_size(vec2(170.0, 27.0), Sense::click());
                                x.widget_info(|| WidgetInfo::selected(Role::Button, true, s.tab == i, n));
                                if s.tab == i || x.hovered() {
                                    ui.painter().rect_filled(r, k.rad(0.6), if s.tab == i { k.soft } else { k.panel3 });
                                }
                                ui.painter().text(r.left_center() + vec2(30.0, 0.0), Align2::LEFT_CENTER, n, FontId::proportional(12.5), k.text);
                                let c = ui.put(Rect::from_min_size(r.min + vec2(4.0, 2.0), vec2(22.0, 23.0)), Checkbox::without_text(on));
                                if c.changed() || x.clicked() {
                                    s.tab = i;
                                }
                                // Der erste Klick auf einen Namen schaltet den Effekt gleich ein.
                                if x.clicked() && !*on {
                                    *on = true;
                                }
                            }
                        });
                    });
                    ui.add_space(12.0);
                    ui.push_id(s.tab, |ui| {
                        ui.vertical(|ui| {
                            ui.set_width(290.0);
                            ui.set_min_height(300.0);
                            style_ui(ui, &mut s.style, s.tab);
                        });
                    });
                });
                ui.checkbox(&mut show, t("Vorschau", "Preview"));
                if *before != *s.style || show != s.show {
                    s.show = show;
                    s.fresh = false;
                }
                footer(ui, "OK", true)
            }
            Dialog::Modify { kind, px } => {
                let hi = if *kind == Modify::Feather { 250.0 } else { 200.0 };
                slider_log(ui, t("Um", "By"), px, 0.5..=hi, "px");
                footer(ui, "OK", true)
            }
            Dialog::ColorRange(m) => {
                hint(ui, t("Klicke im Bild auf die gewünschte Farbe.", "Click the wanted color in the image."));
                let mut ch = false;
                field(ui, t("Farbe", "Color"), |ui| ch |= color_button(ui, &mut m.color, false, t("Gesuchte Farbe", "Target color")));
                ch |= slider(ui, t("Toleranz", "Fuzziness"), &mut m.fuzz, 0.0..=200.0, "").changed();
                ch |= ui.checkbox(&mut m.invert, t("Umkehren", "Invert")).changed();
                m.job.stale |= ch;
                let v = view_choice(ui, &mut m.show);
                self.after_view(v, dlg);
                footer(ui, "OK", true)
            }
            Dialog::Refine(m) => {
                let mut ch = false;
                ch |= slider(ui, t("Kantenradius", "Edge Radius"), &mut m.radius, 0.0..=100.0, "px").changed();
                hint(ui, t("Folgt feinen Kanten im Bild, etwa Haaren.", "Follows fine edges in the image such as hair."));
                ch |= slider(ui, t("Abrunden", "Smooth"), &mut m.smooth, 0.0..=50.0, "px").changed();
                ch |= slider(ui, t("Weiche Kante", "Feather"), &mut m.feather, 0.0..=100.0, "px").changed();
                ch |= slider(ui, t("Kontrast", "Contrast"), &mut m.contrast, 0.0..=100.0, "%").changed();
                ch |= slider(ui, t("Kante verschieben", "Shift Edge"), &mut m.shift, -100.0..=100.0, "%").changed();
                m.job.stale |= ch;
                field(ui, t("Ausgabe als", "Output to"), |ui| _ = choice(ui, "refine-out", &mut m.out, &[(0, t("Auswahl", "Selection")), (1, t("Ebenenmaske", "Layer Mask")), (2, t("Neue Ebene", "New Layer"))], 140.0));
                let v = view_choice(ui, &mut m.show);
                self.after_view(v, dlg);
                footer(ui, "OK", true)
            }
            Dialog::Ask(a) => self.ask_ui(ui, a),
            Dialog::Guide { horizontal, pos } => {
                ui.horizontal(|ui| {
                    ui.selectable_value(horizontal, false, t("Vertikal", "Vertical"));
                    ui.selectable_value(horizontal, true, "Horizontal");
                });
                field(ui, t("Position", "Position"), |ui| _ = num(ui, pos, 0.0..=30000.0, "px", 0));
                footer(ui, "OK", true)
            }
            Dialog::Palette { q, sel } => self.palette_ui(ui, q, sel),
            Dialog::Shortcuts => {
                ui.columns(2, |c| {
                    let row = |ui: &mut Ui, n: &str, s: &str| {
                        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 19.0), Sense::hover());
                        ui.painter().with_clip_rect(r.with_max_x(r.max.x - 62.0).intersect(ui.clip_rect())).text(r.left_center(), Align2::LEFT_CENTER, n, FontId::proportional(11.5), k.text);
                        ui.painter().text(r.right_center() - vec2(6.0, 0.0), Align2::RIGHT_CENTER, s, FontId::proportional(11.5), k.accent2);
                    };
                    section(&mut c[0], t("Befehle", "Commands"));
                    for x in Cmd::all() {
                        if !x.shortcut_text().is_empty() {
                            row(&mut c[0], &x.name(), &x.shortcut_text());
                        }
                    }
                    section(&mut c[1], t("Werkzeuge", "Tools"));
                    for x in Tool::ALL.iter().filter(|x| !x.key().is_empty()) {
                        row(&mut c[1], x.name(), x.key());
                    }
                    section(&mut c[1], t("Auf der Leinwand", "On the canvas"));
                    for (a, b) in [
                        (t("Leertaste", "Space"), t("Bild verschieben", "Pan")),
                        (t("Strg/Cmd halten", "Hold Ctrl/Cmd"), t("Ebene verschieben", "Move layer")),
                        ("Alt", t("Farbe aufnehmen, Quelle setzen", "Pick color, set source")),
                        (t("Alt + Mausrad", "Alt + wheel"), "Zoom"),
                        ("[  ]", t("Pinselgröße", "Brush size")),
                        ("{  }", t("Pinselhärte", "Brush hardness")),
                        ("0 – 9", t("Deckkraft", "Opacity")),
                        ("X", t("Farben tauschen", "Swap colors")),
                        ("D", t("Schwarz und Weiß", "Black and white")),
                        (t("Umschalt + Taste", "Shift + key"), t("Werkzeug der Gruppe wechseln", "Cycle tool group")),
                        (t("Zwei Finger", "Two fingers"), t("Verschieben, zoomen, drehen", "Pan, zoom, rotate")),
                        (t("Trackpad doppelt tippen", "Double-tap trackpad"), t("Ganzes Bild oder 100 %", "Fit or 100 %")),
                        (t("Tippen, 2 Finger (Touch)", "Tap, 2 fingers (touch)"), t("Rückgängig", "Undo")),
                        (t("Tippen, 3 Finger (Touch)", "Tap, 3 fingers (touch)"), t("Wiederherstellen", "Redo")),
                    ] {
                        let (r, _) = c[1].allocate_exact_size(vec2(c[1].available_width(), 19.0), Sense::hover());
                        c[1].painter().text(r.left_center(), Align2::LEFT_CENTER, b, FontId::proportional(11.5), k.text);
                        c[1].painter().text(r.right_center() - vec2(6.0, 0.0), Align2::RIGHT_CENTER, a, FontId::proportional(11.5), k.accent2);
                    }
                });
                let own = ui.button(t("Anpassen …", "Customize…")).clicked();
                let e = close_button(ui);
                if own {
                    self.customize(0);
                    return End::Cancel;
                }
                e
            }
            Dialog::Customize => {
                self.customize_ui(ui);
                close_button(ui)
            }
            Dialog::About => {
                ui.vertical_centered(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(76.0), Sense::hover());
                    icons::logo(ui.painter(), r);
                    ui.add_space(6.0);
                    let w = 130.0;
                    ui.allocate_ui(vec2(w, 32.0), |ui| wordmark(ui, 24.0));
                    ui.label(format!("Version {VERSION}"));
                    hint(ui, App::install_text());
                    ui.add_space(6.0);
                    hint(ui, t("Eigenständige Bildbearbeitung in Rust. Lizenzen der verwendeten Bibliotheken liegen dem Programm bei.", "A standalone image editor in Rust. Licenses of the libraries used ship with the program."));
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.add_space((ui.available_width() - 226.0).max(0.0) / 2.0);
                        if ui.button(t("Nach Updates suchen", "Check for Updates")).clicked() {
                            self.check_updates(true);
                        }
                        if ui.button("GitHub").clicked() {
                            self.run(Cmd::Website);
                        }
                    });
                });
                close_button(ui)
            }
            Dialog::Live(l) => {
                let mut ch = match &mut l.op {
                    Op::Filter { id, v } => filter_params(ui, id, v),
                    Op::Adjust(a) => {
                        let mut err = None;
                        let c = adjust_ui(ui, a, Some(&l.hist), &mut self.ui, &mut err);
                        if let Some(e) = err {
                            self.error(e);
                        }
                        c
                    }
                    Op::ShadowsHighlights([s, h, r]) => {
                        slider(ui, t("Tiefen aufhellen", "Lift Shadows"), s, 0.0..=100.0, "%").changed()
                            | slider(ui, t("Lichter abdunkeln", "Recover Highlights"), h, 0.0..=100.0, "%").changed()
                            | slider(ui, t("Radius", "Radius"), r, 1.0..=200.0, "px").changed()
                    }
                    Op::Develop { v, areas, raw } => self.develop_ui(ui, v, areas.len(), raw),
                    Op::Gallery(s) => self.gallery_ui(ui, s),
                    Op::Carve(c) => c.ui(ui),
                    Op::Calc(c) => self.calc_ui(ui, c),
                };
                ui.horizontal(|ui| {
                    if ui.checkbox(&mut l.show, t("Vorschau", "Preview")).changed() {
                        ch = true;
                        if !l.show {
                            let uid = l.uid;
                            if let Some(d) = self.by_uid(uid) {
                                d.preview = None;
                                d.touch_all();
                            }
                        }
                    }
                    if l.job.running {
                        ui.add(Spinner::new().size(13.0).color(k.accent2));
                    }
                    if l.target.is_some() {
                        hint(ui, t("wirkt auf Maske oder Kanal", "applies to mask or channel"));
                    }
                });
                l.job.stale |= ch;
                footer(ui, t("Anwenden", "Apply"), true)
            }
            Dialog::Batch(s) => {
                let ok = self.batch_setup_ui(ui, s);
                footer(ui, t("Starten", "Start"), ok)
            }
            Dialog::BatchRun => {
                if self.batch_ui(ui) { End::Open } else { End::Cancel }
            }
            Dialog::Print(s) => match self.print_ui(ui, s) {
                crate::print::Go::Stay => End::Open,
                crate::print::Go::Print => End::Ok,
                crate::print::Go::Close => End::Cancel,
            },
            Dialog::Unsaved { uid, after } => {
                let n = self.docs.iter().find(|d| d.uid == *uid).map(|d| &d.title).or(self.cad.docs.iter().find(|d| d.uid == *uid).map(|d| &d.title)).cloned().unwrap_or_default();
                ui.label(t("„{}“ hat ungesicherte Änderungen. Ohne Speichern gehen sie verloren.", "“{}” has unsaved changes. They will be lost if you don't save.").replace("{}", &n));
                let mut e = End::Open;
                ui.add_space(12.0);
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    if primary(ui, t("Speichern", "Save")).clicked() {
                        e = End::Ok;
                    }
                    if second(ui, t("Abbrechen", "Cancel"), false).clicked() {
                        e = End::Cancel;
                    }
                    if second(ui, t("Nicht speichern", "Don't Save"), true).clicked() {
                        let (uid, after) = (*uid, *after);
                        if let Some(i) = self.docs.iter().position(|d| d.uid == uid) {
                            self.drop_doc(i);
                        } else if let Some(i) = self.cad.docs.iter().position(|d| d.uid == uid) {
                            self.cad_drop(i);
                        }
                        e = End::Cancel;
                        self.next = Some(after);
                    }
                });
                if let Some(a) = self.next.take() {
                    // Nach dem Verwerfen gleich zum nächsten Bild; ein neuer Dialog ersetzt diesen.
                    self.close_next(a);
                }
                e
            }
            Dialog::Recovery { files, dirs } => {
                ui.label(t("PixelFlop wurde beim letzten Mal nicht regulär beendet. Diese Arbeiten wurden automatisch gesichert:", "PixelFlop did not quit normally last time. This work was backed up automatically:"));
                for f in files.iter() {
                    ui.label(RichText::new(format!("•  {}", f.title)).font(semibold(12.5)));
                }
                let mut e = End::Open;
                ui.add_space(12.0);
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    if primary(ui, t("Wiederherstellen", "Recover")).clicked() {
                        e = End::Ok;
                    }
                    if second(ui, t("Später", "Later"), false).clicked() {
                        e = End::Cancel;
                    }
                    if second(ui, t("Verwerfen", "Discard"), true).clicked() {
                        for d in dirs.iter() {
                            let _ = std::fs::remove_dir_all(d);
                        }
                        e = End::Cancel;
                    }
                });
                e
            }
            Dialog::Update => {
                if self.update_ui(ui) { End::Open } else { End::Cancel }
            }
        }
    }
    fn after_view(&mut self, changed: bool, dlg: &mut Dialog) {
        if changed {
            // Die Vorschau liest den Dialog aus `self`; dafür kurz zurücklegen.
            let d = std::mem::replace(dlg, Dialog::About);
            self.dialog = Some(d);
            self.show_mask_preview();
            if let Some(d) = self.dialog.take() {
                *dlg = d;
            }
        }
    }

    fn prefs_ui(&mut self, ui: &mut Ui) -> End {
        let tab_id = Id::unique("prefs-tab");
        let mut tab: usize = ui.data(|d| d.get_temp(tab_id)).unwrap_or_default();
        ui.horizontal(|ui| {
            for (i, n) in [(0, t("Allgemein", "General")), (1, t("Design", "Design")), (3, t("Speicher", "Memory")), (2, t("KI", "AI"))] {
                if ui.selectable_label(tab == i, n).clicked() {
                    tab = i;
                }
            }
        });
        ui.data_mut(|d| d.insert_temp(tab_id, tab));
        ui.add_space(2.0);
        match tab {
            0 => self.prefs_general(ui),
            1 => self.prefs_design(ui),
            3 => self.prefs_memory(ui),
            _ => self.prefs_ai(ui),
        }
        let e = close_button(ui);
        if e != End::Open {
            self.set.save();
        }
        e
    }
    fn prefs_design(&mut self, ui: &mut Ui) {
        let k = tk();
        section(ui, t("Theme", "Theme"));
        ui.horizontal(|ui| {
            for th in Theme::ALL {
                let c = Tokens::of(th);
                let (r, s) = ui.allocate_exact_size(vec2(114.0, 92.0), Sense::click());
                let on = self.set.theme == th;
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
                    self.set_theme(th);
                }
            }
        });
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.set.follow_system, t("Hell und dunkel wie im System", "Light and dark like the system"));
            if self.set.follow_system {
                let list = Theme::ALL.map(|t| (t, t.name()));
                ui.label(t("Tag", "Day"));
                choice(ui, "day", &mut self.set.day, &list, 100.0);
                ui.label(t("Nacht", "Night"));
                choice(ui, "night", &mut self.set.night, &list, 100.0);
            }
        });
        ui.add_space(4.0);
        self.design_ui(ui);
    }
    fn prefs_general(&mut self, ui: &mut Ui) {
        section(ui, t("Oberfläche", "Interface"));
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
        field(ui, t("Rasterweite", "Grid size"), |ui| {
            ui.add(DragValue::new(&mut self.set.grid_size).range(2..=2000).suffix(" px"));
        });
        ui.add_space(4.0);
        section(ui, t("Arbeit und Sicherheit", "Work and Safety"));
        field(ui, t("Sicherung", "Backup"), |ui| {
            choice(ui, "autosave", &mut self.set.autosave_minutes, &[(0, t("Aus", "Off")), (1, t("Jede Minute", "Every minute")), (5, t("Alle 5 Minuten", "Every 5 minutes")), (10, t("Alle 10 Minuten", "Every 10 minutes")), (30, t("Alle 30 Minuten", "Every 30 minutes"))], 150.0);
        });
        ui.checkbox(&mut self.set.turn_gesture, t("Ansicht mit zwei Fingern drehen", "Rotate the view with two fingers")).on_hover_text(t("Gilt für Trackpad und Touchbildschirm. Gerade Lagen rasten ein.", "For trackpads and touch screens. Straight angles snap."));
        let name = self.gpu.as_ref().map(|g| g.name.clone());
        ui.add_enabled_ui(name.is_some(), |ui| {
            let tip = match &name {
                Some(n) => format!("{n}. {}", t("Ebenen fasst beim Speichern immer der Prozessor zusammen. Aufwendige Filter und große Pinsel weichen auf der Grafikkarte in der Regel höchstens um eine Tonstufe ab.", "Layers are always merged by the processor when saving. Heavy filters and large brushes usually differ by one tonal level at most on the graphics card.")),
                None => t("Diese Grafikkarte eignet sich nicht dafür.", "This graphics card is not suitable.").into(),
            };
            let mut on = self.set.gpu && name.is_some();
            if ui.checkbox(&mut on, t("Bild, Filter, Pinsel und 3D-Ansicht auf der Grafikkarte berechnen", "Use the graphics card for images, filters, brushes and the 3D view")).on_hover_text(&tip).on_disabled_hover_text(&tip).changed() {
                self.set.gpu = on;
                self.sync_engine();
                for i in 0..self.docs.len() {
                    self.docs[i].comp = self.compositor();
                    self.docs[i].touch_all();
                }
            }
        });
        self.prefs_system(ui);
        ui.add_space(4.0);
        ui.checkbox(&mut self.set.check_updates, t("Automatisch nach Updates suchen", "Check for updates automatically")).on_hover_text(t("Fragt bei GitHub nach der neuesten Version. Installiert wird nur nach deiner Bestätigung.", "Asks GitHub for the latest version. Nothing installs without your confirmation."));
    }

    fn palette_ui(&mut self, ui: &mut Ui, q: &mut String, sel: &mut usize) -> End {
        let k = tk();
        let e = ui.add(TextEdit::singleline(q).hint_text(t("Befehl, Filter oder Werkzeug suchen", "Search commands, filters or tools")).desired_width(f32::INFINITY).font(FontId::proportional(15.0)));
        if !e.has_focus() {
            e.request_focus();
        }
        if e.changed() {
            *sel = 0;
        }
        enum Hit {
            C(Cmd),
            T(Tool),
            M(CadCmd),
        }
        let cad = self.m().is_some();
        let has = self.d().is_some() && !cad;
        let words: Vec<String> = q.to_lowercase().split_whitespace().map(Into::into).collect();
        let good = |n: &str| {
            let n = n.to_lowercase();
            words.iter().all(|w| n.contains(w.as_str()))
        };
        let first = words.first().cloned().unwrap_or_default();
        let mut list: Vec<(bool, String, String, Hit)> = vec![];
        if cad {
            for c in self.cad_found() {
                list.push((false, c.name().into(), c.key().into(), Hit::M(c)));
            }
        }
        for x in Tool::ALL.iter().filter(|x| !cad && self.shows_tool(**x)) {
            list.push((false, x.name().into(), x.key().into(), Hit::T(*x)));
        }
        for c in Cmd::all() {
            if cad && c.pictures() {
                continue;
            }
            if self.shows(c) && (has || !c.needs_doc() || cad && matches!(c, Cmd::Save | Cmd::SaveAs | Cmd::Close | Cmd::Undo | Cmd::Redo)) {
                let n = crate::custom::full_name(c);
                list.push((false, n, c.shortcut_text(), Hit::C(c)));
            }
        }
        list.retain(|l| good(&l.1));
        for l in &mut list {
            l.0 = !l.1.to_lowercase().starts_with(&first);
        }
        list.sort_by_key(|l| l.0);
        let n = list.len();
        let (up, down, enter) = ui.input(|i| (i.key_pressed(Key::ArrowUp), i.key_pressed(Key::ArrowDown), i.key_pressed(Key::Enter)));
        if n > 0 {
            if down {
                *sel = (*sel + 1) % n;
            }
            if up {
                *sel = (*sel + n - 1) % n;
            }
            *sel = (*sel).min(n - 1);
        }
        let mut run = enter.then_some(*sel);
        ui.add_space(4.0);
        ScrollArea::vertical().max_height(330.0).min_scrolled_height(330.0).auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            for (i, (_, name, key, hit)) in list.iter().enumerate().take(80) {
                let (r, s) = ui.allocate_exact_size(vec2(ui.available_width(), 27.0), Sense::click());
                s.widget_info(|| WidgetInfo::selected(Role::Button, true, i == *sel, name));
                if i == *sel || s.hovered() {
                    ui.painter().rect_filled(r, k.rad(0.6), if i == *sel { k.soft } else { k.panel3 });
                }
                if i == *sel && (up || down) {
                    s.scroll_to_me(None);
                }
                let icon = match hit {
                    Hit::T(x) => Some(x.icon()),
                    Hit::M(c) => Some(c.icon()),
                    Hit::C(_) => None,
                };
                if let Some(i) = icon {
                    icons::paint(ui.painter(), Rect::from_center_size(r.left_center() + vec2(14.0, 0.0), Vec2::splat(16.0)), i, k.accent2);
                }
                ui.painter().text(r.left_center() + vec2(30.0, 0.0), Align2::LEFT_CENTER, name, FontId::proportional(13.0), k.text);
                ui.painter().text(r.right_center() - vec2(8.0, 0.0), Align2::RIGHT_CENTER, key, FontId::proportional(12.0), k.muted);
                if s.clicked() {
                    run = Some(i);
                }
            }
            if n == 0 {
                hint(ui, t("Nichts gefunden.", "Nothing found."));
            }
        });
        if let Some(h) = run.and_then(|i| list.into_iter().nth(i)) {
            match h.3 {
                Hit::C(c) => self.run(c),
                Hit::T(x) => self.set_tool(x),
                Hit::M(c) => self.cad_run(c),
            }
            // Ein vom Befehl geöffneter Dialog bleibt bestehen.
            return End::Cancel;
        }
        End::Open
    }
}

pub fn close_button(ui: &mut Ui) -> End {
    ui.add_space(10.0);
    let mut e = End::Open;
    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
        if primary(ui, t("Schließen", "Close")).clicked() {
            e = End::Cancel;
        }
    });
    e
}
fn view_choice(ui: &mut Ui, v: &mut usize) -> bool {
    let b = *v;
    ui.horizontal(|ui| {
        ui.label(RichText::new(t("Ansicht", "View")).color(tk().muted).size(11.5));
        for (i, n) in [t("Überlagert", "Overlay"), t("Schwarzweiß", "Black & White"), t("Umriss", "Outline")].iter().enumerate() {
            ui.selectable_value(v, i, *n);
        }
    });
    b != *v
}
fn bytes(n: usize) -> String {
    let f = n as f32;
    if f < 1e6 { format!("{:.0} KB", (f / 1e3).max(1.0)) } else { format!("{:.1} MB", f / 1e6) }
}

fn pct(ui: &mut Ui, n: &str, v: &mut f32) {
    let mut p = *v * 100.0;
    if slider(ui, n, &mut p, 0.0..=100.0, "%").changed() {
        *v = p / 100.0;
    }
}
fn style_ui(ui: &mut Ui, s: &mut LayerStyle, tab: usize) {
    let blend = |ui: &mut Ui, b: &mut pixelflop_core::blend::BlendMode| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(t("Mischmodus", "Blend Mode")).color(tk().muted).size(11.5));
            crate::panels::layers::blend_combo(ui, "fx-blend", b, false, 150.0);
        });
    };
    let color = |ui: &mut Ui, c: &mut [u8; 3]| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(t("Farbe", "Color")).color(tk().muted).size(11.5));
            color3_button(ui, c, t("Effektfarbe", "Effect color"));
        });
    };
    let shadow = |ui: &mut Ui, x: &mut Shadow| {
        blend(ui, &mut x.blend);
        color(ui, &mut x.color);
        pct(ui, t("Deckkraft", "Opacity"), &mut x.opacity);
        slider(ui, t("Winkel", "Angle"), &mut x.angle, -180.0..=180.0, "°");
        slider(ui, t("Abstand", "Distance"), &mut x.distance, 0.0..=250.0, "px");
        slider(ui, t("Überfüllen", "Spread"), &mut x.spread, 0.0..=100.0, "%");
        slider(ui, t("Größe", "Size"), &mut x.size, 0.0..=250.0, "px");
    };
    let glow = |ui: &mut Ui, x: &mut Glow| {
        blend(ui, &mut x.blend);
        color(ui, &mut x.color);
        pct(ui, t("Deckkraft", "Opacity"), &mut x.opacity);
        slider(ui, t("Überfüllen", "Spread"), &mut x.spread, 0.0..=100.0, "%");
        slider(ui, t("Größe", "Size"), &mut x.size, 0.0..=250.0, "px");
    };
    let over = |ui: &mut Ui, x: &mut Overlay| {
        blend(ui, &mut x.blend);
        pct(ui, t("Deckkraft", "Opacity"), &mut x.opacity);
        fill_ui(ui, &mut x.fill);
    };
    match tab {
        0 => shadow(ui, &mut s.drop_shadow),
        1 => shadow(ui, &mut s.inner_shadow),
        2 => glow(ui, &mut s.outer_glow),
        3 => glow(ui, &mut s.inner_glow),
        4 => {
            let Bevel { size, depth, angle, altitude, soften, down, highlight, highlight_opacity, shadow, shadow_opacity, .. } = &mut s.bevel;
            slider(ui, t("Tiefe", "Depth"), depth, 1.0..=500.0, "%");
            slider(ui, t("Größe", "Size"), size, 0.0..=100.0, "px");
            slider(ui, t("Weichzeichnen", "Soften"), soften, 0.0..=16.0, "px");
            slider(ui, t("Winkel", "Angle"), angle, -180.0..=180.0, "°");
            slider(ui, t("Höhe", "Altitude"), altitude, 0.0..=90.0, "°");
            ui.checkbox(down, t("Nach unten", "Down"));
            ui.horizontal(|ui| {
                hint(ui, t("Lichter", "Highlight"));
                color3_button(ui, highlight, t("Lichterfarbe", "Highlight color"));
                hint(ui, t("Tiefen", "Shadow"));
                color3_button(ui, shadow, t("Tiefenfarbe", "Shadow color"));
            });
            pct(ui, t("Deckkraft Lichter", "Highlight Opacity"), highlight_opacity);
            pct(ui, t("Deckkraft Tiefen", "Shadow Opacity"), shadow_opacity);
        }
        5 => {
            let Satin { color: c, opacity, angle, distance, size, invert, blend: b, .. } = &mut s.satin;
            blend(ui, b);
            color(ui, c);
            pct(ui, t("Deckkraft", "Opacity"), opacity);
            slider(ui, t("Winkel", "Angle"), angle, -180.0..=180.0, "°");
            slider(ui, t("Abstand", "Distance"), distance, 1.0..=250.0, "px");
            slider(ui, t("Größe", "Size"), size, 0.0..=250.0, "px");
            ui.checkbox(invert, t("Umkehren", "Invert"));
        }
        6 => over(ui, &mut s.color),
        7 => over(ui, &mut s.gradient),
        8 => over(ui, &mut s.pattern),
        _ => {
            let StrokeFx { color: c, opacity, size, pos, blend: b, .. } = &mut s.stroke;
            slider(ui, t("Größe", "Size"), size, 1.0..=250.0, "px");
            choice(ui, "fx-pos", pos, &stroke_positions(), 100.0);
            blend(ui, b);
            color(ui, c);
            pct(ui, t("Deckkraft", "Opacity"), opacity);
        }
    }
}
