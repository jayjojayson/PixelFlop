//! Rechtsklick-Menü im Bild. Es passt sich dem Werkzeug an: Befehle für die Auswahl oder die Ebene,
//! dazu die Einstellungen aus der Optionsleiste mit Schiebereglern.

use crate::app::App;
use crate::canvas::{Act, P};
use crate::commands::{Cmd, FillKind, Modify};
use crate::icons::{self, BLUE, GREEN, Icon, ORANGE, VIOLET};
use crate::lang::t;
use crate::more::Extra;
use crate::mouse::{self, Tap};
use crate::theme::{semibold, tk};
use crate::tools::Tool;
use crate::widgets::{dot, hint, stacked};
use eframe::egui::*;
use pixelflop_core::document::{Document, Layer, LayerId, LayerKind};

/// Offenes Menü: Ort auf dem Schirm und im Bild.
#[derive(Clone, Copy)]
pub struct Quick {
    at: Pos2,
    p: P,
    /// Zählt Öffnungen, damit jedes Menü seine Größe neu bestimmt.
    n: u64,
}

const WIDE: f32 = 250.0;

fn row(ui: &mut Ui, icon: Option<(Icon, Color32)>, name: &str, key: &str, on: bool, able: bool) -> bool {
    let k = tk();
    let wide = |s: &str, n: f32| ui.painter().layout_no_wrap(s.into(), FontId::proportional(n), k.text).size().x;
    let need = 40.0 + wide(name, 12.5) + if key.is_empty() { 0.0 } else { wide(key, 11.5) + 18.0 };
    let w = ui.available_width().max(need);
    let (r, x) = ui.allocate_exact_size(vec2(w, 23.0), if able { Sense::click() } else { Sense::hover() });
    x.widget_info(|| WidgetInfo::selected(Role::Button, able, on, name));
    if able && (x.hovered() || x.has_focus()) {
        ui.painter().rect_filled(r, k.rad(0.6), k.soft);
    }
    let fade = if able { 1.0 } else { 0.35 };
    let at = Rect::from_center_size(r.left_center() + vec2(15.0, 0.0), Vec2::splat(16.0));
    if on {
        icons::paint(ui.painter(), at, Icon::Check, k.accent2);
    } else if let Some((i, c)) = icon {
        icons::paint_color(ui.painter(), at, i, c, fade);
    }
    let text = if able { k.text } else { k.muted.gamma_multiply(0.7) };
    ui.painter().text(r.left_center() + vec2(30.0, 0.0), Align2::LEFT_CENTER, name, FontId::proportional(12.5), text);
    ui.painter().text(r.right_center() - vec2(8.0, 0.0), Align2::RIGHT_CENTER, key, FontId::proportional(11.5), k.muted.gamma_multiply(fade));
    x.clicked()
}

fn look(c: Cmd) -> Option<(Icon, Color32)> {
    use Cmd::*;
    Some(match c {
        ViaCopy | Copy | DupLayer => (Icon::Duplicate, BLUE),
        ViaCut | Cut => (Icon::Scissors, ORANGE),
        CopyMerged => (Icon::Pages, BLUE),
        Paste => (Icon::Paste, BLUE),
        Clear | DelLayer => (Icon::Trash, BLUE),
        Deselect => (Icon::Close, ORANGE),
        Inverse => (Icon::Exclude, BLUE),
        SelAll | SelFromLayer => (Icon::MarqueeRect, BLUE),
        Reselect => (Icon::Redo, BLUE),
        Refine => (Icon::SelectBrush, VIOLET),
        ColorRange => (Icon::Eyedropper, BLUE),
        SaveSel => (Icon::Save, BLUE),
        Transform => (Icon::Transform, BLUE),
        CropSel => (Icon::Crop, ORANGE),
        Fill | FillFg | FillBg => (Icon::Bucket, BLUE),
        ContentFill => (Icon::Magic, VIOLET),
        StrokeSel => (Icon::Rect, BLUE),
        Styles => (Icon::Fx, VIOLET),
        RenameLayer => (Icon::Text, BLUE),
        Merge => (Icon::Pages, GREEN),
        ToSmart => (Icon::Smart, VIOLET),
        NewLayer => (Icon::New, BLUE),
        Fit => (Icon::CadFit, BLUE),
        ZoomIn => (Icon::Plus, BLUE),
        ZoomOut => (Icon::Minus, BLUE),
        X(Extra::TransformSel) => (Icon::Selection, BLUE),
        X(Extra::Subject) => (Icon::ObjectSelect, VIOLET),
        X(Extra::PickScreen) => (Icon::Eyedropper, BLUE),
        _ => return None,
    })
}

/// Zeile für einen Befehl. Im Bearbeiten-Menü ausgeblendete Befehle fehlen auch hier.
fn cmd(ui: &mut Ui, c: Cmd, name: &str, able: bool, go: &mut Option<Cmd>) {
    if !crate::custom::hidden(c) && row(ui, look(c), name, &c.shortcut_text(), false, able) {
        *go = Some(c);
        ui.close();
    }
}
fn cmds(ui: &mut Ui, l: &[Cmd], go: &mut Option<Cmd>) {
    for c in l {
        cmd(ui, *c, &c.name(), true, go);
    }
}
fn line(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 7.0), Sense::hover());
    ui.painter().hline(r.x_range().shrink(6.0), r.center().y, Stroke::new(1.0, tk().border));
}
fn sub(ui: &mut Ui, name: &str, f: impl FnOnce(&mut Ui)) {
    ui.with_layout(Layout::top_down_justified(Align::Min), |ui| {
        ui.spacing_mut().button_padding = vec2(30.0, 3.0);
        ui.menu_button(RichText::new(name).size(12.5), |ui| {
            crate::system::tall(ui, |ui| {
                ui.set_min_width(200.0);
                f(ui);
            });
        });
    });
}

/// Sichtbare Ebenen mit Inhalt an dieser Stelle, die oberste zuerst.
pub fn layers_at(doc: &Document, p: P) -> Vec<LayerId> {
    fn go(v: &[Layer], x: i32, y: i32, out: &mut Vec<LayerId>) {
        for l in v.iter().rev().filter(|l| l.visible) {
            if let Some(c) = l.children() {
                go(c, x, y, out);
            } else if l.has_pixels() && l.pixels.get(x - l.x, y - l.y)[3] > 12 && l.mask.as_ref().is_none_or(|m| !m.enabled || m.at(x, y) > 12) {
                out.push(l.id);
            }
        }
    }
    let mut v = vec![];
    go(&doc.layers, p[0].floor() as i32, p[1].floor() as i32, &mut v);
    v
}

impl App {
    /// Öffnet und zeigt das Menü über der Leinwand.
    pub fn quick_menu(&mut self, ui: &Ui, resp: &Response, doc: &dyn Fn(Pos2) -> P) {
        let ctx = ui.ctx().clone();
        let at = resp.interact_pointer_pos().or_else(|| ctx.pointer_latest_pos());
        if let (true, Some(at)) = (resp.secondary_clicked() && self.dialog.is_none() && matches!(self.act, Act::None) && mouse::now().taps[0] == Tap::None, at) {
            self.ui.quick = Some(Quick { at, p: doc(at), n: self.ui.quick_n });
            self.ui.quick_n += 1;
        }
        let Some(q) = self.ui.quick else { return };
        // Drücken außerhalb schließt; Farbwähler und Untermenüs liegen in der gleichen Schicht und zählen zum Menü.
        let out = ctx.input(|i| i.pointer.any_pressed().then(|| i.pointer.interact_pos()).flatten()).is_some_and(|p| ctx.layer_id_at(p).is_none_or(|l| l.order != Order::Foreground));
        if out || self.dialog.is_some() {
            self.ui.quick = None;
            return;
        }
        let (mut open, mut go) = (true, None);
        Popup::new(Id::unique(("quick", q.n)), ctx.clone(), q.at, ui.layer_id())
            .kind(PopupKind::Menu)
            .layout(Layout::top_down(Align::Min))
            .style(containers::menu::menu_style)
            .gap(0.0)
            .close_behavior(PopupCloseBehavior::IgnoreClicks)
            .accessible_name(t("Rechtsklick-Menü", "Context Menu"))
            .open_bool(&mut open)
            .show(|ui| {
                ui.set_width(WIDE);
                crate::system::tall(ui, |ui| {
                    ui.set_width(WIDE);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    self.quick_items(ui, q.p, &mut go);
                });
            });
        if !open {
            self.ui.quick = None;
        }
        if let Some(c) = go {
            self.ui.quick = None;
            self.run(c);
        }
        ctx.request_repaint_after_secs(0.1);
    }

    fn quick_items(&mut self, ui: &mut Ui, p: P, go: &mut Option<Cmd>) {
        let (k, tool) = (tk(), self.tool);
        if self.xf.is_some() {
            return self.quick_transform(ui);
        }
        let options = |a: &mut App, ui: &mut Ui| {
            ui.scope(|ui| {
                // Schaltflächen brauchen hier wieder einen sichtbaren Rahmen.
                ui.spacing_mut().button_padding = vec2(8.0, 3.0);
                ui.visuals_mut().widgets.inactive.weak_bg_fill = k.panel3;
                ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
                stacked(|| a.tool_options(ui));
            });
        };
        if self.warp.is_some() {
            return options(self, ui);
        }
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
            icons::paint(ui.painter(), r.shrink(1.0), tool.icon(), k.accent2);
            ui.label(RichText::new(tool.name()).font(semibold(12.0)).color(k.muted));
        });
        line(ui);
        let has = self.d().is_some_and(|d| d.doc.selection.is_some());
        match tool {
            Tool::Move | Tool::Frame | Tool::Artboard => {
                if has {
                    self.quick_selection(ui, go);
                    line(ui);
                }
                self.quick_layers(ui, p, go);
            }
            Tool::Eyedropper | Tool::Sampler => {
                for n in [1, 3, 5, 11, 31] {
                    let name = if n == 1 { t("1 Pixel", "Point").to_string() } else { t("Durchschnitt {n} × {n} Pixel", "{n} × {n} Average").replace("{n}", &n.to_string()) };
                    if row(ui, None, &name, "", self.opt.sample == n, true) {
                        self.opt.sample = n;
                        ui.close();
                    }
                }
                line(ui);
                let hex = format!("#{:02x}{:02x}{:02x}", self.fg[0], self.fg[1], self.fg[2]);
                if row(ui, Some((Icon::Duplicate, BLUE)), t("Farbwert kopieren", "Copy Color Value"), &hex, false, true) {
                    ui.ctx().copy_text(hex);
                    ui.close();
                }
                cmds(ui, &[Cmd::X(Extra::PickScreen)], go);
            }
            Tool::Hand | Tool::Zoom | Tool::RotateView => {
                cmds(ui, &[Cmd::Fit, Cmd::Zoom100, Cmd::Zoom200, Cmd::X(Extra::PrintSize)], go);
                line(ui);
                cmds(ui, &[Cmd::ZoomIn, Cmd::ZoomOut], go);
                line(ui);
                cmds(ui, &[Cmd::X(Extra::MirrorView), Cmd::X(Extra::TurnReset)], go);
            }
            Tool::Text => {
                let text = self.d().and_then(|d| d.doc.active_layer()).is_some_and(|l| matches!(l.kind, LayerKind::Text(_)));
                if text {
                    cmds(ui, &[Cmd::X(Extra::TextShape), Cmd::X(Extra::TextPath), Cmd::Rasterize, Cmd::X(Extra::ToPoint), Cmd::X(Extra::ToBox)], go);
                    line(ui);
                    cmds(ui, &[Cmd::X(Extra::Spelling), Cmd::X(Extra::FindText), Cmd::X(Extra::Glyphs)], go);
                    line(ui);
                }
                cmds(ui, &[Cmd::Styles, Cmd::DupLayer, Cmd::Transform, Cmd::Paste], go);
                line(ui);
                options(self, ui);
            }
            x if x.selects() => {
                if x.has_brush() {
                    options(self, ui);
                    line(ui);
                }
                self.quick_selection(ui, go);
                if !x.has_brush() {
                    line(ui);
                    options(self, ui);
                }
            }
            x if x.paints() => {
                options(self, ui);
                line(ui);
                CollapsingHeader::new(RichText::new(t("Pinselvorgaben", "Brush Presets")).size(12.5)).id_salt("quick-brushes").show_unindented(ui, |ui| {
                    ScrollArea::vertical().max_height(220.0).show(ui, |ui| self.brush_shelf(ui, x));
                });
                if has {
                    sub(ui, t("Auswahl", "Selection"), |ui| self.quick_selection(ui, go));
                }
            }
            _ => {
                options(self, ui);
                line(ui);
                let form = self.d().and_then(|d| d.doc.active_layer()).is_some_and(|l| matches!(l.kind, LayerKind::Shape(_)));
                if tool.is_shape() && form {
                    cmds(ui, &[Cmd::X(Extra::KeepShape), Cmd::Rasterize], go);
                    line(ui);
                }
                if has {
                    sub(ui, t("Auswahl", "Selection"), |ui| self.quick_selection(ui, go));
                }
                cmds(ui, &[Cmd::Paste, Cmd::Transform], go);
            }
        }
    }

    /// Alles, was mit einer Auswahl geht, oder wie man zu einer kommt.
    fn quick_selection(&mut self, ui: &mut Ui, go: &mut Option<Cmd>) {
        let Some(d) = self.d() else { return };
        if d.doc.selection.is_none() {
            cmds(ui, &[Cmd::SelAll, Cmd::Reselect, Cmd::ColorRange, Cmd::X(Extra::Subject)], go);
            line(ui);
            cmds(ui, &[Cmd::SelFromLayer, Cmd::Paste], go);
            return;
        }
        cmd(ui, Cmd::ViaCopy, t("Neue Ebene durch Kopie", "New Layer via Copy"), true, go);
        cmd(ui, Cmd::ViaCut, t("Neue Ebene durch Ausschneiden", "New Layer via Cut"), true, go);
        line(ui);
        cmds(ui, &[Cmd::Cut, Cmd::Copy, Cmd::CopyMerged, Cmd::Paste, Cmd::Clear], go);
        line(ui);
        cmds(ui, &[Cmd::Deselect, Cmd::Inverse, Cmd::Refine], go);
        sub(ui, t("Auswahl verändern", "Modify Selection"), |ui| {
            cmds(ui, &[Modify::Feather, Modify::Grow, Modify::Shrink, Modify::Border, Modify::Smooth].map(Cmd::SelMod), go);
            line(ui);
            cmds(ui, &[Cmd::X(Extra::TransformSel), Cmd::X(Extra::SelShape), Cmd::SaveSel], go);
        });
        line(ui);
        cmds(ui, &[Cmd::Transform, Cmd::CropSel], go);
        sub(ui, t("Füllen und Kontur", "Fill and Stroke"), |ui| cmds(ui, &[Cmd::Fill, Cmd::FillFg, Cmd::FillBg, Cmd::ContentFill, Cmd::StrokeSel], go));
    }

    /// Ebenen unter dem Zeiger zur Wahl, danach Befehle für die gewählte.
    fn quick_layers(&mut self, ui: &mut Ui, p: P, go: &mut Option<Cmd>) {
        let Some(d) = self.dm() else { return };
        let under = layers_at(&d.doc, p);
        if !under.is_empty() {
            hint(ui, t("Ebene wählen", "Choose Layer"));
            for id in under.into_iter().take(12) {
                let name = d.doc.layer(id).map(|l| l.name.clone()).unwrap_or_default();
                if row(ui, None, &name, "", d.doc.selected.contains(&id), true) {
                    d.select_layer(id);
                    ui.close();
                }
            }
            line(ui);
        }
        cmds(ui, &[Cmd::Transform, Cmd::DupLayer, Cmd::DelLayer, Cmd::RenameLayer], go);
        line(ui);
        cmds(ui, &[Cmd::Styles, Cmd::ToSmart, Cmd::Rasterize], go);
        line(ui);
        sub(ui, t("Anordnen", "Arrange"), |ui| cmds(ui, &[Cmd::LayerFront, Cmd::LayerUp, Cmd::LayerDown, Cmd::LayerBack], go));
        sub(ui, t("Ausrichten", "Align"), |ui| {
            cmds(ui, &[Cmd::AlignL, Cmd::AlignCH, Cmd::AlignR, Cmd::AlignT, Cmd::AlignCV, Cmd::AlignB], go);
            line(ui);
            cmds(ui, &[Cmd::DistH, Cmd::DistV], go);
        });
        let merge = self.label(Cmd::Merge);
        cmd(ui, Cmd::Merge, &merge, true, go);
        sub(ui, t("Neue Ebene", "New Layer"), |ui| cmds(ui, &[Cmd::NewLayer, Cmd::FillLayer(FillKind::Solid), Cmd::FillLayer(FillKind::Gradient), Cmd::FillLayer(FillKind::Pattern)], go));
        cmds(ui, &[Cmd::Copy, Cmd::Paste], go);
    }

    fn quick_transform(&mut self, ui: &mut Ui) {
        if row(ui, Some((Icon::Check, GREEN)), t("Übernehmen", "Apply"), t("Eingabe", "Enter"), false, true) {
            ui.close();
            return self.commit_transform();
        }
        if row(ui, Some((Icon::Close, ORANGE)), t("Abbrechen", "Cancel"), "Esc", false, true) {
            ui.close();
            return self.cancel_transform();
        }
        line(ui);
        let Some(x) = &mut self.xf else { return };
        let old = x.values();
        let mut v = old;
        let turn = |a: f32, by: f32| (a + by + 180.0).rem_euclid(360.0) - 180.0;
        for (i, name, by, flip) in [
            (Some((Icon::Redo, BLUE)), t("90° im Uhrzeigersinn", "90° Clockwise"), 90.0, false),
            (Some((Icon::Undo, BLUE)), t("90° gegen den Uhrzeigersinn", "90° Counter Clockwise"), -90.0, false),
            (None, t("180°", "180°"), 180.0, false),
            (None, t("Horizontal spiegeln", "Flip Horizontal"), 180.0, true),
            (None, t("Vertikal spiegeln", "Flip Vertical"), 0.0, true),
        ] {
            if row(ui, i, name, "", false, true) {
                v[4] = turn(if flip { -v[4] } else { v[4] }, by);
                if flip {
                    v[3] = -v[3];
                }
                ui.close();
            }
        }
        line(ui);
        ui.spacing_mut().item_spacing.y = 5.0;
        let mut big = v[2];
        if crate::widgets::slider(ui, t("Größe", "Size"), &mut big, 1.0..=400.0, "%").changed() && v[2].abs() > 0.01 {
            (v[2], v[3]) = (big, v[3] * big / v[2]);
        }
        crate::widgets::slider(ui, t("Winkel", "Angle"), &mut v[4], -180.0..=180.0, "°");
        if v != old {
            x.set_values(v);
            self.render_transform();
        }
    }
}

/// Auswahl als Reihe von Knöpfen; Aufklapplisten würden im Menü ein zweites Fenster öffnen.
pub fn chips<T: PartialEq + Copy>(ui: &mut Ui, v: &mut T, opts: &[(T, &str)]) -> bool {
    let mut ch = false;
    if opts.len() == 2 {
        ui.vertical(|ui| {
            for (o, n) in opts {
                if dot(ui, *v == *o, *n).clicked() && *v != *o {
                    (*v, ch) = (*o, true);
                }
            }
        });
        return ch;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(4.0);
        ui.spacing_mut().button_padding = vec2(7.0, 2.0);
        for (o, n) in opts {
            if ui.add(Button::selectable(*v == *o, RichText::new(*n).size(11.5)).stroke(Stroke::new(1.0, tk().border))).clicked() && *v != *o {
                (*v, ch) = (*o, true);
            }
        }
    });
    ch
}
