//! Seitenleiste mit drei Paneelgruppen.

pub mod adjust;
pub mod color;
pub mod layers;
pub mod props;

use crate::app::App;
use pixelflop_core::shape::subpaths;
use crate::doc::{Show, Target};
use pixelflop_core::color::Mode;
use crate::icons::{self, Icon};
use crate::lang::{de, loc, t};
use crate::layout::area_frame;
use crate::theme::{semibold, tk};
use crate::tools::Tool;
use crate::widgets::*;
use eframe::egui::*;
use pixelflop_core::adjust::Adjustment;
use pixelflop_core::document::{Document, FillSpec, Layer, StrokePos};
use pixelflop_core::selection::{self, Combine};
use pixelflop_core::shape::{self, ShapeKind, ShapeSpec};
use pixelflop_core::tile::Tile;
use crate::commands::Cmd;

/// Runder Pinselabdruck mit weicher Kante.
pub fn brush_dot(p: &Painter, c: Pos2, r: f32, hard: f32, col: Color32) {
    let n = 8;
    if hard > 0.95 {
        p.circle_filled(c, r, col);
        return;
    }
    for i in 0..n {
        let f = i as f32 / n as f32;
        p.circle_filled(c, r * (1.0 - f * (1.0 - hard)), col.gamma_multiply(1.0 / n as f32 * (1.0 + f * 2.0)));
    }
}

fn tip_choice(ui: &mut Ui, id: &str, v: &mut Option<Tile>, list: &[Tile]) {
    tile_choice(ui, id, v, list, t("Rund", "Round"));
}
fn tile_choice(ui: &mut Ui, id: &str, v: &mut Option<Tile>, list: &[Tile], none: &str) -> bool {
    let mut i = v.as_ref().map_or(0, |t| list.iter().position(|l| l.map == t.map).map_or(usize::MAX, |i| i + 1));
    let mut names: Vec<(usize, &str)> = vec![(0, none)];
    names.extend(list.iter().enumerate().map(|(i, t)| (i + 1, t.name.as_str())));
    let own = v.as_ref().map(|t| t.name.clone()).unwrap_or_default();
    if i == usize::MAX {
        names.push((i, &own));
    }
    let ch = choice(ui, id, &mut i, &names, 160.0);
    if ch && i != usize::MAX {
        *v = i.checked_sub(1).and_then(|i| list.get(i)).cloned();
    }
    ch
}

impl App {
    pub fn sidebar(&mut self, ui: &mut Ui) {
        let k = tk();
        let full = ui.available_rect_before_wrap();
        let gap = if k.gap > 0.0 { k.gap } else { 1.0 };
        let h = full.height() - 2.0 * gap;
        let [a, b] = self.set.split;
        let ha = (h * a).max(120.0).round();
        let hb = (h * b).max(120.0).min((h - ha - 160.0).max(60.0)).round();
        let mut y = full.min.y;
        let groups: [&[&str]; 3] = [
            &[t("Farbe", "Color"), t("Felder", "Swatches"), t("Navigator", "Navigator"), t("Histogramm", "Histogram")],
            &[t("Eigenschaften", "Properties"), t("Korrekturen", "Adjustments"), t("Pinsel", "Brushes"), t("Formen", "Shapes")],
            &[t("Ebenen", "Layers"), t("Kanäle", "Channels"), t("Pfade", "Paths"), t("Protokoll", "History"), t("Aktionen", "Actions")],
        ];
        // Einfach heißt: Farbe wählen und Ebenen, sonst nichts.
        let simple = self.set.simple;
        for (gi, names) in groups.iter().enumerate() {
            let names = if simple { &names[..if gi == 0 { 2 } else { 1 }] } else { names };
            let gh = match gi {
                1 if simple => continue,
                0 if simple => ha.max(230.0),
                0 => ha,
                1 => hb,
                _ => full.max.y - y,
            };
            let r = Rect::from_min_size(pos2(full.min.x, y), vec2(full.width(), gh));
            if gi > 0 {
                // Griff zum Ändern der Höhe.
                let g = Rect::from_center_size(pos2(full.center().x, y - gap / 2.0), vec2(full.width(), 7.0));
                let s = ui.interact(g, ui.scope_id().with(("split", gi)), Sense::drag()).on_hover_cursor(CursorIcon::ResizeVertical);
                if s.dragged() {
                    let v = &mut self.set.split[gi - 1];
                    *v = (*v + s.drag_delta().y / h).clamp(0.08, 0.6);
                }
                if k.lines {
                    ui.painter().hline(full.x_range(), y - 0.5, Stroke::new(1.0, if s.hovered() || s.dragged() { k.accent } else { k.border }));
                }
            }
            let mut child = ui.new_child(UiBuilder::new().id_salt(("group", gi)).max_rect(r));
            child.set_clip_rect(r.intersect(ui.clip_rect()));
            let f = area_frame(k.panel, Margin::ZERO);
            child.painter().rect_filled(r, f.corner_radius, k.panel);
            self.tab_row(&mut child, gi, names);
            let body = child.available_rect_before_wrap().shrink2(vec2(10.0, 0.0));
            let mut inner = child.new_child(UiBuilder::new().id_salt("body").max_rect(body.with_max_y(r.max.y - 4.0)));
            inner.set_clip_rect(Rect::from_min_max(pos2(r.min.x, body.min.y), pos2(r.max.x, r.max.y - 2.0)).intersect(ui.clip_rect()));
            self.panel(&mut inner, gi);
            y += gh + gap;
        }
    }

    fn tab_row(&mut self, ui: &mut Ui, gi: usize, names: &[&str]) {
        let k = tk();
        let h = (29.0 * k.density).round();
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
        let mut x = r.min.x + 6.0;
        // Passt die Schrift nicht, wird sie etwas enger gesetzt.
        let widths = |s: f32| -> Vec<f32> { names.iter().map(|n| ui.painter().layout_no_wrap((*n).into(), semibold(s), k.text).size().x).collect() };
        let mut size = 11.5;
        let mut pad = 8.0;
        let mut w = widths(size);
        while w.iter().sum::<f32>() + names.len() as f32 * 2.0 * pad > r.width() - 8.0 && size > 9.5 {
            size -= 0.5;
            pad = (pad - 1.0f32).max(4.0);
            w = widths(size);
        }
        for (i, n) in names.iter().enumerate() {
            let tr = Rect::from_min_size(pos2(x, r.min.y), vec2(w[i] + 2.0 * pad, h));
            x = tr.max.x;
            let on = self.ui.tabs[gi] == i;
            let s = ui.interact(tr, ui.scope_id().with(("tab", i)), Sense::click());
            s.widget_info(|| WidgetInfo::selected(Role::Button, true, on, *n));
            ui.painter().text(tr.center(), Align2::CENTER_CENTER, *n, semibold(size), if on { k.text } else if s.hovered() { k.accent2 } else { k.muted });
            if on {
                ui.painter().hline(tr.shrink2(vec2(pad, 0.0)).x_range(), tr.max.y - 1.0, Stroke::new(2.0, k.accent));
            }
            if s.clicked() {
                self.ui.tabs[gi] = i;
            }
        }
        if k.lines {
            ui.painter().hline(r.x_range(), r.max.y, Stroke::new(1.0, k.border));
        }
        ui.add_space(8.0);
    }

    fn panel(&mut self, ui: &mut Ui, gi: usize) {
        let tab = self.ui.tabs[gi];
        if (gi, tab) == (2, 0) {
            self.layers_panel(ui);
            return;
        }
        ScrollArea::vertical().id_salt(("scroll", gi, tab)).auto_shrink(false).show(ui, |ui| {
            match (gi, tab) {
                (0, 0) => {
                    let rows = if color::cmyk() { 100.0 } else { 74.0 };
                    let h = (ui.available_height() - rows).clamp(60.0, 200.0);
                    color::picker(ui, &mut self.fg, h, false);
                }
                (0, 1) => self.swatches_panel(ui),
                (0, 2) => self.navigator(ui),
                (0, 3) => self.histogram_panel(ui),
                (1, 0) => self.properties(ui),
                (1, 1) => self.adjust_catalog(ui),
                (1, 2) => {
                    let x = if self.tool.has_brush() { self.tool } else { Tool::Brush };
                    self.brush_picker(ui, x);
                }
                (1, 3) => self.figures_panel(ui),
                (2, 1) => self.channels_panel(ui),
                (2, 2) => self.paths_panel(ui),
                (2, 4) => self.actions_panel(ui),
                _ => self.history_panel(ui),
            }
            ui.add_space(6.0);
        });
    }

    fn swatches_panel(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        let mut del = None;
        ui.horizontal_wrapped(|ui| {
            for (i, c) in self.set.swatches.iter().enumerate() {
                let r = swatch(ui, rgb(*c), Vec2::splat(21.0), &format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]));
                if r.clicked() {
                    let v = [c[0], c[1], c[2], 255];
                    if ui.input(|i| i.modifiers.alt) { self.bg = v } else { self.fg = v }
                }
                if r.secondary_clicked() {
                    del = Some(i);
                }
                r.on_hover_text(format!("#{:02x}{:02x}{:02x}\n{}", c[0], c[1], c[2], t("Alt: Hintergrund, Rechtsklick: entfernen", "Alt: background, right-click: remove")));
            }
            if icon_button(ui, Icon::Plus, 21.0, false, t("Vordergrundfarbe hinzufügen", "Add foreground color")).clicked() {
                let c = [self.fg[0], self.fg[1], self.fg[2]];
                if !self.set.swatches.contains(&c) {
                    self.set.swatches.push(c);
                }
            }
        });
        if let Some(i) = del {
            self.set.swatches.remove(i);
        }
    }

    fn navigator(&mut self, ui: &mut Ui) {
        let k = tk();
        let Some(rect) = self.ui.canvas else { return };
        let ppp = ui.pixels_per_point();
        let avail = vec2(ui.available_width(), (ui.available_height() - 34.0).max(50.0));
        let Some(d) = self.docs.get_mut(self.cur) else { return };
        let (w, h) = (d.doc.width as f32, d.doc.height as f32);
        let s = (avail.x / w).min(avail.y / h);
        let (area, resp) = ui.allocate_exact_size(avail, Sense::click_and_drag());
        let r = Rect::from_center_size(area.center(), vec2(w, h) * s);
        checker(ui.painter(), r, 5.0);
        if let Some(tex) = d.overview(ui.ctx()) {
            ui.painter().image(tex, r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        if let Some(v) = &mut d.view {
            if let Some(p) = resp.interact_pointer_pos() {
                v.center = [((p.x - r.min.x) / s).clamp(0.0, w), ((p.y - r.min.y) / s).clamp(0.0, h)];
            }
            let half = rect.size() * ppp / v.zoom / 2.0;
            let c = r.min + vec2(v.center[0], v.center[1]) * s;
            ui.painter().with_clip_rect(area).rect_stroke(Rect::from_center_size(c, half * 2.0 * s).intersect(r), 1.0, Stroke::new(1.5, k.accent), StrokeKind::Middle);
        }
        let mut z = d.view.map_or(1.0, |v| v.zoom) * 100.0;
        if slider_log(ui, "Zoom", &mut z, 1.0..=3200.0, "%").changed() {
            self.zoom_to(z / 100.0, None);
        }
    }

    pub fn document_histogram(&mut self) -> Option<&[[u32; 256]; 4]> {
        let d = self.docs.get(self.cur)?;
        let key = d.hist.current().id ^ d.uid << 32;
        if self.ui.hist.as_ref().is_none_or(|h| h.0 != key) {
            // Außer bei RGB zeigt das Histogramm die Bildschirmfarben.
            let img = if d.doc.color.translates() { d.comp.view(&d.doc, d.doc.rect(), &Default::default()) } else { d.comp.flatten(&d.doc) };
            self.ui.hist = Some((key, Box::new(pixelflop_core::adjust::histogram(&img, d.doc.selection.as_deref()))));
        }
        self.ui.hist.as_ref().map(|h| &*h.1)
    }
    fn histogram_panel(&mut self, ui: &mut Ui) {
        let h = (ui.available_height() - 24.0).max(60.0);
        let Some(hist) = self.document_histogram() else { return };
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
        adjust::paint_histogram(ui.painter(), r, hist, None);
        let (n, s): (u64, u64) = hist[3].iter().enumerate().fold((0, 0), |(n, s), (i, c)| (n + *c as u64, s + i as u64 * *c as u64));
        hint(ui, &format!("{} {:.0}   {} {n}", t("Mittelwert", "Mean"), s as f64 / n.max(1) as f64, t("Pixel", "Pixels")));
    }

    fn adjust_catalog(&mut self, ui: &mut Ui) {
        hint(ui, t("Fügt eine Einstellungsebene hinzu, das Bild bleibt unverändert.", "Adds an adjustment layer, the image stays untouched."));
        let icons = [
            Icon::Sun, Icon::Levels, Icon::Curve, Icon::Image, Icon::Magic, Icon::Drop, Icon::Adjust, Icon::Mask, Icon::Eyedropper, Icon::Settings, Icon::Grid, Icon::Intersect, Icon::AlignLeft, Icon::Clip,
            Icon::Gradient, Icon::Eye,
        ];
        let mut add = None;
        let w = (ui.available_width() - 6.0) / 2.0;
        let cat = Adjustment::catalog();
        for (ri, row) in cat.chunks(2).enumerate() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for (ci, a) in row.iter().enumerate() {
                    let i = ri * 2 + ci;
                    let k = tk();
                    let (r, s) = ui.allocate_exact_size(vec2(w, 28.0 * k.density), Sense::click());
                    let n = loc(a.name(de()));
                    s.widget_info(|| WidgetInfo::labeled(Role::Button, true, n));
                    ui.painter().rect(r, k.rad(0.7), if s.hovered() { k.panel3 } else { k.panel2 }, Stroke::new(1.0, if s.hovered() { k.accent } else { k.border }), StrokeKind::Inside);
                    icons::paint(ui.painter(), Rect::from_center_size(r.left_center() + vec2(15.0, 0.0), Vec2::splat(16.0)), icons[i % icons.len()], k.accent2);
                    let g = ui.painter().layout(n.into(), FontId::proportional(11.0), k.text, w - 30.0);
                    let p = ui.painter().with_clip_rect(r.shrink(1.0).intersect(ui.clip_rect()));
                    p.galley(pos2(r.min.x + 27.0, r.center().y - g.size().y / 2.0), g, k.text);
                    if s.on_hover_text(n).clicked() {
                        add = Some(i);
                    }
                }
            });
        }
        if let Some(i) = add {
            self.run(crate::commands::Cmd::AdjLayer(i));
        }
    }

    pub fn brush_picker(&mut self, ui: &mut Ui, x: Tool) {
        let k = tk();
        let mut pick = None;
        let mut del = None;
        ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
        ui.horizontal_wrapped(|ui| {
            let own = self.set.brushes.clone();
            let base = pixelflop_core::paint::presets().into_iter().map(|(d, e, b)| (t(d, e).to_string(), b));
            let nb = pixelflop_core::paint::presets().len();
            for (i, (n, b)) in base.chain(own).enumerate() {
                let (r, s) = ui.allocate_exact_size(vec2(56.0, 42.0), Sense::click());
                s.widget_info(|| WidgetInfo::labeled(Role::Button, true, &n));
                ui.painter().rect(r, k.rad(0.6), k.panel2, Stroke::new(1.0, if s.hovered() { k.accent } else { k.border }), StrokeKind::Inside);
                // Ein echter Probestrich zeigt den Charakter des Pinsels.
                let tex = self.brush_sample(ui.ctx(), &format!("{i} {n} {}", b.size), &b);
                ui.painter().image(tex, Rect::from_min_size(r.min, vec2(r.width(), 30.0)), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), k.text);
                ui.painter().with_clip_rect(r.intersect(ui.clip_rect())).text(r.center_bottom() - vec2(0.0, 2.0), Align2::CENTER_BOTTOM, &n, FontId::proportional(9.0), k.muted);
                if s.clicked() {
                    pick = Some(b);
                }
                if i >= nb && s.secondary_clicked() {
                    del = Some(i - nb);
                }
                s.on_hover_text(if i >= nb { format!("{n}\n{}", t("Rechtsklick entfernt", "Right-click removes")) } else { n });
            }
        });
        if let Some(i) = del {
            self.set.brushes.remove(i);
        }
        if let Some(b) = pick {
            let keep = self.opt.brush(x);
            // Beim Radierer und Co. bleibt die eingestellte Deckkraft erhalten.
            *self.opt.brush_mut(x) = pixelflop_core::paint::Brush { opacity: keep.opacity, ..b };
        }
        // Alle bekannten Spitzen: aus Vorlagen und eigenen Pinseln.
        let mut tips: Vec<Tile> = vec![];
        for b in pixelflop_core::paint::presets().into_iter().map(|p| p.2).chain(self.set.brushes.iter().map(|b| b.1.clone())) {
            if let Some(t) = b.tip.filter(|t| !tips.contains(t)) {
                tips.push(t);
            }
        }
        let b = self.opt.brush_mut(x);
        slider_log(ui, t("Größe", "Size"), &mut b.size, 1.0..=1000.0, "px");
        let pct = |ui: &mut Ui, n: &str, v: &mut f32, hi: f32| {
            let mut p = *v * 100.0;
            if slider(ui, n, &mut p, 0.0..=hi, "%").changed() {
                *v = p / 100.0;
            }
        };
        pct(ui, t("Härte", "Hardness"), &mut b.hardness, 100.0);
        let mut s = b.spacing * 100.0;
        if slider(ui, t("Abstand", "Spacing"), &mut s, 1.0..=200.0, "%").changed() {
            b.spacing = s / 100.0;
        }
        pct(ui, t("Rundheit", "Roundness"), &mut b.roundness, 100.0);
        b.roundness = b.roundness.max(0.05);
        slider(ui, t("Winkel", "Angle"), &mut b.angle, -180.0..=180.0, "°");
        let fold = |ui: &mut Ui, n: &str, on: bool, f: &mut dyn FnMut(&mut Ui)| {
            let n = RichText::new(n).font(semibold(12.0)).color(if on { k.accent2 } else { k.text });
            CollapsingHeader::new(n).id_salt(ui.next_auto_id()).show_unindented(ui, |ui| f(ui));
        };
        fold(ui, t("Spitze", "Tip"), b.tip.is_some(), &mut |ui| tip_choice(ui, "tip", &mut b.tip, &tips));
        fold(ui, t("Formeinstellungen", "Shape Dynamics"), b.size_jitter + b.angle_jitter + b.scatter > 0.0 || b.follow, &mut |ui| {
            pct(ui, t("Größen-Jitter", "Size Jitter"), &mut b.size_jitter, 100.0);
            pct(ui, t("Winkel-Jitter", "Angle Jitter"), &mut b.angle_jitter, 100.0);
            slider(ui, t("Streuung", "Scatter"), &mut b.scatter, 0.0..=10.0, "");
            ui.checkbox(&mut b.follow, t("Winkel folgt dem Strich", "Angle follows the stroke"));
        });
        fold(ui, t("Struktur", "Texture"), b.grain.is_some() || b.texture > 0.0, &mut |ui| {
            let mut list = pixelflop_core::tile::grains(de());
            list.iter_mut().for_each(|x| x.name = loc(&x.name).into());
            if tile_choice(ui, "grain", &mut b.grain, &list, t("Ohne", "None")) && b.grain.is_some() && b.grain_depth <= 0.0 {
                b.grain_depth = 0.7;
            }
            if b.grain.is_some() {
                pct(ui, t("Tiefe", "Depth"), &mut b.grain_depth, 100.0);
                pct(ui, t("Maßstab", "Scale"), &mut b.grain_scale, 400.0);
            }
            pct(ui, t("Körnung", "Grain"), &mut b.texture, 100.0);
        });
        fold(ui, t("Dualer Pinsel", "Dual Brush"), b.dual.is_some(), &mut |ui| {
            let mut on = b.dual.is_some();
            if ui.checkbox(&mut on, t("Zweite Spitze begrenzt die erste", "A second tip masks the first")).changed() {
                b.dual = on.then(|| pixelflop_core::paint::Dual { size: (b.size / 4.0).max(2.0), ..Default::default() });
            }
            if let Some(u) = &mut b.dual {
                tip_choice(ui, "dual-tip", &mut u.tip, &tips);
                slider_log(ui, t("Größe", "Size"), &mut u.size, 1.0..=500.0, "px");
                pct(ui, t("Härte", "Hardness"), &mut u.hardness, 100.0);
                pct(ui, t("Abstand", "Spacing"), &mut u.spacing, 200.0);
                u.spacing = u.spacing.max(0.02);
                slider(ui, t("Streuung", "Scatter"), &mut u.scatter, 0.0..=10.0, "");
            }
        });
        fold(ui, t("Farbeinstellungen", "Color Dynamics"), b.back_jitter + b.color_jitter + b.sat_jitter + b.val_jitter + b.purity.abs() > 0.0, &mut |ui| {
            pct(ui, t("Vorder-/Hintergrund", "Foreground/Background"), &mut b.back_jitter, 100.0);
            pct(ui, t("Farbton", "Hue"), &mut b.color_jitter, 100.0);
            pct(ui, t("Sättigung", "Saturation"), &mut b.sat_jitter, 100.0);
            pct(ui, t("Helligkeit", "Brightness"), &mut b.val_jitter, 100.0);
            let mut v = b.purity * 100.0;
            if slider(ui, t("Reinheit", "Purity"), &mut v, -100.0..=100.0, "%").changed() {
                b.purity = v / 100.0;
            }
        });
        ui.checkbox(&mut b.wet, t("Nasse Kanten", "Wet Edges"));
        ui.checkbox(&mut b.pressure_size, t("Stiftdruck steuert die Größe", "Pen pressure controls size"));
        ui.checkbox(&mut b.pressure_opacity, t("Stiftdruck steuert die Deckkraft", "Pen pressure controls opacity"));
        let b = b.clone();
        if ui.add_enabled(!self.docs.is_empty(), Button::new(t("Spitze aus Auswahl", "Tip from Selection"))).on_hover_text(t("Dunkles in der Auswahl oder im ganzen Bild wird zur Spitze", "Dark areas in the selection or image become the tip")).clicked() {
            self.define_tip();
        }
        if ui.button(t("Als eigenen Pinsel sichern", "Save as Custom Brush")).clicked() {
            let n = format!("{} {}", t("Eigener", "Custom"), self.set.brushes.len() + 1);
            self.set.brushes.push((n, b));
        }
    }

    fn channels_panel(&mut self, ui: &mut Ui) {
        let k = tk();
        let Some(d) = self.d() else { return };
        let cur = d.show;
        let target = d.target;
        let names: Vec<(String, Option<[u8; 3]>)> = d.doc.channels.iter().map(|c| (c.name.clone(), c.spot.map(|s| s.color))).collect();
        let mask = d.doc.active_layer().filter(|l| l.mask.is_some()).map(|l| (l.id, l.name.clone()));
        let mut rows = vec![(Show::Image, loc(d.doc.color.mode.title(de())).to_string(), k.text)];
        let plates: &[(&str, [u8; 3])] = match d.doc.color.mode {
            Mode::Cmyk => &[("Cyan", [0, 174, 224]), ("Magenta", [225, 40, 135]), (t("Gelb", "Yellow"), [245, 205, 30]), (t("Schwarz", "Black"), [70, 72, 78])],
            Mode::Lab => &[(t("Helligkeit", "Lightness"), [150, 150, 150]), ("a", [200, 70, 140]), ("b", [220, 190, 50])],
            Mode::Gray => &[(t("Grau", "Gray"), [140, 140, 140])],
            Mode::Duotone => &[(t("Tonwerte", "Tones"), [140, 140, 140])],
            Mode::Multichannel => &[],
            Mode::Rgb => &[(t("Rot", "Red"), [235, 80, 80]), (t("Grün", "Green"), [70, 190, 100]), (t("Blau", "Blue"), [80, 130, 250])],
        };
        rows.extend(plates.iter().enumerate().map(|(i, (n, c))| (Show::Color(i), (*n).to_string(), Color32::from_rgb(c[0], c[1], c[2]))));
        if let Some((id, n)) = mask {
            rows.push((Show::Mask(id), format!("{} {n}", t("Maske:", "Mask:")), k.muted));
        }
        for (i, n) in names.iter().enumerate() {
            rows.push((Show::Alpha(i), n.0.clone(), n.1.map_or(k.muted, rgb)));
        }
        let (mut show, mut load, mut del, mut edit, mut brush) = (None, None, None, None, None);
        for (s, n, c) in rows {
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 27.0 * k.density), Sense::click());
            let hot = matches!(s, Show::Alpha(i) if target == Target::Channel(i));
            let on = cur == s || hot && cur == Show::Image;
            resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on, &n));
            if on || resp.hovered() {
                ui.painter().rect_filled(r, k.rad(0.6), if on { k.soft } else { k.panel3 });
            }
            ui.painter().circle_filled(r.left_center() + vec2(12.0, 0.0), 5.0, c);
            ui.painter().text(r.left_center() + vec2(26.0, 0.0), Align2::LEFT_CENTER, n, FontId::proportional(12.5), k.text);
            if let Show::Alpha(i) = s {
                let spot = names[i].1.is_some();
                let mut tools = vec![(0, Icon::Trash, t("Kanal löschen", "Delete channel")), (1, Icon::Selection, t("Als Auswahl laden", "Load as selection"))];
                if spot {
                    tools.push((2, Icon::Settings, t("Druckfarbe ändern", "Edit ink")));
                    tools.push((3, Icon::Brush, t("Im Bild bemalen", "Paint within the image")));
                }
                for (j, ic, tip) in tools {
                    let br = Rect::from_center_size(r.right_center() - vec2(14.0 + j as f32 * 24.0, 0.0), Vec2::splat(22.0));
                    let b = ui.interact(br, resp.id.with(j), Sense::click()).on_hover_text(tip);
                    paint_icon_button(ui, br, &b, ic, j == 3 && hot && cur == Show::Image);
                    if b.clicked() {
                        match j {
                            0 => del = Some(i),
                            1 => load = Some(i),
                            2 => edit = Some(i),
                            _ => brush = Some(i),
                        }
                    }
                }
            }
            if resp.clicked() {
                show = Some(s);
            }
        }
        ui.add_space(4.0);
        if ui.button(crate::commands::Cmd::SaveSel.name()).clicked() {
            self.run(crate::commands::Cmd::SaveSel);
        }
        if ui.button(crate::commands::Cmd::NewSpot.name()).clicked() {
            self.run(crate::commands::Cmd::NewSpot);
        }
        if edit.is_some() {
            self.open_spot(edit);
        }
        if let (Some(i), Some(d)) = (brush, self.dm()) {
            (d.target, d.show) = if hot_in_image(d, i) { (Target::Pixels, Show::Image) } else { (Target::Channel(i), Show::Image) };
            d.touch_all();
        }
        if let Some(s) = show {
            self.show(s);
        }
        if let Some(i) = load {
            self.run(crate::commands::Cmd::LoadSel(i));
        }
        if let Some(i) = del {
            self.edit(t("Kanal löschen", "Delete Channel"), |d, _| {
                d.channels.remove(i);
                true
            });
        }
    }

    fn paths_panel(&mut self, ui: &mut Ui) {
        self.path_list(ui);
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| self.path_options(ui));
        ui.add_space(4.0);
        let sel = self.d().is_some_and(|d| d.doc.selection.is_some());
        if ui.add_enabled(sel, Button::new(t("Pfad aus Auswahl", "Path from Selection"))).clicked() {
            if let Some(d) = self.dm() {
                d.leave_path();
                if let Some(s) = &d.doc.selection {
                    d.path_work = trace(&selection::outline(s));
                    d.pen_open = false;
                }
            }
        }
    }

    /// 0 Auswahl, 1 Formebene, 2 Füllen, 3 Kontur mit Pinselgröße, 4 Löschen.
    pub fn path_action(&mut self, what: u8) {
        if what == 5 {
            self.run(Cmd::VecFromPath);
            return;
        }
        let Some(d) = self.dm() else { return };
        d.pen_open = false;
        if what == 4 {
            d.path_work.clear();
            d.pen_sel = None;
            return;
        }
        let subs = d.path_work.clone();
        let (w, h) = (d.doc.width, d.doc.height);
        let Some(path) = shape::combined(&subs) else { return };
        let fg = self.fg;
        match what {
            0 => {
                let m = selection::from_path(w, h, Some(path));
                self.select(t("Pfad als Auswahl", "Path to Selection"), m, Combine::Replace);
            }
            1 => {
                let s = ShapeSpec {
                    kind: ShapeKind::Path(subs),
                    w: w as f32,
                    h: h as f32,
                    matrix: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
                    fill: Some(FillSpec::Solid(fg)),
                    stroke: self.opt.shape_stroke,
                    stroke_width: self.opt.shape_stroke_width,
                    stroke_pos: StrokePos::Center,
                    dash: self.opt.shape_dash,
                };
                self.edit(t("Formebene aus Pfad", "Shape from Path"), |d, _| {
                    d.insert_above_active(Layer::shape(t("Form", "Shape"), s));
                    true
                });
                if self.d().is_some_and(|d| d.path_home == crate::forms::PathHome::Work) {
                    self.path_action(4);
                }
            }
            _ => {
                let size = self.opt.brush(Tool::Brush).size;
                let path = if what == 3 { shape::stroke_path(&path, size, 0.0) } else { Some(path) };
                let m = selection::from_path(w, h, path);
                self.edit_pixels(if what == 3 { t("Pfadkontur", "Stroke Path") } else { t("Pfad füllen", "Fill Path") }, |d: &mut Document, _| d.fill_mask(&m, fg, 1.0));
            }
        }
    }

    fn history_panel(&mut self, ui: &mut Ui) {
        let k = tk();
        let Some(d) = self.d() else { return };
        let (pos, src) = (d.hist.pos, d.brush_source);
        let names: Vec<String> = d.hist.entries.iter().map(|e| e.name.clone()).collect();
        let (mut go, mut mark) = (None, None);
        let snaps: Vec<String> = d.snaps.iter().map(|s| s.0.clone()).collect();
        let (mut use_snap, mut drop_snap) = (None, None);
        ui.spacing_mut().item_spacing.y = 1.0;
        if ui.button(crate::more::Extra::Snapshot.name()).on_hover_text(t("Merkt sich den jetzigen Stand, auch wenn das Protokoll ihn später vergisst.", "Keeps the current state even after the history forgets it.")).clicked() {
            self.run(Cmd::X(crate::more::Extra::Snapshot));
        }
        for (i, n) in snaps.iter().enumerate() {
            ui.horizontal(|ui| {
                if icon_button(ui, Icon::Trash, 22.0, false, t("Schnappschuss löschen", "Delete snapshot")).clicked() {
                    drop_snap = Some(i);
                }
                if ui.selectable_label(false, n).clicked() {
                    use_snap = Some(i);
                }
            });
        }
        if !snaps.is_empty() {
            ui.separator();
        }
        for (i, n) in names.iter().enumerate() {
            let (r, s) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0 * k.density), Sense::click());
            let on = i == pos;
            s.widget_info(|| WidgetInfo::selected(Role::Button, true, on, n));
            if on || s.hovered() {
                ui.painter().rect_filled(r, k.rad(0.6), if on { k.soft } else { k.panel3 });
            }
            let br = Rect::from_center_size(r.left_center() + vec2(11.0, 0.0), Vec2::splat(18.0));
            let b = ui.interact(br, s.id.with("src"), Sense::click()).on_hover_text(t("Quelle für den Protokollpinsel", "Source for the history brush"));
            if i == src || b.hovered() {
                icons::paint(ui.painter(), br.shrink(2.0), Icon::HistoryBrush, if i == src { k.accent2 } else { k.border2 });
            }
            ui.painter().with_clip_rect(r.intersect(ui.clip_rect())).text(r.left_center() + vec2(26.0, 0.0), Align2::LEFT_CENTER, n, FontId::proportional(12.0), if i > pos { k.muted.gamma_multiply(0.6) } else { k.text });
            if on && ui.data(|d| d.get_temp::<usize>(Id::unique("hist-pos"))) != Some(pos) {
                s.scroll_to_me(None);
            }
            if b.clicked() {
                mark = Some(i);
            } else if s.clicked() {
                go = Some(i);
            }
        }
        ui.data_mut(|d| d.insert_temp(Id::unique("hist-pos"), pos));
        if let Some(i) = go {
            self.finish_modes();
            if let Some(d) = self.dm() {
                d.goto(i);
            }
        }
        if use_snap.is_some() {
            self.finish_modes();
        }
        if let Some(d) = self.dm() {
            if let Some(i) = mark {
                d.brush_source = i;
            }
            if let Some(i) = use_snap {
                d.use_snapshot(i);
            }
            if let Some(i) = drop_snap {
                d.snaps.remove(i);
            }
        }
    }
}

/// Umriss einer Auswahl als Pfad.
pub fn selection_path(m: &pixelflop_core::buffer::Mask) -> Vec<shape::SubPath> {
    trace(&selection::outline(m))
}

/// Verbindet die Randsegmente einer Auswahl zu geschlossenen Pfaden.
fn trace(seg: &[[[i32; 2]; 2]]) -> Vec<shape::SubPath> {
    use std::collections::HashMap;
    let mut at: HashMap<[i32; 2], Vec<usize>> = HashMap::new();
    for (i, s) in seg.iter().enumerate() {
        at.entry(s[0]).or_default().push(i);
        at.entry(s[1]).or_default().push(i);
    }
    let mut used = vec![false; seg.len()];
    let mut out = vec![];
    for i in 0..seg.len() {
        if used[i] {
            continue;
        }
        used[i] = true;
        let (start, mut p) = (seg[i][0], seg[i][1]);
        let mut pts = vec![start, p];
        while p != start {
            let Some(j) = at.get(&p).and_then(|v| v.iter().copied().find(|j| !used[*j])) else { break };
            used[j] = true;
            p = if seg[j][0] == p { seg[j][1] } else { seg[j][0] };
            pts.push(p);
        }
        pts.pop();
        if pts.len() < 3 {
            continue;
        }
        // Treppenstufen über Kantenmitten glätten; lange gerade Kanten behalten ihre Ecken.
        let n = pts.len();
        let long = |a: [i32; 2], b: [i32; 2]| (a[0] - b[0]).abs() + (a[1] - b[1]).abs() > 8;
        let mut v: Vec<[f32; 2]> = vec![];
        for k in 0..n {
            let (a, b, c) = (pts[(k + n - 1) % n], pts[k], pts[(k + 1) % n]);
            if long(a, b) && long(b, c) {
                v.push([b[0] as f32, b[1] as f32]);
            }
            if !(long(b, c)) {
                v.push([(b[0] + c[0]) as f32 / 2.0, (b[1] + c[1]) as f32 / 2.0]);
            } else if !(long(a, b) && long(b, c)) {
                v.push([b[0] as f32, b[1] as f32]);
            }
        }
        let anchors = v.into_iter().map(shape::Anchor::corner).collect();
        out.push(shape::SubPath { anchors, closed: true, op: None });
    }
    out
}

/// Umrisse eines Textes als Formen, eine je Farbe.
pub fn text_to_shapes(s: &pixelflop_core::text::TextSpec, w: u32, h: u32) -> Vec<ShapeSpec> {
    let shape = |(c, p): (_, shape::Path)| ShapeSpec {
        kind: ShapeKind::Path(subpaths(&p)),
        w: w as f32,
        h: h as f32,
        matrix: s.matrix,
        fill: Some(FillSpec::Solid(c)),
        stroke: None,
        stroke_width: 1.0,
        stroke_pos: StrokePos::Center,
        dash: 0.0,
    };
    pixelflop_core::text::outlines(s).into_iter().map(shape).collect()
}

fn hot_in_image(d: &crate::doc::Doc, i: usize) -> bool {
    d.show == Show::Image && d.target == Target::Channel(i)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pixelflop_core::buffer::IRect;

    #[test]
    fn selection_outline_becomes_closed_path() {
        let m = selection::rect(100, 80, IRect::new(10, 20, 60, 50));
        let v = trace(&selection::outline(&m));
        assert_eq!(v.len(), 1);
        assert!(v[0].closed);
        assert_eq!(v[0].anchors.len(), 4);
        let back = selection::from_path(100, 80, shape::subpaths_to_path(&v));
        assert_eq!(back.bounds(), m.bounds());
    }
}
