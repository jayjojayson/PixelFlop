//! Layout und Druckvorstufe: Seiten, verkettete Textrahmen, Tabellen, Codes, Vorlagen, PDF lesen und schreiben.

use crate::app::App;
use crate::dialogs::{Dialog, End, field, footer};
use crate::files::{file_name, stem, with_ext};
use crate::icons::Icon;
use crate::lang::{de, msg, t};
use crate::more::{Ask, Extra};
use crate::theme::tk;
use crate::widgets::*;
use eframe::egui::*;
use pixelflop_core::codes::{self, Code, Fault, Safety};
use pixelflop_core::document::{Document, FillSpec, Layer, LayerId, LayerKind, StrokePos};
use pixelflop_core::io::book::{Job, Sheets, Standard};
use pixelflop_core::io::{self, book, pdfin, write_atomic};
use pixelflop_core::pages::Book;
use pixelflop_core::shape::{ShapeKind, ShapeSpec, SubPath};
use pixelflop_core::table::{Cell, Lines, Table};
use pixelflop_core::text::{Align as TextAlign, TextSpec};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone)]
pub struct CodeAsk {
    pub code: Code,
    pub text: String,
    pub safety: Safety,
    /// Breite in Millimetern ohne Ruhezone
    pub size: f32,
    /// Höhe der Striche in Millimetern
    pub tall: f32,
    pub caption: bool,
    pub back: bool,
    pub ink: [u8; 4],
}
pub struct TableAsk {
    pub id: Option<LayerId>,
    pub table: Table,
    /// Als Text mit Tabulatoren bearbeiten
    pub raw: Option<String>,
    pub sel: Option<[usize; 2]>,
}
#[derive(Clone)]
pub struct PageAsk {
    pub size: [f32; 2],
    pub count: usize,
    pub fresh: bool,
    pub book: Book,
}
pub struct PdfIn {
    pub book: Arc<pdfin::Book>,
    pub name: String,
    pub path: PathBuf,
    pub on: Vec<bool>,
    pub range: String,
    pub dpi: f32,
    pub paper: bool,
    pub into: Into,
    pub thumbs: Vec<Option<TextureHandle>>,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Into {
    /// Ein Dokument mit Seiten
    Pages,
    /// Jede Seite als eigenes Bild
    Images,
    /// Ebenen im offenen Bild
    Layers,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Card,
    Postcard,
    Folder,
    Brochure,
    Novel,
    Labels(usize),
}
#[derive(Clone)]
pub struct Start {
    pub kind: Kind,
    pub pages: usize,
    pub words: bool,
}
pub enum PressAsk {
    Code(CodeAsk),
    Table(Box<TableAsk>),
    Pages(PageAsk),
    Out(Box<Job>),
    In(Box<PdfIn>),
    Start(Start),
}

/// Etikettenbögen A4: Breite, Höhe, Spalten, Zeilen, Abstand quer und längs.
const LABELS: [(f32, f32, usize, usize, f32, f32); 8] = [
    (70.0, 37.0, 3, 8, 0.0, 0.0),
    (63.5, 38.1, 3, 7, 2.5, 0.0),
    (99.1, 38.1, 2, 7, 2.5, 0.0),
    (99.1, 67.7, 2, 4, 2.5, 0.0),
    (105.0, 148.5, 2, 2, 0.0, 0.0),
    (38.1, 21.2, 5, 13, 2.5, 0.0),
    (48.5, 25.4, 4, 11, 0.0, 0.0),
    (85.0, 54.0, 2, 5, 10.0, 0.0),
];
const A4: [f32; 2] = [210.0, 297.0];
const PAPERS: [(&str, [f32; 2]); 4] = [("A4", A4), ("A3", [297.0, 420.0]), ("SRA3", [320.0, 450.0]), ("Letter", [215.9, 279.4])];
const INK: [u8; 4] = [28, 32, 43, 255];
const BRAND: [u8; 4] = [79, 140, 255, 255];

fn mm(ui: &mut Ui, v: &mut f32, r: std::ops::RangeInclusive<f32>) -> bool {
    ui.add_sized(vec2(84.0, 24.0), DragValue::new(v).range(r).speed(0.2).max_decimals(1).suffix(" mm")).changed()
}
fn names() -> [&'static str; 2] {
    [t("Flächen", "Fills"), t("Linien", "Lines")]
}
fn path_layer(name: &str, p: Vec<SubPath>, w: f32, h: f32, at: [f32; 2], fill: [u8; 4]) -> Layer {
    let matrix = [1.0, 0.0, 0.0, 1.0, at[0], at[1]];
    Layer::shape(name, ShapeSpec { kind: ShapeKind::Path(p), w, h, matrix, fill: Some(FillSpec::Solid(fill)), stroke: None, stroke_width: 0.0, stroke_pos: StrokePos::Center, dash: 0.0 })
}
fn rect_layer(name: &str, r: [f32; 4], fill: [u8; 4]) -> Layer {
    let matrix = [1.0, 0.0, 0.0, 1.0, r[0], r[1]];
    Layer::shape(name, ShapeSpec { kind: ShapeKind::Rect { radius: 0.0 }, w: r[2], h: r[3], matrix, fill: Some(FillSpec::Solid(fill)), stroke: None, stroke_width: 0.0, stroke_pos: StrokePos::Center, dash: 0.0 })
}
fn words(name: &str, text: &str, at: [f32; 2], size: f32, bold: bool, color: [u8; 4], align: TextAlign, width: Option<f32>) -> Layer {
    Layer::text(name, TextSpec { text: text.into(), size, bold, color, align, box_width: width, matrix: [1.0, 0.0, 0.0, 1.0, at[0], at[1]], ..Default::default() })
}
pub fn fault(f: Fault) -> String {
    match f {
        Fault::Empty => t("Der Inhalt fehlt.", "The content is missing.").into(),
        Fault::TooLong => t("Der Inhalt ist zu lang für diesen Code.", "The content is too long for this code.").into(),
        Fault::Letters => t("Dieser Code kennt einige der Zeichen nicht.", "This code does not support some of the characters.").into(),
        Fault::Digits(n) => format!("{} {n}", t("Erwartete Anzahl an Ziffern:", "Expected number of digits:")),
        Fault::Check(d) => format!("{} {d}", t("Die Prüfziffer stimmt nicht, richtig wäre", "The check digit is wrong, it should be")),
    }
}

impl CodeAsk {
    fn new(d: &Document) -> CodeAsk {
        let side = d.active_page().unwrap_or(d.rect());
        let size = (side.w().min(side.h()) as f32 * 25.4 / d.dpi.max(1.0) / 3.0).clamp(10.0, 500.0);
        CodeAsk { code: Code::Qr, text: String::new(), safety: Safety::Medium, size, tall: size * 0.4, caption: true, back: true, ink: [0, 0, 0, 255] }
    }
    /// Fertige Gruppe, die in der Mitte von `mid` liegt.
    pub fn layer(&self, d: &Document, mid: [f32; 2]) -> Result<Layer, Fault> {
        let g = codes::make(self.code, &self.text, self.safety)?;
        let one = (d.mm(self.size) / g.w as f32).max(0.01);
        // Ganze Pixel je Feld halten die Kanten scharf, solange das Maß dadurch kaum abweicht.
        let one = if (one.round() / one - 1.0).abs() < 0.05 { one.round() } else { one };
        let flat = self.code == Code::Qr;
        let tall = if flat { g.h as f32 } else { d.mm(self.tall) / one };
        let (w, h) = (g.w as f32 * one, tall * one);
        let size = (w * 0.09).min(h * 0.3);
        let caption = !flat && self.caption;
        let full = h + if caption { size * 1.25 } else { 0.0 };
        let at = [(mid[0] - w / 2.0).round(), (mid[1] - full / 2.0).round()];
        let mut kids = vec![];
        if self.back {
            let q = g.quiet as f32 * one;
            let v = if flat { q } else { q.min(size) };
            kids.push(rect_layer(t("Hintergrund", "Background"), [at[0] - q, at[1] - v, w + 2.0 * q, full + 2.0 * v], [255; 4]));
        }
        kids.push(path_layer(self.code.name(), g.path(one, tall), w, h, at, self.ink));
        if caption {
            kids.push(words("Text", &g.text, [at[0] + w / 2.0, at[1] + h + size], size, false, self.ink, TextAlign::Center, None));
        }
        let mut short: String = self.text.chars().take(24).collect();
        if short.len() < self.text.len() {
            short.push('…');
        }
        Ok(Layer::group(format!("{} {}", self.code.name(), short.replace('\n', " ")), kids))
    }
}

/// Seitengröße des ganzen Dokuments in Millimetern.
fn page_mm(d: &Document) -> [f32; 2] {
    let r = d.pages().first().map_or(d.rect(), |p| p.rect);
    [r.w() as f32, r.h() as f32].map(|v| v * 25.4 / d.dpi.max(1.0))
}

impl Start {
    /// Seitengröße in Millimetern, Seitenzahl und Angaben zum Heft.
    fn plan(&self) -> ([f32; 2], usize, Book) {
        let b = Book::default();
        match self.kind {
            Kind::Card => ([85.0, 55.0], 2, Book { margin: [5.0; 4], sheets: Sheets::Grid { cols: 2, rows: 5, gap: [0.0; 2], paper: A4, repeat: true }, ..b }),
            Kind::Postcard => ([148.0, 105.0], 2, Book { margin: [7.0; 4], ..b }),
            Kind::Folder => ([297.0, 210.0], 2, Book { margin: [10.0; 4], ..b }),
            Kind::Brochure => ([148.0, 210.0], self.pages, Book { facing: true, margin: [15.0, 13.0, 18.0, 15.0], sheets: Sheets::Booklet, ..b }),
            Kind::Novel => ([135.0, 215.0], self.pages, Book { facing: true, margin: [18.0, 16.0, 22.0, 20.0], ..b }),
            Kind::Labels(i) => {
                let l = LABELS[i.min(LABELS.len() - 1)];
                ([l.0, l.1], 1, Book { bleed: 0.0, margin: [(l.1 * 0.1).min(4.0); 4], sheets: Sheets::Grid { cols: l.2, rows: l.3, gap: [l.4, l.5], paper: A4, repeat: true }, ..b })
            }
        }
    }
    pub fn build(&self) -> Document {
        let (size, count, book) = self.plan();
        let dpi = 300.0;
        let px = |v: f32| v * dpi / 25.4;
        let (w, h) = (px(size[0]).round() as u32, px(size[1]).round() as u32);
        let mut d = Document::new(w, h, dpi, None, "");
        d.layers.clear();
        d.book = Some(book);
        let word = t("Seite", "Page");
        d.start_pages(&format!("{word} 1"));
        for i in 1..count {
            d.add_page(i - 1, &format!("{word} {}", i + 1), false);
        }
        let pages = d.pages();
        let mut put = |nr: usize, l: Layer| {
            let r = pages[nr].rect;
            let mut l = l;
            l.translate(r.x0, r.y0);
            if let Some(k) = d.layer_mut(pages[nr].id).and_then(|l| l.children_mut()) {
                k.push(l);
            }
        };
        let (fw, fh) = (w as f32, h as f32);
        // Flächen am Rand reichen in den Beschnitt.
        let over = px(3.0);
        let muted = [104, 112, 130, 255];
        if self.words {
            match self.kind {
                Kind::Card => {
                    let m = px(7.0);
                    put(0, rect_layer(t("Farbfläche", "Color Area"), [-over, -over, px(4.0) + over, fh + 2.0 * over], BRAND));
                    put(0, words(t("Name", "Name"), t("Vorname Name", "First Last"), [m + px(4.0), px(16.0)], px(5.0), true, INK, TextAlign::Left, None));
                    put(0, words(t("Beruf", "Job"), t("Beruf oder Aufgabe", "Job or Role"), [m + px(4.0), px(21.5)], px(3.0), false, BRAND, TextAlign::Left, None));
                    let address = t("Musterstraße 1\n12345 Musterstadt\nTelefon 01234 56789\nname@beispiel.de", "1 Example Street\nExample City 12345\nPhone 01234 56789\nname@example.com");
                    put(0, words(t("Anschrift", "Address"), address, [m + px(4.0), px(35.0)], px(2.6), false, INK, TextAlign::Left, None));
                    put(1, rect_layer(t("Farbfläche", "Color Area"), [-over, -over, fw + 2.0 * over, fh + 2.0 * over], BRAND));
                    put(1, words(t("Firma", "Company"), t("Firma", "Company"), [fw / 2.0, fh / 2.0 + px(3.0)], px(9.0), true, [255; 4], TextAlign::Center, None));
                }
                Kind::Postcard => {
                    put(0, rect_layer(t("Bild oder Farbe", "Image or Color"), [-over, -over, fw + 2.0 * over, fh + 2.0 * over], BRAND));
                    put(0, words(t("Überschrift", "Heading"), t("Viele Grüße", "Greetings"), [fw / 2.0, fh / 2.0 + px(5.0)], px(15.0), true, [255; 4], TextAlign::Center, None));
                    let x = fw * 0.55;
                    put(1, rect_layer(t("Trennlinie", "Divider"), [x, px(10.0), px(0.3), fh - px(20.0)], muted));
                    put(1, rect_layer(t("Briefmarke", "Stamp"), [fw - px(30.0), px(8.0), px(22.0), px(26.0)], [228, 232, 241, 255]));
                    for i in 0..4 {
                        put(1, rect_layer(t("Zeile", "Line"), [x + px(8.0), px(52.0 + 10.0 * i as f32), fw - x - px(16.0), px(0.2)], muted));
                    }
                }
                Kind::Folder => {
                    // Wickelfalz: Die eingeschlagene Seite ist zwei Millimeter schmaler.
                    for (nr, folds, titles) in [(0, [97.0, 197.0], [t("Innenklappe", "Inside Flap"), t("Rückseite", "Back"), t("Titel", "Title")]), (1, [100.0, 200.0], [t("Innen links", "Inside Left"), t("Innen Mitte", "Inside Middle"), t("Innen rechts", "Inside Right")])] {
                        let edges = [0.0, folds[0], folds[1], 297.0];
                        if nr == 0 {
                            put(0, rect_layer(t("Farbfläche", "Color Area"), [px(folds[1]), -over, px(297.0 - folds[1]) + over, fh + 2.0 * over], BRAND));
                        }
                        for i in 0..3 {
                            let title = nr == 0 && i == 2;
                            let (x, ww) = (px(edges[i] + 8.0), px(edges[i + 1] - edges[i] - 16.0));
                            put(nr, words(t("Überschrift", "Heading"), titles[i], [x, px(if title { 90.0 } else { 24.0 })], px(if title { 11.0 } else { 7.0 }), true, if title { [255; 4] } else { INK }, TextAlign::Left, Some(ww)));
                            put(nr, words(t("Text", "Type"), t("Hier steht der Text dieser Spalte.", "The text of this column goes here."), [x, px(if title { 106.0 } else { 34.0 })], px(3.6), false, if title { [255; 4] } else { muted }, TextAlign::Left, Some(ww)));
                        }
                    }
                }
                Kind::Brochure | Kind::Novel => {
                    let novel = self.kind == Kind::Novel;
                    let m = px(16.0);
                    if !novel {
                        put(0, rect_layer(t("Farbfläche", "Color Area"), [-over, -over, fw + 2.0 * over, fh * 0.62 + over], BRAND));
                    }
                    let (c, y) = if novel { (INK, fh * 0.34) } else { ([255; 4], fh * 0.45) };
                    put(0, words(t("Titel", "Title"), t("Titel", "Title"), [if novel { fw / 2.0 } else { m }, y], px(15.0), true, c, if novel { TextAlign::Center } else { TextAlign::Left }, None));
                    put(0, words(t("Untertitel", "Subtitle"), t("Untertitel oder Name", "Subtitle or Name"), [if novel { fw / 2.0 } else { m }, y + px(11.0)], px(5.0), false, c, if novel { TextAlign::Center } else { TextAlign::Left }, None));
                    for nr in 1..count {
                        let left = nr % 2 == 1;
                        let x = if novel { fw / 2.0 } else if left { px(13.0) } else { fw - px(13.0) };
                        let a = if novel { TextAlign::Center } else if left { TextAlign::Left } else { TextAlign::Right };
                        put(nr, words(t("Seitenzahl", "Page Number"), "{n}", [x, fh - px(9.0)], px(3.4), false, muted, a, None));
                    }
                }
                Kind::Labels(_) => {
                    let s = (fh * 0.16).min(fw * 0.09);
                    put(0, words(t("Name", "Name"), t("Vorname Name", "First Last"), [px(4.0).min(fw * 0.08), fh * 0.36], s, true, INK, TextAlign::Left, None));
                    put(0, words(t("Anschrift", "Address"), t("Musterstraße 1\n12345 Musterstadt", "1 Example Street\nExample City 12345"), [px(4.0).min(fw * 0.08), fh * 0.6], s * 0.8, false, INK, TextAlign::Left, None));
                }
            }
        }
        if self.kind == Kind::Folder {
            let r = pages[0].rect;
            for (p, folds) in pages.iter().zip([[97.0, 197.0], [100.0, 200.0]]) {
                // Untereinander stehende Seiten teilen sich senkrechte Hilfslinien nicht; sie liegen je Seite richtig.
                if p.rect.x0 == r.x0 || p.rect.y0 == r.y0 {
                    d.guides_v.extend(folds.map(|f| p.rect.x0 as f32 + px(f)));
                }
            }
        }
        d.number_pages(None);
        d.select_layer(pages[0].id);
        d
    }
    fn title(&self) -> String {
        match self.kind {
            Kind::Card => t("Visitenkarte", "Business Card").into(),
            Kind::Postcard => t("Postkarte", "Postcard").into(),
            Kind::Folder => t("Faltblatt", "Folded Leaflet").into(),
            Kind::Brochure => t("Broschüre", "Brochure").into(),
            Kind::Novel => t("Buch", "Book").into(),
            Kind::Labels(_) => t("Etiketten", "Labels").into(),
        }
    }
}

impl PressAsk {
    pub fn title(&self) -> &'static str {
        match self {
            PressAsk::Code(_) => t("QR- oder Strichcode", "QR Code or Barcode"),
            PressAsk::Table(_) => t("Tabelle", "Table"),
            PressAsk::Pages(_) => t("Seiten einrichten", "Page Setup"),
            PressAsk::Out(_) => t("PDF für den Druck", "PDF for Printing"),
            PressAsk::In(_) => t("PDF öffnen", "Open PDF"),
            PressAsk::Start(_) => t("Vorlagen", "Templates"),
        }
    }
    pub fn width(&self) -> f32 {
        match self {
            PressAsk::Table(_) => 660.0,
            PressAsk::In(_) => 560.0,
            PressAsk::Start(_) => 500.0,
            _ => 390.0,
        }
    }
    pub fn typing(&self) -> bool {
        matches!(self, PressAsk::Table(_) | PressAsk::Code(CodeAsk { code: Code::Qr, .. }))
    }
}

fn show(ctx: &Context, name: &str, p: &pixelflop_core::buffer::PixelBuf) -> TextureHandle {
    ctx.load_texture(name, ColorImage::from_rgba_unmultiplied([p.w as usize, p.h as usize], &p.data), TextureOptions::LINEAR)
}

impl App {
    fn text_ids(&self) -> Vec<LayerId> {
        let Some(d) = self.d().map(|d| &d.doc) else { return vec![] };
        let pages = d.pages();
        let mut v: Vec<(usize, i32, i32, LayerId)> = d
            .selected
            .iter()
            .filter_map(|i| d.layer(*i))
            .filter(|l| matches!(l.kind, LayerKind::Text(_)))
            .map(|l| (pages.iter().position(|p| d.layer(p.id).is_some_and(|p| p.find(l.id))).unwrap_or(0), l.content_bounds().x0, l.content_bounds().y0, l.id))
            .collect();
        // Gelesen wird Spalte für Spalte: erst Seite, dann links vor rechts, dann oben vor unten.
        let near = d.rect().w().min(d.rect().h()) / 40;
        v.sort_by(|a, b| a.0.cmp(&b.0).then(if (a.1 - b.1).abs() <= near { a.2.cmp(&b.2) } else { a.1.cmp(&b.1) }));
        v.into_iter().map(|v| v.3).collect()
    }
    pub fn press_cmd(&mut self, x: Extra) {
        let name = x.name().trim_end_matches(['…', ' ']);
        let ask = |a: PressAsk| Some(Dialog::Ask(Ask::Press(a)));
        let word = t("Seite", "Page");
        if x == Extra::Templates {
            self.dialog = ask(PressAsk::Start(Start { kind: Kind::Card, pages: 8, words: true }));
            return;
        }
        let Some(d) = self.d().map(|d| &d.doc) else { return };
        match x {
            Extra::CodeNew => {
                let last = self.ctx.data(|m| m.get_temp::<CodeAsk>(Id::unique("last-code")));
                self.dialog = ask(PressAsk::Code(last.unwrap_or_else(|| CodeAsk::new(d))));
            }
            Extra::TableNew => {
                let id = d.table_of(d.active);
                let table = id.and_then(|i| d.layer(i)).and_then(|l| l.table.as_deref().cloned()).unwrap_or_else(|| {
                    let r = d.active_page().unwrap_or(d.rect());
                    let size = (r.w().min(r.h()) as f32 / 40.0).clamp(9.0, 200.0).round();
                    Table { width: (r.w() as f32 * 0.8).round(), size, pad: (size * 0.45).round(), line_width: (size / 18.0).max(1.0), ..Table::empty(4, 3) }
                });
                self.dialog = ask(PressAsk::Table(Box::new(TableAsk { id, table, raw: None, sel: None })));
            }
            Extra::PageSetup => {
                let p = d.pages();
                self.dialog = ask(PressAsk::Pages(PageAsk { size: page_mm(d), count: p.len().max(1), fresh: p.is_empty(), book: d.book.unwrap_or_default() }));
            }
            Extra::PageAdd | Extra::PageCopy => {
                let n = d.pages().len();
                let at = d.page_now().unwrap_or(n.saturating_sub(1));
                if !self.edit(name, |d, _| d.add_page(at, &format!("{word} {}", n.max(1) + 1), x == Extra::PageCopy).is_some()) {
                    self.toast(t("Das Dokument würde zu groß.", "The document would become too large."));
                }
                self.refit(true);
            }
            Extra::PageDelete => {
                let Some(at) = d.page_now() else { return self.toast(t("Zuerst eine Seite auswählen.", "Select a page first.")) };
                self.edit(name, |d, _| d.delete_page(at));
                self.refit(true);
            }
            Extra::PageBack | Extra::PageOn => {
                let Some(at) = d.page_now() else { return };
                let to = if x == Extra::PageBack { at.checked_sub(1) } else { Some(at + 1) };
                if let Some(to) = to {
                    self.edit(name, |d, _| d.move_page(at, to));
                }
            }
            Extra::PageNumbers => {
                self.edit(name, |d, _| {
                    d.start_pages(&format!("{word} 1"));
                    let size = d.mm(3.5).max(6.0);
                    for (i, p) in d.pages().iter().enumerate() {
                        let y = d.type_area(i).map_or(p.rect.y1 as f32 - size, |a| (a[3] + p.rect.y1 as f32) / 2.0 + size * 0.3);
                        let l = words(t("Seitenzahl", "Page Number"), "{n}", [(p.rect.x0 + p.rect.x1) as f32 / 2.0, y], size, false, INK, TextAlign::Center, None);
                        if let Some(k) = d.layer_mut(p.id).and_then(|l| l.children_mut()) {
                            k.push(l);
                        }
                    }
                    true
                });
            }
            Extra::OnAllPages => {
                let id = d.active;
                let mut n = 0;
                self.edit(name, |d, _| {
                    n = d.spread_layer(id);
                    n > 0
                });
                if n == 0 {
                    self.toast(t("Wähle eine Ebene auf einer Seite; das Dokument braucht mehrere Seiten.", "Select a layer on a page; the document needs several pages."));
                }
            }
            Extra::Chain => {
                let ids = self.text_ids();
                if !self.edit(name, |d, _| d.chain_texts(&ids)) {
                    self.toast(t("Wähle mindestens zwei Textebenen aus. Text auf einem Pfad lässt sich nicht verketten.", "Select at least two type layers. Type on a path cannot be linked."));
                }
            }
            Extra::Unchain => {
                let id = d.active;
                self.edit(name, |d, _| d.unchain(id));
            }
            Extra::ChainNext => {
                let id = d.active;
                if !self.edit(name, |d, _| next_frame(d, id)) {
                    self.toast(t("Zuerst eine Textebene auswählen, die nicht auf einem Pfad steht.", "Select a type layer first that is not on a path."));
                }
                self.refit(true);
            }
            Extra::ChainPages => {
                let id = d.active;
                let mut n = 0;
                self.edit(name, |d, _| {
                    // Einfacher Absatztext wird zuerst zum Rahmen bis zum Seitenrand.
                    let plain = matches!(d.layer(id).map(|l| &l.kind), Some(LayerKind::Text(t)) if t.flow.is_none());
                    if plain && !d.frame_text(id) {
                        return false;
                    }
                    n = d.fill_pages(id, 500, word, t("Textrahmen", "Text Frame"));
                    n > 0
                });
                self.toast(if n > 0 { format!("{} {n}", t("Neue Seiten:", "New pages:")) } else { t("Der Text passt schon in seine Rahmen.", "The text already fits its frames.").into() });
                self.refit(n > 0);
            }
            Extra::PdfOut => {
                let b = d.book.unwrap_or_default();
                let many = !d.pages().is_empty();
                let job = Job { bleed: if many { b.bleed } else { 0.0 }, marks: false, sheets: if many { b.sheets } else { Sheets::Single }, title: self.export_name(), ..Default::default() };
                self.dialog = ask(PressAsk::Out(Box::new(job)));
            }
            _ => {}
        }
    }

    /// Fragt nach Seiten und Auflösung, sobald die Datei gelesen ist.
    pub fn open_pdf(&mut self, p: PathBuf) {
        self.spawn(&format!("{} {}", t("Öffne", "Opening"), file_name(&p)), move || {
            let r = std::fs::read(&p).map_err(io::Error::from).and_then(|b| pdfin::Book::open(&b));
            Box::new(move |a: &mut App| match r {
                Ok(b) => {
                    a.set.add_recent(&p);
                    a.set.save();
                    let n = b.len();
                    let into = if n > 1 { Into::Pages } else { Into::Images };
                    let book = Arc::new(b);
                    a.pdf_thumbs(&book, &p);
                    let ask = PdfIn { book, name: stem(&file_name(&p)), path: p, on: vec![n <= 50; n], range: if n <= 50 { String::new() } else { "1".into() }, dpi: 300.0, paper: true, into, thumbs: vec![None; n] };
                    let mut ask = ask;
                    if n > 50 {
                        ask.on[0] = true;
                    }
                    a.dialog = Some(Dialog::Ask(Ask::Press(PressAsk::In(Box::new(ask)))));
                }
                Err(e) => a.error(format!("{}: {}", file_name(&p), msg(e.message(de())))),
            })
        });
    }
    fn pdf_thumbs(&mut self, b: &Arc<pdfin::Book>, p: &std::path::Path) {
        let (b, p, n) = (b.clone(), p.to_path_buf(), b.len().min(200));
        self.spawn(t("Seitenvorschau", "Page preview"), move || {
            let v: Vec<_> = (0..n)
                .map(|i| {
                    let s = b.size(i);
                    b.render(i, 72.0 * 130.0 / s[0].max(s[1]).max(1.0), true).ok()
                })
                .collect();
            Box::new(move |a: &mut App| {
                let ctx = a.ctx.clone();
                if let Some(Dialog::Ask(Ask::Press(PressAsk::In(d)))) = &mut a.dialog {
                    if d.path == p {
                        for (o, p) in d.thumbs.iter_mut().zip(v) {
                            *o = p.map(|p| show(&ctx, "pdf", &p));
                        }
                    }
                }
            })
        });
    }

    pub fn press_ui(&mut self, ui: &mut Ui, a: &mut PressAsk) -> End {
        match a {
            PressAsk::Code(c) => self.code_ui(ui, c),
            PressAsk::Table(x) => self.table_ui(ui, x),
            PressAsk::Pages(p) => {
                field(ui, t("Breite", "Width"), |ui| _ = mm(ui, &mut p.size[0], 5.0..=5000.0));
                field(ui, t("Höhe", "Height"), |ui| {
                    mm(ui, &mut p.size[1], 5.0..=5000.0);
                    if icon_button(ui, Icon::Swap, 24.0, false, t("Hoch- und Querformat tauschen", "Swap orientation")).clicked() {
                        p.size.swap(0, 1);
                    }
                });
                if p.fresh {
                    field(ui, t("Seiten", "Pages"), |ui| _ = ui.add_sized(vec2(84.0, 24.0), DragValue::new(&mut p.count).range(1..=500)));
                }
                ui.checkbox(&mut p.book.facing, t("Doppelseiten wie in einem Buch", "Facing pages, as in a book"));
                field(ui, t("Beschnitt", "Bleed"), |ui| _ = mm(ui, &mut p.book.bleed, 0.0..=50.0));
                let inner = p.book.facing;
                let list = [t("Rand oben", "Top Margin"), if inner { t("Rand außen", "Outer Margin") } else { t("Rand rechts", "Right Margin") }, t("Rand unten", "Bottom Margin"), if inner { t("Rand innen", "Inner Margin") } else { t("Rand links", "Left Margin") }];
                for (n, v) in list.into_iter().zip(&mut p.book.margin) {
                    field(ui, n, |ui| _ = mm(ui, v, 0.0..=500.0));
                }
                hint(ui, t("Ränder und Beschnitt sind im Bild als Linien zu sehen, solange Hilfslinien eingeblendet sind.", "Margins and bleed show as lines in the image while guides are visible."));
                footer(ui, "OK", true)
            }
            PressAsk::Out(j) => self.out_ui(ui, j),
            PressAsk::In(p) => self.in_ui(ui, p),
            PressAsk::Start(s) => start_ui(ui, s),
        }
    }
    fn code_ui(&mut self, ui: &mut Ui, c: &mut CodeAsk) -> End {
        let list: Vec<(Code, &str)> = Code::ALL.iter().map(|c| (*c, c.name())).collect();
        field(ui, t("Art", "Type"), |ui| _ = choice(ui, "code-kind", &mut c.code, &list, 170.0));
        let qr = c.code == Code::Qr;
        if qr {
            field(ui, t("Inhalt", "Content"), |ui| _ = ui.add(TextEdit::multiline(&mut c.text).desired_rows(3).desired_width(220.0).hint_text(t("Adresse einer Webseite oder Text", "Web address or text"))));
            let s = [(Safety::Low, "7 %"), (Safety::Medium, "15 %"), (Safety::High, "25 %"), (Safety::Best, "30 %")];
            field(ui, t("Fehlerkorrektur", "Error Correction"), |ui| _ = choice(ui, "code-safe", &mut c.safety, &s, 90.0));
        } else {
            field(ui, t("Inhalt", "Content"), |ui| _ = ui.add(TextEdit::singleline(&mut c.text).desired_width(220.0)));
        }
        field(ui, t("Breite", "Width"), |ui| _ = mm(ui, &mut c.size, 3.0..=2000.0));
        if !qr {
            field(ui, t("Höhe", "Height"), |ui| _ = mm(ui, &mut c.tall, 2.0..=2000.0));
            ui.checkbox(&mut c.caption, t("Klartext darunter", "Readable text below"));
        }
        field(ui, t("Farbe", "Color"), |ui| _ = color_button(ui, &mut c.ink, false, t("Farbe", "Color")));
        ui.checkbox(&mut c.back, t("Weißer Grund mit Ruhezone", "White background with quiet zone"));
        let r = codes::make(c.code, &c.text, c.safety);
        ui.add_space(6.0);
        let (r0, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 120.0), Sense::hover());
        resp.widget_info(|| WidgetInfo::labeled(Role::Image, true, t("Vorschau", "Preview")));
        let k = tk();
        ui.painter().rect_filled(r0, k.rad(0.6), Color32::WHITE);
        let ok = r.is_ok();
        match r {
            Ok(g) => {
                let tall = if qr { g.h as f32 } else { g.w as f32 * (c.tall / c.size.max(0.1)).min(1.0) };
                let z = ((r0.width() - 20.0) / g.w as f32).min((r0.height() - 20.0) / tall);
                let o = r0.center() - vec2(g.w as f32, tall) * z / 2.0;
                for y in 0..g.h {
                    for x in (0..g.w).filter(|x| g.on[y * g.w + x]) {
                        let h = if qr { z } else { tall * z };
                        ui.painter().rect_filled(Rect::from_min_size(o + vec2(x as f32, y as f32) * z, vec2(z, h)), 0.0, c32(c.ink));
                    }
                }
            }
            Err(Fault::Empty) => {}
            Err(f) => _ = ui.painter().text(r0.center(), Align2::CENTER_CENTER, fault(f), FontId::proportional(12.0), Color32::from_rgb(170, 40, 40)),
        }
        if c.ink[0] as u32 + c.ink[1] as u32 + c.ink[2] as u32 > 380 {
            hint(ui, t("Helle Codes werden oft nicht gelesen.", "Light codes often cannot be read."));
        }
        footer(ui, t("Einfügen", "Insert"), ok)
    }
    fn table_ui(&mut self, ui: &mut Ui, x: &mut TableAsk) -> End {
        let k = tk();
        let (n, m) = x.table.count();
        ui.horizontal(|ui| {
            let (mut r, mut c) = (n, m);
            ui.label(t("Zeilen", "Rows"));
            ui.add(DragValue::new(&mut r).range(1..=200));
            ui.label(t("Spalten", "Columns"));
            ui.add(DragValue::new(&mut c).range(1..=40));
            if (r, c) != (n, m) {
                x.table.rows.resize(r, vec![]);
                x.table.rows.iter_mut().for_each(|v| v.resize(c, Cell::default()));
                x.table.cols.truncate(c);
                x.sel = None;
            }
            let mut raw = x.raw.is_some();
            if ui.checkbox(&mut raw, t("Als Text", "As Text")).on_hover_text(t("Spalten mit Tabulator, Semikolon oder Komma getrennt, zum Beispiel aus einer Tabellenkalkulation eingefügt", "Columns separated by tab, semicolon or comma, for example pasted from a spreadsheet")).changed() {
                x.raw = raw.then(|| x.table.to_text());
            }
            if ui.button(t("Datei laden …", "Load File…")).clicked() {
                if let Some(p) = self.picker().add_filter("CSV, TSV", &["csv", "tsv", "txt"]).pick_file() {
                    if let Ok(b) = std::fs::read(p) {
                        x.table.rows = Table::parse(String::from_utf8_lossy(&b).trim_start_matches('\u{feff}'));
                        x.table.rows.truncate(200);
                        x.raw = None;
                    }
                }
            }
        });
        ui.add_space(4.0);
        if let Some(s) = &mut x.raw {
            ScrollArea::both().id_salt("table-raw").max_height(240.0).show(ui, |ui| {
                if ui.add(TextEdit::multiline(s).code_editor().desired_rows(12).desired_width(600.0)).changed() {
                    let old = std::mem::replace(&mut x.table.rows, Table::parse(s));
                    // Gestaltung einzelner Zellen bleibt an ihrem Platz.
                    for (r, o) in x.table.rows.iter_mut().zip(old) {
                        for (c, o) in r.iter_mut().zip(o) {
                            *c = Cell { text: std::mem::take(&mut c.text), ..o };
                        }
                    }
                }
            });
        } else {
            let w = ((ui.available_width() - 20.0) / m.max(1) as f32 - 4.0).max(90.0);
            ScrollArea::both().id_salt("table-cells").max_height(240.0).show(ui, |ui| {
                Grid::new("cells").spacing(vec2(4.0, 4.0)).show(ui, |ui| {
                    for (r, row) in x.table.rows.iter_mut().enumerate() {
                        for (c, cell) in row.iter_mut().enumerate() {
                            let head = r < x.table.head;
                            let font = if head { crate::theme::semibold(12.5) } else { FontId::proportional(12.5) };
                            let e = ui.add_sized(vec2(w, 24.0), TextEdit::singleline(&mut cell.text).font(font));
                            if e.has_focus() {
                                x.sel = Some([r, c]);
                            }
                        }
                        ui.end_row();
                    }
                });
            });
            if let Some(cell) = x.sel.and_then(|[r, c]| x.table.rows.get_mut(r)?.get_mut(c)) {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let [r, c] = x.sel.unwrap_or_default();
                    ui.label(RichText::new(format!("{} {} / {}", t("Zelle", "Cell"), r + 1, c + 1)).color(k.muted));
                    let mut a = cell.align;
                    if choice(ui, "cell-align", &mut a, &[(None, t("Links", "Left")), (Some(TextAlign::Center), t("Mitte", "Center")), (Some(TextAlign::Right), t("Rechts", "Right"))], 84.0) {
                        cell.align = a;
                    }
                    let mut b = cell.bold.unwrap_or(r < x.table.head);
                    if ui.checkbox(&mut b, t("Fett", "Bold")).changed() {
                        cell.bold = Some(b);
                    }
                    let mut on = cell.fill.is_some();
                    if ui.checkbox(&mut on, t("Fläche", "Fill")).changed() {
                        cell.fill = on.then_some([255, 236, 170, 255]);
                    }
                    if let Some(f) = &mut cell.fill {
                        color_button(ui, f, true, t("Farbe der Zelle", "Cell Color"));
                    }
                    ui.label(t("Verbinden mit", "Merge with"));
                    ui.add(DragValue::new(&mut cell.span[0]).range(0..=m.saturating_sub(c + 1)).prefix("→ "));
                    ui.add(DragValue::new(&mut cell.span[1]).range(0..=n.saturating_sub(r + 1)).prefix("↓ "));
                });
                ui.horizontal(|ui| {
                    let [r, c] = x.sel.unwrap_or_default();
                    if ui.button(t("Zeile einfügen", "Insert Row")).clicked() {
                        x.table.rows.insert(r + 1, vec![Cell::default(); m]);
                    }
                    if ui.add_enabled(n > 1, Button::new(t("Zeile löschen", "Delete Row"))).clicked() {
                        x.table.rows.remove(r);
                        x.sel = None;
                    }
                    if ui.button(t("Spalte einfügen", "Insert Column")).clicked() {
                        x.table.rows.iter_mut().for_each(|v| v.insert((c + 1).min(v.len()), Cell::default()));
                        x.table.cols.clear();
                    }
                    if ui.add_enabled(m > 1, Button::new(t("Spalte löschen", "Delete Column"))).clicked() {
                        x.table.rows.iter_mut().filter(|v| c < v.len()).for_each(|v| _ = v.remove(c));
                        x.table.cols.clear();
                        x.sel = None;
                    }
                    if ui.button(t("Spalte ausrichten", "Align Column")).on_hover_text(t("Ausrichtung dieser Zelle für die ganze Spalte übernehmen", "Use this cell’s alignment for the whole column")).clicked() {
                        let a = x.table.rows.get(r).and_then(|v| v.get(c)).and_then(|c| c.align);
                        x.table.rows.iter_mut().filter_map(|v| v.get_mut(c)).for_each(|c| c.align = a);
                    }
                });
            }
        }
        ui.separator();
        let q = &mut x.table;
        ui.horizontal(|ui| {
            if let Some(f) = font_button(ui, "table-font", &q.family, 170.0, None, pixelflop_core::text::families()) {
                q.family = f;
            }
            ui.add(DragValue::new(&mut q.size).range(4.0..=2000.0).max_decimals(1).suffix(" px")).on_hover_text(t("Schriftgröße", "Font Size"));
            color_button(ui, &mut q.color, false, t("Textfarbe", "Text Color"));
            ui.label(t("Breite", "Width"));
            ui.add(DragValue::new(&mut q.width).range(20.0..=30000.0).max_decimals(0).suffix(" px"));
            ui.label(t("Innenabstand", "Padding"));
            ui.add(DragValue::new(&mut q.pad).range(0.0..=500.0).max_decimals(0).suffix(" px"));
        });
        ui.horizontal(|ui| {
            ui.label(t("Kopfzeilen", "Header Rows"));
            ui.add(DragValue::new(&mut q.head).range(0..=n));
            let mut on = q.head_fill.is_some();
            if ui.checkbox(&mut on, t("Kopffarbe", "Header Fill")).changed() {
                q.head_fill = on.then_some(BRAND);
                q.head_color = if on { [255; 4] } else { q.color };
            }
            if let Some(f) = &mut q.head_fill {
                color_button(ui, f, false, t("Kopffarbe", "Header Fill"));
                color_button(ui, &mut q.head_color, false, t("Textfarbe im Kopf", "Header Text Color"));
            }
            let mut on = q.zebra.is_some();
            if ui.checkbox(&mut on, t("Zeilen abwechselnd färben", "Alternate Row Colors")).changed() {
                q.zebra = on.then_some([240, 243, 250, 255]);
            }
            if let Some(f) = &mut q.zebra {
                color_button(ui, f, false, t("Farbe jeder zweiten Zeile", "Color of Every Other Row"));
            }
        });
        ui.horizontal(|ui| {
            ui.label(t("Linien", "Lines"));
            choice(ui, "table-lines", &mut q.lines, &[(Lines::None, t("Keine", "None")), (Lines::Rows, t("Waagerecht", "Horizontal")), (Lines::All, t("Alle", "All")), (Lines::Frame, t("Rahmen", "Frame"))], 110.0);
            color_button(ui, &mut q.line, false, t("Linienfarbe", "Line Color"));
            ui.add(DragValue::new(&mut q.line_width).range(0.1..=100.0).speed(0.1).max_decimals(1).suffix(" px"));
            let mut even = !q.cols.is_empty();
            if ui.checkbox(&mut even, t("Gleich breite Spalten", "Equal Column Widths")).changed() {
                q.cols = if even { vec![1.0; m] } else { vec![] };
            }
        });
        footer(ui, if x.id.is_some() { "OK" } else { t("Einfügen", "Insert") }, true)
    }
    fn out_ui(&mut self, ui: &mut Ui, j: &mut Job) -> End {
        let Some(d) = self.d().map(|d| &d.doc) else { return End::Cancel };
        let (n, facing, size, has) = (d.pages().len().max(1), d.book.is_some_and(|b| b.facing), page_mm(d), d.color.is_cmyk());
        field(ui, t("Titel", "Title"), |ui| _ = ui.add(TextEdit::singleline(&mut j.title).desired_width(220.0)));
        let list = [(Standard::Plain, t("Gewöhnliches PDF", "Regular PDF")), (Standard::X4, "PDF/X-4"), (Standard::X1a, "PDF/X-1a")];
        field(ui, t("Norm", "Standard"), |ui| _ = choice(ui, "pdf-std", &mut j.standard, &list, 190.0));
        hint(
            ui,
            match j.standard {
                Standard::Plain => t("Für Bildschirm und Büro. Die Farben bleiben, wie sie sind.", "For screen and office. Colors stay as they are."),
                Standard::X4 => t("Für Druckereien: CMYK mit Druckbedingung, Transparenz bleibt erhalten.", "For print shops: CMYK with output intent, transparency is kept."),
                Standard::X1a => t("Für ältere Druckstrecken: CMYK ohne Transparenz.", "For older print workflows: CMYK without transparency."),
            },
        );
        if j.standard != Standard::Plain && !has {
            hint(ui, t("Das Bild wird für die Ausgabe nach CMYK umgewandelt. Für ein eigenes Druckprofil vorher Bild › Modus › In Profil umwandeln wählen.", "The image is converted to CMYK for output. To use your own print profile, choose Image › Mode › Convert to Profile first."));
        }
        if n > 1 {
            let mut s = self.ctx.data(|m| m.get_temp::<String>(Id::unique("pdf-range"))).unwrap_or_default();
            field(ui, t("Seiten", "Pages"), |ui| {
                if ui.add(TextEdit::singleline(&mut s).desired_width(140.0).hint_text(t("Alle, oder 1-3, 7", "All, or 1-3, 7"))).changed() {
                    self.ctx.data_mut(|m| m.insert_temp(Id::unique("pdf-range"), s.clone()));
                }
            });
            j.pages = if s.trim().is_empty() { vec![] } else { pdfin::range(&s, n) };
        }
        field(ui, t("Beschnitt", "Bleed"), |ui| _ = mm(ui, &mut j.bleed, 0.0..=50.0));
        ui.checkbox(&mut j.marks, t("Schneid- und Passmarken, Farbkeil", "Crop and registration marks, color bar"));
        ui.checkbox(&mut j.vectors, t("Text und Formen als Vektoren", "Text and shapes as vectors"));
        let mut how = match j.sheets {
            Sheets::Single => 0,
            Sheets::Spreads => 1,
            Sheets::Booklet => 2,
            Sheets::Grid { .. } => 3,
        };
        let list = [(0, t("Einzelne Seiten", "Single Pages")), (1, t("Doppelseiten", "Spreads")), (2, t("Heft zum Falzen und Klammern", "Booklet to Fold and Staple")), (3, t("Mehrere Nutzen je Bogen", "Several Copies per Sheet"))];
        if choice(ui, "pdf-sheets", &mut how, &list, 230.0) {
            j.sheets = match how {
                0 => Sheets::Single,
                1 => Sheets::Spreads,
                2 => Sheets::Booklet,
                _ => {
                    let fit = |a: f32, b: f32| ((a - 10.0) / b).floor().max(1.0) as usize;
                    Sheets::Grid { cols: fit(A4[0], size[0]), rows: fit(A4[1], size[1]), gap: [0.0; 2], paper: A4, repeat: n == 1 }
                }
            };
        }
        let mut ok = true;
        match &mut j.sheets {
            Sheets::Booklet => hint(ui, &format!("{} {}. {}", t("Bögen, beidseitig bedruckt:", "Sheets, printed on both sides:"), n.div_ceil(4), t("Beim Drucken an der kurzen Kante wenden.", "Flip on the short edge when printing."))),
            Sheets::Spreads if !facing => hint(ui, t("Seite 1 und 2 stehen nebeneinander, danach 3 und 4.", "Pages 1 and 2 are side by side, then 3 and 4.")),
            Sheets::Grid { cols, rows, gap, paper, repeat } => {
                field(ui, t("Papier", "Paper"), |ui| {
                    let mut i = PAPERS.iter().position(|p| p.1 == *paper || [p.1[1], p.1[0]] == *paper).unwrap_or(0);
                    let list: Vec<(usize, &str)> = PAPERS.iter().map(|p| p.0).enumerate().collect();
                    if choice(ui, "pdf-paper", &mut i, &list, 90.0) {
                        *paper = PAPERS[i].1;
                    }
                    if icon_button(ui, Icon::Swap, 24.0, false, t("Hoch- und Querformat tauschen", "Swap orientation")).clicked() {
                        paper.swap(0, 1);
                    }
                });
                field(ui, t("Spalten × Zeilen", "Columns × Rows"), |ui| {
                    ui.add(DragValue::new(cols).range(1..=100));
                    ui.add(DragValue::new(rows).range(1..=100));
                });
                field(ui, t("Abstand", "Gutter"), |ui| {
                    mm(ui, &mut gap[0], 0.0..=100.0);
                    mm(ui, &mut gap[1], 0.0..=100.0);
                });
                ui.checkbox(repeat, t("Jede Seite füllt einen ganzen Bogen", "Each page fills a whole sheet"));
                let w = *cols as f32 * (size[0] + gap[0]) - gap[0];
                let h = *rows as f32 * (size[1] + gap[1]) - gap[1];
                ok = w <= paper[0] + 0.1 && h <= paper[1] + 0.1;
                if !ok {
                    ui.label(RichText::new(format!("{} {w:.0} × {h:.0} mm", t("Zu groß für das Papier:", "Too large for the paper:"))).color(tk().danger));
                }
            }
            _ => {}
        }
        footer(ui, t("Speichern …", "Save…"), ok && (n < 2 || self.ctx.data(|m| m.get_temp::<String>(Id::unique("pdf-range"))).unwrap_or_default().trim().is_empty() || !j.pages.is_empty()))
    }
    fn in_ui(&mut self, ui: &mut Ui, p: &mut PdfIn) -> End {
        let k = tk();
        let n = p.on.len();
        ScrollArea::vertical().id_salt("pdf-pages").max_height(300.0).auto_shrink([false, true]).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                for i in 0..n {
                    let (r, s) = ui.allocate_exact_size(vec2(96.0, 118.0), Sense::click());
                    let on = p.on[i];
                    s.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, format!("{} {}", t("Seite", "Page"), i + 1)));
                    if !ui.is_rect_visible(r) {
                        continue;
                    }
                    ui.painter().rect(r, k.rad(0.6), if on { k.soft } else { k.panel3 }, Stroke::new(if on { 1.5 } else { 1.0 }, if on { k.accent } else { k.border }), StrokeKind::Inside);
                    let z = p.book.size(i);
                    let f = (84.0 / z[0].max(1.0)).min(92.0 / z[1].max(1.0));
                    let q = Rect::from_center_size(r.center_top() + vec2(0.0, 51.0), vec2(z[0], z[1]) * f);
                    ui.painter().rect_filled(q, 0.0, Color32::WHITE);
                    if let Some(Some(x)) = p.thumbs.get(i) {
                        ui.painter().image(x.id(), q, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
                    }
                    ui.painter().text(r.center_bottom() - vec2(0.0, 5.0), Align2::CENTER_BOTTOM, (i + 1).to_string(), FontId::proportional(11.0), if on { k.text } else { k.muted });
                    if s.clicked() {
                        p.on[i] = !on;
                        p.range = spans(&p.on);
                    }
                }
            });
        });
        ui.add_space(6.0);
        if n > 1 {
            field(ui, t("Seiten", "Pages"), |ui| {
                if ui.add(TextEdit::singleline(&mut p.range).desired_width(150.0).hint_text(t("Alle, oder 1-3, 7", "All, or 1-3, 7"))).changed() {
                    let v = pdfin::range(&p.range, n);
                    p.on = (0..n).map(|i| v.contains(&i)).collect();
                }
                if ui.button(t("Alle", "All")).clicked() {
                    p.on.fill(true);
                    p.range.clear();
                }
                if ui.button(t("Keine", "None")).clicked() {
                    p.on.fill(false);
                    p.range = spans(&p.on);
                }
            });
        }
        field(ui, t("Auflösung", "Resolution"), |ui| {
            ui.add_sized(vec2(84.0, 24.0), DragValue::new(&mut p.dpi).range(18.0..=2400.0).max_decimals(0).suffix(" ppi"));
            for v in [72.0, 150.0, 300.0, 600.0] {
                if ui.add(Button::selectable(p.dpi == v, format!("{v:.0}"))).clicked() {
                    p.dpi = v;
                }
            }
        });
        let mut list = vec![(Into::Pages, t("Ein Dokument mit Seiten", "One Document with Pages")), (Into::Images, t("Einzelne Bilder", "Separate Images"))];
        if !self.docs.is_empty() {
            list.push((Into::Layers, t("Ebenen im offenen Bild", "Layers in the Open Image")));
        }
        field(ui, t("Öffnen als", "Open As"), |ui| _ = choice(ui, "pdf-into", &mut p.into, &list, 210.0));
        ui.checkbox(&mut p.paper, t("Weißes Papier", "White Paper"));
        let first = p.on.iter().position(|o| *o);
        if let Some(i) = first {
            let z = p.book.size(i).map(|v| v * p.dpi / 72.0);
            let c = p.on.iter().filter(|o| **o).count();
            hint(ui, &format!("{c} {} · {:.0} × {:.0} px", if c == 1 { t("Seite", "Page") } else { t("Seiten", "Pages") }, z[0], z[1]));
        }
        footer(ui, t("Öffnen", "Open"), first.is_some())
    }

    pub fn press_done(&mut self, a: PressAsk) {
        let title = a.title();
        match a {
            PressAsk::Code(c) => {
                let Some(d) = self.d().map(|d| &d.doc) else { return };
                let r = d.active_page().unwrap_or(d.rect());
                let l = c.layer(d, [(r.x0 + r.x1) as f32 / 2.0, (r.y0 + r.y1) as f32 / 2.0]);
                self.ctx.data_mut(|m| m.insert_temp(Id::unique("last-code"), c));
                match l {
                    Ok(l) => _ = self.edit(title, |d, _| d.insert_above_active(l) > 0),
                    Err(f) => self.error(fault(f)),
                }
            }
            PressAsk::Table(x) => {
                self.edit(title, |d, _| match x.id {
                    Some(id) => d.set_table(id, x.table, names()),
                    None => {
                        let r = d.active_page().unwrap_or(d.rect());
                        let at = [r.x0 as f32 + (r.w() as f32 - x.table.width) / 2.0, r.y0 as f32 + r.h() as f32 * 0.12].map(f32::round);
                        let l = Document::table_layer(title, x.table, at, names());
                        d.insert_above_active(l) > 0
                    }
                });
            }
            PressAsk::Pages(p) => {
                let word = t("Seite", "Page");
                let ok = self.edit(title, |d, _| {
                    d.start_pages(&format!("{word} 1"));
                    d.book = Some(p.book);
                    let size = p.size.map(|v| d.mm(v).round().max(1.0) as i32);
                    for l in d.layers.iter_mut() {
                        if let Some(b) = &mut l.board {
                            // Die Umrechnung in Millimeter darf unberührte Seiten nicht verändern.
                            if (b.rect.w() - size[0]).abs() > 1 || (b.rect.h() - size[1]).abs() > 1 {
                                (b.rect.x1, b.rect.y1) = (b.rect.x0 + size[0], b.rect.y0 + size[1]);
                            }
                        }
                    }
                    let n = d.pages().len();
                    (n..if p.fresh { p.count } else { n }).all(|i| d.add_page(i - 1, &format!("{word} {}", i + 1), false).is_some()) && d.arrange_pages()
                });
                if ok {
                    self.show_pages();
                    self.refit(true);
                } else {
                    self.toast(t("Das Dokument würde zu groß.", "The document would become too large."));
                }
            }
            PressAsk::Out(j) => {
                self.finish_modes();
                let Some(p) = self.pick_export("pdf", "PDF") else { return };
                self.write_pdf(*j, with_ext(p, "pdf"));
            }
            PressAsk::In(p) => {
                let v: Vec<usize> = p.on.iter().enumerate().filter(|o| *o.1).map(|o| o.0).collect();
                self.pdf_start(p.book, v, p.dpi, p.paper, p.into, p.name);
            }
            PressAsk::Start(s) => {
                let first = t("Neu", "New");
                self.add_doc(s.build(), s.title(), None, first);
                self.show_pages();
            }
        }
    }
    pub fn write_pdf(&mut self, j: Job, p: PathBuf) {
        let Some((doc, comp)) = self.d().map(|d| (d.doc.clone(), d.comp.clone())) else { return };
        self.spawn(t("Schreibe Datei", "Writing file"), move || {
            let r = book::encode(&doc, &comp, &j).and_then(|b| write_atomic(&p, &b));
            Box::new(move |a: &mut App| match r {
                Ok(()) => a.toast(format!("{} {}", t("Gespeichert:", "Saved:"), file_name(&p))),
                Err(e) => a.error(msg(e.message(de()))),
            })
        });
    }
    pub fn pdf_start(&mut self, b: Arc<pdfin::Book>, pages: Vec<usize>, dpi: f32, paper: bool, into: Into, name: String) {
        let word = t("Seite", "Page");
        let into = if self.docs.is_empty() && into == Into::Layers { Into::Pages } else { into };
        self.spawn(t("Zeichne Seiten", "Rendering pages"), move || {
            let r: io::Result<Vec<Document>> = match into {
                Into::Pages => pdfin::document(&b, &pages, dpi, paper, word).map(|d| vec![d]),
                _ => pages.iter().map(|p| pdfin::document(&b, &[*p], dpi, paper, word)).collect(),
            };
            Box::new(move |a: &mut App| match r {
                Ok(v) if into == Into::Layers => {
                    a.edit(t("PDF-Seiten einfügen", "Insert PDF Pages"), |d, _| {
                        let to = d.color.clone();
                        for mut l in v.into_iter().flat_map(|d| d.layers) {
                            l.pixels = Arc::new(d.take(&l.pixels, &pixelflop_core::color::srgb()));
                            d.insert_above_active(l);
                        }
                        d.color = to;
                        true
                    });
                }
                Ok(v) => {
                    let many = v.len() > 1;
                    for (d, i) in v.into_iter().zip(&pages) {
                        a.add_doc(d, if many { format!("{name} {}", i + 1) } else { name.clone() }, None, t("Öffnen", "Open"));
                    }
                }
                Err(e) => a.error(msg(e.message(de()))),
            })
        });
    }

    /// Blendet das Paneel mit den Seiten ein, beim ersten Mal in einer eigenen Spalte links.
    pub fn show_pages(&mut self) {
        use crate::dock::{Pane, Target};
        if !self.set.simple && self.set.panels.find(Pane::Pages).is_none() {
            self.set.panels.put(Pane::Pages, Target::Left(0));
        } else {
            self.show_pane(Pane::Pages);
        }
    }
    /// Paneel mit allen Seiten.
    pub fn pages_panel(&mut self, ui: &mut Ui) {
        let k = tk();
        let Some(d) = self.docs.get_mut(self.cur) else { return };
        let (pages, now) = (d.doc.pages(), d.doc.page_now());
        let (w, h) = (d.doc.width as f32, d.doc.height as f32);
        let mut go = None;
        ui.horizontal(|ui| {
            for (i, x) in [(Icon::Plus, Extra::PageAdd), (Icon::Duplicate, Extra::PageCopy), (Icon::StepBack, Extra::PageBack), (Icon::StepNext, Extra::PageOn), (Icon::Trash, Extra::PageDelete), (Icon::Settings, Extra::PageSetup)] {
                ui.add_enabled_ui(!pages.is_empty() || matches!(x, Extra::PageAdd | Extra::PageSetup), |ui| {
                    if icon_button(ui, i, 26.0, false, x.name()).clicked() {
                        go = Some(x);
                    }
                });
            }
        });
        if pages.is_empty() {
            hint(ui, t("Dieses Bild hat noch keine Seiten. Mit dem Plus wird es zur ersten Seite und bekommt eine zweite.", "This image has no pages yet. The plus turns it into the first page and adds a second one."));
        } else {
            let tex = d.overview(ui.ctx());
            let facing = d.doc.book.is_some_and(|b| b.facing);
            let cell = ((ui.available_width() - 14.0) / 2.0).clamp(60.0, 150.0);
            let big = pages.iter().map(|p| p.rect.w().max(p.rect.h())).max().unwrap_or(1) as f32;
            let mut rows: Vec<Vec<Option<usize>>> = vec![];
            let mut i = 0;
            if facing {
                rows.push(vec![None, Some(0)]);
                i = 1;
            }
            while i < pages.len() {
                rows.push(vec![Some(i), (i + 1 < pages.len()).then_some(i + 1)]);
                i += 2;
            }
            let mut pick = None;
            for r in rows {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = if facing { 0.0 } else { 6.0 };
                    for q in r {
                        let Some(i) = q else {
                            ui.allocate_exact_size(vec2(cell, 10.0), Sense::hover());
                            continue;
                        };
                        let p = &pages[i];
                        let size = vec2(p.rect.w() as f32, p.rect.h() as f32) * (cell - 6.0) / big;
                        let (r, s) = ui.allocate_exact_size(vec2(cell, size.y + 22.0), Sense::click());
                        let on = now == Some(i);
                        s.widget_info(|| WidgetInfo::selected(Role::ListItem, true, on, format!("{} {}", t("Seite", "Page"), i + 1)));
                        let q = Rect::from_center_size(pos2(r.center().x, r.top() + 2.0 + size.y / 2.0), size);
                        checker(ui.painter(), q, 5.0);
                        if let Some(t) = tex {
                            let uv = Rect::from_min_max(pos2(p.rect.x0 as f32 / w, p.rect.y0 as f32 / h), pos2(p.rect.x1 as f32 / w, p.rect.y1 as f32 / h));
                            ui.painter().image(t, q, uv, Color32::WHITE);
                        }
                        ui.painter().rect_stroke(q, 0.0, Stroke::new(if on { 2.0 } else { 1.0 }, if on { k.accent } else if s.hovered() { k.accent2 } else { k.border2 }), StrokeKind::Outside);
                        ui.painter().text(r.center_bottom() - vec2(0.0, 3.0), Align2::CENTER_BOTTOM, (i + 1).to_string(), FontId::proportional(11.0), if on { k.text } else { k.muted });
                        if s.on_hover_text(&p.name).clicked() {
                            pick = Some(p.id);
                        }
                    }
                });
            }
            if let Some(id) = pick {
                d.select_layer(id);
                let r = d.doc.pages().iter().find(|p| p.id == id).map(|p| p.rect);
                if let (Some(r), Some(c)) = (r, self.ui.canvas) {
                    let ppp = ui.pixels_per_point();
                    let z = ((c.width() - 48.0).max(40.0) * ppp / r.w().max(1) as f32).min((c.height() - 48.0).max(40.0) * ppp / r.h().max(1) as f32);
                    if let Some(v) = &mut d.view {
                        (v.zoom, v.center, v.fit) = (z.clamp(0.01, 64.0), [(r.x0 + r.x1) as f32 / 2.0, (r.y0 + r.y1) as f32 / 2.0], false);
                    }
                }
            }
        }
        if let Some(x) = go {
            self.run(crate::commands::Cmd::X(x));
        }
    }
    /// Ränder und Beschnitt der Seiten im Bild.
    pub fn page_lines(&self, p: &Painter, at: &dyn Fn([f32; 2]) -> Pos2) {
        let Some(d) = self.d().map(|d| &d.doc).filter(|_| self.set.guides) else { return };
        let Some(b) = d.book else { return };
        let k = tk();
        let quad = |r: [f32; 4], c: Color32| p.add(Shape::closed_line([[r[0], r[1]], [r[2], r[1]], [r[2], r[3]], [r[0], r[3]]].map(at).to_vec(), Stroke::new(1.0, c)));
        for (i, q) in d.pages().iter().enumerate() {
            if let Some(a) = d.type_area(i).filter(|_| b.margin.iter().any(|m| *m > 0.0)) {
                quad(a, k.accent.gamma_multiply(0.55));
            }
            if b.bleed > 0.0 {
                let e = d.mm(b.bleed);
                let r = q.rect;
                quad([r.x0 as f32 - e, r.y0 as f32 - e, r.x1 as f32 + e, r.y1 as f32 + e], k.danger.gamma_multiply(0.5));
            }
        }
    }
}

/// Zusammengefasste Angabe der gewählten Seiten; leer heißt alle.
fn spans(on: &[bool]) -> String {
    if on.iter().all(|o| *o) {
        return String::new();
    }
    // Leer hieße „alle“.
    if !on.contains(&true) {
        return "0".into();
    }
    let mut v = vec![];
    let mut i = 0;
    while i < on.len() {
        if on[i] {
            let from = i;
            while i + 1 < on.len() && on[i + 1] {
                i += 1;
            }
            v.push(if from == i { format!("{}", i + 1) } else { format!("{}-{}", from + 1, i + 1) });
        }
        i += 1;
    }
    v.join(", ")
}

/// Nächster Rahmen: rechts daneben, sonst darunter, sonst auf der folgenden Seite.
fn next_frame(d: &mut Document, id: LayerId) -> bool {
    if !d.frame_text(id) {
        return false;
    }
    let Some(b) = d.frame_rect(id) else { return false };
    let nr = d.pages().iter().position(|p| d.layer(p.id).is_some_and(|l| l.find(id)));
    let area = nr.and_then(|n| d.type_area(n)).unwrap_or([0.0, 0.0, d.width as f32, d.height as f32]);
    let (w, h, gap) = (b[2] - b[0], b[3] - b[1], d.mm(5.0).min((b[2] - b[0]) / 4.0));
    let name = t("Textrahmen", "Text Frame");
    let page = nr.map(|n| d.pages()[n].id);
    let r = if b[2] + gap + w <= area[2] + 1.0 {
        [b[2] + gap, b[1], b[2] + gap + w, b[3]]
    } else if b[3] + gap + h <= area[3] + 1.0 {
        [b[0], b[3] + gap, b[2], b[3] + gap + h]
    } else {
        d.start_pages(&format!("{} 1", t("Seite", "Page")));
        let n = nr.unwrap_or(0);
        if n + 1 >= d.pages().len() && d.add_page(n, &format!("{} {}", t("Seite", "Page"), n + 2), false).is_none() {
            return false;
        }
        let (Some(a), Some(p)) = (d.type_area(n + 1), d.pages().get(n + 1).map(|p| p.id)) else { return false };
        return d.chain_more(id, a, Some(p), name).is_some();
    };
    d.chain_more(id, r, page, name).is_some()
}

fn start_ui(ui: &mut Ui, s: &mut Start) -> End {
    let k = tk();
    let list = [Kind::Card, Kind::Postcard, Kind::Folder, Kind::Brochure, Kind::Novel, Kind::Labels(0)];
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        for x in list {
            let one = Start { kind: x, ..s.clone() };
            let on = std::mem::discriminant(&x) == std::mem::discriminant(&s.kind);
            let (r, e) = ui.allocate_exact_size(vec2(148.0, 104.0), Sense::click());
            let n = one.title();
            e.widget_info(|| WidgetInfo::selected(Role::Button, true, on, &n));
            ui.painter().rect(r, k.rad(0.8), if on { k.soft } else { k.panel3.gamma_multiply(if e.hovered() { 1.0 } else { 0.55 }) }, Stroke::new(1.0, if on { k.accent } else { k.border }), StrokeKind::Inside);
            let line = Stroke::new(1.3, if on { k.accent2 } else { k.muted });
            let c = r.center() - vec2(0.0, 12.0);
            let (z, _, b) = one.plan();
            let f = 48.0 / z[0].max(z[1]);
            let q = vec2(z[0], z[1]) * f;
            match (x, b.sheets) {
                (Kind::Labels(_), Sheets::Grid { cols, rows, .. }) => {
                    let q = Rect::from_center_size(c, vec2(38.0, 54.0));
                    ui.painter().rect_stroke(q, 1.0, line, StrokeKind::Middle);
                    for i in 1..cols {
                        ui.painter().vline(q.left() + q.width() * i as f32 / cols as f32, q.y_range(), line);
                    }
                    for i in 1..rows {
                        ui.painter().hline(q.x_range(), q.top() + q.height() * i as f32 / rows as f32, line);
                    }
                }
                _ if b.facing => {
                    for dx in [-0.5, 0.5] {
                        ui.painter().rect_stroke(Rect::from_center_size(c + vec2(dx * q.x, 0.0), q), 1.0, line, StrokeKind::Middle);
                    }
                }
                _ => {
                    let q = Rect::from_center_size(c, q * 1.3);
                    ui.painter().rect_stroke(q, 1.0, line, StrokeKind::Middle);
                    if x == Kind::Folder {
                        for i in [1.0, 2.0] {
                            ui.painter().vline(q.left() + q.width() * i / 3.0, q.y_range(), line);
                        }
                    }
                }
            }
            ui.painter().text(r.center_bottom() - vec2(0.0, 7.0), Align2::CENTER_BOTTOM, n, FontId::proportional(12.0), k.text);
            if e.clicked() && !on {
                s.kind = x;
                if matches!(x, Kind::Brochure | Kind::Novel) {
                    s.pages = if x == Kind::Novel { 32 } else { 8 };
                }
            }
        }
    });
    ui.add_space(6.0);
    match &mut s.kind {
        Kind::Labels(i) => {
            let texts: Vec<String> = LABELS.iter().map(|l| format!("{} × {} mm · {} {}", l.0, l.1, l.2 * l.3, t("Stück", "per sheet"))).collect();
            let opts: Vec<(usize, &str)> = texts.iter().map(String::as_str).enumerate().collect();
            field(ui, t("Bogen A4", "A4 Sheet"), |ui| _ = choice(ui, "label-kind", i, &opts, 230.0));
            hint(ui, t("Du gestaltest ein Etikett. „Für den Druck als PDF ausgeben“ füllt damit den ganzen Bogen.", "You design one label. “Export PDF for Printing” fills the whole sheet with it."));
        }
        Kind::Brochure | Kind::Novel => {
            field(ui, t("Seiten", "Pages"), |ui| _ = ui.add_sized(vec2(84.0, 24.0), DragValue::new(&mut s.pages).range(4..=200)));
            if s.kind == Kind::Brochure && s.pages % 4 != 0 {
                hint(ui, t("Ein geheftetes Heft braucht eine durch 4 teilbare Seitenzahl; am Ende bleiben sonst Seiten leer.", "A stapled booklet needs a page count divisible by 4; otherwise pages at the end stay blank."));
            }
        }
        _ => {}
    }
    let (z, n, b) = s.plan();
    ui.checkbox(&mut s.words, t("Mit Beispieltexten", "With sample text"));
    hint(ui, &format!("{} × {} mm · {} {n} · {} {} mm · 300 dpi", z[0], z[1], t("Seiten:", "Pages:"), t("Beschnitt", "Bleed"), b.bleed));
    footer(ui, t("Anlegen", "Create"), true)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn page_choices_read_as_ranges() {
        assert_eq!(spans(&[true, true, true, false, true]), "1-3, 5");
        assert_eq!(spans(&[true, true]), "");
        assert_eq!(pdfin::range("1-3, 5", 5), [0, 1, 2, 4]);
        assert!(pdfin::range(&spans(&[false, false]), 2).is_empty());
    }
    #[test]
    fn every_template_builds_and_prints() {
        for kind in [Kind::Card, Kind::Postcard, Kind::Folder, Kind::Brochure, Kind::Novel].into_iter().chain((0..LABELS.len()).map(Kind::Labels)) {
            let s = Start { kind, pages: 8, words: true };
            let d = s.build();
            let (size, n, b) = s.plan();
            assert_eq!(d.pages().len(), n, "{kind:?}");
            assert!((page_mm(&d)[0] - size[0]).abs() < 0.1);
            if let Sheets::Grid { cols, rows, gap, paper, .. } = b.sheets {
                assert!(cols as f32 * (size[0] + gap[0]) - gap[0] <= paper[0] + 0.1 && rows as f32 * (size[1] + gap[1]) - gap[1] <= paper[1] + 0.1, "{kind:?}");
            }
            let j = Job { bleed: b.bleed, sheets: b.sheets, ..Default::default() };
            let r = pdfin::Book::open(&book::encode(&d, &Default::default(), &j).unwrap()).unwrap();
            assert!(!r.is_empty());
        }
    }
    #[test]
    fn frames_go_right_then_below_then_to_the_next_page() {
        let mut d = Document::new(1000, 1000, 72.0, None, "");
        d.start_pages("Seite 1");
        let l = Layer::text("T", TextSpec { text: "Wort ".repeat(900), size: 20.0, box_width: Some(350.0), matrix: [1.0, 0.0, 0.0, 1.0, 60.0, 80.0], ..Default::default() });
        let id = d.insert_above_active(l);
        assert!(next_frame(&mut d, id));
        let a = d.frame_rect(d.active).unwrap();
        assert!(a[0] > 400.0 && d.pages().len() == 1);
        let id = d.active;
        assert!(next_frame(&mut d, id));
        assert_eq!(d.pages().len(), 2);
        assert_eq!(d.page_now(), Some(1));
    }
}
