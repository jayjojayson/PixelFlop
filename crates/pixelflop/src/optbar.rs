//! Optionsleiste: zeigt die Einstellungen des aktiven Werkzeugs.

use crate::app::App;
use crate::commands::Cmd;
use crate::icons::{self, Icon};
use crate::lang::{de, t};
use crate::theme::{semibold, tk};
use crate::tools::{MarqueeStyle, ShapeMode, Tool, gradient_presets};
use crate::widgets::*;
use eframe::egui::*;
use pixelflop_core::document::{GradientKind, LayerKind, StrokePos};
use pixelflop_core::ops::AlignTo;
use pixelflop_core::paint::Tone;
use pixelflop_core::selection::Combine;

fn num(ui: &mut Ui, label: &str, v: &mut f32, r: std::ops::RangeInclusive<f32>, unit: &str, dec: usize) -> bool {
    ui.label(RichText::new(label).color(tk().muted).size(11.5));
    let sp = (*r.end() - *r.start()).min(1000.0) / 300.0;
    ui.add(DragValue::new(v).range(r).speed(sp).max_decimals(dec).suffix(if unit.is_empty() { String::new() } else { format!(" {unit}") }).update_while_editing(false)).on_hover_text(label).changed()
}
/// Prozentwert für einen Anteil von 0 bis 1.
fn pct(ui: &mut Ui, label: &str, v: &mut f32) -> bool {
    let mut p = *v * 100.0;
    let c = num(ui, label, &mut p, 0.0..=100.0, "%", 0);
    if c {
        *v = p / 100.0;
    }
    c
}

pub fn gradient_kinds() -> [(GradientKind, &'static str); 5] {
    [
        (GradientKind::Linear, t("Linear", "Linear")),
        (GradientKind::Radial, t("Kreis", "Radial")),
        (GradientKind::Angle, t("Winkel", "Angle")),
        (GradientKind::Reflected, t("Gespiegelt", "Reflected")),
        (GradientKind::Diamond, t("Raute", "Diamond")),
    ]
}
pub fn stroke_positions() -> [(StrokePos, &'static str); 3] {
    [(StrokePos::Outside, t("Außen", "Outside")), (StrokePos::Center, t("Mitte", "Center")), (StrokePos::Inside, t("Innen", "Inside"))]
}

impl App {
    pub fn options_bar(&mut self, ui: &mut Ui) {
        let k = tk();
        ui.spacing_mut().interact_size.y = 22.0 * k.density;
        if self.xf.is_some() {
            self.transform_options(ui);
            return;
        }
        let tool = self.tool;
        let (r, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
        icons::paint(ui.painter(), r, tool.icon(), k.accent2);
        ui.label(RichText::new(tool.name()).font(semibold(12.5)));
        vline(ui);
        match tool {
            Tool::Move => {
                ui.checkbox(&mut self.opt.auto_select, t("Automatisch auswählen", "Auto-Select"));
                vline(ui);
                for (i, a, c) in [
                    (Icon::ObjLeft, AlignTo::Left, Cmd::AlignL),
                    (Icon::ObjCenterH, AlignTo::CenterH, Cmd::AlignCH),
                    (Icon::ObjRight, AlignTo::Right, Cmd::AlignR),
                    (Icon::ObjTop, AlignTo::Top, Cmd::AlignT),
                    (Icon::ObjCenterV, AlignTo::CenterV, Cmd::AlignCV),
                    (Icon::ObjBottom, AlignTo::Bottom, Cmd::AlignB),
                ] {
                    let _ = a;
                    if icon_button(ui, i, 26.0, false, &format!("{}: {}", t("Ausrichten", "Align"), c.name())).clicked() {
                        self.run(c);
                    }
                }
                vline(ui);
                for (i, c) in [(Icon::DistributeH, Cmd::DistH), (Icon::DistributeV, Cmd::DistV)] {
                    if icon_button(ui, i, 26.0, false, &c.name()).clicked() {
                        self.run(c);
                    }
                }
                vline(ui);
                if ui.button(Cmd::Transform.name()).on_hover_text(Cmd::Transform.shortcut_text()).clicked() {
                    self.run(Cmd::Transform);
                }
            }
            x if x.selects() => self.select_options(ui, x),
            x if x.paints() => self.brush_options(ui, x),
            Tool::EraserMagic | Tool::Bucket => {
                self.tolerance(ui);
                pct(ui, t("Deckkraft", "Opacity"), &mut self.opt.fill_opacity);
            }
            Tool::Gradient => self.gradient_options(ui),
            Tool::Crop => {
                let cur = self.opt.crop_ratio;
                let size = self.d().map_or([1.0, 1.0], |d| [d.doc.width as f32, d.doc.height as f32]);
                let list: Vec<(Option<[f32; 2]>, &str)> = vec![
                    (None, t("Frei", "Free")),
                    (Some(size), t("Originalverhältnis", "Original Ratio")),
                    (Some([1.0, 1.0]), "1:1"),
                    (Some([5.0, 4.0]), "5:4"),
                    (Some([4.0, 3.0]), "4:3"),
                    (Some([3.0, 2.0]), "3:2"),
                    (Some([16.0, 9.0]), "16:9"),
                    (Some([9.0, 16.0]), "9:16"),
                    (Some([21.0, 9.0]), "21:9"),
                ];
                let mut v = cur;
                if choice(ui, "crop-ratio", &mut v, &list, 130.0) {
                    self.opt.crop_ratio = v;
                    self.fit_crop_ratio();
                }
                if let Some([a, b]) = self.opt.crop_ratio {
                    if icon_button(ui, Icon::Swap, 26.0, false, t("Hoch- und Querformat tauschen", "Swap orientation")).clicked() {
                        self.opt.crop_ratio = Some([b, a]);
                        self.fit_crop_ratio();
                    }
                }
                ui.checkbox(&mut self.opt.crop_delete, t("Pixel außerhalb löschen", "Delete Cropped Pixels"));
                vline(ui);
                if primary(ui, t("Freistellen", "Crop")).clicked() {
                    self.commit_crop();
                }
                if ui.button(t("Zurücksetzen", "Reset")).clicked() {
                    self.start_crop();
                }
            }
            Tool::Eyedropper => {
                ui.label(RichText::new(t("Aufnahmebereich", "Sample Size")).color(k.muted).size(11.5));
                choice(ui, "sample", &mut self.opt.sample, &[(1, t("1 Pixel", "Point")), (3, "3 × 3"), (5, "5 × 5"), (11, "11 × 11"), (31, "31 × 31")], 90.0);
            }
            Tool::Ruler => {
                if let Some((a, b)) = self.ruler {
                    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                    let ang = -dy.atan2(dx).to_degrees();
                    ui.label(format!("{}: {:.1} px   {}: {:.1}°   B: {:.0}   H: {:.0}", t("Länge", "Length"), dx.hypot(dy), t("Winkel", "Angle"), ang, dx.abs(), dy.abs()));
                    if dx.hypot(dy) > 2.0 && ui.button(t("Bild gerade ausrichten", "Straighten Image")).clicked() {
                        // Auf die nächste Achse drehen.
                        let a = (ang + 45.0).rem_euclid(90.0) - 45.0;
                        self.edit(t("Gerade ausrichten", "Straighten"), |d, _| {
                            d.rotate_any(a);
                            true
                        });
                        self.ruler = None;
                        self.refit(true);
                    }
                    if ui.button(t("Löschen", "Clear")).clicked() {
                        self.ruler = None;
                    }
                } else {
                    hint(ui, tool.tip());
                }
            }
            Tool::Pen | Tool::PenFree | Tool::PathSelect => self.path_options(ui),
            Tool::Text => self.text_options(ui),
            x if x.is_shape() => self.shape_options(ui, x),
            Tool::Hand | Tool::Zoom => {
                for c in [Cmd::Fit, Cmd::Zoom100, Cmd::Zoom200] {
                    if ui.button(c.name()).clicked() {
                        self.run(c);
                    }
                }
            }
            _ => hint(ui, tool.tip()),
        }
    }

    fn transform_options(&mut self, ui: &mut Ui) {
        let k = tk();
        ui.label(RichText::new(Cmd::Transform.name()).font(semibold(12.5)));
        vline(ui);
        let mut done = 0;
        if let Some(x) = &mut self.xf {
            let mut v = x.values();
            let mut ch = num(ui, "X", &mut v[0], -30000.0..=30000.0, "px", 1);
            ch |= num(ui, "Y", &mut v[1], -30000.0..=30000.0, "px", 1);
            ch |= num(ui, t("B", "W"), &mut v[2], 0.1..=10000.0, "%", 1);
            ch |= num(ui, t("H", "H"), &mut v[3], -10000.0..=10000.0, "%", 1);
            ch |= num(ui, t("Winkel", "Angle"), &mut v[4], -180.0..=180.0, "°", 1);
            if ch {
                x.set_values(v);
            }
            vline(ui);
            if primary(ui, t("Übernehmen", "Apply")).clicked() {
                done = 1;
            }
            if ui.button(t("Abbrechen", "Cancel")).clicked() {
                done = 2;
            }
            ui.label(RichText::new(t("Umschalt: frei · Alt: Mitte · Strg/Cmd: verzerren", "Shift: free · Alt: center · Ctrl/Cmd: distort")).size(11.5).color(k.muted));
            if ch {
                self.render_transform();
            }
        }
        match done {
            1 => self.commit_transform(),
            2 => self.cancel_transform(),
            _ => {}
        }
    }

    fn tolerance(&mut self, ui: &mut Ui) {
        let mut v = self.opt.tolerance as f32;
        if num(ui, t("Toleranz", "Tolerance"), &mut v, 0.0..=255.0, "", 0) {
            self.opt.tolerance = v as u32;
        }
        ui.checkbox(&mut self.opt.contiguous, t("Benachbart", "Contiguous"));
        ui.checkbox(&mut self.opt.antialias, t("Glätten", "Anti-alias"));
        ui.checkbox(&mut self.opt.all_layers, t("Alle Ebenen", "All Layers"));
    }

    fn select_options(&mut self, ui: &mut Ui, x: Tool) {
        for (c, i, n) in [
            (Combine::Replace, Icon::MarqueeRect, t("Neue Auswahl", "New selection")),
            (Combine::Add, Icon::AddTo, t("Der Auswahl hinzufügen (Umschalt)", "Add to selection (Shift)")),
            (Combine::Subtract, Icon::Subtract, t("Von der Auswahl abziehen (Alt)", "Subtract from selection (Alt)")),
            (Combine::Intersect, Icon::Intersect, t("Schnittmenge bilden (Umschalt+Alt)", "Intersect with selection (Shift+Alt)")),
        ] {
            if icon_button(ui, i, 26.0, self.opt.combine == c, n).clicked() {
                self.opt.combine = c;
            }
        }
        vline(ui);
        match x {
            Tool::MarqueeRect | Tool::MarqueeEllipse => {
                choice(ui, "marquee", &mut self.opt.marquee, &[(MarqueeStyle::Free, t("Frei", "Normal")), (MarqueeStyle::Ratio, t("Festes Verhältnis", "Fixed Ratio")), (MarqueeStyle::Fixed, t("Feste Größe", "Fixed Size"))], 120.0);
                if self.opt.marquee != MarqueeStyle::Free {
                    let [a, b] = &mut self.opt.marquee_size;
                    let u = if self.opt.marquee == MarqueeStyle::Fixed { "px" } else { "" };
                    num(ui, t("B", "W"), a, 1.0..=30000.0, u, 1);
                    num(ui, "H", b, 1.0..=30000.0, u, 1);
                }
            }
            Tool::Wand => self.tolerance(ui),
            Tool::QuickSelect => {
                num(ui, t("Größe", "Size"), &mut self.opt.brush_mut(x).size, 1.0..=1000.0, "px", 0);
                let mut v = self.opt.tolerance as f32;
                if num(ui, t("Toleranz", "Tolerance"), &mut v, 1.0..=255.0, "", 0) {
                    self.opt.tolerance = v as u32;
                }
                ui.checkbox(&mut self.opt.all_layers, t("Alle Ebenen", "All Layers"));
            }
            _ => {}
        }
        num(ui, t("Weiche Kante", "Feather"), &mut self.opt.feather, 0.0..=250.0, "px", 1);
        if self.d().is_some_and(|d| d.doc.selection.is_some()) {
            vline(ui);
            if ui.button(t("Kante verfeinern …", "Refine Edge…")).clicked() {
                self.run(Cmd::Refine);
            }
        }
    }

    fn brush_options(&mut self, ui: &mut Ui, x: Tool) {
        let b = self.opt.brush_mut(x);
        let (size, hard) = (b.size, b.hardness);
        // Pinselvorschau öffnet die Auswahl.
        let (r, resp) = ui.allocate_exact_size(vec2(44.0, 26.0), Sense::click());
        let name = t("Pinsel auswählen", "Choose brush");
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
        let k = tk();
        ui.painter().rect(r, k.rad(0.6), k.panel3, Stroke::new(1.0, if resp.hovered() { k.accent } else { k.border2 }), StrokeKind::Inside);
        crate::panels::brush_dot(ui.painter(), r.left_center() + vec2(14.0, 0.0), (size / 6.0).clamp(2.0, 9.0), hard, k.text);
        icons::paint(ui.painter(), Rect::from_center_size(r.right_center() - vec2(11.0, 0.0), Vec2::splat(13.0)), Icon::Down, k.muted);
        let resp = resp.on_hover_text(name);
        Popup::from_toggle_button_response(&resp).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            ui.set_width(270.0);
            self.brush_picker(ui, x);
        });
        let b = self.opt.brush_mut(x);
        num(ui, t("Größe", "Size"), &mut b.size, 1.0..=3000.0, "px", 0);
        if x != Tool::Pencil {
            pct(ui, t("Härte", "Hardness"), &mut b.hardness);
        }
        match x {
            Tool::Dodge | Tool::Burn => {
                choice(ui, "tone", &mut self.opt.tone, &[(Tone::Shadows, t("Tiefen", "Shadows")), (Tone::Midtones, t("Mitteltöne", "Midtones")), (Tone::Highlights, t("Lichter", "Highlights"))], 100.0);
            }
            Tool::Sponge => {
                choice(ui, "sponge", &mut self.opt.saturate, &[(true, t("Sättigung erhöhen", "Saturate")), (false, t("Sättigung verringern", "Desaturate"))], 140.0);
            }
            _ => {}
        }
        let b = self.opt.brush_mut(x);
        pct(ui, if matches!(x, Tool::Blur | Tool::Sharpen | Tool::Smudge | Tool::Dodge | Tool::Burn | Tool::Sponge) { t("Stärke", "Strength") } else { t("Deckkraft", "Opacity") }, &mut b.opacity);
        if matches!(x, Tool::Brush | Tool::Eraser | Tool::Stamp | Tool::HistoryBrush) {
            pct(ui, t("Fluss", "Flow"), &mut b.flow);
        }
        if matches!(x, Tool::Brush | Tool::Pencil | Tool::Eraser) {
            pct(ui, t("Glättung", "Smoothing"), &mut b.smoothing);
        }
        if matches!(x, Tool::Stamp | Tool::Heal) {
            ui.checkbox(&mut self.opt.aligned, t("Ausgerichtet", "Aligned"));
            ui.checkbox(&mut self.opt.all_layers, t("Alle Ebenen", "All Layers"));
        }
        if self.masking() {
            vline(ui);
            ui.label(RichText::new(t("Ziel: Maske", "Target: mask")).color(k.accent2).font(semibold(12.0)));
        }
    }

    fn gradient_options(&mut self, ui: &mut Ui) {
        let g = self.gradient_spec();
        let r = gradient_bar(ui, &g.stops, vec2(120.0, 20.0), t("Verlauf bearbeiten", "Edit gradient"));
        Popup::from_toggle_button_response(&r).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            ui.set_width(300.0);
            section(ui, t("Vorlagen", "Presets"));
            ui.horizontal_wrapped(|ui| {
                let (fg, bg) = (self.fg, self.bg);
                let live = |c: [u8; 4]| vec![pixelflop_core::adjust::GradientStop { pos: 0.0, color: fg }, pixelflop_core::adjust::GradientStop { pos: 1.0, color: c }];
                for (n, m, s) in [(t("Vorder- zu Hintergrund", "Foreground to Background"), 1, live(bg)), (t("Vordergrund zu transparent", "Foreground to Transparent"), 2, live([fg[0], fg[1], fg[2], 0]))] {
                    if gradient_bar(ui, &s, vec2(44.0, 26.0), n).clicked() {
                        self.opt.gradient_live = m;
                    }
                }
                for (n, s) in gradient_presets() {
                    if gradient_bar(ui, &s, vec2(44.0, 26.0), n).clicked() {
                        self.opt.gradient = s;
                        self.opt.gradient_live = 0;
                    }
                }
            });
            ui.separator();
            section(ui, t("Bearbeiten", "Edit"));
            hint(ui, t("Klick auf die Leiste setzt eine Marke, Rechtsklick entfernt sie.", "Click the bar to add a stop, right-click to remove it."));
            let mut s = self.gradient_spec().stops;
            if gradient_editor(ui, &mut s) {
                self.opt.gradient = s;
                self.opt.gradient_live = 0;
            }
        });
        choice(ui, "gradient-kind", &mut self.opt.gradient_kind, &gradient_kinds(), 100.0);
        pct(ui, t("Deckkraft", "Opacity"), &mut self.opt.fill_opacity);
        ui.checkbox(&mut self.opt.gradient_reverse, t("Umkehren", "Reverse"));
        ui.checkbox(&mut self.opt.gradient_dither, t("Dithering", "Dither"));
    }

    /// Farbe mit „ohne“ zur Auswahl.
    fn paint_choice(ui: &mut Ui, label: &str, c: &mut Option<[u8; 4]>, def: [u8; 4]) -> bool {
        ui.label(RichText::new(label).color(tk().muted).size(11.5));
        let mut on = c.is_some();
        let mut ch = ui.checkbox(&mut on, "").on_hover_text(label).changed();
        if ch {
            *c = on.then_some(def);
        }
        if let Some(v) = c {
            ch |= color_button(ui, v, true, label);
        }
        ch
    }

    fn shape_options(&mut self, ui: &mut Ui, x: Tool) {
        choice(ui, "shape-mode", &mut self.opt.shape_mode, &[(ShapeMode::Layer, t("Form", "Shape")), (ShapeMode::Path, t("Pfad", "Path")), (ShapeMode::Pixels, t("Pixel", "Pixels"))], 74.0);
        vline(ui);
        if x != Tool::ShapeLine {
            ui.label(RichText::new(t("Fläche", "Fill")).color(tk().muted).size(11.5));
            let mut mode = if self.opt.shape_fill_fg { 0 } else if self.opt.shape_fill.is_some() { 1 } else { 2 };
            if choice(ui, "shape-fill", &mut mode, &[(0, t("Vordergrund", "Foreground")), (1, t("Eigene Farbe", "Custom")), (2, t("Ohne", "None"))], 105.0) {
                self.opt.shape_fill_fg = mode == 0;
                self.opt.shape_fill = (mode == 1).then_some(self.fg);
            }
            if let (false, Some(c)) = (self.opt.shape_fill_fg, &mut self.opt.shape_fill) {
                color_button(ui, c, true, t("Füllfarbe", "Fill color"));
            }
        }
        let bg = self.bg;
        Self::paint_choice(ui, t("Kontur", "Stroke"), &mut self.opt.shape_stroke, bg);
        if self.opt.shape_stroke.is_some() || x == Tool::ShapeLine {
            num(ui, t("Breite", "Width"), &mut self.opt.shape_stroke_width, 0.5..=500.0, "px", 1);
            num(ui, t("Strichelung", "Dash"), &mut self.opt.shape_dash, 0.0..=100.0, "", 1);
            if x != Tool::ShapeLine {
                choice(ui, "shape-pos", &mut self.opt.shape_stroke_pos, &stroke_positions(), 74.0);
            }
        }
        match x {
            Tool::ShapeRect => {
                num(ui, t("Eckenradius", "Corner Radius"), &mut self.opt.radius, 0.0..=2000.0, "px", 0);
            }
            Tool::ShapePolygon => {
                let mut v = self.opt.sides as f32;
                if num(ui, t("Seiten", "Sides"), &mut v, 3.0..=60.0, "", 0) {
                    self.opt.sides = v as u32;
                }
            }
            Tool::ShapeStar => {
                let mut v = self.opt.star_points as f32;
                if num(ui, t("Zacken", "Points"), &mut v, 3.0..=60.0, "", 0) {
                    self.opt.star_points = v as u32;
                }
                pct(ui, t("Innenradius", "Inner Radius"), &mut self.opt.star_inner);
            }
            _ => {}
        }
    }

    pub fn path_options(&mut self, ui: &mut Ui) {
        for x in [Tool::Pen, Tool::PenFree, Tool::PathSelect] {
            self.tool_button(ui, x);
        }
        vline(ui);
        let on = self.d().is_some_and(|d| !d.path_work.is_empty());
        for (i, n, tip) in [
            (0, t("Auswahl", "Selection"), t("Pfad in eine Auswahl umwandeln", "Turn the path into a selection")),
            (1, t("Formebene", "Shape Layer"), t("Pfad als bearbeitbare Form einsetzen", "Insert the path as an editable shape")),
            (2, t("Füllen", "Fill"), t("Fläche mit der Vordergrundfarbe füllen", "Fill the area with the foreground color")),
            (3, t("Kontur", "Stroke"), t("Pfad in Pinselgröße nachzeichnen", "Trace the path at brush size")),
            (4, t("Löschen", "Delete"), t("Arbeitspfad entfernen", "Remove the work path")),
        ] {
            if ui.add_enabled(on, Button::new(n)).on_hover_text(tip).clicked() {
                self.path_action(i);
            }
        }
    }

    pub fn text_options(&mut self, ui: &mut Ui) {
        let Some(l) = self.d().and_then(|d| d.doc.active_layer()) else { return };
        let LayerKind::Text(s) = &l.kind else {
            hint(ui, Tool::Text.tip());
            return;
        };
        let mut s = s.clone();
        if self.text_controls(ui, &mut s, true) {
            self.set_text_spec(s);
        }
        if self.text.is_some() {
            vline(ui);
            if primary(ui, t("Fertig", "Done")).clicked() {
                self.end_text();
            }
        }
        let _ = de();
    }
}
