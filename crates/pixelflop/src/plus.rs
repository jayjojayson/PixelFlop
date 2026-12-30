//! Farbtabellen, Datei-Informationen, Messen und Variablen: Befehle samt ihren Dialogen.

use crate::actions::Step;
use crate::app::App;
use crate::dialogs::{Dialog, End, field, footer};
use crate::extras::clean_name;
use crate::files::{encode_file, file_name, stem, with_ext};
use crate::lang::{de, msg, t};
use crate::more::{Ask, Extra};
use crate::theme::{semibold, tk};
use crate::widgets::*;
use eframe::egui::*;
use pixelflop_core::buffer::PixelBuf;
use pixelflop_core::dataset::{DataSet, Var, VarKind, Variables, kind_for, table};
use pixelflop_core::document::{Document, Measured, Scale};
use pixelflop_core::io::{self, flat, write_atomic};
use pixelflop_core::meta::FileInfo;
use pixelflop_core::palette::{Dither, Dot, Rgb, Screen, Source, Table};
use std::path::{Path, PathBuf};

pub enum PlusAsk {
    Indexed { src: Source, count: usize, how: Dither, amount: f32 },
    Bitmap { dpi: f32, how: usize, lpi: f32, angle: f32, dot: Dot },
    Colors { list: Vec<Rgb>, sel: usize },
    Trap { px: f32 },
    /// Datei-Informationen; die Stichwörter stehen durch Komma getrennt im Feld.
    Info(Box<FileInfo>, String),
    Scale(Scale),
    Log,
    Vars { v: Variables, tab: usize, sel: usize },
    /// Zielordner und Format für alle Datensätze.
    Sets { to: Option<PathBuf>, ext: &'static str },
}
impl PlusAsk {
    pub fn title(&self) -> &'static str {
        match self {
            PlusAsk::Indexed { .. } => t("Indizierte Farben", "Indexed Color"),
            PlusAsk::Bitmap { .. } => "Bitmap",
            PlusAsk::Colors { .. } => t("Farbtabelle", "Color Table"),
            PlusAsk::Trap { .. } => t("Überfüllung", "Trapping"),
            PlusAsk::Info(..) => t("Datei-Informationen", "File Info"),
            PlusAsk::Scale(_) => t("Maßstab", "Measurement Scale"),
            PlusAsk::Log => t("Messprotokoll", "Measurement Log"),
            PlusAsk::Vars { .. } => t("Variablen und Datensätze", "Variables and Data Sets"),
            PlusAsk::Sets { .. } => t("Datensätze exportieren", "Export Data Sets"),
        }
    }
    pub fn width(&self) -> f32 {
        match self {
            PlusAsk::Log => 640.0,
            PlusAsk::Vars { .. } => 540.0,
            PlusAsk::Info(..) => 440.0,
            _ => 330.0,
        }
    }
    /// Die Eingabetaste gehört hier den Feldern.
    pub fn typing(&self) -> bool {
        matches!(self, PlusAsk::Info(..) | PlusAsk::Vars { .. } | PlusAsk::Log)
    }
    /// Der Dialog als Schritt einer Aktion.
    pub fn step(&self) -> Option<Step> {
        Some(match self {
            PlusAsk::Indexed { src, count, how, amount } => Step::Indexed { src: *src, count: *count, how: *how, amount: *amount },
            PlusAsk::Bitmap { dpi, how, lpi, angle, dot } => Step::Bitmap { dpi: *dpi, how: screen(*how, *lpi, *angle, *dot) },
            PlusAsk::Trap { px } => Step::Trap(px.round() as u32),
            // Eine Aktion soll fremde Aufnahmedaten nicht überschreiben.
            PlusAsk::Info(i, keys) => Step::Info(Box::new(FileInfo { shot: None, keywords: words(keys), ..(**i).clone() })),
            _ => return None,
        })
    }
    /// Wirkung im Bild sichtbar lassen.
    pub fn floats(&self) -> bool {
        matches!(self, PlusAsk::Colors { .. })
    }
}

fn screen(how: usize, lpi: f32, angle: f32, dot: Dot) -> Screen {
    match how {
        0 => Screen::Threshold,
        1 => Screen::Diffusion,
        2 => Screen::Pattern,
        _ => Screen::Halftone { lpi, angle, dot },
    }
}
fn words(s: &str) -> Vec<String> {
    s.split([',', ';']).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
}

pub fn dithers() -> [(Dither, &'static str); 4] {
    [(Dither::None, t("Keins", "None")), (Dither::Diffusion, t("Diffusion", "Diffusion")), (Dither::Pattern, t("Muster", "Pattern")), (Dither::Noise, t("Rauschen", "Noise"))]
}
fn text(ui: &mut Ui, name: &str, v: &mut String, w: f32) {
    field(ui, name, |ui| _ = ui.add(TextEdit::singleline(v).desired_width(w)));
}
fn units() -> [&'static str; 7] {
    ["px", "µm", "mm", "cm", "m", "km", "in"]
}
fn kinds() -> [(VarKind, &'static str); 3] {
    [(VarKind::Text, t("Text", "Text")), (VarKind::Image, t("Bild", "Image")), (VarKind::Visible, t("Sichtbarkeit", "Visibility"))]
}
/// Holt ein Bild für einen Datensatz.
pub fn picture(path: &str) -> Option<PixelBuf> {
    let o = io::open(Path::new(path)).ok()?;
    Some(o.doc.plain(&Default::default()))
}

impl App {
    pub fn plus_cmd(&mut self, x: Extra) {
        let ask = |a: PlusAsk| Some(Dialog::Ask(Ask::Plus(a)));
        let Some(d) = self.d() else { return };
        match x {
            Extra::Indexed => self.dialog = ask(PlusAsk::Indexed { src: Source::Adaptive, count: 256, how: Dither::Diffusion, amount: 75.0 }),
            Extra::Bitmap => self.dialog = ask(PlusAsk::Bitmap { dpi: d.doc.dpi, how: 1, lpi: 20.0, angle: 45.0, dot: Dot::Round }),
            Extra::ColorTable => match d.doc.color.table.as_ref().filter(|t| !t.bitmap) {
                Some(c) => self.dialog = ask(PlusAsk::Colors { list: c.colors.clone(), sel: 0 }),
                None => self.toast(t("Eine Farbtabelle haben nur Bilder mit indizierten Farben.", "Only images with indexed color have a color table.")),
            },
            Extra::Trap => {
                if d.doc.color.is_cmyk() {
                    self.dialog = ask(PlusAsk::Trap { px: 1.0 });
                } else {
                    self.toast(t("Überfüllung gibt es nur in CMYK-Bildern.", "Trapping is only available for CMYK images."));
                }
            }
            Extra::FileInfo => self.dialog = ask(PlusAsk::Info(Box::new(d.doc.info.clone()), d.doc.info.keywords.join(", "))),
            Extra::SetScale => {
                let line = self.ruler.map(|(a, b)| (b[0] - a[0]).hypot(b[1] - a[1])).filter(|l| *l >= 1.0);
                let old = d.doc.scale.clone();
                // Ohne gemessene Strecke bietet sich die Druckgröße an.
                let s = match (line, old) {
                    (Some(px), o) => Scale { px, length: 1.0, unit: o.map_or("mm".into(), |o| o.unit) },
                    (None, Some(o)) => o,
                    (None, None) => Scale { px: d.doc.dpi / 2.54, length: 1.0, unit: "cm".into() },
                };
                self.dialog = ask(PlusAsk::Scale(s));
            }
            Extra::Measure => self.measure(),
            Extra::MeasureLog => self.dialog = ask(PlusAsk::Log),
            Extra::Variables => self.dialog = ask(PlusAsk::Vars { v: d.doc.variables.clone(), tab: 0, sel: 0 }),
            Extra::ExportSets => {
                if d.doc.variables.sets.is_empty() {
                    self.toast(t("Lege zuerst Variablen und Datensätze an.", "Create variables and data sets first."));
                } else {
                    self.dialog = ask(PlusAsk::Sets { to: None, ext: "png" });
                }
            }
            _ => {}
        }
    }

    /// Hält Auswahl, Strecke oder Zählungen im Protokoll fest, je nachdem, was es gerade gibt.
    pub fn measure(&mut self) {
        let Some(d) = self.d() else { return };
        let doc = &d.doc;
        let n = doc.measured.len() + 1;
        let ruler = self.ruler.filter(|(a, b)| (b[0] - a[0]).hypot(b[1] - a[1]) >= 0.5);
        let line = self.tool == crate::tools::Tool::Ruler || doc.selection.is_none();
        let list: Vec<Measured> = if let (Some((a, b)), true) = (ruler, line) {
            vec![doc.measure_line(a, b, format!("{} {n}", t("Strecke", "Line")))]
        } else if self.tool != crate::tools::Tool::Count && doc.selection.is_some() {
            let seen = d.comp.view(doc, doc.selection_bounds(), &Default::default());
            doc.measure_selection(&seen, format!("{} {n}", t("Auswahl", "Selection"))).into_iter().collect()
        } else {
            doc.tallies.iter().filter(|c| !c.points.is_empty()).map(|c| Measured { name: c.name.clone(), count: c.points.len() as u32, ..Default::default() }).collect()
        };
        if list.is_empty() {
            self.toast(t("Zum Messen einen Bereich auswählen, mit dem Lineal eine Strecke ziehen oder Stellen zählen.", "To measure, select an area, drag a line with the ruler or count spots."));
            return;
        }
        self.edit(t("Messen", "Measure"), |d, _| {
            d.measured.extend(list);
            true
        });
        self.dialog = Some(Dialog::Ask(Ask::Plus(PlusAsk::Log)));
    }

    pub fn to_indexed(&mut self, src: Source, count: usize, how: Dither, amount: f32) {
        let custom: Vec<Rgb> = self.set.swatches.clone();
        self.edit(t("Indizierte Farben", "Indexed Color"), |d, c| {
            let p = d.plain(c);
            let table = Table::make(src, count, &p, &custom);
            d.to_indexed(c, table, how, amount / 100.0, t("Bild", "Image"));
            true
        });
    }
    pub fn to_bitmap(&mut self, dpi: f32, how: Screen) {
        if self.edit("Bitmap", |d, c| {
            d.to_bitmap(c, dpi, how, t("Bild", "Image"));
            true
        }) {
            self.refit(true);
        }
    }
    pub fn trap(&mut self, px: u32) {
        if !self.edit(t("Überfüllung", "Trapping"), |d, c| d.trap(c, px, t("Überfüllt", "Trapped"))) {
            self.toast(t("Überfüllung gibt es nur in CMYK-Bildern.", "Trapping is only available for CMYK images."));
        }
    }

    pub fn plus_ui(&mut self, ui: &mut Ui, a: &mut PlusAsk) -> End {
        let k = tk();
        match a {
            PlusAsk::Indexed { src, count, how, amount } => {
                let list = [
                    (Source::Adaptive, t("Aus dem Bild", "Adaptive")),
                    (Source::Uniform, t("Gleichmäßig", "Uniform")),
                    (Source::Web, t("Webfarben", "Web Colors")),
                    (Source::Grays, t("Graustufen", "Grays")),
                    (Source::Custom, t("Eigene Farbfelder", "Own Swatches")),
                ];
                field(ui, t("Palette", "Palette"), |ui| _ = choice(ui, "idx-src", src, &list, 170.0));
                if !matches!(src, Source::Web | Source::Custom) {
                    field(ui, t("Farben", "Colors"), |ui| {
                        ui.add_sized(vec2(70.0, 24.0), DragValue::new(count).range(2..=256));
                        for n in [16, 64, 256] {
                            if ui.add(Button::selectable(*count == n, n.to_string())).clicked() {
                                *count = n;
                            }
                        }
                    });
                }
                field(ui, "Dithering", |ui| _ = choice(ui, "idx-dither", how, &dithers(), 170.0));
                if *how != Dither::None {
                    slider(ui, t("Stärke", "Strength"), amount, 0.0..=100.0, "%");
                }
                hint(ui, t("Alle Ebenen werden zu einer. Danach enthält das Bild nur noch die Farben der Tabelle.", "All layers become one. Afterwards the image only holds the colors of the table."));
                footer(ui, t("Umwandeln", "Convert"), true)
            }
            PlusAsk::Bitmap { dpi, how, lpi, angle, dot } => {
                field(ui, t("Auflösung", "Resolution"), |ui| _ = ui.add_sized(vec2(110.0, 24.0), DragValue::new(dpi).range(1.0..=4800.0).max_decimals(0).suffix(" dpi")));
                let list = [(0, t("Schwellenwert 50 %", "50% Threshold")), (1, t("Diffusion", "Diffusion")), (2, t("Muster", "Pattern")), (3, t("Druckraster", "Halftone Screen"))];
                field(ui, t("Verfahren", "Method"), |ui| _ = choice(ui, "bmp-how", how, &list, 170.0));
                if *how == 3 {
                    let dots = [(Dot::Round, t("Rund", "Round")), (Dot::Diamond, t("Raute", "Diamond")), (Dot::Line, t("Linie", "Line")), (Dot::Square, t("Quadrat", "Square")), (Dot::Cross, t("Kreuz", "Cross"))];
                    field(ui, t("Form", "Shape"), |ui| _ = choice(ui, "bmp-dot", dot, &dots, 170.0));
                    slider(ui, t("Linien je Zoll", "Lines per inch"), lpi, 1.0..=200.0, "");
                    slider(ui, t("Winkel", "Angle"), angle, -90.0..=90.0, "°");
                }
                hint(ui, t("Das Bild besteht danach nur aus schwarzen und weißen Punkten auf einer Ebene.", "Afterwards the image consists of black and white dots on one layer."));
                footer(ui, t("Umwandeln", "Convert"), true)
            }
            PlusAsk::Colors { list, sel } => {
                let mut ch = false;
                let cols = 16;
                let size = ((ui.available_width() - 15.0 * 2.0) / cols as f32).floor();
                ui.spacing_mut().item_spacing = vec2(2.0, 2.0);
                for (r, row) in list.chunks(cols).enumerate() {
                    ui.horizontal(|ui| {
                        for (i, c) in row.iter().enumerate() {
                            let n = r * cols + i;
                            let s = swatch(ui, rgb(*c), Vec2::splat(size), &format!("{} {n}: #{:02x}{:02x}{:02x}", t("Farbe", "Color"), c[0], c[1], c[2]));
                            if n == *sel {
                                ui.painter().rect_stroke(s.rect, 2.0, Stroke::new(2.0, k.accent), StrokeKind::Outside);
                            }
                            if s.clicked() {
                                *sel = n;
                            }
                        }
                    });
                }
                ui.spacing_mut().item_spacing = vec2(8.0, 7.0);
                if let Some(c) = list.get_mut(*sel) {
                    field(ui, &format!("{} {sel}", t("Farbe", "Color")), |ui| ch |= color3_button(ui, c, t("Farbe ändern", "Change color")));
                }
                ui.horizontal(|ui| {
                    if ui.button(t("Laden …", "Load…")).clicked() {
                        let f = self.picker().add_filter(t("Farbtabellen", "Color tables"), &["act", "gpl", "pal", "txt", "hex"]).pick_file();
                        match f.map(|p| std::fs::read(p).ok().and_then(|b| read_table(&b))) {
                            Some(Some(v)) => (*list, *sel, ch) = (v, 0, true),
                            Some(None) => self.error(t("Das ist keine lesbare Farbtabelle.", "This is not a readable color table.")),
                            None => {}
                        }
                    }
                    if ui.button(t("Sichern …", "Save…")).clicked() {
                        if let Some(p) = self.picker().add_filter(t("Farbtabelle", "Color table"), &["act"]).set_file_name("farben.act").save_file() {
                            if let Err(e) = write_atomic(&with_ext(p, "act"), &write_table(list)) {
                                self.error(msg(e.message(de())));
                            }
                        }
                    }
                });
                if ch {
                    let new = list.clone();
                    if let Some(d) = self.dm() {
                        // Immer vom Ausgangsbild aus, sonst verschmelzen Farben, die kurz gleich waren.
                        d.doc = d.hist.now().clone();
                        d.doc.recolor(new);
                        d.touch_all();
                    }
                }
                footer(ui, "OK", true)
            }
            PlusAsk::Trap { px } => {
                slider(ui, t("Breite", "Width"), px, 1.0..=10.0, "px");
                hint(ui, t("Hellere Druckfarben reichen ein Stück unter die dunkleren, damit bei ungenauem Druck kein Papier durchblitzt. Alle Ebenen werden zu einer.", "Lighter inks reach a little under darker ones, so no paper shows through when printing is slightly off. All layers become one."));
                footer(ui, "OK", true)
            }
            PlusAsk::Info(i, keys) => {
                text(ui, t("Titel", "Title"), &mut i.title, 280.0);
                text(ui, t("Urheber", "Author"), &mut i.author, 280.0);
                field(ui, t("Beschreibung", "Description"), |ui| _ = ui.add(TextEdit::multiline(&mut i.caption).desired_width(280.0).desired_rows(3)));
                text(ui, t("Stichwörter", "Keywords"), keys, 280.0);
                text(ui, "Copyright", &mut i.copyright, 280.0);
                text(ui, t("Webadresse", "Web Address"), &mut i.url, 280.0);
                field(ui, t("Bewertung", "Rating"), |ui| {
                    for n in 1..=5u8 {
                        let s = if n <= i.rating { "★" } else { "☆" };
                        let r = ui.add(Button::new(RichText::new(s).size(17.0).color(if n <= i.rating { k.accent2 } else { k.muted })).frame(false)).on_hover_text(format!("{n} {}", t("von 5", "of 5")));
                        if r.clicked() {
                            i.rating = if i.rating == n { 0 } else { n };
                        }
                    }
                });
                let mut drop = false;
                if let Some(s) = &i.shot {
                    section(ui, t("Aufnahme", "Shot"));
                    let time = if s.time > 0.0 && s.time < 1.0 { format!("1/{:.0} s", 1.0 / s.time) } else { format!("{} s", s.time) };
                    let some = |v: f64, f: String| (v > 0.0).then_some(f);
                    let rows = [
                        (t("Kamera", "Camera"), Some(format!("{} {}", s.make, s.model).trim().to_string())),
                        (t("Objektiv", "Lens"), Some(s.lens.clone())),
                        (t("Zeitpunkt", "Taken"), Some(s.taken.clone())),
                        (t("Belichtung", "Exposure"), some(s.time, time)),
                        (t("Blende", "Aperture"), some(s.aperture, format!("f/{:.1}", s.aperture))),
                        ("ISO", some(s.iso as f64, s.iso.to_string())),
                        (t("Brennweite", "Focal Length"), some(s.focal, format!("{:.0} mm", s.focal))),
                        (t("Ort", "Location"), s.place.map(|p| format!("{:.5}, {:.5}", p[0], p[1]))),
                    ];
                    for (n, v) in rows {
                        if let Some(v) = v.filter(|v| !v.is_empty()) {
                            field(ui, n, |ui| _ = ui.label(v));
                        }
                    }
                    drop = ui.button(t("Aufnahmedaten entfernen", "Remove Shot Data")).on_hover_text(t("Kamera, Zeitpunkt und Ort stehen dann nicht mehr in der Datei.", "Camera, time and location will no longer be in the file.")).clicked();
                }
                if drop {
                    i.shot = None;
                }
                footer(ui, "OK", true)
            }
            PlusAsk::Scale(s) => {
                field(ui, t("Pixel", "Pixels"), |ui| _ = ui.add_sized(vec2(110.0, 24.0), DragValue::new(&mut s.px).range(0.01..=1e6).max_decimals(2).suffix(" px")));
                field(ui, t("entsprechen", "equal"), |ui| {
                    ui.add_sized(vec2(110.0, 24.0), DragValue::new(&mut s.length).range(0.0001..=1e6).max_decimals(4));
                    let mut u = units().iter().position(|u| *u == s.unit).unwrap_or(2);
                    let list: Vec<(usize, &str)> = units().into_iter().enumerate().collect();
                    if choice(ui, "scale-unit", &mut u, &list, 60.0) {
                        s.unit = units()[u].into();
                    }
                });
                hint(ui, &format!("1 px = {:.4} {}", s.per_px(), s.unit));
                hint(ui, t("Tipp: Erst mit dem Lineal eine bekannte Strecke ziehen, dann steht ihre Länge hier schon.", "Tip: drag a known distance with the ruler first, then its length is already filled in."));
                footer(ui, "OK", s.px > 0.0 && s.length > 0.0)
            }
            PlusAsk::Log => self.log_ui(ui),
            PlusAsk::Vars { v, tab, sel } => self.vars_ui(ui, v, tab, sel),
            PlusAsk::Sets { to, ext } => {
                let n = self.d().map_or(0, |d| d.doc.variables.sets.len());
                folder(ui, t("Ziel", "Destination"), t("Zielordner", "Destination Folder"), to);
                let list = [("png", "PNG"), ("jpg", "JPEG"), ("webp", "WebP"), ("tif", "TIFF"), ("pdf", "PDF"), ("psd", "PSD"), (pixelflop_core::io::OWN, "PixelFlop")];
                field(ui, "Format", |ui| _ = choice(ui, "sets-ext", ext, &list, 130.0));
                hint(ui, &format!("{n} {}", t("Dateien, benannt nach den Datensätzen. Vorhandene werden nicht überschrieben.", "files, named after the data sets. Existing ones are not overwritten.")));
                footer(ui, t("Exportieren", "Export"), to.is_some() && n > 0)
            }
        }
    }

    fn log_ui(&mut self, ui: &mut Ui) -> End {
        let k = tk();
        let Some(list) = self.d().map(|d| d.doc.measured.clone()) else { return End::Cancel };
        let head = [t("Name", "Name"), t("Anzahl", "Count"), t("Länge", "Length"), t("Winkel", "Angle"), t("Fläche", "Area"), t("Umfang", "Perimeter"), t("B × H", "W × H"), t("Grau Ø", "Gray Avg")];
        let mut del = None;
        ScrollArea::vertical().max_height(320.0).auto_shrink([false, true]).show(ui, |ui| {
            Grid::new("log").num_columns(9).striped(true).spacing(vec2(12.0, 5.0)).show(ui, |ui| {
                for h in head {
                    ui.label(RichText::new(h).font(semibold(11.5)).color(k.muted));
                }
                ui.end_row();
                let f = |v: Option<f32>, u: &str| v.map_or("–".into(), |v| format!("{v:.2} {u}"));
                for (i, m) in list.iter().enumerate() {
                    ui.label(&m.name);
                    ui.label(m.count.to_string());
                    ui.label(f(m.length, &m.unit));
                    ui.label(f(m.angle, "°"));
                    ui.label(f(m.area, &format!("{}²", m.unit)));
                    ui.label(f(m.perimeter, &m.unit));
                    ui.label(if m.w > 0.0 || m.h > 0.0 { format!("{:.1} × {:.1}", m.w, m.h) } else { "–".into() });
                    ui.label(m.gray.map_or("–".into(), |g| format!("{:.0}", g[1])));
                    if icon_button(ui, crate::icons::Icon::Close, 18.0, false, t("Zeile entfernen", "Remove row")).clicked() {
                        del = Some(i);
                    }
                    ui.end_row();
                }
            });
        });
        if list.is_empty() {
            hint(ui, t("Noch nichts gemessen. Wähle einen Bereich aus oder ziehe eine Strecke und rufe „Messen“ auf.", "Nothing measured yet. Select an area or drag a line, then choose Measure."));
        }
        if let Some(i) = del {
            self.tweak(t("Messprotokoll ändern", "Change Measurement Log"), |d| _ = d.measured.remove(i));
        }
        let mut end = End::Open;
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.add_enabled_ui(!list.is_empty(), |ui| {
                if ui.button(t("Als Tabelle sichern …", "Save as Table…")).clicked() {
                    self.save_log();
                }
                if ui.button(t("Leeren", "Clear")).clicked() {
                    self.tweak(t("Messprotokoll ändern", "Change Measurement Log"), |d| d.measured.clear());
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if primary(ui, t("Schließen", "Close")).clicked() {
                    end = End::Cancel;
                }
            });
        });
        end
    }
    fn save_log(&mut self) {
        let Some((s, name)) = self.d().map(|d| {
            let head = [t("Name", "Name"), t("Anzahl", "Count"), t("Länge", "Length"), t("Winkel", "Angle"), t("Fläche", "Area"), t("Umfang", "Perimeter"), t("Breite", "Width"), t("Höhe", "Height"), t("Grau min", "Gray Min"), t("Grau Ø", "Gray Avg"), t("Grau max", "Gray Max"), t("Einheit", "Unit")];
            (d.doc.measured_csv(&head), format!("{} {}.csv", stem(&d.title), t("Messung", "measurements")))
        }) else {
            return;
        };
        let Some(p) = self.picker().add_filter("CSV", &["csv"]).set_file_name(name).save_file().map(|p| with_ext(p, "csv")) else { return };
        // Mit Kennung am Anfang erkennen Tabellenprogramme die Umlaute.
        self.wrote(&p, write_atomic(&p, format!("\u{feff}{s}").as_bytes()));
    }
    pub fn wrote(&mut self, p: &Path, r: io::Result<()>) {
        match r {
            Ok(()) => self.toast(format!("{} {}", t("Gespeichert:", "Saved:"), file_name(p))),
            Err(e) => self.error(msg(e.message(de()))),
        }
    }

    fn vars_ui(&mut self, ui: &mut Ui, v: &mut Variables, tab: &mut usize, sel: &mut usize) -> End {
        let k = tk();
        ui.horizontal(|ui| {
            for (i, n) in [t("Variablen", "Variables"), t("Datensätze", "Data Sets")].into_iter().enumerate() {
                if ui.add(Button::selectable(*tab == i, n)).clicked() {
                    *tab = i;
                }
            }
        });
        ui.add_space(4.0);
        if *tab == 0 {
            hint(ui, t("Kreuze an, was sich von Datensatz zu Datensatz ändern soll.", "Check what should change from data set to data set."));
            let layers: Vec<(u64, String, VarKind)> = self.d().map_or(vec![], |d| d.doc.all_layers().iter().rev().map(|l| (l.id, l.name.clone(), kind_for(l))).collect());
            ScrollArea::vertical().max_height(300.0).auto_shrink([false, true]).show(ui, |ui| {
                for (id, name, kind) in layers {
                    ui.horizontal(|ui| {
                        let at = v.vars.iter().position(|x| x.layer == id);
                        let mut on = at.is_some();
                        let w = 190.0;
                        if ui.add_sized(vec2(w, 24.0), |ui: &mut Ui| crate::widgets::tick(ui, &mut on, &name)).changed() {
                            match at {
                                Some(i) => {
                                    v.vars.remove(i);
                                    v.sets.iter_mut().filter(|s| i < s.values.len()).for_each(|s| _ = s.values.remove(i));
                                }
                                None => {
                                    v.vars.push(Var { name: name.clone(), layer: id, kind });
                                    v.sets.iter_mut().for_each(|s| s.values.push(String::new()));
                                }
                            }
                        }
                        if let Some(x) = v.vars.iter_mut().find(|x| x.layer == id) {
                            ui.add(TextEdit::singleline(&mut x.name).desired_width(140.0)).on_hover_text(t("Name der Spalte", "Column name"));
                            // Was die Ebene hergibt, dazu geht immer die Sichtbarkeit.
                            let list: Vec<_> = kinds().into_iter().filter(|o| o.0 == kind || o.0 == VarKind::Visible).collect();
                            choice(ui, &format!("var-{id}"), &mut x.kind, &list, 110.0);
                        }
                    });
                }
            });
        } else {
            ui.horizontal(|ui| {
                if ui.button(t("Tabelle laden …", "Load Table…")).clicked() {
                    if let Some(p) = self.picker().add_filter(t("Tabelle", "Table"), &["csv", "tsv", "txt"]).pick_file() {
                        if let Some(d) = self.d() {
                            let mut doc = d.doc.clone();
                            doc.variables = v.clone();
                            match load_sets(&mut doc, &p) {
                                Some(_) => (*v, *sel) = (doc.variables, 0),
                                None => self.error(t("Keine Spalte passt zu einer Variablen oder Ebene. Die erste Zeile muss die Namen enthalten.", "No column matches a variable or layer. The first row must hold the names.")),
                            }
                        }
                    }
                }
                ui.add_enabled_ui(!v.vars.is_empty(), |ui| {
                    if ui.button(t("Vorlage sichern …", "Save Template…")).on_hover_text(t("Tabelle mit den passenden Spalten zum Ausfüllen", "Table with the matching columns to fill in")).clicked() {
                        if let Some(p) = self.picker().add_filter("CSV", &["csv"]).set_file_name("daten.csv").save_file().map(|p| with_ext(p, "csv")) {
                            let s = table(v, t("Name", "Name"));
                            self.wrote(&p, write_atomic(&p, format!("\u{feff}{s}").as_bytes()));
                        }
                    }
                    if ui.button("+").on_hover_text(t("Neuer Datensatz", "New Data Set")).clicked() {
                        let n = v.sets.len() + 1;
                        let values = v.sets.get(*sel).map_or(vec![String::new(); v.vars.len()], |s| s.values.clone());
                        v.sets.push(DataSet { name: format!("{} {n}", t("Datensatz", "Data Set")), values });
                        *sel = n - 1;
                    }
                });
                if ui.add_enabled(*sel < v.sets.len(), Button::new("−")).on_hover_text(t("Datensatz löschen", "Delete Data Set")).clicked() {
                    v.sets.remove(*sel);
                    *sel = sel.saturating_sub(1);
                }
            });
            ui.add_space(4.0);
            let names: Vec<(usize, String)> = v.sets.iter().enumerate().map(|(i, s)| (i, s.name.clone())).collect();
            let list: Vec<(usize, &str)> = names.iter().map(|(i, n)| (*i, n.as_str())).collect();
            if list.is_empty() {
                hint(ui, t("Noch keine Datensätze. Lade eine Tabelle oder lege mit + einen an.", "No data sets yet. Load a table or add one with +."));
            } else {
                field(ui, t("Datensatz", "Data Set"), |ui| {
                    choice(ui, "set", sel, &list, 190.0);
                    ui.label(RichText::new(format!("{} / {}", *sel + 1, list.len())).color(k.muted));
                });
            }
            if let Some(s) = v.sets.get_mut(*sel) {
                text(ui, t("Name", "Name"), &mut s.name, 260.0);
                s.values.resize(v.vars.len(), String::new());
                for (x, val) in v.vars.iter().zip(&mut s.values) {
                    field(ui, &x.name, |ui| match x.kind {
                        VarKind::Visible => {
                            let mut on = !matches!(val.trim().to_lowercase().as_str(), "" | "0" | "false" | "nein" | "no" | "falsch");
                            if tick(ui, &mut on, t("sichtbar", "visible")).changed() {
                                *val = if on { "1" } else { "0" }.into();
                            }
                        }
                        VarKind::Text => _ = ui.add(TextEdit::singleline(val).desired_width(300.0)),
                        VarKind::Image => {
                            ui.add(TextEdit::singleline(val).desired_width(220.0));
                            if ui.button(t("Wählen …", "Choose…")).clicked() {
                                if let Some(p) = self.picker().add_filter(t("Alle Bildformate", "All image formats"), io::OPEN_EXT).pick_file() {
                                    *val = p.display().to_string();
                                }
                            }
                        }
                    });
                }
                if ui.button(t("Im Bild zeigen", "Show in Image")).clicked() {
                    let (v, i) = (v.clone(), *sel);
                    self.show_set(v, i);
                }
            }
        }
        footer(ui, "OK", true)
    }
    /// Setzt einen Datensatz ins Bild ein.
    pub fn show_set(&mut self, v: Variables, i: usize) {
        let mut missing = vec![];
        self.edit(&format!("{} {}", t("Datensatz", "Data Set"), v.sets.get(i).map_or("", |s| &s.name)), |d, _| {
            d.variables = v;
            missing = d.apply_set(i, &picture);
            true
        });
        if !missing.is_empty() {
            self.error(format!("{} {}", t("Bilder nicht gefunden:", "Images not found:"), missing.join(", ")));
        }
    }

    pub fn plus_done(&mut self, a: PlusAsk) {
        let title = a.title();
        match a {
            PlusAsk::Indexed { src, count, how, amount } => self.to_indexed(src, count, how, amount),
            PlusAsk::Bitmap { dpi, how, lpi, angle, dot } => self.to_bitmap(dpi, screen(how, lpi, angle, dot)),
            PlusAsk::Colors { list, .. } => {
                let Some(base) = self.d().map(|d| d.hist.now().clone()) else { return };
                self.edit(title, |d, _| {
                    *d = base;
                    d.recolor(list)
                });
            }
            PlusAsk::Trap { px } => self.trap(px.round() as u32),
            PlusAsk::Info(mut i, keys) => {
                i.keywords = words(&keys);
                if self.d().is_some_and(|d| d.doc.info != *i) {
                    self.edit(title, |d, _| {
                        d.info = (*i).clone();
                        true
                    });
                }
            }
            PlusAsk::Scale(s) => {
                self.edit(title, |d, _| {
                    d.scale = Some(s);
                    true
                });
            }
            PlusAsk::Log => {}
            PlusAsk::Vars { v, .. } => {
                if self.d().is_some_and(|d| d.doc.variables != v) {
                    self.edit(title, |d, _| {
                        d.variables = v;
                        true
                    });
                }
            }
            PlusAsk::Sets { to, ext } => {
                if let Some(to) = to {
                    self.export_sets(to, ext);
                }
            }
        }
    }
    /// Verwirft die Vorschau der Farbtabelle.
    pub fn plus_cancel(&mut self, a: &PlusAsk) {
        if let (PlusAsk::Colors { .. }, Some(d)) = (a, self.dm()) {
            d.doc = d.hist.now().clone();
            d.touch_all();
        }
    }
    pub fn export_sets(&mut self, to: PathBuf, ext: &'static str) {
        let Some((doc, comp)) = self.d().map(|d| (d.doc.clone(), d.comp.clone())) else { return };
        self.spawn(t("Exportiere", "Exporting"), move || {
            let (mut good, mut bad) = (0, vec![]);
            for (i, s) in doc.variables.sets.iter().enumerate() {
                let mut d = doc.clone();
                bad.extend(d.apply_set(i, &picture));
                let o = flat::ExportOptions { dpi: d.dpi, ..Default::default() };
                let r = encode_file(&d, &comp, ext, &o).and_then(|(b, _)| write_atomic(&crate::actions::free_name(&to, &clean_name(&s.name), ext), &b));
                match r {
                    Ok(()) => good += 1,
                    Err(e) => bad.push(msg(e.message(de()))),
                }
            }
            Box::new(move |a: &mut App| {
                let s = format!("{good} {}", t("Dateien gespeichert", "files saved"));
                if bad.is_empty() { a.toast(s) } else { a.error(format!("{s}\n{}", bad.join("\n"))) }
            })
        });
    }
}

/// Liest eine Tabelle ein. Bilder dürfen darin relativ zur Tabelle stehen.
pub fn load_sets(doc: &mut Document, p: &Path) -> Option<usize> {
    let b = std::fs::read(p).ok()?;
    let s = String::from_utf8(b).unwrap_or_else(|e| e.into_bytes().iter().map(|c| *c as char).collect());
    let n = doc.import_sets(s.trim_start_matches('\u{feff}'));
    let dir = p.parent()?;
    let v = &mut doc.variables;
    for s in &mut v.sets {
        for (x, val) in v.vars.iter().zip(&mut s.values) {
            let f = dir.join(val.trim());
            if x.kind == VarKind::Image && !val.trim().is_empty() && f.is_file() {
                *val = f.display().to_string();
            }
        }
    }
    (n > 0).then_some(n)
}

/// Zeile zum Wählen eines Ordners.
pub fn folder(ui: &mut Ui, name: &str, title: &str, dir: &mut Option<PathBuf>) {
    field(ui, name, |ui| {
        let label = dir.as_ref().map_or_else(|| t("Ordner wählen …", "Choose Folder…").into(), |d| d.file_name().map_or_else(|| d.display().to_string(), |n| n.to_string_lossy().into_owned()));
        let b = ui.add_sized(vec2(180.0, 24.0), Button::new(label).truncate());
        if b.clicked() {
            if let Some(d) = rfd::FileDialog::new().set_title(title).pick_folder() {
                *dir = Some(d);
            }
        }
    });
}

/// Farbtabelle aus einer Datei: 768 Byte roh, sonst Text mit einer Farbe je Zeile.
pub fn read_table(b: &[u8]) -> Option<Vec<Rgb>> {
    if b.len() == 768 || b.len() == 772 {
        let n = if b.len() == 772 { u16::from_be_bytes([b[768], b[769]]) as usize } else { 256 };
        return Some(b[..768].as_chunks::<3>().0.iter().take(n.clamp(1, 256)).copied().collect());
    }
    let s = std::str::from_utf8(b).ok()?;
    let v: Vec<Rgb> = s
        .lines()
        .filter_map(|l| {
            let l = l.trim();
            let h = l.trim_start_matches('#');
            if h.len() == 6 && h.is_ascii() {
                if let Ok(n) = u32::from_str_radix(h, 16) {
                    return Some([(n >> 16) as u8, (n >> 8) as u8, n as u8]);
                }
            }
            let n: Vec<u8> = l.split([' ', '\t', ',', ';']).filter(|p| !p.is_empty()).map_while(|p| p.parse().ok()).take(3).collect();
            <[u8; 3]>::try_from(n).ok()
        })
        .take(256)
        .collect();
    (!v.is_empty()).then_some(v)
}
pub fn write_table(v: &[Rgb]) -> Vec<u8> {
    let mut b: Vec<u8> = v.iter().take(256).flatten().copied().collect();
    b.resize(768, 0);
    b.extend((v.len().min(256) as u16).to_be_bytes());
    b.extend([0xff, 0xff]);
    b
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn color_tables_come_back() {
        let v: Vec<Rgb> = (0..40).map(|i| [i, 2 * i, 255 - i]).collect();
        assert_eq!(read_table(&write_table(&v)).unwrap(), v);
        assert_eq!(read_table(b"GIMP Palette\nName: x\n#\n255 0 10 Rot\n  1 2 3\n").unwrap(), [[255, 0, 10], [1, 2, 3]]);
        assert_eq!(read_table(b"#ff8000\n00ff00\n").unwrap(), [[255, 128, 0], [0, 255, 0]]);
        assert!(read_table(b"nichts").is_none());
    }
}
