//! Bildinhalte erzeugen: neues Bild, gefüllte Auswahl oder veränderte Fassung, immer als eigene Ebene.

use crate::ai::{Job, Link, Provider};
use crate::app::App;
use crate::bridge::{STOPPED, Stop};
use crate::dialogs::{Dialog, End, field, footer};
use crate::lang::{de, msg, t};
use crate::more::Ask;
use crate::remote::Res;
use crate::widgets::*;
use eframe::egui::*;
use pixelflop_core::buffer::{IRect, Mask, PixelBuf};
use pixelflop_core::color::ColorSetup;
use pixelflop_core::document::{Document, Layer, LayerMask};
use pixelflop_core::io::{self, flat};
use pixelflop_core::transform::{Resample, resample};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode {
    New,
    Fill,
    Change,
}
pub struct Make {
    pub mode: Mode,
    pub prompt: String,
    pub who: Provider,
    /// 0 quadratisch, 1 quer, 2 hoch.
    pub shape: usize,
    pub strength: f32,
}
impl Make {
    pub fn title(&self) -> &'static str {
        match self.mode {
            Mode::New => t("Bild erzeugen", "Generate Image"),
            Mode::Fill => t("Auswahl mit Beschreibung füllen", "Fill Selection from Description"),
            Mode::Change => t("Bild nach Beschreibung ändern", "Change Image from Description"),
        }
    }
}

/// Seitenverhältnisse, die alle Dienste kennen.
const SIZES: [(u32, u32); 3] = [(1024, 1024), (1536, 1024), (1024, 1536)];
fn best_shape(w: f32, h: f32) -> usize {
    let r = w / h.max(1.0);
    if r > 1.22 { 1 } else if r < 0.82 { 2 } else { 0 }
}
/// Vergrößert ein Rechteck um seine Mitte auf eines der Verhältnisse.
fn frame(r: IRect, shape: usize) -> IRect {
    let (w, h) = (r.w() as f32, r.h() as f32);
    let k = SIZES[shape].0 as f32 / SIZES[shape].1 as f32;
    let (nw, nh) = if w / h > k { (w, w / k) } else { (h * k, h) };
    let (nw, nh) = (nw.round() as i32, nh.round() as i32);
    let (x, y) = (r.x0 - (nw - r.w()) / 2, r.y0 - (nh - r.h()) / 2);
    IRect::new(x, y, x + nw, y + nh)
}
/// Ausschnitt, der außerhalb des Bildes mit dessen Randpixeln weitergeht.
fn cut(p: &PixelBuf, r: IRect) -> PixelBuf {
    let mut o = PixelBuf::new(r.w() as u32, r.h() as u32);
    for y in 0..r.h() {
        for x in 0..r.w() {
            o.set(x, y, p.get_clamped(r.x0 + x, r.y0 + y));
        }
    }
    o
}
fn png(p: &PixelBuf) -> Res<Vec<u8>> {
    flat::encode(p, &ColorSetup::default(), &flat::ExportOptions { depth: 8, embed: false, ..Default::default() }).map_err(|e| msg(e.message(de())))
}

/// Alles, was der Hintergrundfaden für den Auftrag braucht.
struct Plan {
    job: Job,
    image: Option<PixelBuf>,
    mask: Option<Mask>,
}
impl Plan {
    fn run(mut self, stop: &Stop) -> Res<(PixelBuf, ColorSetup)> {
        let (w, h) = self.job.size;
        if let Some(p) = &self.image {
            self.job.image = Some(png(&resample(p, w, h, Resample::Bicubic))?);
        }
        if let Some(m) = &self.mask {
            let p = resample(&m.to_pixels(), w, h, Resample::Bilinear);
            self.job.mask = Some(png(&p)?);
            let mut hole = p.clone();
            for y in 0..h as i32 {
                for x in 0..w as i32 {
                    hole.set(x, y, [0, 0, 0, if p.get(x, y)[0] > 8 { 0 } else { 255 }]);
                }
            }
            self.job.hole = Some(png(&hole)?);
        }
        let b = self.job.run(stop)?;
        // Die Dateiart erkennt der Leser am Inhalt.
        let ext = match b.get(..4) {
            Some([0xff, 0xd8, ..]) => "jpg",
            Some(b"RIFF") => "webp",
            _ => "png",
        };
        let d = io::open_bytes(&b, ext, "").map_err(|e| msg(e.message(de())))?.doc;
        let l = d.layers.first().ok_or("")?;
        Ok(((*l.pixels).clone(), d.color.clone()))
    }
}

impl App {
    pub fn ask_make(&mut self, mode: Mode) {
        if mode == Mode::Fill && !self.need_selection() {
            return;
        }
        let shape = self.d().map_or(0, |d| best_shape(d.doc.width as f32, d.doc.height as f32));
        self.dialog = Some(Dialog::Ask(Ask::Make(Make { mode, prompt: String::new(), who: self.set.ai.painter, shape, strength: 0.75 })));
    }
    pub fn make_ui(&mut self, ui: &mut Ui, m: &mut Make) -> End {
        let tip = match m.mode {
            Mode::New => t("Was soll zu sehen sein?", "What should be visible?"),
            Mode::Fill => t("Was soll in der Auswahl zu sehen sein?", "What should be visible in the selection?"),
            Mode::Change => t("Was soll sich am Bild ändern?", "What should change in the image?"),
        };
        let e = ui.add(TextEdit::multiline(&mut m.prompt).hint_text(tip).desired_rows(4).desired_width(f32::INFINITY));
        e.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, tip));
        if m.prompt.is_empty() && !e.has_focus() {
            e.request_focus();
        }
        field(ui, t("Dienst", "Service"), |ui| _ = choice(ui, "make-who", &mut m.who, &Provider::PAINT.map(|p| (p, p.name())), 170.0));
        if m.mode == Mode::New {
            field(ui, t("Format", "Format"), |ui| _ = choice(ui, "make-shape", &mut m.shape, &[(0, t("Quadratisch", "Square")), (1, t("Querformat", "Landscape")), (2, t("Hochformat", "Portrait"))], 170.0));
        }
        if m.who == Provider::Diffusion && m.mode != Mode::New {
            slider(ui, t("Stärke", "Strength"), &mut m.strength, 0.05..=1.0, "");
        }
        let link = Link::new(&self.set.ai, &self.keys, m.who, true);
        let missing = link.missing(true);
        if let Some(w) = missing {
            hint(ui, w);
            if ui.link(t("Einstellungen öffnen", "Open preferences")).clicked() {
                self.set.ai.painter = m.who;
                self.open_prefs(crate::prefs::Page::Ai);
            }
        } else if !m.who.local() {
            hint(ui, &match m.mode {
                Mode::New => format!("{} {}.", t("Die Beschreibung geht an", "The description is sent to"), m.who.name()),
                _ => format!("{} {}. {}", t("Beschreibung und Bildausschnitt gehen an", "The description and this part of the image are sent to"), m.who.name(), t("Je nach Tarif kostet das etwas.", "Depending on your plan this costs money.")),
            });
        }
        footer(ui, t("Erzeugen", "Generate"), missing.is_none() && !m.prompt.trim().is_empty() && self.making.is_none())
    }
    pub fn make_start(&mut self, m: Make) {
        self.set.ai.painter = m.who;
        let link = Link::new(&self.set.ai, &self.keys, m.who, true);
        let (mut shape, mut at, mut image, mut mask, mut keep) = (m.shape, None, None, None, None);
        if let (Some(d), true) = (self.d(), m.mode != Mode::New) {
            let (all, sel) = (d.doc.rect(), d.doc.selection.clone());
            let r = match (&sel, m.mode) {
                (Some(s), Mode::Fill) => {
                    // Etwas Umgebung hilft dem Modell, das Neue passend einzufügen.
                    let b = s.bounds();
                    let r = b.expand((b.w().max(b.h()) / 3).max(32)).intersect(&all.union(&b));
                    if r.w().max(r.h()) < 384 { r.expand((384 - r.w().max(r.h())) / 2) } else { r }
                }
                _ => all,
            };
            shape = best_shape(r.w() as f32, r.h() as f32);
            let r = frame(r, shape);
            image = self.sample_image(true).map(|p| cut(&p, r));
            if let (Some(s), Mode::Fill) = (&sel, m.mode) {
                mask = Some(s.crop(r, 0));
            }
            keep = sel;
            at = Some((d.uid, r));
        } else if let Some(d) = self.d() {
            at = Some((d.uid, IRect::EMPTY));
        }
        let (stop, poster) = (Stop::default(), self.poster());
        self.making = Some(stop.clone());
        let name: String = m.prompt.trim().chars().take(40).collect();
        let title = m.title();
        let job = Job { link, prompt: m.prompt.trim().into(), size: SIZES[shape], image: None, mask: None, hole: None, strength: m.strength };
        std::thread::spawn(move || {
            let r = Plan { job, image, mask }.run(&stop);
            poster.post(move |a| {
                if stop.on() {
                    return;
                }
                a.making = None;
                match r {
                    Err(e) if e == STOPPED => {}
                    Err(e) => a.error(e),
                    Ok((p, color)) => a.make_done(title, name, p, &color, at, keep, m.mode),
                }
            });
        });
    }
    #[allow(clippy::too_many_arguments)]
    fn make_done(&mut self, title: &str, name: String, p: PixelBuf, color: &ColorSetup, at: Option<(u64, IRect)>, sel: Option<Arc<Mask>>, mode: Mode) {
        let i = at.and_then(|(u, _)| self.docs.iter().position(|d| d.uid == u));
        let (Some(i), Some((_, r))) = (i, at) else {
            // Ohne offenes Bild, oder wenn es inzwischen geschlossen ist, entsteht ein neues.
            let mut d = Document::from_layers(p.w, p.h, 72.0, vec![Layer::raster(name.clone(), p, 0, 0)]);
            d.color = color.clone();
            self.add_doc(d, name, None, title);
            return;
        };
        self.cur = i;
        self.edit(title, |d, _| {
            let p = d.take(&p, &color.profile());
            let r = if r.is_empty() {
                let k = (d.width as f32 / p.w as f32).min(d.height as f32 / p.h as f32);
                let (w, h) = (((p.w as f32 * k).round() as i32).max(1), ((p.h as f32 * k).round() as i32).max(1));
                let (x, y) = ((d.width as i32 - w) / 2, (d.height as i32 - h) / 2);
                IRect::new(x, y, x + w, y + h)
            } else {
                r
            };
            let p = resample(&p, r.w() as u32, r.h() as u32, Resample::Bicubic);
            // Was über das Bild hinausreichte, war nur Ergänzung für den Dienst.
            let v = r.intersect(&d.rect());
            let (p, x, y) = if v == r || mode == Mode::New { (p, r.x0, r.y0) } else { (p.crop(v.translate(-r.x0, -r.y0)), v.x0, v.y0) };
            let mut l = Layer::raster(name, p, x, y);
            if let (Some(s), true) = (sel, mode != Mode::New) {
                l.mask = Some(LayerMask::new((*s).clone()));
            }
            d.insert_above_active(l);
            d.selection = None;
            true
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_cover_the_selection() {
        for r in [IRect::new(10, 10, 110, 40), IRect::new(0, 0, 30, 300), IRect::new(5, 5, 105, 100)] {
            let s = best_shape(r.w() as f32, r.h() as f32);
            let f = frame(r, s);
            assert!(f.intersect(&r) == r, "{f:?}");
            let k = f.w() as f32 / f.h() as f32 / (SIZES[s].0 as f32 / SIZES[s].1 as f32);
            assert!((k - 1.0).abs() < 0.03, "{k}");
        }
    }
}
