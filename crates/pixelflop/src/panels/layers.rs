//! Ebenenpaneel mit Miniaturen, Sperren, Ziehen und Kontextmenü.

use crate::app::App;
use crate::commands::{Cmd, FillKind};
use crate::doc::{Show, Target};
use crate::forms::PathHome;
use crate::icons::{self, Icon};
use crate::lang::{de, loc, t};
use crate::more::Extra;
use crate::theme::tk;
use crate::widgets::*;
use eframe::egui::{self, *};
use pixelflop_core::adjust::Adjustment;
use pixelflop_core::blend::BlendMode;
use pixelflop_core::document::{Layer, LayerId, LayerKind};
use pixelflop_core::shape::SubPath;

const LABELS: [Option<[u8; 3]>; 7] = [None, Some([222, 76, 76]), Some([235, 146, 52]), Some([226, 196, 60]), Some([76, 175, 100]), Some([72, 128, 230]), Some([156, 96, 220])];

struct Row {
    id: LayerId,
    name: String,
    depth: usize,
    visible: bool,
    /// Eine übergeordnete Gruppe ist ausgeblendet.
    dim: bool,
    group: Option<bool>,
    clip: bool,
    mask: Option<bool>,
    vector: Option<(bool, Vec<SubPath>)>,
    linked: bool,
    locked: bool,
    fx: Option<bool>,
    label: u8,
    icon: Option<Icon>,
}
fn rows(v: &[Layer], depth: usize, dim: bool, out: &mut Vec<Row>) {
    for l in v.iter().rev() {
        let icon = match &l.kind {
            LayerKind::Raster => None,
            LayerKind::Group { .. } if l.board.is_some() => Some(Icon::Artboard),
            LayerKind::Group { .. } if l.frame => Some(Icon::Frame),
            LayerKind::Group { .. } => Some(Icon::Folder),
            LayerKind::Adjustment(_) => Some(Icon::Adjust),
            LayerKind::Fill(_) => Some(Icon::Bucket),
            LayerKind::Text(_) => Some(Icon::Text),
            LayerKind::Shape(_) => Some(Icon::Rect),
            LayerKind::Smart(_) => Some(Icon::Smart),
        };
        let group = if let LayerKind::Group { open, .. } = &l.kind { Some(*open) } else { None };
        out.push(Row {
            id: l.id,
            name: l.name.clone(),
            depth,
            visible: l.visible,
            dim,
            group,
            clip: l.clip,
            mask: l.mask.as_ref().map(|m| m.enabled),
            vector: l.vector.as_ref().map(|v| (v.enabled, v.path.clone())),
            linked: l.link > 0,
            locked: l.lock_pixels || l.lock_position || l.lock_alpha,
            fx: l.style.as_ref().filter(|s| s.any()).map(|s| s.visible),
            label: l.label,
            icon,
        });
        if let (Some(true), Some(c)) = (group, l.children()) {
            rows(c, depth + 1, dim || !l.visible, out);
        }
    }
}

pub fn blend_combo(ui: &mut Ui, id: &str, v: &mut BlendMode, group: bool, width: f32) -> bool {
    let name = |m: BlendMode| t(m.name_de(), m.name_en());
    let mut ch = false;
    ComboBox::from_id_salt(id).width(width).height(460.0).selected_text(name(*v)).show_ui(ui, |ui| {
        let mut last = 0;
        for m in BlendMode::ALL {
            if *m == BlendMode::PassThrough && !group {
                continue;
            }
            if m.menu_group() != last {
                ui.separator();
                last = m.menu_group();
            }
            ch |= ui.selectable_value(v, *m, name(*m)).changed();
        }
    });
    ch
}

#[derive(Clone, Copy, PartialEq)]
enum Drop {
    Above(LayerId),
    Below(LayerId),
    Into(LayerId),
}

/// Suche nach Art, Name und Farbmarkierung.
#[derive(Default, Clone)]
pub struct Find {
    pub kind: usize,
    pub text: String,
    pub label: Option<u8>,
}
fn kinds() -> [&'static str; 12] {
    [
        t("Alle Arten", "All Kinds"), t("Pixel", "Pixels"), t("Korrektur", "Adjustment"), t("Füllung", "Fill"), t("Text", "Text"), t("Form", "Shape"), t("Smartobjekt", "Smart Object"), t("Gruppe", "Group"), t("Rahmen", "Frame"),
        t("Mit Stil", "With Style"), t("Mit Maske", "With Mask"), t("Ausgeblendet", "Hidden"),
    ]
}
impl Find {
    pub fn fits(&self, l: &Layer) -> bool {
        let kind = match self.kind {
            0 => true,
            1 => l.is_raster(),
            2 => matches!(l.kind, LayerKind::Adjustment(_)),
            3 => matches!(l.kind, LayerKind::Fill(_)),
            4 => matches!(l.kind, LayerKind::Text(_)),
            5 => matches!(l.kind, LayerKind::Shape(_)),
            6 => matches!(l.kind, LayerKind::Smart(_)),
            7 => l.is_group() && !l.frame,
            8 => l.frame,
            9 => l.style.as_ref().is_some_and(|s| s.any()),
            10 => l.mask.is_some() || l.vector.is_some(),
            _ => !l.visible,
        };
        kind && self.label.is_none_or(|x| x == l.label) && l.name.to_lowercase().contains(&self.text.trim().to_lowercase())
    }
}
/// Alle Ebenen ohne Einrückung, auch aus zugeklappten Gruppen.
fn found(v: &[Layer], dim: bool, f: &Find, out: &mut Vec<Row>) {
    for l in v.iter().rev() {
        if f.fits(l) {
            rows(std::slice::from_ref(l), 0, dim, out);
            // Nur die Ebene selbst; ihre Kinder prüft die nächste Runde.
            let at = out.iter().rposition(|r| r.id == l.id).unwrap_or(0);
            out.truncate(at + 1);
        }
        if let Some(c) = l.children() {
            found(c, dim || !l.visible, f, out);
        }
    }
}

impl App {
    fn find_bar(&mut self, ui: &mut Ui) {
        let Some(mut f) = self.ui.find.clone() else { return };
        let mut open = true;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let w = (ui.available_width() - 152.0).max(60.0);
            ui.add(TextEdit::singleline(&mut f.text).hint_text(t("Name", "Name")).desired_width(w));
            let names: Vec<(usize, &str)> = kinds().into_iter().enumerate().collect();
            choice(ui, "find-kind", &mut f.kind, &names, 84.0);
            let c = LABELS[f.label.unwrap_or(0) as usize % LABELS.len()].map_or(tk().panel3, rgb);
            let s = swatch(ui, c, Vec2::splat(18.0), t("Nach Farbmarkierung", "By color label"));
            Popup::menu(&s).show(|ui| {
                if ui.button(t("Alle Farben", "All Colors")).clicked() {
                    f.label = None;
                }
                ui.horizontal(|ui| {
                    for (i, c) in LABELS.iter().enumerate() {
                        let n = format!("{} {i}", t("Farbmarkierung", "Color label"));
                        if swatch(ui, c.map_or(tk().panel3, rgb), Vec2::splat(17.0), &n).clicked() {
                            f.label = Some(i as u8);
                            ui.close();
                        }
                    }
                });
            });
            open = !icon_button(ui, Icon::Close, 20.0, false, t("Suche beenden", "Close search")).clicked();
        });
        self.ui.find = open.then_some(f);
    }

    pub fn layers_panel(&mut self, ui: &mut Ui) {
        let k = tk();
        let Some(l) = self.d().and_then(|d| d.doc.active_layer()) else {
            hint(ui, t("Keine Ebene ausgewählt.", "No layer selected."));
            return;
        };
        let (mut blend, mut op, mut fill, group) = (l.blend, l.opacity * 100.0, l.fill * 100.0, l.is_group());
        let (la, lp, lm) = (l.lock_alpha, l.lock_pixels, l.lock_position);
        let simple = self.set.simple;
        let mut go: Option<Cmd> = None;
        ui.spacing_mut().interact_size.y = 21.0;
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 130.0).max(80.0);
            if simple {
                ui.set_min_width(0.0);
            } else if blend_combo(ui, "layer-blend", &mut blend, group, w) {
                self.tweak(t("Mischmodus", "Blend Mode"), |d| {
                    for i in d.selected.clone() {
                        if let Some(l) = d.layer_mut(i).filter(|l| blend != BlendMode::PassThrough || l.is_group()) {
                            l.blend = blend;
                        }
                    }
                });
            }
            ui.label(RichText::new(t("Deckkr.", "Opacity")).size(11.0).color(k.muted));
            if ui.add(DragValue::new(&mut op).range(0.0..=100.0).suffix(" %").max_decimals(0).speed(0.5)).on_hover_text(t("Deckkraft", "Opacity")).changed() {
                self.tweak(t("Deckkraft", "Opacity"), |d| {
                    for i in d.selected.clone() {
                        if let Some(l) = d.layer_mut(i) {
                            l.opacity = op / 100.0;
                        }
                    }
                });
            }
        });
        if !simple {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.label(RichText::new(t("Sperren", "Lock")).size(11.0).color(k.muted));
            for (i, (ic, on, n)) in [
                (Icon::LockAlpha, la, t("Transparente Pixel sperren", "Lock transparent pixels")),
                (Icon::Brush, lp, t("Bildpixel sperren", "Lock image pixels")),
                (Icon::Move, lm, t("Position sperren", "Lock position")),
                (Icon::Lock, lp && lm, t("Alles sperren", "Lock all")),
            ]
            .into_iter()
            .enumerate()
            {
                if icon_button(ui, ic, 22.0, on, n).clicked() {
                    self.tweak(t("Ebene sperren", "Lock Layer"), |d| {
                        for id in d.selected.clone() {
                            let Some(l) = d.layer_mut(id) else { continue };
                            match i {
                                0 => l.lock_alpha = !on,
                                1 => l.lock_pixels = !on,
                                2 => l.lock_position = !on,
                                _ => (l.lock_pixels, l.lock_position, l.lock_alpha) = (!on, !on, false),
                            }
                        }
                    });
                }
            }
            if icon_button(ui, Icon::Search, 22.0, self.ui.find.is_some(), t("Ebenen suchen und filtern", "Search and filter layers")).clicked() {
                self.ui.find = if self.ui.find.is_some() { None } else { Some(Find::default()) };
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(DragValue::new(&mut fill).range(0.0..=100.0).suffix(" %").max_decimals(0).speed(0.5)).on_hover_text(t("Wirkt nur auf den Inhalt, nicht auf den Ebenenstil", "Affects the contents only, not the layer style")).changed() {
                    self.tweak(t("Fläche", "Fill"), |d| {
                        if let Some(l) = d.active_mut() {
                            l.fill = fill / 100.0;
                        }
                    });
                }
                ui.label(RichText::new(t("Fläche", "Fill")).size(11.0).color(k.muted));
            });
        });
        }
        if !simple {
            self.find_bar(ui);
        }
        ui.add_space(3.0);

        let foot = 32.0;
        let h = (ui.available_height() - foot - 4.0).max(40.0);
        ui.allocate_ui(vec2(ui.available_width(), h), |ui| {
            ScrollArea::vertical().id_salt("layers").auto_shrink(false).show(ui, |ui| self.layer_rows(ui, &mut go));
        });
        // Fußleiste
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), foot), Sense::hover());
        if k.lines {
            ui.painter().hline(r.expand2(vec2(10.0, 0.0)).x_range(), r.min.y, Stroke::new(1.0, k.border));
        }
        let mut ui = ui.new_child(UiBuilder::new().max_rect(r).layout(Layout::right_to_left(Align::Center)));
        let ui = &mut ui;
        ui.spacing_mut().item_spacing.x = 3.0;
        for (i, c) in [(Icon::Trash, Cmd::DelLayer), (Icon::New, Cmd::NewLayer), (Icon::Folder, Cmd::GroupSel)] {
            if (!simple || c != Cmd::GroupSel) && icon_button(ui, i, 27.0, false, &c.name()).clicked() {
                go = Some(c);
            }
        }
        if simple {
            if let Some(c) = go {
                self.run(c);
            }
            return;
        }
        let add = icon_button(ui, Icon::Adjust, 27.0, false, t("Neue Füll- oder Einstellungsebene", "New fill or adjustment layer"));
        Popup::menu(&add).show(|ui| {
            for f in [FillKind::Solid, FillKind::Gradient, FillKind::Pattern] {
                if ui.add(Button::new(Cmd::FillLayer(f).name()).wrap_mode(TextWrapMode::Extend)).clicked() {
                    go = Some(Cmd::FillLayer(f));
                }
            }
            ui.separator();
            for (i, a) in Adjustment::catalog().iter().enumerate() {
                if ui.add(Button::new(loc(a.name(de()))).wrap_mode(TextWrapMode::Extend)).clicked() {
                    go = Some(Cmd::AdjLayer(i));
                }
            }
        });
        for (i, c) in [(Icon::Mask, Cmd::MaskReveal), (Icon::Fx, Cmd::Styles), (Icon::Link, Cmd::LinkLayers)] {
            if icon_button(ui, i, 27.0, false, &c.name()).clicked() {
                go = Some(c);
            }
        }
        if let Some(c) = go {
            self.run(c);
        }
    }

    fn layer_rows(&mut self, ui: &mut Ui, go: &mut Option<Cmd>) {
        let k = tk();
        let ctx = ui.ctx().clone();
        ui.spacing_mut().item_spacing.y = 1.0;
        let Some(d) = self.docs.get_mut(self.cur) else { return };
        let mut list = vec![];
        let find = self.ui.find.clone().filter(|_| !self.set.simple);
        match &find {
            Some(f) => found(&d.doc.layers, false, f, &mut list),
            None => rows(&d.doc.layers, 0, false, &mut list),
        }
        if list.is_empty() {
            hint(ui, t("Keine passenden Ebenen.", "No matching layers."));
        }
        let (active, selected, target, show) = (d.doc.active, d.doc.selected.clone(), d.target, d.show);
        let drag_id = Id::unique("layer-drag");
        let dragging: Option<LayerId> = ctx.data(|m| m.get_temp(drag_id));
        let pointer = ctx.input(|i| i.pointer.latest_pos());
        let mut drop: Option<(Drop, Rect)> = None;
        let mut action: Option<Box<dyn FnOnce(&mut App)>> = None;
        let h = 42.0 * k.density;
        for row in &list {
            let id = row.id;
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click_and_drag());
            let on = selected.contains(&id);
            resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on, &row.name));
            if !ui.is_rect_visible(r) {
                continue;
            }
            let p = ui.painter().clone();
            let bg = if on { k.soft } else if resp.hovered() { k.panel3.gamma_multiply(0.6) } else { Color32::TRANSPARENT };
            p.rect_filled(r, k.rad(0.6), bg);
            if id == active {
                p.rect_stroke(r, k.rad(0.6), Stroke::new(1.0, k.accent.gamma_multiply(0.7)), StrokeKind::Inside);
            }
            if let Some(c) = LABELS[row.label as usize % LABELS.len()] {
                p.rect_filled(Rect::from_min_size(r.min + vec2(0.0, 6.0), vec2(3.0, h - 12.0)), 1.5, rgb(c));
            }
            let mods = ui.input(|i| i.modifiers);
            let mut x = r.min.x + 5.0;
            let cy = r.center().y;
            let mut spot = |ui: &Ui, w: f32, key: &str| {
                let rr = Rect::from_center_size(pos2(x + w / 2.0, cy), vec2(w, h.min(26.0)));
                x += w;
                (rr, ui.interact(rr, resp.id.with(key), Sense::click()))
            };
            let (er, eye) = spot(ui, 22.0, "eye");
            let label = format!("{} {}", t("Sichtbarkeit:", "Visibility:"), row.name);
            eye.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, row.visible, &label));
            icons::paint(&p, Rect::from_center_size(er.center(), Vec2::splat(15.0)), if row.visible { Icon::Eye } else { Icon::EyeOff }, if row.visible && !row.dim { k.text } else { k.muted.gamma_multiply(0.6) });
            if eye.clicked() {
                let solo = mods.alt;
                action = Some(Box::new(move |a: &mut App| {
                    a.tweak(t("Sichtbarkeit", "Visibility"), |d| {
                        if solo {
                            // Alt blendet alle anderen Ebenen derselben Stufe aus und wieder ein.
                            if let Some(p) = d.path_of(id) {
                                let (i, up) = (p[p.len() - 1], &p[..p.len() - 1]);
                                if let Some(v) = d.siblings_mut(up) {
                                    let any = v.iter().enumerate().any(|(j, l)| j != i && l.visible);
                                    v.iter_mut().enumerate().for_each(|(j, l)| l.visible = j == i || !any);
                                }
                            }
                        } else if let Some(l) = d.layer_mut(id) {
                            l.visible = !l.visible;
                        }
                    });
                }));
            }
            let _ = spot(ui, row.depth as f32 * 12.0 + 1.0, "indent");
            if let Some(open) = row.group {
                let (tr, tw) = spot(ui, 16.0, "twist");
                icons::paint(&p, Rect::from_center_size(tr.center(), Vec2::splat(12.0)), if open { Icon::Down } else { Icon::Right }, k.muted);
                if tw.clicked() {
                    action = Some(Box::new(move |a: &mut App| {
                        // Auf- und Zuklappen ist kein Bearbeitungsschritt.
                        if let Some(d) = a.dm() {
                            let n = d.hist.pos;
                            for doc in [&mut d.doc, &mut d.hist.entries[n].doc] {
                                if let Some(LayerKind::Group { open, .. }) = doc.layer_mut(id).map(|l| &mut l.kind) {
                                    *open = !*open;
                                }
                            }
                        }
                    }));
                }
            }
            if row.clip {
                let (cr, _) = spot(ui, 14.0, "clip");
                icons::paint(&p, Rect::from_center_size(cr.center(), Vec2::splat(12.0)), Icon::Clip, k.muted);
            }
            // Miniatur
            let ts = h - 10.0;
            let (tr, th) = spot(ui, ts, "thumb");
            let tr = Rect::from_center_size(tr.center(), Vec2::splat(ts));
            let simple = matches!(row.icon, Some(Icon::Folder | Icon::Artboard | Icon::Frame | Icon::Adjust | Icon::Bucket));
            if let (true, Some(i)) = (simple, row.icon) {
                if !matches!(i, Icon::Folder | Icon::Artboard | Icon::Frame) {
                    p.rect_filled(tr, 3.0, k.panel3);
                }
                icons::paint(&p, tr.shrink(ts * 0.22), i, k.muted);
            } else {
                let Some(d) = self.docs.get_mut(self.cur) else { return };
                let (dw, dh) = (d.doc.width as f32, d.doc.height as f32);
                let ir = Rect::from_center_size(tr.center(), vec2(dw, dh) * (ts / dw.max(dh)));
                checker(&p, ir, 4.0);
                if let Some(tex) = d.thumb(&ctx, id, false) {
                    p.image(tex, ir, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                }
                let hot = id == active && target == Target::Pixels;
                p.rect_stroke(ir, 1.0, Stroke::new(if hot { 1.5 } else { 1.0 }, if hot { k.accent } else { k.border2 }), StrokeKind::Outside);
                if let Some(i) = row.icon {
                    let b = Rect::from_min_size(tr.max - Vec2::splat(12.0), Vec2::splat(13.0));
                    p.rect_filled(b, 3.0, k.panel2);
                    icons::paint(&p, b.shrink(1.5), i, k.text);
                }
            }
            if th.clicked() {
                let c = mods.command;
                action = Some(Box::new(move |a: &mut App| {
                    if let Some(d) = a.dm() {
                        d.select_layer(id);
                        if d.doc.active_layer().is_some_and(|l| l.is_raster()) {
                            d.target = Target::Pixels;
                        }
                    }
                    if c {
                        a.run(Cmd::SelFromLayer);
                    }
                }));
            }
            if th.double_clicked() {
                action = Some(Box::new(move |a: &mut App| a.open_layer(id)));
            }
            // Maske
            if let Some(enabled) = row.mask {
                let _ = spot(ui, 4.0, "gap");
                let (mr, ms) = spot(ui, ts, "mask");
                let label = format!("{} {}", t("Maske:", "Mask:"), row.name);
                ms.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
                let Some(d) = self.docs.get_mut(self.cur) else { return };
                let (dw, dh) = (d.doc.width as f32, d.doc.height as f32);
                let ir = Rect::from_center_size(mr.center(), vec2(dw, dh) * (ts / dw.max(dh)));
                if let Some(tex) = d.thumb(&ctx, id, true) {
                    p.image(tex, ir, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                }
                let hot = id == active && target == Target::Mask;
                p.rect_stroke(ir, 1.0, Stroke::new(if hot { 1.5 } else { 1.0 }, if hot { k.accent } else { k.border2 }), StrokeKind::Outside);
                if !enabled {
                    p.line_segment([ir.left_top(), ir.right_bottom()], Stroke::new(2.0, k.danger));
                    p.line_segment([ir.right_top(), ir.left_bottom()], Stroke::new(2.0, k.danger));
                }
                if show == Show::Mask(id) {
                    p.rect_stroke(ir.expand(2.0), 1.0, Stroke::new(1.0, k.danger), StrokeKind::Outside);
                }
                if ms.clicked() {
                    action = Some(Box::new(move |a: &mut App| {
                        if let Some(d) = a.dm() {
                            d.doc.select_layer(id);
                            d.target = Target::Mask;
                        }
                        if mods.command {
                            a.run(Cmd::SelFromMask);
                        } else if mods.alt {
                            a.show(Show::Mask(id));
                        } else if mods.shift {
                            a.run(Cmd::MaskToggle);
                        }
                    }));
                }
                ms.on_hover_text(t("Klick: bemalen · Alt: anzeigen · Umschalt: aus/ein · Strg/Cmd: als Auswahl", "Click: paint · Alt: view · Shift: toggle · Ctrl/Cmd: load as selection"));
            }
            // Vektormaske
            if let Some((enabled, path)) = &row.vector {
                let _ = spot(ui, 4.0, "vgap");
                let (mr, ms) = spot(ui, ts, "vector");
                let label = format!("{} {}", t("Vektormaske:", "Vector mask:"), row.name);
                ms.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
                let Some(d) = self.d() else { return };
                let (dw, dh) = (d.doc.width as f32, d.doc.height as f32);
                let f = ts / dw.max(dh);
                let ir = Rect::from_center_size(mr.center(), vec2(dw, dh) * f);
                p.rect_filled(ir, 0.0, Color32::from_gray(140));
                let hot = d.path_home == PathHome::Mask(id);
                let cp = p.with_clip_rect(ir.intersect(ui.clip_rect()));
                for s in path {
                    let v: Vec<Pos2> = crate::canvas::flat(s).iter().map(|q| ir.min + vec2(q[0], q[1]) * f).collect();
                    cp.add(Shape::line(v, Stroke::new(1.2, Color32::WHITE)));
                }
                p.rect_stroke(ir, 1.0, Stroke::new(if hot { 1.5 } else { 1.0 }, if hot { k.accent } else { k.border2 }), StrokeKind::Outside);
                if !enabled {
                    p.line_segment([ir.left_top(), ir.right_bottom()], Stroke::new(2.0, k.danger));
                    p.line_segment([ir.right_top(), ir.left_bottom()], Stroke::new(2.0, k.danger));
                }
                if ms.clicked() {
                    action = Some(Box::new(move |a: &mut App| {
                        if let Some(d) = a.dm() {
                            d.select_layer(id);
                        }
                        if mods.shift { a.run(Cmd::VecToggle) } else { a.edit_path_of(PathHome::Mask(id)) }
                    }));
                }
                ms.on_hover_text(t("Klick: Pfad bearbeiten · Umschalt: aus/ein", "Click: edit the path · Shift: toggle"));
            }
            // Name
            let mut right = r.max.x - 6.0;
            for (on, i, c) in [(row.linked, Icon::Link, k.muted), (row.fx.is_some(), Icon::Fx, if row.fx == Some(true) { k.accent2 } else { k.muted }), (row.locked, Icon::Lock, k.muted)] {
                if on {
                    icons::paint(&p, Rect::from_center_size(pos2(right - 7.0, cy), Vec2::splat(13.0)), i, c);
                    right -= 17.0;
                }
            }
            let nr = Rect::from_min_max(pos2(x + 7.0, r.min.y), pos2(right, r.max.y));
            let mut renaming = false;
            if let Some((rid, s, first)) = &mut self.ui.rename {
                if *rid == id {
                    renaming = true;
                    let e = ui.put(nr.shrink2(vec2(0.0, 9.0)), TextEdit::singleline(s));
                    if std::mem::take(first) {
                        e.request_focus();
                    }
                    if e.lost_focus() {
                        let cancel = ui.input(|i| i.key_pressed(Key::Escape));
                        let n = s.trim().to_string();
                        action = Some(Box::new(move |a: &mut App| {
                            a.ui.rename = None;
                            if !cancel && !n.is_empty() && a.d().and_then(|d| d.doc.layer(id)).is_some_and(|l| l.name != n) {
                                a.edit(t("Ebene umbenennen", "Rename Layer"), |d, _| {
                                    if let Some(l) = d.layer_mut(id) {
                                        l.name = n;
                                    }
                                    true
                                });
                            }
                        }));
                    }
                }
            }
            if !renaming {
                let g = p.layout_no_wrap(row.name.clone(), FontId::proportional(12.5), if row.visible && !row.dim { k.text } else { k.muted });
                p.with_clip_rect(nr.intersect(ui.clip_rect())).galley(pos2(nr.min.x, cy - g.size().y / 2.0), g, k.text);
            }
            if resp.double_clicked() {
                let on_name = resp.interact_pointer_pos().is_some_and(|q| q.x > nr.min.x);
                let name = row.name.clone();
                action = Some(Box::new(move |a: &mut App| if on_name { a.ui.rename = Some((id, name, true)) } else { a.open_layer(id) }));
            } else if resp.clicked() || resp.secondary_clicked() && !on {
                let order: Vec<LayerId> = list.iter().map(|r| r.id).collect();
                let plain = resp.secondary_clicked();
                action = Some(Box::new(move |a: &mut App| {
                    a.finish_modes();
                    let Some(d) = a.dm() else { return };
                    if mods.command && !plain {
                        if let (Some(i), true) = (d.doc.selected.iter().position(|s| *s == id), d.doc.selected.len() > 1) {
                            d.doc.selected.remove(i);
                            d.doc.active = d.doc.selected[0];
                        } else if !d.doc.selected.contains(&id) {
                            d.doc.selected.push(id);
                            d.doc.active = id;
                        }
                    } else if mods.shift && !plain {
                        let at = |l: LayerId| order.iter().position(|o| *o == l).unwrap_or(0);
                        let (x, y) = (at(d.doc.active).min(at(id)), at(d.doc.active).max(at(id)));
                        d.doc.selected = order[x..=y].to_vec();
                    } else {
                        d.select_layer(id);
                    }
                }));
            }
            // In der gefilterten Liste sagt die Reihenfolge nichts über den Platz.
            if resp.drag_started() && find.is_none() {
                ctx.data_mut(|m| m.insert_temp(drag_id, id));
            }
            if let (Some(dg), Some(q)) = (dragging, pointer) {
                if r.expand2(vec2(0.0, 0.5)).contains(q) && dg != id {
                    let f = (q.y - r.min.y) / r.height();
                    let line = |y: f32| Rect::from_min_max(pos2(r.min.x, y - 1.0), pos2(r.max.x, y + 1.0));
                    drop = Some(if row.group.is_some() && f > 0.25 && (f < 0.75 || row.group == Some(true)) {
                        (Drop::Into(id), r)
                    } else if f < 0.5 {
                        (Drop::Above(id), line(r.min.y))
                    } else {
                        (Drop::Below(id), line(r.max.y))
                    });
                }
            }
            let merge = self.label(Cmd::Merge);
            let merge_many = self.d().is_some_and(|d| d.doc.selected.len() > 1);
            let simple = self.set.simple;
            resp.context_menu(|ui| {
                let mut item = |ui: &mut Ui, c: Cmd| {
                    let k = c.shortcut_text();
                    let n = if c == Cmd::Merge { merge.clone() } else { c.name() };
                    if ui.add(Button::new(n).shortcut_text(k).wrap_mode(TextWrapMode::Extend)).clicked() {
                        *go = Some(c);
                    }
                };
                if simple {
                    for c in [Cmd::DupLayer, Cmd::DelLayer, Cmd::RenameLayer, Cmd::Merge] {
                        item(ui, c);
                    }
                    return;
                }
                for c in [Cmd::Styles, Cmd::DupLayer, Cmd::DelLayer, Cmd::RenameLayer] {
                    item(ui, c);
                }
                ui.separator();
                for c in [Cmd::ToSmart, Cmd::Rasterize, Cmd::Clip, Cmd::LinkLayers, Cmd::Warp] {
                    item(ui, c);
                }
                let special: &[Extra] = match row.icon {
                    Some(Icon::Smart) => &[Extra::SmartEdit, Extra::SmartReplace, Extra::SmartExport],
                    Some(Icon::Frame) => &[Extra::FramePlace, Extra::FrameCover, Extra::FrameContain],
                    _ => &[],
                };
                if !special.is_empty() {
                    ui.separator();
                }
                for x in special {
                    item(ui, Cmd::X(*x));
                }
                if row.vector.is_some() {
                    ui.separator();
                    for c in [Cmd::VecToggle, Cmd::VecRaster, Cmd::VecDelete] {
                        item(ui, c);
                    }
                }
                if matches!(row.icon, Some(Icon::Rect)) {
                    ui.separator();
                    if ui.button(t("Pfad bearbeiten", "Edit Path")).clicked() {
                        action = Some(Box::new(move |a: &mut App| {
                            if let Some(d) = a.dm() {
                                d.select_layer(id);
                            }
                            a.edit_path_of(PathHome::Shape(id));
                        }));
                    }
                    if merge_many {
                        for (o, _, _) in crate::forms::bool_ops() {
                            item(ui, Cmd::Combine(o));
                        }
                    }
                }
                if matches!(row.icon, Some(Icon::Text)) && ui.button(t("In Form umwandeln", "Convert to Shape")).clicked() {
                    action = Some(Box::new(|a: &mut App| a.convert_text()));
                }
                ui.separator();
                for c in [Cmd::CopyStyle, Cmd::PasteStyle, Cmd::ClearStyle] {
                    item(ui, c);
                }
                ui.separator();
                for c in [Cmd::Merge, Cmd::MergeVisible, Cmd::Flatten] {
                    item(ui, c);
                }
                ui.separator();
                ui.horizontal(|ui| {
                    for (i, c) in LABELS.iter().enumerate() {
                        let n = format!("{} {i}", t("Farbmarkierung", "Color label"));
                        if swatch(ui, c.map_or(k.panel3, rgb), Vec2::splat(17.0), &n).clicked() {
                            action = Some(Box::new(move |a: &mut App| {
                                a.edit(t("Farbmarkierung", "Color Label"), |d, _| {
                                    for s in d.selected.clone() {
                                        if let Some(l) = d.layer_mut(s) {
                                            l.label = i as u8;
                                        }
                                    }
                                    true
                                });
                            }));
                            ui.close();
                        }
                    }
                });
            });
        }
        // Klick in die Leere hebt nichts auf, nimmt aber dem Umbenennen den Fokus.
        if let Some(dg) = dragging {
            if let Some((_, r)) = drop {
                if r.height() > 4.0 {
                    ui.painter().rect_stroke(r, k.rad(0.6), Stroke::new(2.0, k.accent), StrokeKind::Inside);
                } else {
                    ui.painter().rect_filled(r, 1.0, k.accent);
                }
            }
            ctx.set_cursor_icon(CursorIcon::Grabbing);
            if !ctx.input(|i| i.pointer.any_down()) {
                ctx.data_mut(|m| m.remove_temp::<LayerId>(drag_id));
                if let Some((to, _)) = drop {
                    self.edit(t("Ebene verschieben", "Move Layer"), |d, _| {
                        // Sind mehrere markiert, wandern alle in ihrer Reihenfolge mit.
                        let mut ids = if d.selected.contains(&dg) { d.selected_roots() } else { vec![dg] };
                        ids.retain(|i| !matches!(to, Drop::Above(x) | Drop::Below(x) | Drop::Into(x) if x == *i));
                        if matches!(to, Drop::Above(_)) {
                            ids.reverse();
                        }
                        let mut any = false;
                        for i in ids {
                            any |= match to {
                                Drop::Above(x) => d.move_layer_to(i, x, true, false),
                                Drop::Below(x) => d.move_layer_to(i, x, false, false),
                                Drop::Into(x) => d.move_layer_to(i, x, false, true),
                            };
                        }
                        any
                    });
                    return;
                }
            }
        }
        if let Some(f) = action {
            f(self);
        }
    }

    /// Doppelklick auf eine Ebene öffnet das Naheliegende.
    fn open_layer(&mut self, id: LayerId) {
        let Some(d) = self.dm() else { return };
        d.select_layer(id);
        match d.doc.layer(id).map(|l| &l.kind) {
            Some(LayerKind::Text(_)) => {
                self.set_tool(crate::tools::Tool::Text);
                self.text = Some(id);
                self.text_focus = true;
            }
            Some(LayerKind::Adjustment(_) | LayerKind::Fill(_) | LayerKind::Shape(_)) => self.show_pane(crate::dock::Pane::Properties),
            Some(LayerKind::Smart(_)) => self.smart_edit(id),
            _ if d.doc.layer(id).is_some_and(|l| l.frame) => self.show_pane(crate::dock::Pane::Properties),
            _ => self.run(Cmd::Styles),
        }
    }
    pub fn convert_text(&mut self) {
        self.edit(t("In Form umwandeln", "Convert to Shape"), |d, _| {
            let (w, h) = (d.width, d.height);
            let Some(l) = d.active_mut() else { return false };
            let LayerKind::Text(s) = &l.kind else { return false };
            let mut v = super::text_to_shapes(s, w, h);
            match v.len() {
                0 => return false,
                1 => l.kind = LayerKind::Shape(v.remove(0)),
                _ => {
                    // Mehrere Farben werden zu einer Gruppe aus je einer Form.
                    let children = v.into_iter().map(|s| Layer::shape(l.name.clone(), s)).collect();
                    l.kind = LayerKind::Group { open: true, children };
                }
            }
            l.rerender();
            true
        });
    }
}
#[allow(unused_imports)]
use egui::Align as _;
