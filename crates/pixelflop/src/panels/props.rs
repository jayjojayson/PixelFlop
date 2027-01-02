//! Eigenschaften der aktiven Ebene.

use super::adjust::adjust_ui;
use crate::app::App;
use crate::commands::Cmd;
use crate::doc::Target;
use crate::icons::Icon;
use crate::lang::{de, loc, t};
use crate::more::Extra;
use crate::optbar::{gradient_kinds, stroke_positions};
use crate::theme::tk;
use crate::widgets::*;
use eframe::egui::*;
use pixelflop_core::adjust::GradientStop;
use pixelflop_core::buffer::IRect;
use pixelflop_core::document::{FillSpec, Layer, LayerId, LayerKind, LayerStyle};
use pixelflop_core::filters;
use pixelflop_core::shape::{ShapeKind, ShapeSpec};
use pixelflop_core::text::{self, TextSpec};
use pixelflop_core::tile;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Füllung bearbeiten: Farbe, Verlauf oder Muster.
pub fn fill_ui(ui: &mut Ui, f: &mut FillSpec) -> bool {
    let mut ch = false;
    let kind = match f {
        FillSpec::Solid(_) => 0,
        FillSpec::Gradient { .. } => 1,
        FillSpec::Pattern { .. } => 2,
        FillSpec::Tile { .. } => 3,
    };
    let mut k = kind;
    if choice(ui, "fill-kind", &mut k, &[(0, t("Farbe", "Color")), (1, t("Verlauf", "Gradient")), (2, t("Muster", "Pattern")), (3, t("Bildmuster", "Image Pattern"))], 110.0) && k != kind {
        let c = if let FillSpec::Solid(c) = f { *c } else { [79, 140, 255, 255] };
        *f = match k {
            0 => FillSpec::Solid(c),
            1 => LayerStyle::default().gradient.fill,
            3 => {
                let p = &tile::patterns()[0];
                match tile::Texture::new(t(p.0, p.1), &p.2) {
                    Some(image) => FillSpec::Tile { image, scale: 100.0 },
                    None => return false,
                }
            }
            _ => FillSpec::Pattern { kind: 0, a: c, b: [255; 4], size: 24.0 },
        };
        ch = true;
    }
    match f {
        FillSpec::Solid(c) => ch |= super::color::picker(ui, c, 90.0, true),
        FillSpec::Gradient { gradient: g, angle, scale } => {
            if let Some(s) = crate::library::gradient_row(ui, vec2(36.0, 18.0)) {
                g.stops = s;
                ch = true;
            }
            ch |= gradient_editor(ui, &mut g.stops);
            ch |= choice(ui, "fill-gradient", &mut g.kind, &gradient_kinds(), 110.0);
            ch |= slider(ui, t("Winkel", "Angle"), angle, -180.0..=180.0, "°").changed();
            ch |= slider(ui, t("Skalierung", "Scale"), scale, 10.0..=300.0, "%").changed();
            ui.horizontal(|ui| {
                ch |= tick(ui, &mut g.reverse, t("Umkehren", "Reverse")).changed();
                ch |= tick(ui, &mut g.dither, t("Dithering", "Dither")).changed();
            });
        }
        FillSpec::Pattern { kind, a, b, size } => {
            ch |= choice(ui, "pattern", kind, &[(0, t("Schachbrett", "Checkerboard")), (1, t("Linien", "Lines")), (2, t("Punkte", "Dots")), (3, t("Raster", "Grid"))], 120.0);
            ui.horizontal(|ui| {
                ch |= color_button(ui, a, true, t("Farbe 1", "Color 1"));
                ch |= color_button(ui, b, true, t("Farbe 2", "Color 2"));
            });
            ch |= slider(ui, t("Größe", "Size"), size, 2.0..=300.0, "px").changed();
        }
        FillSpec::Tile { image, scale } => {
            if let Some(x) = crate::library::pattern_row(ui, Some(image)) {
                *image = x;
                ch = true;
            }
            ch |= slider_log(ui, t("Skalierung", "Scale"), scale, 5.0..=1000.0, "%").changed();
        }
    }
    ch
}

/// Regler für die Werte eines Filters.
pub fn filter_params(ui: &mut Ui, id: &str, v: &mut [f32]) -> bool {
    let Some(f) = filters::find(id) else { return false };
    let mut ch = false;
    for (p, v) in f.params.iter().zip(v) {
        let n = t(p.de, p.en);
        if p.unit == "bool" {
            let mut on = *v > 0.5;
            if tick(ui, &mut on, n).changed() {
                *v = f32::from(u8::from(on));
                ch = true;
            }
        } else if p.max - p.min > 200.0 && p.min >= 0.0 && p.unit == "px" {
            ch |= slider_log(ui, n, v, p.min..=p.max, p.unit).changed();
        } else {
            ch |= slider(ui, n, v, p.min..=p.max, p.unit).changed();
        }
    }
    ch
}

fn drag(ui: &mut Ui, label: &str, v: &mut f32, r: std::ops::RangeInclusive<f32>, unit: &str, dec: usize) -> bool {
    if crate::widgets::is_stacked() {
        return crate::widgets::number(ui, label, v, r, unit.trim(), dec);
    }
    ui.label(RichText::new(label).color(tk().muted).size(11.5));
    let speed = ((*r.end() - *r.start()) / 400.0).min(1.0);
    ui.add(DragValue::new(v).range(r).speed(speed).max_decimals(dec).suffix(unit)).on_hover_text(label).changed()
}

impl App {
    /// Zustand sichern, solange Text getippt wird erst am Ende.
    pub fn set_text_spec(&mut self, s: TextSpec) {
        let editing = self.text.is_some();
        let Some(d) = self.dm() else { return };
        if let Some(l) = d.doc.active_mut() {
            l.kind = LayerKind::Text(s);
            l.rerender();
        }
        if !editing {
            crate::actions::note_change(d.hist.now(), &d.doc);
            d.commit_merged(t("Texteigenschaften", "Text Properties"));
        }
        d.touch_all();
    }

    /// Bedienfelder für Text. Ist beim Tippen etwas markiert, zeigen und ändern sie nur das.
    pub fn text_controls(&mut self, ui: &mut Ui, spec: &mut TextSpec, bar: bool) -> bool {
        let sel = self.text_sel.filter(|_| self.text.is_some());
        let old = spec.look_at(sel.map_or(0, |s| s.0));
        let mut v = spec.clone();
        v.set_look(old.clone());
        let par = spec.par_at(spec.par_of(sel.map_or(0, |s| s.0)));
        v.set_par(par.clone());
        if !self.text_fields(ui, &mut v, bar) {
            return false;
        }
        (spec.box_width, spec.dir, spec.flow) = (v.box_width, v.dir, v.flow.clone());
        spec.restyle_pars(sel, &par, &v.par());
        (spec.warp, spec.warp_amount) = (v.warp, v.warp_amount);
        spec.restyle(sel, &old, &v.look());
        true
    }
    fn text_fields(&mut self, ui: &mut Ui, s: &mut TextSpec, bar: bool) -> bool {
        let k = tk();
        let mut ch = false;
        // Schriftliste mit Suche
        let w = if bar { 150.0 } else { ui.available_width() };
        if let Some(f) = font_button(ui, "font-search", &s.family, w, None, text::families()) {
            s.family = f;
            ch = true;
        }
        let row = |ui: &mut Ui, f: &mut dyn FnMut(&mut Ui)| if bar && !crate::widgets::is_stacked() { f(ui) } else { _ = ui.horizontal_wrapped(|ui| f(ui)) };
        row(ui, &mut |ui| {
            ch |= drag(ui, t("Größe", "Size"), &mut s.size, 1.0..=3000.0, " px", 1);
            ch |= color_button(ui, &mut s.color, true, t("Textfarbe", "Text color"));
        });
        row(ui, &mut |ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            for (on, n, tip) in [
                (&mut s.bold, RichText::new("B").strong(), t("Fett", "Bold")),
                (&mut s.italic, RichText::new("I").italics(), t("Kursiv", "Italic")),
                (&mut s.underline, RichText::new("U").underline(), t("Unterstrichen", "Underline")),
                (&mut s.strike, RichText::new("S").strikethrough(), t("Durchgestrichen", "Strikethrough")),
                (&mut s.caps, RichText::new("TT"), t("Großbuchstaben", "All caps")),
            ] {
                if ui.add(Button::selectable(*on, n).min_size(Vec2::splat(22.0))).on_hover_text(tip).clicked() {
                    *on = !*on;
                    ch = true;
                }
            }
            for (a, i, tip) in [
                (text::Align::Left, Icon::AlignLeft, t("Linksbündig", "Align left")),
                (text::Align::Center, Icon::AlignCenter, t("Zentriert", "Center")),
                (text::Align::Right, Icon::AlignRight, t("Rechtsbündig", "Align right")),
                (text::Align::Justify, Icon::AlignJustify, t("Blocksatz", "Justify")),
            ] {
                if icon_button(ui, i, 23.0, s.align == a, tip).clicked() {
                    s.align = a;
                    ch = true;
                }
            }
        });
        if !bar {
            ui.horizontal(|ui| {
                ui.label(RichText::new(t("Richtung", "Direction")).color(k.muted).size(11.5));
                use text::{Align, Dir};
                if choice(ui, "text-dir", &mut s.dir, &[(Dir::Auto, t("Automatisch", "Automatic")), (Dir::Ltr, t("Von links nach rechts", "Left to Right")), (Dir::Rtl, t("Von rechts nach links", "Right to Left"))], 150.0) {
                    s.align = match (s.dir, s.align) {
                        (Dir::Rtl, Align::Left) => Align::Right,
                        (Dir::Ltr, Align::Right) => Align::Left,
                        (_, a) => a,
                    };
                    ch = true;
                }
            });
            ch |= slider(ui, t("Zeilenabstand", "Leading"), &mut s.leading, 0.5..=3.0, "×").changed();
            ch |= slider(ui, t("Laufweite", "Tracking"), &mut s.tracking, -200.0..=800.0, "").changed();
            ui.horizontal(|ui| {
                ui.label(RichText::new(t("Verkrümmen", "Warp")).color(k.muted).size(11.5));
                ch |= choice(ui, "warp", &mut s.warp, &[(0, t("Ohne", "None")), (1, t("Bogen", "Arc")), (2, t("Flagge", "Flag")), (3, t("Wulst", "Bulge"))], 110.0);
            });
            if s.warp > 0 {
                let mut p = s.warp_amount * 100.0;
                if slider(ui, t("Biegung", "Bend"), &mut p, -100.0..=100.0, "%").changed() {
                    s.warp_amount = p / 100.0;
                    ch = true;
                }
            }
            if let Some(w) = &mut s.box_width {
                ui.horizontal(|ui| ch |= drag(ui, t("Absatzbreite", "Paragraph width"), w, 10.0..=30000.0, " px", 0));
            }
            let mut cmd = None;
            ch |= crate::typeset::fine_ui(ui, s, &mut cmd);
            ui.horizontal_wrapped(|ui| {
                for (x, n) in [(Extra::Styles, t("Formate", "Styles")), (Extra::Glyphs, t("Glyphen", "Glyphs"))] {
                    if ui.button(n).on_hover_text(x.name()).clicked() {
                        cmd = Some(x);
                    }
                }
            });
            if let Some(x) = cmd {
                self.run(crate::commands::Cmd::X(x));
                return false;
            }
        }
        ch
    }

    pub fn properties(&mut self, ui: &mut Ui) {
        let k = tk();
        let Some(d) = self.d() else { return };
        let Some(l) = d.doc.active_layer() else {
            hint(ui, t("Keine Ebene ausgewählt.", "No layer selected."));
            return;
        };
        let (id, name, kind) = (l.id, l.name.clone(), l.kind.clone());
        let framed = l.frame;
        let has_mask = l.mask.is_some();
        let on_mask = d.target == Target::Mask && has_mask;
        let bounds = if matches!(self.act, crate::canvas::Act::Paint(_)) && self.ui.bounds.is_some() {
            // Beim Malen bleibt der letzte Umriss stehen, sonst müsste jedes Bild die ganze Ebene absuchen.
            self.ui.bounds.map_or(IRect::EMPTY, |b| b.1)
        } else {
            let mut m = std::hash::DefaultHasher::new();
            (d.uid, d.hist.current().id).hash(&mut m);
            stand(l, &mut m);
            let key = m.finish();
            match self.ui.bounds {
                Some((k, b)) if k == key => b,
                _ => {
                    let b = l.content_bounds();
                    self.ui.bounds = Some((key, b));
                    b
                }
            }
        };
        ui.label(RichText::new(&name).font(crate::theme::semibold(12.5)));
        ui.add_space(2.0);
        match kind {
            LayerKind::Adjustment(mut a) => {
                hint(ui, loc(a.name(de())));
                let hist = self.document_histogram().map(|h| Box::new(*h));
                let mut err = None;
                let ch = adjust_ui(ui, &mut a, hist.as_deref(), &mut self.ui, &mut err);
                if let Some(e) = err {
                    self.error(e);
                }
                if ch {
                    let n = loc(a.name(de()));
                    self.tweak(n, |d| {
                        if let Some(l) = d.active_mut() {
                            l.kind = LayerKind::Adjustment(a);
                        }
                    });
                }
            }
            LayerKind::Fill(mut f) => {
                if fill_ui(ui, &mut f) {
                    self.tweak(t("Füllung", "Fill"), |d| {
                        if let Some(l) = d.active_mut() {
                            l.kind = LayerKind::Fill(f);
                        }
                    });
                }
            }
            LayerKind::Text(mut s) => {
                if self.text_controls(ui, &mut s, false) {
                    self.set_text_spec(s);
                }
                ui.horizontal(|ui| {
                    if ui.button(t("Text bearbeiten", "Edit Text")).clicked() {
                        self.set_tool(crate::tools::Tool::Text);
                        self.text = Some(id);
                        self.text_focus = true;
                    }
                    if ui.button(t("In Form umwandeln", "Convert to Shape")).clicked() {
                        self.convert_text();
                    }
                });
            }
            LayerKind::Shape(mut s) => {
                if shape_ui(ui, &mut s) {
                    self.tweak(t("Formeigenschaften", "Shape Properties"), |d| {
                        if let Some(l) = d.active_mut() {
                            l.kind = LayerKind::Shape(s);
                            l.rerender();
                        }
                    });
                }
            }
            LayerKind::Smart(mut s) => {
                hint(ui, &format!("{} {} × {} px", t("Smartobjekt, Original", "Smart object, original"), s.source.w, s.source.h));
                self.smart_props(ui);
                let mut ch = false;
                let mut del = None;
                if s.filters.is_empty() {
                    hint(ui, t("Filter aus dem Filtermenü bleiben hier jederzeit änderbar.", "Filters from the Filter menu stay editable here."));
                } else {
                    section(ui, t("Smartfilter", "Smart Filters"));
                }
                for (i, f) in s.filters.iter_mut().enumerate() {
                    let n = filters::find(&f.id).map_or(f.id.as_str(), |f| t(f.de, f.en)).to_string();
                    ui.horizontal(|ui| {
                        ch |= tick(ui, &mut f.enabled, n.as_str()).changed();
                        if icon_button(ui, Icon::Trash, 20.0, false, t("Filter entfernen", "Remove filter")).clicked() {
                            del = Some(i);
                        }
                    });
                    ui.push_id(i, |ui| ui.indent("params", |ui| ch |= filter_params(ui, &f.id, &mut f.params)));
                }
                if let Some(i) = del {
                    s.filters.remove(i);
                    ch = true;
                }
                if ch {
                    self.tweak(t("Smartfilter", "Smart Filter"), |d| {
                        if let Some(l) = d.active_mut() {
                            l.kind = LayerKind::Smart(s);
                            l.rerender();
                        }
                    });
                }
            }
            LayerKind::Group { .. } if framed => self.frame_props(ui),
            LayerKind::Raster | LayerKind::Group { .. } => {}
        }
        if on_mask {
            ui.add_space(4.0);
            section(ui, t("Ebenenmaske", "Layer Mask"));
            ui.horizontal_wrapped(|ui| {
                for (c, n) in [(Cmd::MaskInvert, t("Umkehren", "Invert")), (Cmd::MaskToggle, t("Ein/Aus", "On/Off")), (Cmd::MaskApply, t("Anwenden", "Apply")), (Cmd::MaskDelete, t("Löschen", "Delete")), (Cmd::SelFromMask, t("Auswahl", "Selection"))] {
                    if ui.button(RichText::new(n).size(11.5)).clicked() {
                        self.run(c);
                    }
                }
            });
            if ui.button(t("Maske weichzeichnen", "Feather Mask")).on_hover_text(t("Weicht die Kante der Maske um 4 Pixel auf", "Softens the mask edge by 4 pixels")).clicked() {
                self.edit(t("Maske weichzeichnen", "Feather Mask"), |d, _| {
                    let Some(m) = d.active_mut().and_then(|l| l.mask.as_mut()) else { return false };
                    m.data = Arc::new(m.data.blur(4.0));
                    true
                });
            }
        }
        if !bounds.is_empty() {
            ui.add_space(4.0);
            section(ui, t("Lage und Größe", "Position and Size"));
            let (mut x, mut y) = (bounds.x0 as f32, bounds.y0 as f32);
            ui.horizontal(|ui| {
                let c = drag(ui, "X", &mut x, -30000.0..=30000.0, " px", 0) | drag(ui, "Y", &mut y, -30000.0..=30000.0, " px", 0);
                if c {
                    self.move_layer_by(id, x as i32 - bounds.x0, y as i32 - bounds.y0);
                }
            });
            ui.label(RichText::new(format!("{} × {} px", bounds.w(), bounds.h())).size(11.5).color(k.muted));
            if ui.button(Cmd::Transform.name()).clicked() {
                self.run(Cmd::Transform);
            }
        }
    }
    fn move_layer_by(&mut self, id: LayerId, dx: i32, dy: i32) {
        self.tweak(t("Verschieben", "Move"), |d| {
            if let Some(l) = d.layer_mut(id).filter(|l| !l.lock_position) {
                l.translate(dx, dy);
            }
        });
    }
}

fn shape_ui(ui: &mut Ui, s: &mut ShapeSpec) -> bool {
    let mut ch = false;
    match &mut s.kind {
        ShapeKind::Rect { radius } => ch |= slider(ui, t("Eckenradius", "Corner Radius"), radius, 0.0..=(s.w.min(s.h) / 2.0).max(1.0), "px").changed(),
        ShapeKind::Polygon { sides, inner } => {
            let mut n = *sides as f32;
            if slider(ui, if *inner < 1.0 { t("Zacken", "Points") } else { t("Seiten", "Sides") }, &mut n, 3.0..=60.0, "").changed() {
                *sides = n.round() as u32;
                ch = true;
            }
            if *inner < 1.0 {
                let mut p = *inner * 100.0;
                if slider(ui, t("Innenradius", "Inner Radius"), &mut p, 5.0..=99.0, "%").changed() {
                    *inner = p / 100.0;
                    ch = true;
                }
            }
        }
        _ => {}
    }
    if !s.is_line() {
        let mut on = s.fill.is_some();
        if tick(ui, &mut on, t("Fläche", "Fill")).changed() {
            s.fill = on.then_some(FillSpec::Solid([79, 140, 255, 255]));
            ch = true;
        }
        if let Some(f) = &mut s.fill {
            ui.push_id("fill", |ui| ch |= fill_ui(ui, f));
        }
    }
    ui.horizontal(|ui| {
        let mut on = s.stroke.is_some();
        if tick(ui, &mut on, t("Kontur", "Stroke")).changed() {
            s.stroke = on.then_some([0, 0, 0, 255]);
            ch = true;
        }
        if let Some(c) = &mut s.stroke {
            ch |= color_button(ui, c, true, t("Konturfarbe", "Stroke color"));
        }
    });
    if s.stroke.is_some() {
        ch |= slider(ui, t("Breite", "Width"), &mut s.stroke_width, 0.5..=200.0, "px").changed();
        ch |= slider(ui, t("Strichelung", "Dash"), &mut s.dash, 0.0..=20.0, "").changed();
        if !s.is_line() {
            ch |= choice(ui, "stroke-pos", &mut s.stroke_pos, &stroke_positions(), 100.0);
        }
    }
    let _: Option<GradientStop> = None;
    ch
}

/// Woran sich erkennen lässt, ob sich der Umriss einer Ebene geändert haben kann.
fn stand(l: &Layer, m: &mut impl Hasher) {
    (l.id, l.x, l.y, l.frame, Arc::as_ptr(&l.pixels) as usize).hash(m);
    if let Some(b) = &l.board {
        [b.rect.x0, b.rect.y0, b.rect.x1, b.rect.y1].hash(m);
    }
    l.children().into_iter().flatten().for_each(|c| stand(c, m));
}
