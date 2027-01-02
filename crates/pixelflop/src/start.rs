//! Startseite: die drei Bereiche, zuletzt verwendete Dateien und Wege zum Projekt.

use crate::app::App;
use crate::commands::Cmd;
use crate::files::file_name;
use crate::icons::{self, Icon};
use crate::lang::t;
use crate::layout::backdrop;
use crate::more::Extra;
use crate::theme::{semibold, tk};
use crate::widgets::{vline, wordmark};
use eframe::egui::*;
use pixelflop_core::buffer::PixelBuf;
use pixelflop_core::io::{self, flat};
use pixelflop_core::transform::{Resample, resample};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

/// So viele Dateien merkt sich das Programm höchstens.
pub const KEPT: usize = 12;
/// So viele davon zeigt die Startseite höchstens.
pub const MOST: usize = 10;

/// Was die Startseite von einer Datei weiß.
struct Seen {
    /// Letzte Änderung; `None`, wenn die Datei gerade nicht da ist.
    changed: Option<u64>,
    tex: Option<TextureHandle>,
}
#[derive(Default)]
pub struct Start {
    seen: HashMap<PathBuf, Seen>,
    list: Vec<PathBuf>,
    pass: u64,
    rx: Option<Receiver<(PathBuf, Option<u64>, Option<ColorImage>)>>,
}
impl Start {
    /// Sieht im Hintergrund nach den Dateien, sobald die Seite erscheint oder sich die Liste ändert.
    fn refresh(&mut self, ctx: &Context, list: &[PathBuf]) {
        let pass = ctx.cumulative_pass_nr();
        let back = pass > self.pass + 1;
        self.pass = pass;
        if back || self.list != list {
            self.list = list.to_vec();
            let (tx, rx) = channel();
            self.rx = Some(rx);
            let (list, ctx) = (list.to_vec(), ctx.clone());
            let cache = crate::settings::dirs().map(|d| d.data.join("thumbs"));
            std::thread::spawn(move || {
                // Erst schnell sagen, was es noch gibt, dann die Bilder.
                let when: Vec<Option<u64>> = list.iter().map(|p| changed(p)).collect();
                for (p, c) in list.iter().zip(&when) {
                    if tx.send((p.clone(), *c, None)).is_err() {
                        return;
                    }
                }
                ctx.request_repaint();
                for (p, c) in list.iter().zip(when) {
                    let Some(i) = c.and_then(|c| small(p, c, cache.as_deref())) else { continue };
                    if tx.send((p.clone(), c, Some(i))).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            });
        }
        for (p, changed, img) in self.rx.iter().flat_map(|r| r.try_iter()) {
            let e = self.seen.entry(p).or_insert(Seen { changed, tex: None });
            e.changed = changed;
            if let Some(i) = img {
                e.tex = Some(ctx.load_texture("zuletzt", i, TextureOptions::LINEAR));
            }
        }
    }
}
fn changed(p: &Path) -> Option<u64> {
    let m = std::fs::metadata(p).ok()?;
    Some(m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs()))
}
fn is_model(p: &Path) -> bool {
    let e = io::kind(p);
    e == pixelflop_cad::io::EXT || pixelflop_cad::io::IN.contains(&e.as_str())
}
/// Kleines Bild einer Datei; sehr große bleiben beim Symbol.
fn small(p: &Path, changed: u64, cache: Option<&Path>) -> Option<ColorImage> {
    if std::fs::metadata(p).ok()?.len() > 400 << 20 {
        return None;
    }
    let b: PixelBuf = if is_model(p) {
        flat::decode_pixels(&pixelflop_cad::io::preview(&std::fs::read(p).ok()?)?, "png").ok()?.pixels
    } else {
        crate::photos::glance(p, changed, cache.filter(|c| c.is_dir()))?.1
    };
    let k = 128.0 / b.w.min(b.h).max(1) as f32;
    let n = |v: u32| ((v as f32 * k).round() as u32).clamp(1, 1024);
    let b = if k < 1.0 { resample(&b, n(b.w), n(b.h), Resample::Bilinear) } else { b };
    Some(ColorImage::from_rgba_unmultiplied([b.w as usize, b.h as usize], &b.data))
}

impl App {
    /// Startbild: Auswahl zwischen Bildern, Fotos und 3D.
    pub fn welcome(&mut self, ui: &mut Ui) {
        let r = ui.available_rect_before_wrap();
        backdrop(ui.painter(), r);
        let list: Vec<PathBuf> = self.set.recent.iter().take(self.set.recent_shown.min(MOST)).cloned().collect();
        let w = 820.0f32.min(r.width() - 40.0);
        let cols = if w > 560.0 { 2 } else { 1 };
        let mut go = None;
        // Die Höhe ist erst nach dem ersten Bild bekannt; so bleibt alles in der Mitte.
        let id = Id::unique("start-height").with((list.len(), cols));
        let h = ui.data(|d| d.get_temp::<f32>(id));
        let mut ui = ui.new_child(UiBuilder::new().max_rect(r).layout(Layout::top_down(Align::Center)));
        ScrollArea::vertical().auto_shrink(false).show(&mut ui, |ui| {
            let top = ((r.height() - h.unwrap_or(500.0)) / 2.0).max(8.0);
            let body = Rect::from_min_size(pos2(r.center().x - w / 2.0, ui.cursor().min.y + top), vec2(w, 100.0));
            let used = ui.scope_builder(UiBuilder::new().max_rect(body).layout(Layout::top_down(Align::Center)), |ui| {
                self.start_areas(ui, &mut go);
                if !list.is_empty() {
                    ui.add_space(18.0);
                    self.start_recent(ui, &list, cols, &mut go);
                }
            });
            let now = used.response.rect.height();
            if h != Some(now) {
                ui.data_mut(|d| d.insert_temp(id, now));
                ui.ctx().request_repaint();
            }
            ui.add_space(8.0);
        });
        if let Some(c) = go {
            self.run(c);
        }
    }
    fn start_areas(&mut self, ui: &mut Ui, go: &mut Option<Cmd>) {
        let k = tk();
        let (lr, _) = ui.allocate_exact_size(Vec2::splat(72.0), Sense::hover());
        icons::logo(ui.painter(), lr);
        ui.add_space(8.0);
        wordmark(ui, 28.0);
        ui.add_space(4.0);
        ui.label(RichText::new(t("Was möchtest du machen?", "What would you like to do?")).size(14.0).color(k.muted));
        ui.add_space(18.0);
        let gap = 16.0;
        let w = (ui.available_width() - gap * 2.0) / 3.0;
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 190.0), Sense::hover());
        let cards = [
            (Icon::Image, t("Bild", "Image"), t("Fotos bearbeiten, malen und gestalten, mit Ebenen, Masken und Filtern", "Edit photos, paint and design with layers, masks and filters"), t("Neues Bild", "New Image"), Cmd::New),
            (Icon::PhotoCompare, t("Fotos", "Photos"), t("Ordner durchsehen, bewerten, RAW entwickeln und viele Fotos auf einmal ausgeben", "Browse folders, rate, develop RAW and output many photos at once"), t("Fotos verwalten", "Manage Photos"), Cmd::X(Extra::Photos)),
            (Icon::CadBox, t("3D-Modell", "3D Model"), t("Skizze zeichnen, in die Höhe ziehen und als STL für den 3D-Druck sichern", "Draw a sketch, pull it into shape and save it as STL for 3D printing"), t("Neues 3D-Modell", "New 3D Model"), Cmd::X(Extra::NewModel)),
        ];
        for (i, (icon, title, text, button, c)) in cards.into_iter().enumerate() {
            let b = Rect::from_min_size(row.min + vec2(i as f32 * (w + gap), 0.0), vec2(w, row.height()));
            let s = ui.interact(b, ui.scope_id().with(("start", i)), Sense::click());
            s.widget_info(|| WidgetInfo::labeled(Role::Button, true, button));
            let hot = s.hovered() || s.has_focus();
            let p = ui.painter();
            p.rect(b, k.rad(1.4), if hot { k.panel2 } else { k.panel }, Stroke::new(if hot { 1.6 } else { 1.0 }, if hot { k.accent } else { k.border2 }), StrokeKind::Inside);
            icons::paint(p, Rect::from_center_size(b.center_top() + vec2(0.0, 40.0), Vec2::splat(40.0)), icon, if hot { k.accent2 } else { k.text });
            p.text(b.center_top() + vec2(0.0, 79.0), Align2::CENTER_CENTER, title, semibold(16.0), k.text);
            let mut job = text::LayoutJob::simple(text.into(), FontId::proportional(12.0), k.muted, w - 40.0);
            job.halign = Align::Center;
            let g = p.layout_job(job);
            p.galley(b.center_top() + vec2(0.0, 97.0), g, k.muted);
            let g = p.layout_no_wrap(button.into(), semibold(12.5), if k.gradient || hot { Color32::WHITE } else { k.accent2 });
            let q = Rect::from_center_size(b.center_bottom() - vec2(0.0, 28.0), g.size() + vec2(32.0, 14.0));
            if k.gradient {
                crate::widgets::brand_rect(p, q, k.rad(0.8), if hot { 1.0 } else { 0.92 });
            } else {
                p.rect(q, k.rad(0.8), if hot { k.accent } else { k.soft }, Stroke::new(1.0, k.accent), StrokeKind::Inside);
            }
            p.galley(q.center() - g.size() / 2.0, g, k.text);
            if s.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                *go = Some(c);
            }
        }
        ui.add_space(16.0);
        ui.allocate_ui_with_layout(vec2(290.0, 29.0), Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            for (n, c) in [(t("Öffnen …", "Open…").to_string(), Cmd::Open), (Cmd::X(Extra::Help).name(), Cmd::X(Extra::Help))] {
                if ui.add(Button::new(n).min_size(vec2(140.0, 29.0))).clicked() {
                    *go = Some(c);
                }
            }
        });
        ui.add_space(8.0);
        ui.label(RichText::new(t("oder Bilder und 3D-Dateien hierher ziehen", "or drop images and 3D files here")).size(12.0).color(k.muted));
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            let id = Id::unique("welcome-view");
            let w = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(130.0);
            ui.add_space((ui.available_width() - w) / 2.0 - ui.spacing().item_spacing.x);
            let x0 = ui.cursor().min.x;
            self.view_choice(ui);
            let used = ui.min_rect().max.x - x0;
            ui.data_mut(|d| d.insert_temp(id, used));
        });
    }
    /// Zuletzt verwendete Dateien als schlichte Zeilen mit Bild, Ordner und Alter.
    fn start_recent(&mut self, ui: &mut Ui, list: &[PathBuf], cols: usize, go: &mut Option<Cmd>) {
        let k = tk();
        self.start.refresh(ui.ctx(), list);
        let gap = 28.0;
        let (all, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0 + ROW * list.len().div_ceil(cols) as f32), Sense::hover());
        let p = ui.painter().clone();
        let head = p.text(all.min + vec2(0.0, 9.0), Align2::LEFT_CENTER, t("Zuletzt verwendet", "Recent"), semibold(12.5), k.muted);
        p.hline(head.max.x + 12.0..=all.max.x, all.min.y + 9.5, Stroke::new(1.0, k.border2));
        let w = (all.width() - gap * (cols - 1) as f32) / cols as f32;
        for (i, f) in list.iter().enumerate() {
            let r = Rect::from_min_size(all.min + vec2((i % cols) as f32 * (w + gap), 28.0 + (i / cols) as f32 * ROW), vec2(w, ROW));
            let name = file_name(f);
            let s = ui.interact(r, ui.scope_id().with(("recent", i)), Sense::click());
            s.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
            let seen = self.start.seen.get(f);
            let gone = seen.is_some_and(|s| s.changed.is_none());
            let hot = ui.ctx().animate_bool_with_time(s.id, s.hovered() || s.has_focus(), 0.12);
            if hot > 0.0 {
                // Läuft nach rechts weich aus.
                let mut m = Mesh::default();
                let c = k.accent.gamma_multiply(0.16 * hot);
                for (q, c) in [(r.left_top(), c), (r.right_top(), Color32::TRANSPARENT), (r.left_bottom(), c), (r.right_bottom(), Color32::TRANSPARENT)] {
                    m.colored_vertex(q, c);
                }
                m.add_triangle(0, 1, 2);
                m.add_triangle(1, 2, 3);
                p.add(m);
            }
            if i + cols < list.len() {
                p.hline(r.x_range(), r.max.y, Stroke::new(1.0, k.border2.gamma_multiply(0.6)));
            }
            let x = r.min.x + 10.0 + 3.0 * hot;
            let pic = Rect::from_min_size(pos2(x, r.center().y - 17.0), vec2(48.0, 34.0));
            let model = is_model(f);
            match seen.and_then(|s| s.tex.as_ref()) {
                Some(tex) => {
                    let z = tex.resolution_vec2();
                    p.rect_filled(pic, 0.0, k.panel3);
                    if model {
                        let n = z * (pic.width() / z.x).min(pic.height() / z.y);
                        p.image(tex.id(), Rect::from_center_size(pic.center(), n), FULL, Color32::WHITE);
                    } else {
                        // Füllt das Feld, was übersteht, fällt weg.
                        let n = z * (pic.width() / z.x).max(pic.height() / z.y);
                        let cut = pic.size() / n;
                        p.image(tex.id(), pic, Rect::from_center_size(pos2(0.5, 0.5), cut), Color32::WHITE);
                    }
                }
                None => {
                    p.rect_filled(pic, 0.0, k.panel3);
                    icons::paint(&p, Rect::from_center_size(pic.center(), Vec2::splat(19.0)), if model { Icon::CadBox } else { Icon::Image }, k.muted);
                }
            }
            let left = pic.max.x + 12.0;
            let line = |s: String, font: FontId, c: Color32| p.layout_job(text::LayoutJob { wrap: text::TextWrapping::truncate_at_width((r.max.x - left - 8.0).max(20.0)), ..text::LayoutJob::simple_singleline(s, font, c) });
            let dir = f.parent().map(file_name).unwrap_or_default();
            let when = match seen {
                Some(Seen { changed: Some(c), .. }) => crate::cad::looks::ago(*c),
                Some(_) => t("nicht gefunden", "not found").into(),
                None => String::new(),
            };
            let sub = [dir, when].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("  ·  ");
            let c = if gone { k.muted } else { k.text };
            p.galley(pos2(left, r.center().y - 17.0), line(name, semibold(13.0), c), c);
            p.galley(pos2(left, r.center().y + 2.0), line(sub, FontId::proportional(11.5), k.muted), k.muted);
            if s.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(f.display().to_string()).clicked() {
                *go = Some(Cmd::Recent(i));
            }
        }
    }
    /// Fußzeile der Startseite: links die Version, rechts die Wege zum Projekt.
    pub fn start_status(&mut self, ui: &mut Ui) {
        let k = tk();
        let small = |s: &str| RichText::new(s).size(11.5).color(k.muted);
        ui.label(small(&format!("PixelFlop {}", env!("CARGO_PKG_VERSION"))));
        let mut go = None;
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(12.0);
            let link = |ui: &mut Ui, name: &str, tip: &str| ui.add(Link::new(RichText::new(name).size(11.5))).on_hover_text(tip).clicked();
            if link(ui, "Issues", t("Fehler melden oder eine Idee vorschlagen", "Report a problem or suggest an idea")) {
                go = Some(Cmd::X(Extra::Issues));
            }
            vline(ui);
            if link(ui, "GitHub", t("Projektseite mit Quelltext und allen Versionen", "Project page with source code and all versions")) {
                go = Some(Cmd::Website);
            }
            let note = t("Gefällt dir PixelFlop? Ein Stern auf GitHub oder ein Tipp an Freunde hilft dem Projekt.", "Like PixelFlop? A star on GitHub or telling a friend helps the project.");
            let g = ui.painter().layout_no_wrap(note.into(), FontId::proportional(11.5), k.muted);
            if g.size().x + 40.0 < ui.available_width() {
                vline(ui);
                ui.label(small(note));
                let (r, _) = ui.allocate_exact_size(Vec2::splat(13.0), Sense::hover());
                icons::paint(ui.painter(), r, Icon::Heart, k.accent2);
            }
        });
        if let Some(c) = go {
            self.run(c);
        }
    }
}
const ROW: f32 = 48.0;
const FULL: Rect = Rect { min: Pos2::ZERO, max: pos2(1.0, 1.0) };
