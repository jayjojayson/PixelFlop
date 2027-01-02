//! Optionsleiste: zeigt die Einstellungen des aktiven Werkzeugs.

use crate::app::App;
use crate::commands::Cmd;
use crate::icons::{self, Icon};
use crate::lang::{de, t};
use crate::more::Extra;
use crate::theme::{semibold, tk};
use crate::tools::{BucketKind, MarqueeStyle, ShapeMode, Tool};
use crate::widgets::*;
use eframe::egui::*;
use pixelflop_core::document::{GradientKind, LayerKind, StrokePos};
use pixelflop_core::ops::AlignTo;
use pixelflop_core::paint::{Sampling, Tone};
use pixelflop_core::selection::Combine;

use crate::widgets::number as num;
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
fn board_sizes() -> Vec<(&'static str, u32, u32)> {
    vec![
        (t("Telefon", "Phone"), 1170, 2532),
        (t("Tablet", "Tablet"), 1640, 2360),
        (t("Notebook", "Laptop"), 1440, 900),
        ("Full HD", 1920, 1080),
        ("4K", 3840, 2160),
        (t("Beitrag, quadratisch", "Square Post"), 1080, 1080),
        (t("Beitrag, hoch", "Portrait Post"), 1080, 1350),
        (t("Story", "Story"), 1080, 1920),
        (t("Vorschaubild", "Thumbnail"), 1280, 720),
        ("A4, 150 dpi", 1240, 1754),
        ("A4, 300 dpi", 2480, 3508),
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
        if self.warp.is_some() {
            self.warp_options(ui);
            return;
        }
        let tool = self.tool;
        let (r, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
        icons::paint(ui.painter(), r, tool.icon(), k.accent2);
        ui.label(RichText::new(tool.name()).font(semibold(12.5)));
        vline(ui);
        if self.set.simple && self.simple_options(ui) {
            return;
        }
        self.tool_options(ui);
    }

    /// Einstellungen des Werkzeugs, in der Leiste nebeneinander, im Rechtsklick-Menü untereinander.
    pub fn tool_options(&mut self, ui: &mut Ui) {
        let (k, tool) = (tk(), self.tool);
        if self.warp.is_some() {
            return self.warp_options(ui);
        }
        match tool {
            Tool::Move => {
                tick(ui, &mut self.opt.auto_select, t("Automatisch auswählen", "Auto-Select"));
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
            Tool::Frame => {
                choice(ui, "frame-form", &mut self.opt.frame_round, &[(false, t("Rechteck", "Rectangle")), (true, t("Ellipse", "Ellipse"))], 110.0);
                vline(ui);
                let on = self.d().is_some_and(|d| d.doc.frame_of(d.doc.active).is_some());
                for x in [Extra::FramePlace, Extra::FrameCover, Extra::FrameContain] {
                    if ui.add_enabled(on, Button::new(x.name())).clicked() {
                        self.run(Cmd::X(x));
                    }
                }
            }
            Tool::Artboard | Tool::Slice => self.area_options(ui, tool == Tool::Slice),
            Tool::PerspCrop => {
                for (i, n) in [t("Breite", "Width"), t("Höhe", "Height")].into_iter().enumerate() {
                    ui.label(RichText::new(n).color(k.muted).size(11.5));
                    let auto = t("automatisch", "automatic");
                    let v = &mut self.opt.persp_size[i];
                    ui.add(DragValue::new(v).range(0.0..=30000.0).max_decimals(0).speed(2.0).custom_formatter(|v, _| if v < 1.0 { auto.into() } else { format!("{v:.0} px") })).on_hover_text(n);
                }
                vline(ui);
                if ui.add_enabled(self.x.persp.is_some(), Button::new(t("Freistellen", "Crop"))).clicked() {
                    self.commit_persp();
                }
                if ui.add_enabled(self.x.persp.is_some(), Button::new(t("Zurücksetzen", "Reset"))).clicked() {
                    self.x.persp = None;
                }
                if self.x.persp.is_none() {
                    hint(ui, tool.tip());
                }
            }
            Tool::Patch => {
                choice(ui, "patch", &mut self.opt.patch_target, &[(false, t("Auswahl ist der Fehler", "Selection is the flaw")), (true, t("Auswahl ist die gute Stelle", "Selection is the good area"))], 190.0);
                hint(ui, tool.tip());
            }
            Tool::ContentMove => {
                choice(ui, "content-move", &mut self.opt.move_extend, &[(false, t("Verschieben", "Move")), (true, t("Verdoppeln", "Extend"))], 110.0);
                hint(ui, tool.tip());
            }
            Tool::Note => {
                let n = self.d().map_or(0, |d| d.doc.notes.len());
                ui.label(format!("{n} {}", if n == 1 { t("Notiz", "note") } else { t("Notizen", "notes") }));
                if ui.add_enabled(self.x.note.is_some(), Button::new(t("Notiz löschen", "Delete Note"))).clicked() {
                    self.delete_note();
                }
                if ui.add_enabled(n > 0, Button::new(t("Alle löschen", "Delete All"))).clicked() {
                    self.x.note = None;
                    self.edit(t("Notizen löschen", "Delete Notes"), |d, _| {
                        d.notes.clear();
                        true
                    });
                }
                hint(ui, tool.tip());
            }
            Tool::Count => self.count_options(ui),
            Tool::SelectBrush => {
                let sub = self.opt.combine == Combine::Subtract;
                in_row(ui, |ui| {
                    for (c, on, i, n) in [(Combine::Add, !sub, Icon::AddTo, t("Der Auswahl hinzufügen", "Add to selection")), (Combine::Subtract, sub, Icon::Subtract, t("Von der Auswahl abziehen (Alt)", "Subtract from selection (Alt)"))] {
                        if icon_button(ui, i, 26.0, on, n).clicked() {
                            self.opt.combine = c;
                        }
                    }
                });
                vline(ui);
                self.brush_options(ui, tool);
                vline(ui);
                tick(ui, &mut self.opt.veil, t("Farbfläche", "Color Overlay")).on_hover_text(t("Färbt das Ausgewählte ein, solange dieses Werkzeug aktiv ist", "Tints the selected area while this tool is active"));
                if self.opt.veil {
                    color_button(ui, &mut self.opt.veil_color, false, t("Farbe der Fläche", "Overlay color"));
                }
                if !is_stacked() && self.d().is_some_and(|d| d.doc.selection.is_some()) {
                    for c in [Cmd::Deselect, Cmd::Inverse] {
                        if ui.button(c.name()).clicked() {
                            self.run(c);
                        }
                    }
                }
            }
            x if x.selects() => self.select_options(ui, x),
            x if x.paints() => self.brush_options(ui, x),
            Tool::EraserMagic | Tool::Bucket => {
                if self.tool == Tool::Bucket {
                    let o = &mut self.opt;
                    choice(ui, "fill-kind", &mut o.fill_kind, &[(BucketKind::Area, t("Füllen", "Fill")), (BucketKind::Rim, t("Umranden", "Outline")), (BucketKind::Both, t("Füllen und umranden", "Fill and outline"))], 130.0);
                    if o.fill_kind != BucketKind::Area {
                        num(ui, t("Rand", "Border"), &mut o.fill_rim, 1.0..=200.0, "px", 0);
                    }
                }
                self.tolerance(ui);
                if self.tool == Tool::Bucket && self.opt.contiguous {
                    let r = ui.scope(|ui| num(ui, t("Lücken schließen", "Close gaps"), &mut self.opt.fill_gap, 0.0..=100.0, "px", 0));
                    r.response.on_hover_text(t("Für Zeichnungen: Offene Stellen in den Linien bis zu dieser Breite halten die Farbe auf.", "For drawings: openings in the lines up to this width stop the color."));
                    let r = ui.scope(|ui| num(ui, t("Unter Linien", "Under lines"), &mut self.opt.fill_under, 0.0..=50.0, "px", 0));
                    r.response.on_hover_text(t("Zieht die Farbe ein Stück unter die Linien, damit kein heller Saum bleibt. Am besten auf einer eigenen Ebene unter der Zeichnung, mit „Alle Ebenen“.", "Extends the color a little under the lines so no light fringe remains. Works best on a layer of its own below the drawing, with “All Layers”."));
                }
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
                tick(ui, &mut self.opt.crop_delete, t("Pixel außerhalb löschen", "Delete Cropped Pixels"));
                vline(ui);
                if primary(ui, t("Freistellen", "Crop")).clicked() {
                    self.commit_crop();
                }
                if ui.button(t("Zurücksetzen", "Reset")).clicked() {
                    self.start_crop();
                }
            }
            Tool::Sampler => {
                ui.label(RichText::new(t("Aufnahmebereich", "Sample Size")).color(k.muted).size(11.5));
                choice(ui, "sample", &mut self.opt.sample, &[(1, t("1 Pixel", "Point")), (3, "3 × 3"), (5, "5 × 5"), (11, "11 × 11"), (31, "31 × 31")], 90.0);
                let n = self.d().map_or(0, |d| d.doc.samplers.len());
                if ui.add_enabled(n > 0, Button::new(t("Alle löschen", "Delete All"))).clicked() {
                    self.edit(t("Farbaufnehmer entfernen", "Remove Color Sampler"), |d, _| {
                        d.samplers.clear();
                        true
                    });
                }
                hint(ui, tool.tip());
            }
            Tool::Eyedropper => {
                if ui.button(t("Vom Bildschirm", "From Screen")).on_hover_text(t("Nimmt eine Farbe von irgendwo auf dem Bildschirm auf, auch aus anderen Programmen; Alt setzt die Hintergrundfarbe", "Picks a color from anywhere on the screen, other programs included; Alt sets the background color")).clicked() {
                    self.run(Cmd::X(Extra::PickScreen));
                }
                tick(ui, &mut self.opt.loupe, t("Lupe", "Loupe"));
                vline(ui);
                ui.label(RichText::new(t("Aufnahmebereich", "Sample Size")).color(k.muted).size(11.5));
                choice(ui, "sample", &mut self.opt.sample, &[(1, t("1 Pixel", "Point")), (3, "3 × 3"), (5, "5 × 5"), (11, "11 × 11"), (31, "31 × 31")], 90.0);
            }
            Tool::Ruler => {
                if let Some((a, b)) = self.ruler {
                    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                    let ang = (-dy).atan2(dx).to_degrees() + 0.0;
                    let (f, unit) = self.d().and_then(|d| d.doc.scale.as_ref()).map_or((1.0, "px".into()), |s| (s.per_px(), s.unit.clone()));
                    ui.label(format!("{}: {:.1} {unit}   {}: {:.1}°   {}: {:.1} × {:.1}", t("Länge", "Length"), dx.hypot(dy) * f, t("Winkel", "Angle"), ang, t("B × H", "W × H"), dx.abs() * f, dy.abs() * f));
                    for c in [Extra::Measure, Extra::SetScale] {
                        if ui.button(c.name()).clicked() {
                            self.run(Cmd::X(c));
                        }
                    }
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
            Tool::Pen | Tool::PenCurve | Tool::PenFree | Tool::PathSelect => self.path_options(ui),
            Tool::Text => self.text_options(ui),
            x if x.is_shape() => self.shape_options(ui, x),
            Tool::Hand | Tool::RotateView | Tool::Zoom => {
                for c in [Cmd::Fit, Cmd::Zoom100, Cmd::Zoom200] {
                    if ui.button(c.name()).clicked() {
                        self.run(c);
                    }
                }
                let mut a = self.d().and_then(|d| d.view).map_or(0.0, |v| v.angle.to_degrees());
                if num(ui, t("Winkel", "Angle"), &mut a, -180.0..=180.0, "°", 1) {
                    if let Some(v) = self.dm().and_then(|d| d.view.as_mut()) {
                        v.angle = crate::views::tidy(a.to_radians());
                    }
                }
                for x in [crate::more::Extra::MirrorView, crate::more::Extra::TurnReset] {
                    if ui.button(x.name()).clicked() {
                        self.run(Cmd::X(x));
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
        tick(ui, &mut self.opt.contiguous, t("Benachbart", "Contiguous"));
        tick(ui, &mut self.opt.antialias, t("Glätten", "Anti-alias"));
        tick(ui, &mut self.opt.all_layers, t("Alle Ebenen", "All Layers"));
    }

    fn select_options(&mut self, ui: &mut Ui, x: Tool) {
        in_row(ui, |ui| for (c, i, n) in [
            (Combine::Replace, Icon::MarqueeRect, t("Neue Auswahl", "New selection")),
            (Combine::Add, Icon::AddTo, t("Der Auswahl hinzufügen (Umschalt)", "Add to selection (Shift)")),
            (Combine::Subtract, Icon::Subtract, t("Von der Auswahl abziehen (Alt)", "Subtract from selection (Alt)")),
            (Combine::Intersect, Icon::Intersect, t("Schnittmenge bilden (Umschalt+Alt)", "Intersect with selection (Shift+Alt)")),
        ] {
            if icon_button(ui, i, 26.0, self.opt.combine == c, n).clicked() {
                self.opt.combine = c;
            }
        });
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
            Tool::ObjectSelect => {
                choice(ui, "object-mode", &mut self.opt.object_lasso, &[(false, t("Rechteck", "Rectangle")), (true, t("Lasso", "Lasso"))], 90.0);
                tick(ui, &mut self.opt.all_layers, t("Alle Ebenen", "All Layers"));
            }
            Tool::QuickSelect => {
                num(ui, t("Größe", "Size"), &mut self.opt.brush_mut(x).size, 1.0..=1000.0, "px", 0);
                let mut v = self.opt.tolerance as f32;
                if num(ui, t("Toleranz", "Tolerance"), &mut v, 1.0..=255.0, "", 0) {
                    self.opt.tolerance = v as u32;
                }
                tick(ui, &mut self.opt.all_layers, t("Alle Ebenen", "All Layers"));
            }
            _ => {}
        }
        num(ui, t("Weiche Kante", "Feather"), &mut self.opt.feather, 0.0..=250.0, "px", 1);
        if !is_stacked() && self.d().is_some_and(|d| d.doc.selection.is_some()) {
            vline(ui);
            if ui.button(t("Kante verfeinern …", "Refine Edge…")).clicked() {
                self.run(Cmd::Refine);
            }
        }
    }

    fn brush_options(&mut self, ui: &mut Ui, x: Tool) {
        let k = tk();
        if !is_stacked() {
            self.brush_button(ui, x);
        }
        let b = self.opt.brush_mut(x);
        num(ui, t("Größe", "Size"), &mut b.size, 1.0..=3000.0, "px", 0);
        if x != Tool::Pencil {
            pct(ui, t("Härte", "Hardness"), &mut b.hardness);
        }
        match x {
            Tool::Dodge | Tool::Burn => {
                choice(ui, "tone", &mut self.opt.tone, &[(Tone::Shadows, t("Tiefen", "Shadows")), (Tone::Midtones, t("Mitteltöne", "Midtones")), (Tone::Highlights, t("Lichter", "Highlights"))], 100.0);
            }
            Tool::Liquify => {
                use pixelflop_core::paint::Liquify as L;
                choice(
                    ui,
                    "liquify",
                    &mut self.opt.liquify,
                    &[(L::Push, t("Schieben", "Push")), (L::TwirlCw, t("Im Uhrzeigersinn drehen", "Twirl Clockwise")), (L::TwirlCcw, t("Gegen den Uhrzeigersinn drehen", "Twirl Counterclockwise")), (L::Pucker, t("Zusammenziehen", "Pucker")), (L::Bloat, t("Aufblasen", "Bloat"))],
                    190.0,
                );
            }
            Tool::Sponge => {
                choice(ui, "sponge", &mut self.opt.saturate, &[(true, t("Sättigung erhöhen", "Saturate")), (false, t("Sättigung verringern", "Desaturate"))], 140.0);
            }
            _ => {}
        }
        match x {
            Tool::PatternStamp => {
                let v = self.patterns();
                let i = self.opt.pattern.min(v.len().saturating_sub(1));
                let (r, resp) = ui.allocate_exact_size(vec2(44.0, 24.0), Sense::click());
                let name = t("Muster auswählen", "Choose pattern");
                resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
                let id = self.pattern_tex(ui.ctx(), &v[i].0, &v[i].1);
                let f = 0.5;
                ui.painter().image(id, r, Rect::from_min_size(Pos2::ZERO, vec2(44.0 / f / v[i].1.w as f32, 24.0 / f / v[i].1.h as f32)), Color32::WHITE);
                ui.painter().rect_stroke(r, 2.0, Stroke::new(1.0, if resp.hovered() { k.accent } else { k.border2 }), StrokeKind::Inside);
                let resp = resp.on_hover_text(format!("{name}: {}", v[i].0));
                Popup::from_toggle_button_response(&resp).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                    ui.set_width(250.0);
                    ScrollArea::vertical().max_height(360.0).show(ui, |ui| self.patterns_panel(ui));
                });
            }
            Tool::Correct => self.correct_options(ui),
            Tool::Mixer => {
                let [wet, load, mix] = &mut self.opt.mixer;
                pct(ui, t("Nässe", "Wet"), wet);
                pct(ui, t("Auftrag", "Load"), load);
                pct(ui, t("Mischen", "Mix"), mix);
            }
            Tool::EraserBg => {
                choice(ui, "bg-sample", &mut self.opt.bg_sample, &[(Sampling::Continuous, t("Fortlaufend", "Continuous")), (Sampling::Once, t("Einmal", "Once")), (Sampling::Back, t("Hintergrundfarbe", "Background Color"))], 130.0);
                pct(ui, t("Toleranz", "Tolerance"), &mut self.opt.bg_tolerance);
                tick(ui, &mut self.opt.bg_contiguous, t("Benachbart", "Contiguous"));
                tick(ui, &mut self.opt.bg_protect, t("Vordergrundfarbe schützen", "Protect Foreground Color"));
            }
            Tool::ArtHistory => {
                use pixelflop_core::paint::ArtStyle as A;
                let list = [(A::Short, t("Kurz", "Short")), (A::Medium, t("Mittel", "Medium")), (A::Long, t("Lang", "Long")), (A::Dab, t("Tupfer", "Dab")), (A::Curl, t("Locken", "Curls")), (A::LongCurl, t("Lange Locken", "Long Curls"))];
                choice(ui, "art-style", &mut self.opt.art.style, &list, 110.0);
                num(ui, t("Bereich", "Area"), &mut self.opt.art.area, 0.0..=500.0, "px", 0);
                pct(ui, t("Toleranz", "Tolerance"), &mut self.opt.art.tolerance);
            }
            _ => {}
        }
        let b = self.opt.brush_mut(x);
        pct(ui, if matches!(x, Tool::Blur | Tool::Sharpen | Tool::Smudge | Tool::Liquify | Tool::Dodge | Tool::Burn | Tool::Sponge) { t("Stärke", "Strength") } else { t("Deckkraft", "Opacity") }, &mut b.opacity);
        if matches!(x, Tool::Brush | Tool::Eraser | Tool::Stamp | Tool::PatternStamp | Tool::Mixer | Tool::HistoryBrush) {
            pct(ui, t("Fluss", "Flow"), &mut b.flow);
        }
        if matches!(x, Tool::Brush | Tool::Pencil | Tool::Mixer | Tool::Eraser) {
            pct(ui, t("Glättung", "Smoothing"), &mut b.smoothing);
            num(ui, t("Schnur", "Rope"), &mut b.rope, 0.0..=300.0, "px", 0);
        }
        if x.mirrors() {
            use pixelflop_core::paint::Symmetry as Y;
            let list = [
                (Y::Off, t("Keine Symmetrie", "No Symmetry")),
                (Y::Vertical, t("Senkrechte Achse", "Vertical Axis")),
                (Y::Horizontal, t("Waagerechte Achse", "Horizontal Axis")),
                (Y::Both, t("Beide Achsen", "Both Axes")),
                (Y::Radial(6), t("Kreis", "Radial")),
                (Y::Mandala(6), t("Mandala", "Mandala")),
            ];
            // Die Zahl der Teile gehört zur selben Einstellung.
            let mut sel = match self.opt.symmetry {
                Y::Radial(_) => Y::Radial(6),
                Y::Mandala(_) => Y::Mandala(6),
                s => s,
            };
            if choice(ui, "symmetry", &mut sel, &list, 130.0) {
                self.opt.symmetry = sel;
            }
            if let Y::Radial(n) | Y::Mandala(n) = &mut self.opt.symmetry {
                let mut v = *n as f32;
                if num(ui, t("Teile", "Segments"), &mut v, 2.0..=32.0, "", 0) {
                    *n = v as u8;
                }
            }
        }
        if x == Tool::PatternStamp {
            tick(ui, &mut self.opt.aligned, t("Ausgerichtet", "Aligned"));
        }
        if matches!(x, Tool::Stamp | Tool::Heal) {
            tick(ui, &mut self.opt.aligned, t("Ausgerichtet", "Aligned"));
            tick(ui, &mut self.opt.all_layers, t("Alle Ebenen", "All Layers"));
            if self.d().is_some_and(|d| d.plane.is_some()) {
                tick(ui, &mut self.opt.in_plane, t("In Perspektive", "In Perspective")).on_hover_text(t("Folgt der Fläche aus „Fluchtpunkt“", "Follows the plane from Vanishing Point"));
            }
        }
        if self.masking() && !matches!(x, Tool::Correct | Tool::SelectBrush) {
            vline(ui);
            let channel = matches!(self.d().and_then(|d| d.grey()), Some(crate::doc::Grey::Channel(_)));
            ui.label(RichText::new(if channel { t("Ziel: Kanal", "Target: channel") } else { t("Ziel: Maske", "Target: mask") }).color(k.accent2).font(semibold(12.0)));
        }
    }

    /// Pinselvorschau, die die Auswahl der Pinsel öffnet.
    fn brush_button(&mut self, ui: &mut Ui, x: Tool) {
        let b = self.opt.brush_mut(x);
        let (size, hard) = (b.size, b.hardness);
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
    }

    fn area_options(&mut self, ui: &mut Ui, slice: bool) {
        let k = tk();
        let n = self.d().map_or(0, |d| if slice { d.doc.slices.len() } else { d.doc.layers.iter().filter(|l| l.board.is_some()).count() });
        if slice {
            if ui.button(t("Aus Hilfslinien", "From Guides")).on_hover_text(t("Teilt das Bild an allen Hilfslinien", "Divides the image at all guides")).clicked() {
                self.slices_from_guides();
            }
        } else {
            let add = ui.button(t("Neu …", "New…"));
            Popup::menu(&add).show(|ui| {
                for (name, w, h) in board_sizes() {
                    if ui.add(Button::new(format!("{name}  ·  {w} × {h}")).wrap_mode(TextWrapMode::Extend)).clicked() {
                        self.board_beside(w, h);
                    }
                }
            });
        }
        // Lage und Größe des gewählten Rechtecks.
        let i = self.x.slice;
        let id = self.active_board().map(|l| l.id);
        let cur = self.d().and_then(|d| if slice { d.doc.slices.get(i?).map(|s| (s.rect, s.name.clone(), None)) } else { d.doc.layer(id?).and_then(|l| l.board.map(|b| (b.rect, l.name.clone(), b.color))) });
        if let Some((r, mut name, mut color)) = cur {
            vline(ui);
            let mut ch = false;
            if slice {
                ch |= ui.add(TextEdit::singleline(&mut name).desired_width(90.0)).on_hover_text(t("Name", "Name")).changed();
            }
            let mut v = [r.x0 as f32, r.y0 as f32, r.w() as f32, r.h() as f32];
            for (j, l) in ["X", "Y", t("B", "W"), "H"].into_iter().enumerate() {
                ch |= num(ui, l, &mut v[j], if j < 2 { -30000.0..=30000.0 } else { 1.0..=30000.0 }, "px", 0);
            }
            if !slice {
                ch |= Self::paint_choice(ui, t("Papier", "Paper"), &mut color, [255; 4]);
                self.opt.board_color = color;
            }
            if ch {
                let nr = pixelflop_core::buffer::IRect::from_size(v[0] as i32, v[1] as i32, v[2] as u32, v[3] as u32);
                self.tweak(if slice { t("Slice ändern", "Change Slice") } else { t("Zeichenfläche ändern", "Resize Artboard") }, |d| {
                    if slice {
                        if let Some(s) = i.and_then(|i| d.slices.get_mut(i)) {
                            (s.rect, s.name) = (nr, name);
                        }
                    } else if let Some(l) = id.and_then(|i| d.layer_mut(i)) {
                        if (nr.w(), nr.h()) == (r.w(), r.h()) {
                            l.translate(nr.x0 - r.x0, nr.y0 - r.y0);
                        }
                        if let Some(b) = &mut l.board {
                            (b.rect, b.color) = (nr, color);
                        }
                    }
                });
            }
        }
        vline(ui);
        if !slice && ui.add_enabled(n > 0, Button::new(t("Arbeitsfläche anpassen", "Fit Canvas"))).on_hover_text(t("Legt die Arbeitsfläche eng um alle Zeichenflächen", "Fits the canvas around all artboards")).clicked() {
            self.edit(t("Arbeitsfläche anpassen", "Fit Canvas"), |d, _| {
                d.fit_boards();
                true
            });
            self.refit(true);
        }
        use pixelflop_core::io::flat::Format;
        choice(ui, "area-format", &mut self.opt.area_format, &[(Format::Png, "PNG"), (Format::Jpeg, "JPEG"), (Format::WebP, "WebP"), (Format::Tiff, "TIFF")], 74.0);
        if ui.add_enabled(n > 0, Button::new(format!("{} ({n}) …", t("Alle exportieren", "Export All")))).clicked() {
            self.export_areas(slice);
        }
        if n == 0 {
            ui.label(RichText::new(self.tool.tip()).size(11.5).color(k.muted));
        }
    }

    fn count_options(&mut self, ui: &mut Ui) {
        let Some(list) = self.d().map(|d| d.doc.tallies.clone()) else { return };
        let i = self.x.tally.min(list.len().saturating_sub(1));
        if list.is_empty() {
            hint(ui, self.tool.tip());
            return;
        }
        let names: Vec<(usize, String)> = list.iter().enumerate().map(|(i, c)| (i, format!("{} ({})", c.name, c.points.len()))).collect();
        let opts: Vec<(usize, &str)> = names.iter().map(|(i, n)| (*i, n.as_str())).collect();
        self.x.tally = i;
        choice(ui, "tally", &mut self.x.tally, &opts, 130.0);
        let i = self.x.tally;
        let mut c = list[i].clone();
        let mut ch = ui.add(TextEdit::singleline(&mut c.name).desired_width(100.0)).on_hover_text(t("Name der Zählung", "Name of the count")).changed();
        ch |= color3_button(ui, &mut c.color, t("Farbe der Zählung", "Count color"));
        if ch {
            self.tweak(t("Zählung ändern", "Change Count"), |d| if let Some(x) = d.tallies.get_mut(i) { *x = c });
        }
        let total: usize = list.iter().map(|c| c.points.len()).sum();
        ui.label(RichText::new(format!("{}: {}   {}: {total}", t("Anzahl", "Count"), list[i].points.len(), t("Gesamt", "Total"))).font(semibold(12.5)));
        vline(ui);
        if ui.button(Extra::Measure.name()).on_hover_text(t("Alle Zählungen ins Messprotokoll", "All counts into the measurement log")).clicked() {
            self.run(Cmd::X(Extra::Measure));
        }
        if ui.button(t("Neue Zählung", "New Count")).clicked() {
            self.edit(t("Neue Zählung", "New Count"), |d, _| {
                d.tallies.push(crate::extras::new_tally(d.tallies.len()));
                true
            });
            self.x.tally = list.len();
        }
        if ui.button(t("Löschen", "Delete")).clicked() {
            self.edit(t("Zählung löschen", "Delete Count"), |d, _| {
                d.tallies.remove(i);
                true
            });
            self.x.tally = i.saturating_sub(1);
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
            });
            if let Some(s) = crate::library::gradient_row(ui, vec2(44.0, 26.0)) {
                (self.opt.gradient, self.opt.gradient_live) = (s, 0);
            }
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
        tick(ui, &mut self.opt.gradient_reverse, t("Umkehren", "Reverse"));
        tick(ui, &mut self.opt.gradient_dither, t("Dithering", "Dither"));
    }

    /// Farbe mit „ohne“ zur Auswahl.
    fn paint_choice(ui: &mut Ui, label: &str, c: &mut Option<[u8; 4]>, def: [u8; 4]) -> bool {
        ui.label(RichText::new(label).color(tk().muted).size(11.5));
        let mut on = c.is_some();
        let mut ch = tick(ui, &mut on, "").on_hover_text(label).changed();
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
        if self.opt.shape_mode != ShapeMode::Pixels {
            in_row(ui, |ui| self.op_buttons(ui, if self.opt.shape_mode == ShapeMode::Layer { t("Neue Ebene", "New Layer") } else { t("Eigener Teilpfad", "Separate Subpath") }));
        }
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
            num(ui, t("Strichelung", "Dash"), &mut self.opt.shape_dash, 0.0..=100.0, "px", 1);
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
        in_row(ui, |ui| for x in [Tool::Pen, Tool::PenCurve, Tool::PenFree, Tool::PathSelect] {
            self.tool_button(ui, x);
        });
        vline(ui);
        in_row(ui, |ui| self.op_buttons(ui, t("Eigener Teilpfad", "Separate Subpath")));
        vline(ui);
        let on = self.d().is_some_and(|d| !d.path_work.is_empty());
        for (i, n, tip) in [
            (0, t("Auswahl", "Selection"), t("Pfad in eine Auswahl umwandeln", "Turn the path into a selection")),
            (1, t("Formebene", "Shape Layer"), t("Pfad als bearbeitbare Form einsetzen", "Insert the path as an editable shape")),
            (2, t("Füllen", "Fill"), t("Fläche mit der Vordergrundfarbe füllen", "Fill the area with the foreground color")),
            (3, t("Kontur", "Stroke"), t("Pfad in Pinselgröße nachzeichnen", "Trace the path at brush size")),
            (5, t("Vektormaske", "Vector Mask"), t("Aktive Ebene mit dem Pfad begrenzen", "Clip the active layer with the path")),
            (4, t("Löschen", "Delete"), t("Arbeitspfad entfernen", "Remove the work path")),
        ] {
            if i == 4 && self.d().is_some_and(|d| d.path_home != crate::forms::PathHome::Work) {
                if ui.button(t("Fertig", "Done")).on_hover_text(t("Zurück zum Arbeitspfad", "Back to the work path")).clicked() {
                    if let Some(d) = self.dm() {
                        d.leave_path();
                    }
                }
                continue;
            }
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
