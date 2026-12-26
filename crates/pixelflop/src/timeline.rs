//! Zeitleiste: Einzelbilder am unteren Rand, Abspielen auf der Leinwand und der Export bewegter Bilder.

use crate::app::App;
use crate::dialogs::{Dialog, End, field, footer};
use crate::doc::Doc;
use crate::files::stem;
use crate::icons::Icon;
use crate::lang::{de, msg, t};
use crate::more::{Ask, Extra};
use crate::plus::dithers;
use crate::theme::{semibold, tk};
use crate::widgets::*;
use eframe::egui::*;
use pixelflop_core::anim::{self, Options};
use pixelflop_core::buffer::PixelBuf;
use pixelflop_core::document::Document;
use pixelflop_core::io::flat::Format;
use pixelflop_core::io::write_atomic;
use pixelflop_core::transform::{Resample, resample};
use std::sync::mpsc::{Receiver, channel};

/// Längste Seite der Bilder, die beim Abspielen zu sehen sind.
const PLAY: u32 = 1600;
const THUMB: u32 = 96;

/// Vorberechnete Bilder zu einem Stand des Dokuments.
struct Reel {
    uid: u64,
    step: u64,
    thumbs: Vec<TextureHandle>,
    full: Vec<TextureHandle>,
}
type Made = (u64, u64, Vec<ColorImage>, Vec<ColorImage>);

#[derive(Default)]
pub struct Strip {
    pub open: bool,
    /// Markierte Bilder neben dem aktuellen.
    pub sel: Vec<usize>,
    pub between: usize,
    reel: Option<Reel>,
    job: Option<Receiver<Made>>,
    /// Dokument, Beginn und Durchläufe beim Abspielen.
    play: Option<(u64, f64)>,
}
impl Strip {
    pub fn playing(&self) -> bool {
        self.play.is_some()
    }
}

/// Welches Bild nach `ms` Millisekunden zu sehen ist; `None`, wenn alle Durchläufe vorbei sind.
pub fn frame_at(times: &[u32], loops: u32, ms: u64) -> Option<usize> {
    let all: u64 = times.iter().map(|t| (*t).max(10) as u64).sum();
    if all == 0 || loops > 0 && ms >= all * loops as u64 {
        return None;
    }
    let mut left = ms % all;
    for (i, t) in times.iter().enumerate() {
        let t = (*t).max(10) as u64;
        if left < t {
            return Some(i);
        }
        left -= t;
    }
    None
}
pub fn small(p: &PixelBuf, side: u32) -> ColorImage {
    let k = side as f32 / p.w.max(p.h).max(1) as f32;
    let r;
    let p = if k < 1.0 {
        r = resample(p, ((p.w as f32 * k) as u32).max(1), ((p.h as f32 * k) as u32).max(1), Resample::Bilinear);
        &r
    } else {
        p
    };
    ColorImage::from_rgba_unmultiplied([p.w as usize, p.h as usize], &p.data)
}

pub struct AnimAsk {
    pub format: Format,
    pub opt: Options,
    pub scale: f32,
}

impl App {
    pub fn anim_cmd(&mut self, x: Extra) {
        let title = x.name().trim_end_matches(['…', ' ']);
        match x {
            Extra::Timeline => {
                self.tl.open = !self.tl.open;
                self.tl.play = None;
            }
            Extra::FramesFromLayers => {
                self.tl.open = true;
                if !self.edit(title, |d, _| d.frames_from_layers()) {
                    self.toast(t("Dafür braucht das Bild mindestens zwei Ebenen.", "This needs at least two layers."));
                }
            }
            Extra::PlayFrames => self.play_frames(),
            Extra::ExportAnim => {
                let Some(d) = self.d() else { return };
                if d.doc.motion.is_some() {
                    return self.motion_cmd(Extra::ExportFilm);
                }
                if !d.doc.animated() {
                    self.toast(t("Die Zeitleiste hat noch keine zwei Bilder.", "The timeline does not have two frames yet."));
                    return;
                }
                let loops = d.doc.timeline.as_ref().map_or(0, |t| t.loops);
                self.dialog = Some(Dialog::Ask(Ask::Anim(AnimAsk { format: Format::Gif, opt: Options { loops, ..Default::default() }, scale: 100.0 })));
            }
            _ => {}
        }
    }
    pub fn play_frames(&mut self) {
        if self.d().is_some_and(|d| d.doc.motion.is_some()) {
            return self.play_motion();
        }
        let now = self.ctx.time();
        let Some(d) = self.d().filter(|d| d.doc.animated()) else { return };
        self.tl.play = if self.tl.play.is_some() { None } else { Some((d.uid, now)) };
        self.tl.open = true;
    }
    /// Hält Bildchen und Abspielbilder aktuell. Gerechnet wird nebenher.
    fn reel_tick(&mut self) {
        let Some((uid, step)) = self.d().map(|d| (d.uid, d.hist.current().id)) else { return };
        if let Some(j) = &self.tl.job {
            match j.try_recv() {
                Ok((uid, step, a, b)) => {
                    let tex = |v: Vec<ColorImage>, n: &str| v.into_iter().map(|c| self.ctx.load_texture(n, c, TextureOptions::LINEAR)).collect();
                    let r = Reel { uid, step, thumbs: tex(a, "frame-small"), full: tex(b, "frame") };
                    (self.tl.reel, self.tl.job) = (Some(r), None);
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.tl.job = None,
                _ => {}
            }
        }
        let fresh = self.tl.reel.as_ref().is_some_and(|r| (r.uid, r.step) == (uid, step));
        if fresh || self.tl.job.is_some() {
            return;
        }
        let Some(d) = self.d() else { return };
        // Solange gezogen wird, ändert sich der Stand laufend; erst der fertige zählt.
        let (doc, comp, ctx) = (d.hist.now().clone(), d.comp.clone(), self.ctx.clone());
        let (tx, rx) = channel();
        self.tl.job = Some(rx);
        std::thread::spawn(move || {
            let v = doc.render_frames(&comp);
            let a = v.iter().map(|f| small(&f.0, THUMB)).collect();
            let b = v.iter().map(|f| small(&f.0, PLAY)).collect();
            let _ = tx.send((uid, step, a, b));
            ctx.request_repaint();
        });
    }
    /// Das Bild, das beim Abspielen über der Leinwand liegt.
    pub fn play_texture(&mut self) -> Option<TextureId> {
        let (uid, from) = self.tl.play?;
        let now = self.ctx.time();
        let d = self.d().filter(|d| d.uid == uid)?;
        let tl = d.doc.timeline.as_ref()?;
        let times: Vec<u32> = tl.frames.iter().map(|f| f.ms).collect();
        let r = self.tl.reel.as_ref().filter(|r| r.uid == uid && r.full.len() == times.len());
        self.ctx.request_repaint();
        let Some(r) = r else {
            // Bis alles gerechnet ist, beginnt die Zeit von vorn.
            self.tl.play = Some((uid, now));
            return None;
        };
        match frame_at(&times, tl.loops, ((now - from) * 1000.0) as u64) {
            Some(i) => Some(r.full[i].id()),
            None => {
                self.tl.play = None;
                None
            }
        }
    }
    /// Wechselt zu einem Einzelbild.
    pub fn go_frame(&mut self, i: usize) {
        if self.d().and_then(|d| d.doc.timeline.as_ref()).is_none_or(|t| t.cur == i || i >= t.frames.len()) {
            return;
        }
        self.finish_modes();
        if let Some(d) = self.dm() {
            d.doc.show_frame(i);
            d.commit_merged(t("Einzelbild wählen", "Go to Frame"));
            d.touch_all();
        }
    }

    pub fn timeline_ui(&mut self, ui: &mut Ui) {
        let k = tk();
        self.reel_tick();
        let Some((frames, cur, loops)) = self.d().map(|d| d.doc.timeline.as_ref().map_or((vec![], 0, 0), |t| (t.frames.iter().map(|f| f.ms).collect::<Vec<u32>>(), t.cur, t.loops))) else { return };
        let n = frames.len();
        self.tl.sel.retain(|i| *i < n);
        let marked: Vec<usize> = if self.tl.sel.contains(&cur) { self.tl.sel.clone() } else { vec![cur] };
        if self.d().is_some_and(|d| d.doc.motion.is_some()) {
            return self.motion_ui(ui);
        }
        self.export_tick();
        let mut close = false;
        ui.horizontal(|ui| {
            ui.set_height(28.0);
            ui.add_space(8.0);
            ui.label(RichText::new(t("Zeitleiste", "Timeline")).font(semibold(12.5)));
            ui.add_space(6.0);
            if n == 0 {
                if primary(ui, t("Bildfolge anlegen", "Create Frame Animation")).clicked() {
                    self.edit(t("Bildfolge anlegen", "Create Frame Animation"), |d, _| {
                        d.start_timeline();
                        true
                    });
                }
                if ui.button(t("Aus Ebenen", "From Layers")).on_hover_text(t("Jede Ebene wird zu einem Einzelbild", "Every layer becomes a frame")).clicked() {
                    self.anim_cmd(Extra::FramesFromLayers);
                }
                if ui.button(t("Bewegung anlegen", "Create Motion")).on_hover_text(t("Schlüsselbilder, Videos und Ton auf einer Zeitachse", "Keyframes, videos and sound on a time axis")).clicked() {
                    self.motion_cmd(Extra::MotionNew);
                }
            } else {
                let on = self.tl.playing();
                ui.add_enabled_ui(n > 1, |ui| {
                    for (i, tip, to) in [
                        (Icon::StepFirst, t("Zum ersten Bild", "First Frame"), 0),
                        (Icon::StepBack, t("Voriges Einzelbild", "Previous Frame"), (cur + n - 1) % n),
                        (if on { Icon::Pause } else { Icon::StepPlay }, if on { t("Anhalten", "Stop") } else { t("Abspielen", "Play") }, usize::MAX),
                        (Icon::StepNext, t("Nächstes Einzelbild", "Next Frame"), (cur + 1) % n),
                    ] {
                        if icon_button(ui, i, 24.0, on && to == usize::MAX, tip).clicked() {
                            if to == usize::MAX { self.play_frames() } else { self.go_frame(to) }
                        }
                    }
                });
                vline(ui);
                if icon_button(ui, Icon::Plus, 24.0, false, t("Einzelbild verdoppeln", "Duplicate Frame")).clicked() {
                    self.edit(t("Neues Einzelbild", "New Frame"), |d, _| {
                        d.new_frame();
                        true
                    });
                    self.tl.sel.clear();
                }
                if ui.add_enabled_ui(marked.len() < n, |ui| icon_button(ui, Icon::Trash, 24.0, false, t("Einzelbilder löschen", "Delete Frames"))).inner.clicked() {
                    self.edit(t("Einzelbilder löschen", "Delete Frames"), |d, _| d.drop_frames(&marked));
                    self.tl.sel.clear();
                }
                ui.add_enabled_ui(n > 1, |ui| {
                    ui.menu_button(t("Übergang", "Tween"), |ui| {
                        self.tl.between = self.tl.between.clamp(1, 100);
                        ui.horizontal(|ui| {
                            ui.label(t("Bilder dazwischen", "Frames between"));
                            ui.add(DragValue::new(&mut self.tl.between).range(1..=100));
                        });
                        hint(ui, t("Lage und Deckkraft gehen weich ins nächste Einzelbild über.", "Position and opacity blend smoothly into the next frame."));
                        if ui.button(t("Einfügen", "Insert")).clicked() {
                            let m = self.tl.between;
                            self.edit(t("Übergang", "Tween"), |d, _| d.tween(cur, m));
                            ui.close();
                        }
                    });
                    if ui.button(t("Umkehren", "Reverse")).clicked() {
                        self.edit(t("Bildfolge umkehren", "Reverse Frames"), |d, _| d.reverse_frames());
                    }
                });
                vline(ui);
                ui.label(RichText::new(t("Dauer", "Duration")).size(11.5).color(k.muted));
                let mut ms = frames[cur] as f32 / 1000.0;
                if ui.add(DragValue::new(&mut ms).range(0.01..=60.0).speed(0.01).max_decimals(2).suffix(" s").update_while_editing(false)).on_hover_text(t("Dauer der markierten Einzelbilder", "Duration of the selected frames")).changed() {
                    self.tweak(t("Dauer ändern", "Change Duration"), |d| {
                        if let Some(t) = &mut d.timeline {
                            t.frames.iter_mut().enumerate().filter(|f| marked.contains(&f.0)).for_each(|f| f.1.ms = (ms * 1000.0).round() as u32);
                        }
                    });
                }
                if ui.button(t("Für alle", "For All")).on_hover_text(t("Diese Dauer für alle Einzelbilder", "Use this duration for all frames")).clicked() {
                    self.tweak(t("Dauer ändern", "Change Duration"), |d| {
                        if let Some(t) = &mut d.timeline {
                            t.frames.iter_mut().for_each(|f| f.ms = frames[cur]);
                        }
                    });
                }
                let mut l = loops;
                let list = [(0, t("Endlos", "Forever")), (1, t("Einmal", "Once")), (2, t("Zweimal", "Twice")), (3, t("Dreimal", "Three Times")), (10, t("Zehnmal", "Ten Times"))];
                if choice(ui, "loops", &mut l, &list, 86.0) {
                    self.tweak(t("Wiederholung ändern", "Change Looping"), |d| if let Some(t) = &mut d.timeline { t.loops = l });
                }
                let sum: u32 = frames.iter().sum();
                ui.label(RichText::new(format!("{} / {n}   {:.2} s", cur + 1, sum as f32 / 1000.0)).size(11.5).color(k.muted));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(6.0);
                close = icon_button(ui, Icon::Close, 22.0, false, t("Zeitleiste schließen", "Close Timeline")).clicked();
                if n > 1 {
                    if ui.button(t("Exportieren …", "Export…")).clicked() {
                        self.anim_cmd(Extra::ExportAnim);
                    }
                    if ui.add_enabled(!self.exporting(), Button::new(t("Als Video …", "As Video…"))).clicked() {
                        self.motion_cmd(Extra::ExportFilm);
                    }
                    self.onion_button(ui);
                }
            });
        });
        if close {
            self.tl.open = false;
            self.tl.play = None;
        }
        if n == 0 {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                hint(ui, t("Jedes Einzelbild merkt sich Lage, Sichtbarkeit, Deckkraft und Stil aller Ebenen. Bewegte GIF-, WebP- und PNG-Dateien öffnen sich hier von selbst.", "Every frame remembers position, visibility, opacity and style of all layers. Animated GIF, WebP and PNG files open here by themselves."));
            });
            return;
        }
        let (mut go, mut mv) = (None, None);
        let m = ui.input(|i| i.modifiers);
        ScrollArea::horizontal().auto_shrink(false).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.spacing_mut().item_spacing.x = 6.0;
                for (i, ms) in frames.iter().enumerate() {
                    let (r, s) = ui.allocate_exact_size(vec2(72.0, 76.0), Sense::click_and_drag());
                    let name = format!("{} {}", t("Einzelbild", "Frame"), i + 1);
                    let on = marked.contains(&i);
                    s.widget_info(|| WidgetInfo::selected(Role::Button, true, i == cur, &name));
                    let p = ui.painter();
                    p.rect(r, k.rad(0.6), if on { k.soft } else { k.panel3 }, Stroke::new(if i == cur { 2.0 } else { 1.0 }, if i == cur { k.accent } else { k.border }), StrokeKind::Inside);
                    let area = Rect::from_min_size(r.min + vec2(5.0, 5.0), vec2(62.0, 50.0));
                    if let Some(tex) = self.tl.reel.as_ref().and_then(|x| x.thumbs.get(i)) {
                        let z = tex.resolution_vec2();
                        let f = (area.width() / z.x).min(area.height() / z.y);
                        let q = Rect::from_center_size(area.center(), z * f);
                        checker(p, q, 5.0);
                        p.image(tex.id(), q, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
                    }
                    p.text(r.left_bottom() + vec2(6.0, -5.0), Align2::LEFT_BOTTOM, (i + 1).to_string(), semibold(11.0), k.text);
                    p.text(r.right_bottom() + vec2(-6.0, -5.0), Align2::RIGHT_BOTTOM, format!("{:.2} s", *ms as f32 / 1000.0), FontId::proportional(10.5), k.muted);
                    if s.clicked() {
                        go = Some(i);
                    }
                    s.dnd_set_drag_payload(i);
                    if let Some(from) = s.dnd_hover_payload::<usize>().filter(|f| **f != i) {
                        let x = if *from < i { r.max.x + 3.0 } else { r.min.x - 3.0 };
                        ui.painter().vline(x, r.y_range(), Stroke::new(2.0, k.accent));
                    }
                    if let Some(from) = s.dnd_release_payload::<usize>() {
                        mv = Some((*from, i));
                    }
                    if i == cur && self.tl.play.is_none() && ui.input(|i| i.pointer.any_released()) {
                        s.scroll_to_me(None);
                    }
                }
            });
        });
        if let Some((a, b)) = mv.filter(|(a, b)| a != b) {
            self.edit(t("Einzelbild verschieben", "Move Frame"), |d, _| d.move_frame(a, b));
            self.tl.sel.clear();
        } else if let Some(i) = go {
            self.tl.sel = match (m.shift, m.command) {
                (true, _) => (cur.min(i)..=cur.max(i)).collect(),
                (_, true) => {
                    let mut v = marked;
                    if let Some(p) = v.iter().position(|x| *x == i) { _ = v.remove(p) } else { v.push(i) }
                    v
                }
                _ => vec![i],
            };
            // Mit Umschalt oder Befehl kommen Bilder nur zur Markierung dazu.
            if !m.shift && !m.command {
                self.go_frame(i);
            }
        }
    }

    pub fn anim_ui(&mut self, ui: &mut Ui, a: &mut AnimAsk) -> End {
        let list = [(Format::Gif, t("GIF, überall lesbar", "GIF, readable everywhere")), (Format::WebP, t("WebP, volle Farben", "WebP, full color")), (Format::Png, t("Bewegtes PNG, volle Farben", "Animated PNG, full color"))];
        field(ui, "Format", |ui| _ = choice(ui, "anim-format", &mut a.format, &list, 190.0));
        if a.format == Format::Gif {
            field(ui, t("Farben je Bild", "Colors per Frame"), |ui| _ = ui.add_sized(vec2(110.0, 24.0), DragValue::new(&mut a.opt.colors).range(2..=256)));
            field(ui, "Dithering", |ui| _ = choice(ui, "anim-dither", &mut a.opt.dither, &dithers(), 130.0));
        }
        let loops = [(0, t("Endlos", "Forever")), (1, t("Einmal", "Once")), (2, t("Zweimal", "Twice")), (3, t("Dreimal", "Three Times")), (10, t("Zehnmal", "Ten Times"))];
        field(ui, t("Wiederholung", "Looping"), |ui| _ = choice(ui, "anim-loops", &mut a.opt.loops, &loops, 130.0));
        ui.checkbox(&mut a.opt.transparency, t("Transparenz erhalten", "Keep transparency"));
        if !a.opt.transparency {
            field(ui, t("Hintergrund", "Background"), |ui| _ = color_button(ui, &mut a.opt.matte, false, t("Hintergrundfarbe", "Background color")));
        }
        slider(ui, t("Skalierung", "Scale"), &mut a.scale, 5.0..=200.0, "%");
        if let Some(d) = self.d() {
            let n = d.doc.timeline.as_ref().map_or(0, |t| t.frames.len());
            hint(ui, &format!("{:.0} × {:.0} px, {n} {}", d.doc.width as f32 * a.scale / 100.0, d.doc.height as f32 * a.scale / 100.0, t("Einzelbilder", "frames")));
        }
        footer(ui, t("Exportieren …", "Export…"), true)
    }
    pub fn anim_done(&mut self, a: AnimAsk) {
        let Some(name) = self.d().map(|d| stem(&d.title)) else { return };
        let ext = a.format.ext();
        let Some(p) = self.picker().add_filter(a.format.name(), &[ext]).set_file_name(format!("{name}.{ext}")).save_file().map(|p| crate::files::with_ext(p, ext)) else {
            self.dialog = Some(Dialog::Ask(Ask::Anim(a)));
            return;
        };
        let Some((doc, comp)) = self.d().map(|d| (d.doc.clone(), d.comp.clone())) else { return };
        self.spawn(t("Exportiere", "Exporting"), move || {
            let r = encode_frames(&doc, &comp, &a).and_then(|b| write_atomic(&p, &b));
            Box::new(move |a: &mut App| match r {
                Ok(()) => a.toast(format!("{} {}", t("Exportiert:", "Exported:"), p.file_name().unwrap_or_default().to_string_lossy())),
                Err(e) => a.error(msg(e.message(de()))),
            })
        });
    }
}
pub fn encode_frames(doc: &Document, comp: &pixelflop_core::compose::Compositor, a: &AnimAsk) -> pixelflop_core::io::Result<Vec<u8>> {
    let mut v = doc.render_frames(comp);
    if a.scale != 100.0 {
        for (p, _) in &mut v {
            let [w, h] = [p.w, p.h].map(|s| ((s as f32 * a.scale / 100.0).round() as u32).max(1));
            *p = resample(p, w, h, Resample::Lanczos);
        }
    }
    anim::encode(&v, a.format, &a.opt)
}

impl Doc {
    /// Vor dem Festhalten eines Schritts: Das aktuelle Einzelbild übernimmt, was sich geändert hat.
    pub fn sync_frames(&mut self) {
        // Verketteter Text fließt neu, Seitenzahlen ziehen nach.
        self.doc.reflow();
        let old = self.hist.now().clone();
        self.doc.number_pages(Some(&old));
        if self.doc.timeline.is_some() {
            let old = self.hist.now().clone();
            self.doc.sync_timeline(&old);
        }
        if self.doc.motion.is_some() {
            self.doc.sync_motion(&old);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frames_follow_their_durations() {
        let t = [100, 200, 50];
        assert_eq!([0, 99, 100, 299, 300, 349].map(|m| frame_at(&t, 0, m)), [Some(0), Some(0), Some(1), Some(1), Some(2), Some(2)]);
        assert_eq!(frame_at(&t, 0, 350), Some(0));
        assert_eq!((frame_at(&t, 2, 699), frame_at(&t, 2, 700)), (Some(2), None));
        assert_eq!(frame_at(&[], 0, 5), None);
    }
}
