//! Viele Bilder auf einmal: Bildprozessor, Kontaktabzug, Einpassen, bedingte Schritte und Programme zum Daraufziehen.

use crate::actions::{BatchFormat, BatchSetup, Step, images};
use crate::app::App;
use crate::commands::Cmd;
use crate::dialogs::{Dialog, End, field, footer};
use crate::extras::clean_name;
use crate::files::{file_name, stem, with_ext};
use crate::lang::{de, msg, t};
use crate::more::{Ask, Extra, PasteHow};
use crate::plus::folder;
use crate::settings::dirs;
use crate::widgets::*;
use eframe::egui::*;
use pixelflop_core::buffer::PixelBuf;
use pixelflop_core::color::Mode;
use pixelflop_core::document::{Document, Layer, LayerKind, size_ok};
use pixelflop_core::io::{self, flat, write_atomic};
use pixelflop_core::text::{Align as TextAlign, TextSpec};
use pixelflop_core::transform::{Resample, resample};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Wonach sich ein bedingter Schritt richtet.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Cond {
    Landscape,
    Portrait,
    Square,
    /// Längere Seite größer als so viele Pixel
    Larger(u32),
    Rgb,
    Cmyk,
    Gray,
    Deep,
    ManyLayers,
    Transparent,
    Selection,
    TextLayer,
    HasProfile,
}
impl Cond {
    pub fn all() -> [Cond; 13] {
        use Cond::*;
        [Landscape, Portrait, Square, Larger(2000), Rgb, Cmyk, Gray, Deep, ManyLayers, Transparent, Selection, TextLayer, HasProfile]
    }
    pub fn name(self) -> String {
        match self {
            Cond::Landscape => t("Querformat", "Landscape").into(),
            Cond::Portrait => t("Hochformat", "Portrait").into(),
            Cond::Square => t("Quadratisch", "Square").into(),
            Cond::Larger(n) => format!("{} {n} px", t("Lange Seite über", "Long edge over")),
            Cond::Rgb => "RGB".into(),
            Cond::Cmyk => "CMYK".into(),
            Cond::Gray => t("Graustufen", "Grayscale").into(),
            Cond::Deep => t("Mehr als 8 Bit", "More than 8 bits").into(),
            Cond::ManyLayers => t("Mehrere Ebenen", "Several layers").into(),
            Cond::Transparent => t("Hat Transparenz", "Has transparency").into(),
            Cond::Selection => t("Auswahl vorhanden", "Has a selection").into(),
            Cond::TextLayer => t("Textebene aktiv", "Type layer active").into(),
            Cond::HasProfile => t("Farbprofil eingebettet", "Has a color profile").into(),
        }
    }
    pub fn holds(self, d: &Document, comp: &pixelflop_core::compose::Compositor) -> bool {
        let (w, h) = (d.width, d.height);
        match self {
            Cond::Landscape => w > h,
            Cond::Portrait => h > w,
            Cond::Square => w == h,
            Cond::Larger(n) => w.max(h) > n,
            Cond::Rgb => d.color.mode == Mode::Rgb,
            Cond::Cmyk => d.color.mode == Mode::Cmyk,
            Cond::Gray => d.color.mode == Mode::Gray,
            Cond::Deep => d.depth > 8,
            Cond::ManyLayers => d.all_layers().len() > 1,
            Cond::Transparent => d.plain(comp).data.as_chunks::<4>().0.iter().any(|p| p[3] < 255),
            Cond::Selection => d.selection.is_some(),
            Cond::TextLayer => d.active_layer().is_some_and(|l| matches!(l.kind, LayerKind::Text(_))),
            Cond::HasProfile => d.color.profile.is_some(),
        }
    }
}

#[derive(Clone)]
pub struct Contact {
    pub from: Option<PathBuf>,
    /// Seite in Millimetern
    pub page: [f32; 2],
    pub dpi: f32,
    pub cols: u32,
    pub rows: u32,
    pub margin: f32,
    pub gap: f32,
    pub names: bool,
    pub back: [u8; 3],
}
impl Default for Contact {
    fn default() -> Self {
        Self { from: None, page: [210.0, 297.0], dpi: 150.0, cols: 4, rows: 5, margin: 12.0, gap: 5.0, names: true, back: [255; 3] }
    }
}
/// Bild in einen Kasten einpassen, nie verzerrt. `grow` vergrößert auch kleinere Bilder.
pub fn fitted(w: u32, h: u32, bw: f32, bh: f32, grow: bool) -> (u32, u32) {
    let k = (bw / w.max(1) as f32).min(bh / h.max(1) as f32);
    let k = if grow { k } else { k.min(1.0) };
    (((w as f32 * k).round() as u32).max(1), ((h as f32 * k).round() as u32).max(1))
}
impl Contact {
    fn px(&self, mm: f32) -> f32 {
        mm * self.dpi / 25.4
    }
    fn size(&self) -> (u32, u32) {
        (self.px(self.page[0]).round().max(1.0) as u32, self.px(self.page[1]).round().max(1.0) as u32)
    }
    /// Feld für ein Bild und Höhe der Beschriftung darunter.
    fn cell(&self) -> (f32, f32, f32) {
        let (w, h) = self.size();
        let (m, g) = (self.px(self.margin), self.px(self.gap));
        let line = if self.names { self.px(4.5) } else { 0.0 };
        let cw = (w as f32 - 2.0 * m - g * (self.cols - 1) as f32) / self.cols as f32;
        let ch = (h as f32 - 2.0 * m - g * (self.rows - 1) as f32) / self.rows as f32 - line;
        (cw, ch, line)
    }
    pub fn fits(&self) -> bool {
        let (w, h) = self.size();
        let (cw, ch, _) = self.cell();
        size_ok(w, h) && cw >= 8.0 && ch >= 8.0
    }
    /// Seiten mit je einer Ebene für jedes Bild und jeden Namen.
    pub fn pages(&self, count: usize, mut load: impl FnMut(usize) -> Option<(String, PixelBuf)>) -> Vec<Document> {
        let (w, h) = self.size();
        let (m, g) = (self.px(self.margin), self.px(self.gap));
        let (cw, ch, line) = self.cell();
        let dark = self.back.iter().map(|v| *v as u32).sum::<u32>() < 384;
        let ink = if dark { [235, 235, 235, 255] } else { [40, 40, 40, 255] };
        let mut out: Vec<Document> = vec![];
        let mut slot = 0;
        for i in 0..count {
            let Some((name, p)) = load(i) else { continue };
            let per = (self.cols * self.rows) as usize;
            if slot % per == 0 {
                out.push(Document::new(w, h, self.dpi, Some([self.back[0], self.back[1], self.back[2], 255]), t("Hintergrund", "Background")));
            }
            let (c, r) = ((slot % per) as u32 % self.cols, (slot % per) as u32 / self.cols);
            slot += 1;
            let Some(d) = out.last_mut() else { continue };
            let (x, y) = (m + c as f32 * (cw + g), m + r as f32 * (ch + line + g));
            let (iw, ih) = fitted(p.w, p.h, cw, ch, false);
            let p = if (iw, ih) == (p.w, p.h) { p } else { resample(&p, iw, ih, Resample::Lanczos) };
            d.insert_above_active(Layer::raster(&*name, p, (x + (cw - iw as f32) / 2.0).round() as i32, (y + (ch - ih as f32) / 2.0).round() as i32));
            if self.names {
                let size = line * 0.62;
                // Zu lange Namen werden gekürzt, damit sie nicht ins Nachbarfeld laufen.
                let most = (cw / (size * 0.52)).max(4.0) as usize;
                let text = if name.chars().count() > most { format!("{}…", name.chars().take(most - 1).collect::<String>()) } else { name };
                let s = TextSpec { text: text.clone(), size, color: ink, align: TextAlign::Center, matrix: [1.0, 0.0, 0.0, 1.0, x + cw / 2.0, y + ch + line * 0.8], ..Default::default() };
                let mut l = Layer::new(&text, LayerKind::Text(s));
                l.rerender();
                d.insert_above_active(l);
            }
        }
        out
    }
}

/// Programm zum Daraufziehen: eine Aktion samt Ausgabe.
#[derive(Clone)]
pub struct Drop {
    pub action: usize,
    pub name: String,
    pub ext: &'static str,
    pub quality: f32,
    /// Ohne Ordner landet das Ergebnis neben dem Original.
    pub to: Option<PathBuf>,
}

pub enum SerialAsk {
    Process(BatchSetup),
    Contact(Contact),
    Fit { w: f32, h: f32, grow: bool },
    Drop(Drop),
    If { cond: Cond, yes: usize, no: usize, at: usize },
}
impl SerialAsk {
    pub fn title(&self) -> &'static str {
        match self {
            SerialAsk::Process(_) => t("Bildprozessor", "Image Processor"),
            SerialAsk::Contact(_) => t("Kontaktabzug", "Contact Sheet"),
            SerialAsk::Fit { .. } => t("Bild einpassen", "Fit Image"),
            SerialAsk::Drop(_) => t("Programm zum Daraufziehen", "Droplet"),
            SerialAsk::If { .. } => t("Bedingter Schritt", "Conditional Step"),
        }
    }
    pub fn step(&self) -> Option<Step> {
        match self {
            SerialAsk::Fit { w, h, grow } => Some(Step::Fit { w: w.round() as u32, h: h.round() as u32, grow: *grow }),
            _ => None,
        }
    }
}

/// Aufruf der eigenen Befehlszeile, der die gezogenen Dateien umwandelt.
pub fn drop_args(action: &Path, d: &Drop) -> Vec<String> {
    let mut v: Vec<String> = vec!["convert".into(), "--action".into(), action.display().to_string(), "--format".into(), d.ext.into(), "--quality".into(), format!("{:.0}", d.quality), "--unique".into()];
    match &d.to {
        Some(p) => v.extend(["--to".into(), p.display().to_string()]),
        None => v.push("--beside".into()),
    }
    v.push("--".into());
    v
}
/// Skript für macOS; `osacompile` macht daraus ein Programm, das Dateien annimmt.
pub fn script_mac(exe: &str, args: &[String]) -> String {
    let sh = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
    let line = std::iter::once(exe).chain(args.iter().map(String::as_str)).map(sh).collect::<Vec<_>>().join(" ");
    let lit = |s: &str| format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""));
    let hello = lit(t("Zieh Bilder oder Ordner auf dieses Symbol.", "Drag images or folders onto this icon."));
    format!("on run\n\tdisplay dialog {hello} buttons {{\"OK\"}} default button 1\nend run\n\non open theFiles\n\tset q to \"\"\n\trepeat with f in theFiles\n\t\tset q to q & \" \" & quoted form of POSIX path of f\n\tend repeat\n\ttry\n\t\tdo shell script {} & q\n\ton error m\n\t\tdisplay alert \"PixelFlop\" message m\n\tend try\nend open\n", lit(&line))
}
pub fn script_windows(exe: &str, args: &[String]) -> String {
    let q = |s: &str| format!("\"{}\"", s.replace('%', "%%"));
    let line = std::iter::once(exe).chain(args.iter().map(String::as_str)).map(q).collect::<Vec<_>>().join(" ");
    format!("@echo off\r\nchcp 65001 >nul\r\n{line} %*\r\nif errorlevel 1 pause\r\n")
}
pub fn script_linux(name: &str, exe: &str, args: &[String]) -> String {
    let q = |s: &str| {
        let e: String = s.chars().flat_map(|c| if "\"`$\\".contains(c) { vec!['\\', c] } else { vec![c] }).collect();
        // Die Datei selbst kennt noch einmal Rückstriche.
        format!("\"{}\"", e.replace('\\', "\\\\").replace('%', "%%"))
    };
    let line = std::iter::once(exe).chain(args.iter().map(String::as_str)).map(q).collect::<Vec<_>>().join(" ");
    format!("[Desktop Entry]\nType=Application\nName={name}\nIcon=pixelflop\nTerminal=false\nMimeType=image/png;image/jpeg;image/tiff;image/webp;\nExec={line} %F\n")
}

impl App {
    pub fn serial_cmd(&mut self, x: Extra) {
        let ask = |a: SerialAsk| Some(Dialog::Ask(Ask::Serial(a)));
        match x {
            Extra::Processor => {
                let Dialog::Batch(mut s) = crate::actions::batch_dialog(self) else { return };
                s.play = false;
                self.dialog = ask(SerialAsk::Process(s));
            }
            Extra::ContactSheet => self.dialog = ask(SerialAsk::Contact(self.ctx.data(|d| d.get_temp::<Contact>(Id::unique("last-contact"))).unwrap_or_default())),
            Extra::FitImage => {
                let Some(d) = self.d() else { return };
                self.dialog = ask(SerialAsk::Fit { w: d.doc.width as f32, h: d.doc.height as f32, grow: false });
            }
            Extra::Droplet => match self.actions.list.get(self.actions.sel) {
                Some(a) => self.dialog = ask(SerialAsk::Drop(Drop { action: self.actions.sel, name: a.name.clone(), ext: "jpg", quality: 90.0, to: None })),
                None => self.toast(t("Lege zuerst eine Aktion an.", "Create an action first.")),
            },
            Extra::Condition => {
                let Some(a) = self.actions.list.get(self.actions.sel) else {
                    self.toast(t("Lege zuerst eine Aktion an.", "Create an action first."));
                    return;
                };
                self.dialog = ask(SerialAsk::If { cond: Cond::Landscape, yes: 0, no: 0, at: a.items.len() });
            }
            Extra::ClipNew => {
                self.paste_how = PasteHow::New;
                self.run(Cmd::Paste);
            }
            Extra::OpenSmart => {
                let title = t("Als Smartobjekt öffnen", "Open as Smart Object");
                if let Some(p) = self.picker().set_title(title).add_filter(t("Alle Bildformate", "All image formats"), io::OPEN_EXT).pick_file() {
                    self.open_smart(p);
                }
            }
            _ => {}
        }
    }
    /// Neues Bild in der Größe der Datei, ihr Inhalt liegt als Smartobjekt darin.
    pub fn open_smart(&mut self, p: PathBuf) {
        let comp = self.compositor();
        self.spawn(t("Öffne", "Opening"), move || {
            let r = io::open(&p).map(|o| {
                let i = o.doc;
                let mut d = Document::new(i.width, i.height, i.dpi, None, "");
                (d.color, d.depth, d.info) = (i.color.clone(), i.depth, i.info.clone());
                // Eine Farbtabelle gilt nur für das Bild selbst.
                d.color.table = None;
                let l = d.smart_layer(&stem(&file_name(&p)), i, &comp);
                l.map(|l| {
                    d.select_layer(l.id);
                    d.layers = vec![l];
                    d
                })
            });
            Box::new(move |a: &mut App| match r {
                Ok(Some(d)) => a.add_doc(d, stem(&file_name(&p)), None, t("Öffnen", "Open")),
                Ok(None) => a.error(t("Dieses Bild ist leer.", "This image is empty.")),
                Err(e) => a.error(msg(e.message(de()))),
            })
        });
    }
    pub fn fit_image(&mut self, w: u32, h: u32, grow: bool) {
        let Some((ow, oh)) = self.d().map(|d| (d.doc.width, d.doc.height)) else { return };
        let (nw, nh) = fitted(ow, oh, w as f32, h as f32, grow);
        if (nw, nh) == (ow, oh) || !size_ok(nw, nh) {
            return;
        }
        self.edit(t("Bild einpassen", "Fit Image"), |d, _| {
            d.resize(nw, nh, Resample::Lanczos);
            true
        });
        self.refit(true);
    }

    pub fn serial_ui(&mut self, ui: &mut Ui, a: &mut SerialAsk) -> End {
        let actions: Vec<(usize, String)> = self.actions.list.iter().enumerate().map(|(i, a)| (i, a.name.clone())).collect();
        let acts: Vec<(usize, &str)> = actions.iter().map(|(i, n)| (*i, n.as_str())).collect();
        match a {
            SerialAsk::Process(s) => {
                folder(ui, t("Quelle", "Source"), t("Ordner mit Bildern", "Folder with Images"), &mut s.from);
                folder(ui, t("Ziel", "Destination"), t("Zielordner", "Destination Folder"), &mut s.to);
                let formats = [(BatchFormat::Flat(flat::Format::Jpeg), "JPEG"), (BatchFormat::Flat(flat::Format::Png), "PNG"), (BatchFormat::Flat(flat::Format::WebP), "WebP"), (BatchFormat::Flat(flat::Format::Tiff), "TIFF"), (BatchFormat::Psd, "PSD")];
                field(ui, t("Speichern als", "Save As"), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for (f, n) in formats {
                        let at = s.formats.iter().position(|x| *x == f);
                        if ui.add(Button::selectable(at.is_some(), n)).clicked() {
                            match at {
                                Some(i) => _ = s.formats.remove(i),
                                None => s.formats.push(f),
                            }
                        }
                    }
                });
                if s.formats.contains(&BatchFormat::Flat(flat::Format::Jpeg)) {
                    slider(ui, t("Qualität", "Quality"), &mut s.quality, 1.0..=100.0, "");
                }
                let mut on = s.fit.is_some();
                if ui.checkbox(&mut on, t("In Größe einpassen", "Resize to Fit")).changed() {
                    s.fit = on.then_some([1920, 1920]);
                }
                if let Some(f) = &mut s.fit {
                    field(ui, t("B × H", "W × H"), |ui| {
                        for v in f {
                            ui.add_sized(vec2(84.0, 24.0), DragValue::new(v).range(1..=30000).suffix(" px"));
                        }
                    });
                }
                ui.checkbox(&mut s.srgb, t("In sRGB umwandeln", "Convert to sRGB"));
                ui.add_enabled_ui(!acts.is_empty(), |ui| ui.checkbox(&mut s.play, t("Aktion ausführen", "Run Action")));
                if s.play {
                    field(ui, t("Aktion", "Action"), |ui| _ = choice(ui, "proc-action", &mut s.action, &acts, 200.0));
                }
                field(ui, "Copyright", |ui| _ = ui.add(TextEdit::singleline(&mut s.copyright).desired_width(200.0)));
                let n = s.from.as_ref().map_or(0, |d| images(d).len());
                hint(
                    ui,
                    &if s.formats.len() > 1 {
                        format!("{n} {}", t("Bilder. Jedes Format bekommt einen eigenen Unterordner, Vorhandenes bleibt.", "images. Each format gets its own subfolder, existing files stay."))
                    } else {
                        format!("{n} {}", t("Bilder. Vorhandene Dateien werden nicht überschrieben.", "images. Existing files are not overwritten."))
                    },
                );
                footer(ui, t("Ausführen", "Run"), n > 0 && s.to.is_some() && !s.formats.is_empty())
            }
            SerialAsk::Contact(c) => {
                folder(ui, t("Quelle", "Source"), t("Ordner mit Bildern", "Folder with Images"), &mut c.from);
                let pages = [([210.0, 297.0], "A4"), ([297.0, 210.0], t("A4 quer", "A4 Landscape")), ([297.0, 420.0], "A3"), ([420.0, 297.0], t("A3 quer", "A3 Landscape")), ([215.9, 279.4], "Letter"), ([100.0, 150.0], "10 × 15 cm")];
                field(ui, t("Seite", "Page"), |ui| {
                    choice(ui, "contact-page", &mut c.page, &pages, 120.0);
                    ui.add(DragValue::new(&mut c.dpi).range(36.0..=600.0).max_decimals(0).suffix(" dpi"));
                });
                field(ui, t("Spalten × Zeilen", "Columns × Rows"), |ui| {
                    ui.add_sized(vec2(60.0, 24.0), DragValue::new(&mut c.cols).range(1..=30));
                    ui.add_sized(vec2(60.0, 24.0), DragValue::new(&mut c.rows).range(1..=30));
                });
                slider(ui, t("Rand", "Margin"), &mut c.margin, 0.0..=50.0, "mm");
                slider(ui, t("Abstand", "Gutter"), &mut c.gap, 0.0..=30.0, "mm");
                field(ui, t("Hintergrund", "Background"), |ui| _ = color3_button(ui, &mut c.back, t("Hintergrundfarbe", "Background color")));
                ui.checkbox(&mut c.names, t("Dateinamen unter die Bilder", "File Names Below Images"));
                let n = c.from.as_ref().map_or(0, |d| images(d).len());
                let p = n.div_ceil((c.cols * c.rows) as usize);
                hint(ui, &format!("{n} {}, {p} {}", t("Bilder", "images"), t("Seiten", "pages")));
                footer(ui, t("Erstellen", "Create"), n > 0 && c.fits())
            }
            SerialAsk::Fit { w, h, grow } => {
                for (n, v) in [(t("Breite höchstens", "Max. Width"), &mut *w), (t("Höhe höchstens", "Max. Height"), &mut *h)] {
                    field(ui, n, |ui| _ = ui.add_sized(vec2(110.0, 24.0), DragValue::new(v).range(1.0..=30000.0).max_decimals(0).suffix(" px")));
                }
                ui.checkbox(grow, t("Kleinere Bilder vergrößern", "Enlarge Smaller Images"));
                if let Some(d) = self.d() {
                    let (nw, nh) = fitted(d.doc.width, d.doc.height, *w, *h, *grow);
                    hint(ui, &format!("{} × {} → {nw} × {nh} px", d.doc.width, d.doc.height));
                }
                footer(ui, "OK", true)
            }
            SerialAsk::Drop(d) => {
                field(ui, t("Aktion", "Action"), |ui| {
                    if choice(ui, "drop-action", &mut d.action, &acts, 180.0) {
                        d.name = actions[d.action].1.clone();
                    }
                });
                field(ui, t("Name", "Name"), |ui| _ = ui.add(TextEdit::singleline(&mut d.name).desired_width(180.0)));
                let list = [("jpg", "JPEG"), ("png", "PNG"), ("webp", "WebP"), ("tif", "TIFF"), ("psd", "PSD"), ("pixelflop", "PixelFlop")];
                field(ui, "Format", |ui| _ = choice(ui, "drop-ext", &mut d.ext, &list, 120.0));
                if d.ext == "jpg" {
                    slider(ui, t("Qualität", "Quality"), &mut d.quality, 1.0..=100.0, "");
                }
                let mut own = d.to.is_some();
                if ui.checkbox(&mut own, t("In einen festen Ordner speichern", "Save to a Fixed Folder")).changed() {
                    d.to = if own { rfd::FileDialog::new().pick_folder() } else { None };
                }
                if d.to.is_some() {
                    folder(ui, t("Ziel", "Destination"), t("Zielordner", "Destination Folder"), &mut d.to);
                }
                hint(ui, t("Es entsteht ein kleines Programm. Bilder und Ordner, die du darauf ziehst, durchlaufen die Aktion; die Originale bleiben unverändert.", "This creates a small program. Images and folders you drop onto it run through the action; the originals stay unchanged."));
                footer(ui, t("Speichern …", "Save…"), !d.name.trim().is_empty() && d.action < acts.len())
            }
            SerialAsk::If { cond, yes, no, at } => {
                let conds = Cond::all().map(|c| if let (Cond::Larger(_), Cond::Larger(_)) = (c, *cond) { *cond } else { c });
                let names = conds.map(|c| c.name());
                let list: Vec<(Cond, &str)> = conds.iter().zip(&names).map(|(c, n)| (*c, n.as_str())).collect();
                field(ui, t("Wenn", "If"), |ui| _ = choice(ui, "if-cond", cond, &list, 190.0));
                if let Cond::Larger(n) = cond {
                    field(ui, t("Pixel", "Pixels"), |ui| _ = ui.add_sized(vec2(110.0, 24.0), DragValue::new(n).range(1..=30000)));
                }
                let mut opts = vec![(0, t("Nichts tun", "Do nothing"))];
                opts.extend(acts.iter().map(|(i, n)| (i + 1, *n)));
                field(ui, t("dann", "then"), |ui| _ = choice(ui, "if-yes", yes, &opts, 190.0));
                field(ui, t("sonst", "else"), |ui| _ = choice(ui, "if-no", no, &opts, 190.0));
                let steps: Vec<String> = self.actions.list.get(self.actions.sel).map_or(vec![], |a| a.items.iter().map(|i| i.step.name()).collect());
                let end = t("Am Ende", "At the end");
                let places: Vec<(usize, &str)> = steps.iter().enumerate().map(|(i, s)| (i, s.as_str())).chain([(steps.len(), end)]).collect();
                field(ui, t("Einfügen vor", "Insert Before"), |ui| _ = choice(ui, "if-at", at, &places, 190.0));
                footer(ui, t("Einfügen", "Insert"), *yes + *no > 0)
            }
        }
    }
    pub fn serial_done(&mut self, a: SerialAsk) {
        match a {
            SerialAsk::Process(s) => self.start_batch(s),
            SerialAsk::Contact(c) => {
                self.ctx.data_mut(|d| d.insert_temp(Id::unique("last-contact"), c.clone()));
                self.contact(c);
            }
            SerialAsk::Fit { w, h, grow } => self.fit_image(w.round() as u32, h.round() as u32, grow),
            SerialAsk::Drop(d) => self.make_drop(d),
            SerialAsk::If { cond, yes, no, at } => {
                let name = |i: usize| i.checked_sub(1).and_then(|i| self.actions.list.get(i)).map(|a| a.name.clone());
                let s = Step::If { cond, yes: name(yes), no: name(no) };
                self.actions.insert(at, s);
            }
        }
    }
    pub fn contact(&mut self, c: Contact) {
        let Some(from) = c.from.clone() else { return };
        self.spawn(t("Kontaktabzug", "Contact Sheet"), move || {
            let files = images(&from);
            let mut bad = 0;
            let pages = c.pages(files.len(), |i| match io::open(&files[i]) {
                Ok(o) => Some((stem(&file_name(&files[i])), o.doc.plain(&Default::default()))),
                Err(_) => {
                    bad += 1;
                    None
                }
            });
            Box::new(move |a: &mut App| {
                let n = pages.len();
                for (i, d) in pages.into_iter().enumerate() {
                    let name = if n > 1 { format!("{} {}", t("Kontaktabzug", "Contact Sheet"), i + 1) } else { t("Kontaktabzug", "Contact Sheet").into() };
                    a.add_doc(d, name, None, t("Kontaktabzug", "Contact Sheet"));
                }
                if bad > 0 {
                    a.error(format!("{bad} {}", t("Dateien ließen sich nicht öffnen.", "files could not be opened.")));
                }
            })
        });
    }
    fn make_drop(&mut self, d: Drop) {
        let Some(act) = self.actions.list.get(d.action).cloned() else { return };
        let ext = if cfg!(target_os = "macos") { "app" } else if cfg!(windows) { "cmd" } else { "desktop" };
        let name = clean_name(&d.name);
        let Some(p) = rfd::FileDialog::new().set_title(t("Programm zum Daraufziehen", "Droplet")).set_file_name(format!("{name}.{ext}")).save_file().map(|p| with_ext(p, ext)) else { return };
        // Die Aktion liegt als Kopie bei den eigenen Daten, damit spätere Änderungen das Programm nicht stören.
        let Some(home) = dirs().map(|d| d.data.join("droplets")) else { return };
        let file = crate::actions::free_name(&home, &name, "pfactions");
        let data = serde_json::to_vec_pretty(&[act]).unwrap_or_default();
        if let Err(e) = std::fs::create_dir_all(&home).map_err(|e| e.to_string()).and_then(|()| write_atomic(&file, &data).map_err(|e| msg(e.message(de())))) {
            self.error(e);
            return;
        }
        let exe = crate::assist::exe().display().to_string();
        let r = write_drop(&p, &name, &exe, &drop_args(&file, &d));
        match r {
            Ok(()) => self.toast(format!("{} {}", t("Gespeichert:", "Saved:"), file_name(&p))),
            Err(e) => self.error(format!("{} {e}", t("Speichern fehlgeschlagen.", "Saving failed."))),
        }
    }
}

#[cfg(target_os = "macos")]
fn write_drop(p: &Path, _name: &str, exe: &str, args: &[String]) -> Result<(), String> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut c = Command::new("/usr/bin/osacompile").arg("-o").arg(p).arg("-").stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    if let Some(mut i) = c.stdin.take() {
        i.write_all(script_mac(exe, args).as_bytes()).map_err(|e| e.to_string())?;
    }
    let o = c.wait_with_output().map_err(|e| e.to_string())?;
    if o.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&o.stderr).trim().into()) }
}
#[cfg(windows)]
fn write_drop(p: &Path, _name: &str, exe: &str, args: &[String]) -> Result<(), String> {
    std::fs::write(p, script_windows(exe, args)).map_err(|e| e.to_string())
}
#[cfg(all(unix, not(target_os = "macos")))]
fn write_drop(p: &Path, name: &str, exe: &str, args: &[String]) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(p, script_linux(name, exe, args)).and_then(|()| std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755))).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn droplets_quote_paths_for_every_system() {
        let d = Drop { action: 0, name: "a".into(), ext: "jpg", quality: 80.0, to: Some("/Bilder/Jan's \"Fotos\" 100%".into()) };
        let a = drop_args(Path::new("/x/y z.pfactions"), &d);
        let m = script_mac("/Applications/Pixel Flop", &a);
        assert!(m.contains("'/Applications/Pixel Flop' 'convert'") && m.contains(r#"Jan'\\''s \"Fotos\" 100%'"#), "{m}");
        assert!(script_windows("C:\\P F\\x.exe", &a).contains("100%%\" \"--\" %*"));
        let l = script_linux("a", "/opt/x", &a);
        assert!(l.contains(r#"\\"Fotos\\" 100%%" "--" %F"#), "{l}");
    }
    #[test]
    fn contact_sheets_fill_page_after_page() {
        let c = Contact { cols: 2, rows: 2, dpi: 50.0, ..Default::default() };
        assert!(c.fits());
        let p = c.pages(6, |i| (i != 2).then(|| (format!("Bild {i}"), PixelBuf::filled(300, 200, [i as u8 * 40, 0, 0, 255]))));
        assert_eq!(p.len(), 2);
        // Hintergrund, dazu je Bild eine Ebene und ein Name.
        assert_eq!((p[0].layers.len(), p[1].layers.len()), (9, 3));
        assert!(p[0].layers.iter().all(|l| p[0].rect().union(&l.rect()) == p[0].rect()));
    }
    #[test]
    fn fitting_keeps_proportions() {
        assert_eq!(fitted(4000, 3000, 800.0, 800.0, false), (800, 600));
        assert_eq!(fitted(100, 50, 800.0, 800.0, false), (100, 50));
        assert_eq!(fitted(100, 50, 800.0, 200.0, true), (400, 200));
    }
}
