//! Farbmodus, Farbtiefe, Duplex und Volltonfarben: alles, was ein Dokument als Ganzes umrechnet.

use crate::actions::Step;
use crate::app::App;
use crate::commands::Cmd;
use crate::dialogs::{Dialog, Job, ProfileUse};
use crate::doc::{Show, Target};
use crate::lang::t;
use crate::panels::adjust::curve_ui;

use crate::widgets::*;
use eframe::egui::*;
use pixelflop_core::buffer::Mask;
use pixelflop_core::color::{DuoInk, Intent, Mode, default_for};
use pixelflop_core::document::{Channel, Document, Spot, Tonemap};
use std::sync::Arc;

pub fn mode_of(c: Cmd) -> Mode {
    match c {
        Cmd::ModeGray => Mode::Gray,
        Cmd::ModeDuotone => Mode::Duotone,
        Cmd::ModeCmyk => Mode::Cmyk,
        Cmd::ModeLab => Mode::Lab,
        Cmd::ModeMulti => Mode::Multichannel,
        _ => Mode::Rgb,
    }
}

pub struct ToneEdit {
    pub depth: u8,
    pub then: Option<Cmd>,
    compress: bool,
    stops: f32,
    gamma: f32,
    uid: u64,
    job: Job,
}
impl ToneEdit {
    pub fn how(&self) -> Tonemap {
        if self.compress { Tonemap::Compress { stops: self.stops } } else { Tonemap::Exposure { stops: self.stops, gamma: self.gamma } }
    }
    pub fn step(&self) -> Step {
        Step::Tone { depth: self.depth, how: self.how() }
    }
    pub fn ui(&mut self, ui: &mut Ui) {
        hint(ui, t("32 Bit fassen Helligkeiten über Weiß. Hier legst du fest, was davon übrig bleibt.", "32 bits hold brightness beyond white. Choose here what remains of it."));
        let mut ch = choice(ui, "tone-how", &mut self.compress, &[(true, t("Lichter komprimieren", "Compress highlights")), (false, t("Belichtung und Gamma", "Exposure and gamma"))], 200.0);
        ch |= slider(ui, t("Belichtung", "Exposure"), &mut self.stops, -8.0..=8.0, "").changed();
        if !self.compress {
            ch |= slider_log(ui, "Gamma", &mut self.gamma, 0.2..=5.0, "").changed();
        }
        self.job.stale |= ch;
    }
}

pub struct DuoEdit {
    pub inks: Vec<DuoInk>,
    sel: usize,
    base: Document,
    fresh: bool,
}
impl DuoEdit {
    fn presets() -> Vec<(&'static str, Vec<DuoInk>)> {
        let ink = |n: &str, c: [u8; 3], pts: &[[f32; 2]]| DuoInk { name: n.into(), color: c, curve: pts.to_vec() };
        let black = |pts: &[[f32; 2]]| ink(t("Schwarz", "Black"), [30, 28, 28], pts);
        let full = [[0.0, 0.0], [255.0, 255.0]];
        vec![
            (t("Nur Schwarz", "Black only"), vec![black(&full)]),
            (t("Schwarz und Blau", "Black and blue"), vec![black(&[[0.0, 0.0], [128.0, 96.0], [255.0, 255.0]]), ink(t("Blau", "Blue"), [30, 90, 170], &[[0.0, 0.0], [128.0, 110.0], [255.0, 200.0]])]),
            (t("Schwarz und Rot", "Black and red"), vec![black(&[[0.0, 0.0], [128.0, 96.0], [255.0, 255.0]]), ink(t("Rot", "Red"), [205, 50, 45], &[[0.0, 0.0], [128.0, 110.0], [255.0, 190.0]])]),
            (t("Sepia, drei Farben", "Sepia, three inks"), vec![black(&[[0.0, 0.0], [128.0, 80.0], [255.0, 240.0]]), ink(t("Braun", "Brown"), [140, 85, 45], &[[0.0, 0.0], [128.0, 90.0], [255.0, 170.0]]), ink(t("Ocker", "Ochre"), [225, 180, 100], &[[0.0, 0.0], [128.0, 120.0], [255.0, 150.0]])]),
        ]
    }
    pub fn ui(&mut self, ui: &mut Ui) {
        let mut ch = false;
        ui.horizontal(|ui| {
            for i in 0..4 {
                let on = i < self.inks.len();
                if on {
                    let c = self.inks[i].color;
                    ch |= color3_button(ui, &mut self.inks[i].color, &format!("{} {}", t("Druckfarbe", "Ink"), i + 1)) || c != self.inks[i].color;
                    if ui.add(Button::selectable(self.sel == i, format!("{}", i + 1))).clicked() {
                        self.sel = i;
                    }
                }
            }
            if self.inks.len() < 4 && ui.button("+").on_hover_text(t("Druckfarbe hinzufügen", "Add ink")).clicked() {
                self.inks.push(DuoInk::new(&format!("{} {}", t("Farbe", "Ink"), self.inks.len() + 1), [200, 60, 60]));
                self.sel = self.inks.len() - 1;
                ch = true;
            }
            if self.inks.len() > 1 && ui.button("−").on_hover_text(t("Gewählte Druckfarbe entfernen", "Remove selected ink")).clicked() {
                self.inks.remove(self.sel);
                self.sel = self.sel.min(self.inks.len() - 1);
                ch = true;
            }
        });
        let i = &mut self.inks[self.sel];
        ui.add(TextEdit::singleline(&mut i.name).desired_width(200.0));
        hint(ui, t("Waagerecht der Tonwert (rechts dunkel), senkrecht die Farbmenge.", "Horizontal: tone (dark on the right), vertical: amount of ink."));
        ch |= curve_ui(ui, &mut i.curve, None, 0);
        ui.menu_button(t("Vorgaben", "Presets"), |ui| {
            for (n, v) in Self::presets() {
                if ui.button(n).clicked() {
                    (self.inks, self.sel) = (v, 0);
                    ch = true;
                    ui.close();
                }
            }
        });
        self.fresh &= !ch;
    }
}

impl App {
    fn float(&self) -> bool {
        self.d().is_some_and(|d| d.doc.depth == 32)
    }
    /// Modi, die keine Werte über Weiß kennen.
    fn no_float(c: Cmd) -> bool {
        matches!(c, Cmd::ModeCmyk | Cmd::ModeLab | Cmd::ModeDuotone | Cmd::ModeMulti)
    }
    pub fn change_depth(&mut self, n: u8) {
        let Some(d) = self.d() else { return };
        if d.doc.depth == n {
            return;
        }
        if n == 32 && !matches!(d.doc.color.mode, Mode::Rgb | Mode::Gray) {
            self.toast(t("32 Bit gibt es nur für RGB und Graustufen.", "32 bits are only available for RGB and grayscale."));
            return;
        }
        if d.doc.depth == 32 {
            self.ask_tone(n, None);
            return;
        }
        self.edit(&format!("{n} {}", t("Bit/Kanal", "Bits/Channel")), |d, _| {
            d.set_depth(n);
            true
        });
    }
    fn ask_tone(&mut self, depth: u8, then: Option<Cmd>) {
        let uid = self.d().map_or(0, |d| d.uid);
        self.dialog = Some(Dialog::Tone(Box::new(ToneEdit { depth, then, compress: true, stops: 0.0, gamma: 1.0, uid, job: Job { running: false, stale: true } })));
    }
    /// In Aktionen wird nicht nachgefragt: Helle Stellen werden zusammengedrückt.
    pub fn leave_float(&mut self, c: Cmd) {
        if self.float() && (matches!(c, Cmd::Depth8 | Cmd::Depth16) || Self::no_float(c)) {
            self.apply_tone(if c == Cmd::Depth8 { 8 } else { 16 }, Tonemap::Compress { stops: 0.0 }, None);
        }
    }
    pub fn apply_tone(&mut self, depth: u8, how: Tonemap, then: Option<Cmd>) {
        if let Some(d) = self.dm() {
            d.preview = None;
            d.touch_all();
        }
        self.edit(t("HDR-Tonung", "HDR Toning"), |d, _| {
            d.tone_down(depth, how);
            true
        });
        if let Some(c) = then {
            self.run(c);
        }
    }
    pub fn poll_tone(&mut self, e: &mut ToneEdit) {
        if !e.job.stale || e.job.running {
            return;
        }
        let (depth, how, uid) = (e.depth, e.how(), e.uid);
        let Some(mut doc) = self.by_uid(uid).map(|d| d.doc.clone()) else { return };
        (e.job.running, e.job.stale) = (true, false);
        self.spawn(t("Vorschau", "Preview"), move || {
            doc.tone_down(depth, how);
            Box::new(move |a: &mut App| {
                let Some(Dialog::Tone(e)) = &mut a.dialog else { return };
                if e.uid != uid {
                    return;
                }
                e.job.running = false;
                if let Some(d) = a.by_uid(uid) {
                    d.preview = Some(doc);
                    d.touch_all();
                }
            })
        });
    }

    pub fn change_mode(&mut self, c: Cmd) {
        let to = mode_of(c);
        let Some(d) = self.d() else { return };
        if self.float() && Self::no_float(c) {
            self.ask_tone(16, Some(c));
            return;
        }
        if to == Mode::Duotone {
            let mut base = d.doc.clone();
            let inks = if base.color.duo.is_empty() { DuoEdit::presets().swap_remove(1).1 } else { base.color.duo.clone() };
            if base.color.mode == Mode::Multichannel {
                base.change_mode(default_for(Mode::Gray), Intent::Perceptual, &d.comp, t("Hintergrund", "Background"));
            }
            base.set_duotone(inks.clone());
            self.dialog = Some(Dialog::Duotone(Box::new(DuoEdit { inks, sel: 0, base, fresh: false })));
            return;
        }
        if d.doc.color.mode == to {
            // Aus Bitmap oder Farbtabelle zurück: Die Pixel stimmen schon, nur die Bindung an die Tabelle fällt.
            if d.doc.color.table.is_some() {
                self.edit(&c.name(), |d, _| {
                    d.free_colors();
                    true
                });
            }
            return;
        }
        if to != Mode::Multichannel {
            self.use_profile(ProfileUse::Convert, default_for(to), Intent::Perceptual);
            return;
        }
        let (mut doc, comp, uid, id) = (d.doc.clone(), d.comp.clone(), d.uid, d.hist.current().id);
        let name = t("Mehrkanal", "Multichannel");
        let names = ["Cyan", "Magenta", t("Gelb", "Yellow"), t("Schwarz", "Black"), t("Papier", "Paper")];
        self.spawn(name, move || {
            doc.to_multichannel(&comp, names);
            Box::new(move |a: &mut App| {
                a.replace_doc(uid, id, doc, name);
                if let Some(d) = a.by_uid(uid).filter(|d| d.doc.color.mode == Mode::Multichannel) {
                    (d.target, d.show) = (Target::Channel(0), Show::Image);
                    a.show_pane(crate::dock::Pane::Channels);
                }
            })
        });
    }
    pub fn poll_duotone(&mut self, e: &mut DuoEdit) {
        if e.fresh {
            return;
        }
        e.fresh = true;
        e.base.color.duo.clone_from(&e.inks);
        let base = e.base.clone();
        if let Some(d) = self.dm() {
            d.preview = Some(base);
            d.touch_all();
        }
    }
    pub fn apply_duotone(&mut self, inks: Vec<DuoInk>) {
        if let Some(d) = self.dm() {
            d.preview = None;
            d.touch_all();
        }
        self.edit(t("Duplex", "Duotone"), |d, comp| {
            if d.color.mode == Mode::Multichannel {
                d.change_mode(default_for(Mode::Gray), Intent::Perceptual, comp, t("Hintergrund", "Background"));
            }
            d.set_duotone(inks);
            true
        });
    }

    /// Dialog für einen neuen oder bestehenden Volltonfarbkanal.
    pub fn open_spot(&mut self, index: Option<usize>) {
        let Some(d) = self.d() else { return };
        let old = index.and_then(|i| d.doc.channels.get(i)).and_then(|c| Some((c.name.clone(), c.spot?)));
        self.dialog = Some(match old {
            Some((name, s)) => Dialog::Spot { index, name, color: s.color, solidity: s.solidity * 100.0 },
            None => {
                let n = d.doc.channels.iter().filter(|c| c.spot.is_some()).count() + 1;
                Dialog::Spot { index: None, name: format!("{} {n}", t("Volltonfarbe", "Spot Color")), color: [230, 60, 40], solidity: 0.0 }
            }
        });
    }
    pub fn apply_spot(&mut self, index: Option<usize>, name: String, color: [u8; 3], solidity: f32) {
        let spot = Some(Spot { color, solidity: (solidity / 100.0).clamp(0.0, 1.0) });
        let ok = self.edit(if index.is_some() { t("Volltonfarbe ändern", "Edit Spot Color") } else { t("Neuer Volltonfarbkanal", "New Spot Channel") }, |d, _| {
            if let Some(c) = index.and_then(|i| d.channels.get_mut(i)) {
                (c.name, c.spot) = (name, spot);
                return true;
            }
            // Eine Auswahl wird gleich mit der Farbe gefüllt.
            let data = d.selection.take().unwrap_or_else(|| Arc::new(Mask::new(d.width, d.height, 0)));
            d.channels.push(Channel { name, spot, data });
            true
        });
        if let (true, None, Some(d)) = (ok, index, self.dm()) {
            (d.target, d.show) = (Target::Channel(d.doc.channels.len() - 1), Show::Image);
            self.show_pane(crate::dock::Pane::Channels);
        }
    }
}
