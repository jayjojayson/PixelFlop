//! Drucken: PixelFlop setzt das Bild auf ein Blatt und übergibt es dem Drucksystem des Rechners.

use crate::app::App;
use crate::files::with_ext;
use crate::lang::{de, msg, t};
use crate::theme::tk;
use crate::widgets::*;
use eframe::egui::*;
use pixelflop_core::buffer::PixelBuf;
use pixelflop_core::color::{self, ColorSetup, Intent};
use pixelflop_core::io::pdf::{self, Page};
use pixelflop_core::io::write_atomic;
use pixelflop_core::transform::{Resample, resample};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

/// Name, Breite und Höhe in Millimetern, Bezeichnung im Drucksystem.
const PAPERS: [(&str, f32, f32, &str); 10] = [
    ("A4", 210.0, 297.0, "A4"),
    ("A3", 297.0, 420.0, "A3"),
    ("A5", 148.0, 210.0, "A5"),
    ("A6", 105.0, 148.0, "A6"),
    ("10 × 15 cm", 101.6, 152.4, "4x6"),
    ("13 × 18 cm", 127.0, 177.8, "5x7"),
    ("20 × 25 cm", 203.2, 254.0, "8x10"),
    ("Letter", 215.9, 279.4, "Letter"),
    ("Legal", 215.9, 355.6, "Legal"),
    ("Tabloid", 279.4, 431.8, "Tabloid"),
];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Fit {
    /// So groß wie möglich innerhalb der Ränder
    Page,
    /// Füllt das Blatt, Überstehendes entfällt
    Cover,
    /// Größe nach der Auflösung des Bildes, in Prozent
    Scale,
}

#[derive(Clone)]
pub struct PrintSetup {
    printers: Option<Vec<String>>,
    printer: usize,
    paper: usize,
    /// 0 passend zum Bild, 1 hoch, 2 quer
    turn: u8,
    fit: Fit,
    percent: f32,
    margin: f32,
    marks: bool,
    copies: u32,
    image: Arc<PixelBuf>,
    color: ColorSetup,
    dpi: f32,
    title: String,
    thumb: Option<TextureHandle>,
}
impl PrintSetup {
    pub fn new(a: &App) -> Option<Self> {
        let d = a.d()?;
        let (image, color) = d.comp.output(&d.doc);
        Some(Self { printers: None, printer: 0, paper: 0, turn: 0, fit: Fit::Page, percent: 100.0, margin: 10.0, marks: false, copies: 1, image: Arc::new(image), color, dpi: d.doc.dpi, title: d.title.clone(), thumb: None })
    }
    pub fn page(&self) -> Page {
        let (_, w, h, _) = PAPERS[self.paper];
        let (iw, ih) = (self.image.w as f32, self.image.h as f32);
        let wide = match self.turn {
            0 => iw > ih,
            t => t == 2,
        };
        let paper = if wide { [h, w] } else { [w, h] };
        let room = [paper[0] - 2.0 * self.margin, paper[1] - 2.0 * self.margin].map(|v| v.max(1.0));
        let k = match self.fit {
            Fit::Page => (room[0] / iw).min(room[1] / ih),
            Fit::Cover => (paper[0] / iw).max(paper[1] / ih),
            Fit::Scale => 25.4 / self.dpi.max(1.0) * self.percent / 100.0,
        };
        let (iw, ih) = (iw * k, ih * k);
        Page { paper, image: [(paper[0] - iw) / 2.0, (paper[1] - ih) / 2.0, iw, ih], marks: self.marks }
    }
    fn pdf(&self) -> pixelflop_core::io::Result<Vec<u8>> {
        pdf::encode(&self.image, &self.color, &self.page())
    }
}

#[cfg(windows)]
fn quiet(c: &mut Command) -> &mut Command {
    use std::os::windows::process::CommandExt;
    // Ohne diese Angabe blitzt ein Konsolenfenster auf.
    c.creation_flags(0x0800_0000)
}
#[cfg(not(windows))]
fn quiet(c: &mut Command) -> &mut Command {
    c
}
fn output(c: &mut Command) -> Result<String, String> {
    let o = quiet(c).stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
    if o.status.success() {
        return Ok(String::from_utf8_lossy(&o.stdout).into_owned());
    }
    let e = String::from_utf8_lossy(&o.stderr).trim().to_string();
    Err(if e.is_empty() { o.status.to_string() } else { e })
}
#[cfg(windows)]
fn powershell(script: &str) -> Command {
    let mut c = Command::new("powershell.exe");
    c.args(["-NoProfile", "-NonInteractive", "-Command", script]);
    c
}

/// Eingerichtete Drucker, der Standarddrucker zuerst.
pub fn printers() -> Vec<String> {
    #[cfg(windows)]
    let (list, first) = {
        let head = "[Console]::OutputEncoding=[Text.Encoding]::UTF8;Add-Type -AssemblyName System.Drawing;";
        (output(&mut powershell(&format!("{head}[System.Drawing.Printing.PrinterSettings]::InstalledPrinters"))), output(&mut powershell(&format!("{head}(New-Object System.Drawing.Printing.PrinterSettings).PrinterName"))).unwrap_or_default().trim().to_string())
    };
    #[cfg(not(windows))]
    let (list, first) = {
        let d = output(Command::new("lpstat").arg("-d").env("LC_ALL", "C")).unwrap_or_default();
        (output(Command::new("lpstat").arg("-e")), d.rsplit(": ").next().filter(|_| d.contains(": ")).unwrap_or_default().trim().to_string())
    };
    let mut v: Vec<String> = list.unwrap_or_default().lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
    v.sort_by_key(|p| *p != first);
    v
}

fn temp(ext: &str) -> PathBuf {
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    std::env::temp_dir().join(format!("pixelflop-{}-{n}.{ext}", std::process::id()))
}

#[cfg(not(windows))]
fn send(s: &PrintSetup, printer: &str) -> Result<(), String> {
    let f = temp("pdf");
    write_atomic(&f, &s.pdf().map_err(|e| msg(e.message(de())))?).map_err(|e| msg(e.message(de())))?;
    let media = PAPERS[s.paper].3;
    let r = output(Command::new("lp").args(["-d", printer, "-n", &s.copies.to_string(), "-t", &s.title, "-o", &format!("media={media}"), "-o", "print-scaling=none", "--"]).arg(&f));
    // Das Drucksystem hat sich die Datei beim Annehmen kopiert.
    let _ = std::fs::remove_file(&f);
    r.map(|_| ())
}
#[cfg(windows)]
fn send(s: &PrintSetup, printer: &str) -> Result<(), String> {
    use pixelflop_core::io::flat;
    // Windows druckt ein Bild mit seinen eigenen Treibern; alle Angaben reisen als Umgebungsvariablen.
    const SCRIPT: &str = r"
$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.Drawing
$inv=[Globalization.CultureInfo]::InvariantCulture
$n={param($k) [single]::Parse([Environment]::GetEnvironmentVariable($k),$inv)}
$img=[System.Drawing.Image]::FromFile($env:PF_FILE)
$doc=New-Object System.Drawing.Printing.PrintDocument
$doc.DocumentName=$env:PF_TITLE
$doc.PrinterSettings.PrinterName=$env:PF_PRINTER
$doc.PrinterSettings.Copies=[int16]$env:PF_COPIES
$doc.PrintController=New-Object System.Drawing.Printing.StandardPrintController
$pw=& $n PF_PW; $ph=& $n PF_PH
$short=[Math]::Min($pw,$ph); $long=[Math]::Max($pw,$ph)
$size=$null
foreach($p in $doc.PrinterSettings.PaperSizes){ if([Math]::Abs($p.Width-$short) -lt 6 -and [Math]::Abs($p.Height-$long) -lt 6){$size=$p;break} }
if(-not $size){$size=New-Object System.Drawing.Printing.PaperSize('PixelFlop',[int]$short,[int]$long)}
$doc.DefaultPageSettings.PaperSize=$size
$doc.DefaultPageSettings.Landscape=$pw -gt $ph
$doc.OriginAtMargins=$false
$x=& $n PF_X; $y=& $n PF_Y; $w=& $n PF_W; $h=& $n PF_H
$doc.add_PrintPage({param($s,$e)
 $g=$e.Graphics
 $g.TranslateTransform(-$e.PageSettings.HardMarginX,-$e.PageSettings.HardMarginY)
 $g.InterpolationMode='HighQualityBicubic'
 $g.DrawImage($img,(New-Object System.Drawing.RectangleF($x,$y,$w,$h)))
 if($env:PF_MARKS -eq '1'){
  $pen=New-Object System.Drawing.Pen([System.Drawing.Color]::Black,0.35)
  foreach($c in @(@($x,-1),@(($x+$w),1))){ foreach($r in @(@($y,-1),@(($y+$h),1))){
   $g.DrawLine($pen,[single]($c[0]+$c[1]*12),[single]$r[0],[single]($c[0]+$c[1]*31),[single]$r[0])
   $g.DrawLine($pen,[single]$c[0],[single]($r[0]+$r[1]*12),[single]$c[0],[single]($r[0]+$r[1]*31)) }}
 }
 $e.HasMorePages=$false
})
$doc.Print()
$img.Dispose()";
    let f = temp("png");
    let b = flat::encode(&s.image, &s.color, &flat::ExportOptions { srgb: true, transparency: false, depth: 8, dpi: s.dpi, ..Default::default() }).map_err(|e| msg(e.message(de())))?;
    write_atomic(&f, &b).map_err(|e| msg(e.message(de())))?;
    let p = s.page();
    let mut c = powershell(SCRIPT);
    c.env("PF_FILE", &f).env("PF_PRINTER", printer).env("PF_TITLE", &s.title).env("PF_COPIES", s.copies.to_string()).env("PF_MARKS", if s.marks { "1" } else { "0" });
    // Hundertstel Zoll
    for (k, v) in [("PF_PW", p.paper[0]), ("PF_PH", p.paper[1]), ("PF_X", p.image[0]), ("PF_Y", p.image[1]), ("PF_W", p.image[2]), ("PF_H", p.image[3])] {
        c.env(k, format!("{:.3}", v / 25.4 * 100.0));
    }
    let r = output(&mut c);
    let _ = std::fs::remove_file(&f);
    r.map(|_| ())
}

/// Öffnet eine Datei mit dem dafür eingerichteten Programm.
fn show(f: &Path) -> Result<(), String> {
    let mut c = if cfg!(target_os = "macos") {
        Command::new("open")
    } else if cfg!(windows) {
        Command::new("explorer.exe")
    } else {
        Command::new("xdg-open")
    };
    quiet(c.arg(f)).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// Was im Druckdialog gewählt wurde.
#[derive(PartialEq, Clone, Copy)]
pub enum Go {
    Stay,
    Print,
    Close,
}

impl App {
    pub fn print_dialog(&mut self) {
        self.finish_modes();
        let Some(s) = PrintSetup::new(self) else { return };
        self.dialog = Some(crate::dialogs::Dialog::Print(Box::new(s)));
        self.spawn(t("Suche Drucker", "Looking for printers"), || {
            let v = printers();
            Box::new(move |a: &mut App| {
                if let Some(crate::dialogs::Dialog::Print(s)) = &mut a.dialog {
                    s.printers = Some(v);
                }
            })
        });
    }
    pub fn print_ui(&mut self, ui: &mut Ui, s: &mut PrintSetup) -> Go {
        let mut go = Go::Stay;
        ui.horizontal_top(|ui| {
            self.sheet(ui, s);
            ui.add_space(14.0);
            ui.vertical(|ui| {
                ui.set_width(300.0);
                let row = |ui: &mut Ui, n: &str, f: &mut dyn FnMut(&mut Ui)| {
                    ui.horizontal(|ui| {
                        let (r, x) = ui.allocate_exact_size(vec2(92.0, 24.0), Sense::hover());
                        x.widget_info(|| WidgetInfo::labeled(Role::Label, true, n));
                        ui.painter().text(r.left_center(), Align2::LEFT_CENTER, n, FontId::proportional(12.5), tk().muted);
                        f(ui);
                    });
                };
                let names = s.printers.clone().unwrap_or_default();
                row(ui, t("Drucker", "Printer"), &mut |ui| {
                    if s.printers.is_none() {
                        ui.add(Spinner::new().size(13.0));
                    } else if names.is_empty() {
                        ui.label(RichText::new(t("Kein Drucker eingerichtet", "No printer set up")).color(tk().muted));
                    } else {
                        let v: Vec<(usize, &str)> = names.iter().map(String::as_str).enumerate().collect();
                        choice(ui, "print-printer", &mut s.printer, &v, 190.0);
                    }
                });
                let papers: Vec<(usize, &str)> = PAPERS.iter().map(|p| p.0).enumerate().collect();
                row(ui, t("Papier", "Paper"), &mut |ui| _ = choice(ui, "print-paper", &mut s.paper, &papers, 190.0));
                row(ui, t("Ausrichtung", "Orientation"), &mut |ui| _ = choice(ui, "print-turn", &mut s.turn, &[(0, t("Passend zum Bild", "Match image")), (1, t("Hochformat", "Portrait")), (2, t("Querformat", "Landscape"))], 190.0));
                row(ui, t("Größe", "Size"), &mut |ui| _ = choice(ui, "print-fit", &mut s.fit, &[(Fit::Page, t("In die Ränder einpassen", "Fit inside margins")), (Fit::Cover, t("Blatt füllen", "Fill the sheet")), (Fit::Scale, t("Originalgröße", "Actual size"))], 190.0));
                match s.fit {
                    Fit::Page => _ = slider(ui, t("Rand", "Margin"), &mut s.margin, 0.0..=50.0, "mm"),
                    Fit::Scale => _ = slider(ui, t("Skalierung", "Scale"), &mut s.percent, 1.0..=400.0, "%"),
                    Fit::Cover => {}
                }
                row(ui, t("Exemplare", "Copies"), &mut |ui| _ = ui.add_sized(vec2(70.0, 24.0), DragValue::new(&mut s.copies).range(1..=99)));
                ui.checkbox(&mut s.marks, t("Schnittmarken", "Crop marks"));
                let p = s.page();
                let dpi = s.image.w as f32 / (p.image[2] / 25.4);
                hint(ui, &format!("{:.1} × {:.1} cm, {dpi:.0} dpi", p.image[2] / 10.0, p.image[3] / 10.0));
                if dpi < 150.0 {
                    hint(ui, t("Unter 150 dpi kann der Druck unscharf wirken.", "Below 150 dpi the print may look soft."));
                }
            });
        });
        ui.add_space(12.0);
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            let ready = s.printers.as_ref().is_some_and(|p| !p.is_empty());
            ui.add_enabled_ui(ready, |ui| {
                if primary(ui, t("Drucken", "Print")).clicked() {
                    go = Go::Print;
                }
            });
            if ui.add_sized(vec2(90.0, 28.0), Button::new(t("Abbrechen", "Cancel"))).clicked() {
                go = Go::Close;
            }
            if ui.add_sized(vec2(130.0, 28.0), Button::new(t("Als PDF sichern …", "Save as PDF…"))).clicked() {
                self.print_pdf(s, false);
            }
            let tip = t("Öffnet die fertige Seite in der PDF-Anzeige, deren Druckdialog alle Einstellungen des Druckers kennt.", "Opens the finished page in your PDF viewer, whose print dialog knows every printer setting.");
            if ui.add_sized(vec2(130.0, 28.0), Button::new(t("In PDF-Anzeige", "In PDF Viewer"))).on_hover_text(tip).clicked() {
                self.print_pdf(s, true);
            }
        });
        go
    }
    /// Das Blatt mit dem Bild in seiner wirklichen Lage.
    fn sheet(&self, ui: &mut Ui, s: &mut PrintSetup) {
        let k = tk();
        let (r, x) = ui.allocate_exact_size(vec2(270.0, 300.0), Sense::hover());
        x.widget_info(|| WidgetInfo::labeled(Role::Image, true, t("Druckvorschau", "Print preview")));
        let p = s.page();
        let f = ((r.width() - 16.0) / p.paper[0]).min((r.height() - 16.0) / p.paper[1]);
        let paper = Rect::from_center_size(r.center(), vec2(p.paper[0], p.paper[1]) * f);
        let g = ui.painter();
        g.rect_filled(r, k.rad(0.8), k.panel3);
        g.rect_filled(paper, 0.0, Color32::WHITE);
        let tex = s.thumb.get_or_insert_with(|| {
            let q = 480.0 / s.image.w.max(s.image.h) as f32;
            let small = if q < 1.0 { resample(&s.image, ((s.image.w as f32 * q) as u32).max(1), ((s.image.h as f32 * q) as u32).max(1), Resample::Bilinear) } else { (*s.image).clone() };
            let mut small = s.color.out(&small, &color::srgb(), Intent::Perceptual);
            small.set_depth(8);
            ui.ctx().load_texture("druck", ColorImage::from_rgba_unmultiplied([small.w as usize, small.h as usize], &small.data), TextureOptions::LINEAR)
        });
        let at = |x: f32, y: f32| paper.min + vec2(x, y) * f;
        let [x, y, w, h] = p.image;
        let img = Rect::from_min_max(at(x, y), at(x + w, y + h));
        g.with_clip_rect(paper).image(tex.id(), img, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
        if s.marks {
            let c = g.with_clip_rect(paper);
            let line = Stroke::new(1.0, Color32::BLACK);
            for (cx, sx) in [(x, -1.0), (x + w, 1.0)] {
                for (cy, sy) in [(y, -1.0), (y + h, 1.0)] {
                    c.line_segment([at(cx + sx * 3.0, cy), at(cx + sx * 8.0, cy)], line);
                    c.line_segment([at(cx, cy + sy * 3.0), at(cx, cy + sy * 8.0)], line);
                }
            }
        }
        g.rect_stroke(paper, 0.0, Stroke::new(1.0, k.border2), StrokeKind::Outside);
    }
    pub fn print_now(&mut self, s: PrintSetup) {
        let Some(name) = s.printers.as_ref().and_then(|p| p.get(s.printer)).cloned() else { return };
        self.spawn(t("Drucke", "Printing"), move || {
            let r = send(&s, &name);
            Box::new(move |a: &mut App| match r {
                Ok(()) => a.toast(format!("{} {name}", t("An den Drucker übergeben:", "Sent to printer:"))),
                Err(e) => a.error(format!("{} {e}", t("Drucken fehlgeschlagen:", "Printing failed:"))),
            })
        });
    }
    fn print_pdf(&mut self, s: &PrintSetup, open: bool) {
        let stem = Path::new(&s.title).file_stem().map_or_else(String::new, |s| s.to_string_lossy().into_owned());
        let to = if open {
            temp("pdf")
        } else {
            let Some(p) = self.picker().set_title(t("Als PDF sichern", "Save as PDF")).add_filter("PDF", &["pdf"]).set_file_name(format!("{stem}.pdf")).save_file() else { return };
            with_ext(p, "pdf")
        };
        let s = s.clone();
        self.spawn(t("Schreibe Datei", "Writing file"), move || {
            let r = s.pdf().and_then(|b| write_atomic(&to, &b)).map_err(|e| msg(e.message(de()))).and_then(|()| if open { show(&to) } else { Ok(()) });
            Box::new(move |a: &mut App| match r {
                Ok(()) if open => {}
                Ok(()) => a.toast(format!("{} {}", t("Gespeichert:", "Saved:"), to.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned()))),
                Err(e) => a.error(e),
            })
        });
    }
}
