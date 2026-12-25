//! Paneele „Info“ und „Kopierquelle“.

use crate::app::App;
use crate::canvas::{P, dist};
use crate::lang::t;
use crate::theme::{semibold, tk};
use crate::widgets::*;
use eframe::egui::*;
use pixelflop_core::adjust::rgb_to_hsv;
use pixelflop_core::buffer::{IRect, PixelBuf};
use pixelflop_core::color::Proof;
use pixelflop_core::transform::{Homography, map};

/// Fünf Plätze für Quellen des Kopierstempels und des Reparaturpinsels.
#[derive(Default)]
pub struct Clones {
    slots: [Slot; 5],
    cur: usize,
}
#[derive(Clone, Copy)]
struct Slot {
    from: Option<P>,
    off: Option<P>,
    turn: f32,
    scale: f32,
}
impl Default for Slot {
    fn default() -> Self {
        Slot { from: None, off: None, turn: 0.0, scale: 1.0 }
    }
}

/// Bringt die gedrehte und skalierte Quelle in die Lage des Ziels: `to` führt vom Ziel zur Quelle.
pub fn turned(img: &PixelBuf, to: &Homography, ox: f32, oy: f32) -> PixelBuf {
    img.each(&|s| {
        let mut o = s.plane_like(s.w, s.h);
        o.rows(|y, r| {
            for x in 0..r.len() {
                let c = map(to, [x as f32 + 0.5 + ox, y as f32 + 0.5 + oy]);
                r.put(x, s.sample(c[0] - ox, c[1] - oy, false));
            }
        });
        o
    })
}

impl App {
    /// Weg vom Ziel zur Quelle, wenn diese gedreht oder skaliert ist.
    pub fn clone_map(&self, from: P, off: P) -> Option<Homography> {
        let (a, s) = (self.opt.clone_turn.to_radians(), self.opt.clone_scale);
        if a.abs() < 1e-4 && (s - 1.0).abs() < 1e-4 {
            return None;
        }
        // Eine doppelt so große Kopie läuft halb so schnell über die Quelle.
        let k = 1.0 / s.max(0.05);
        let (c, d) = (a.cos() * k, a.sin() * k);
        let p = [from[0] - off[0], from[1] - off[1]];
        Some([c, d, from[0] - c * p[0] - d * p[1], -d, c, from[1] + d * p[0] - c * p[1], 0.0, 0.0, 1.0])
    }

    pub fn clone_panel(&mut self, ui: &mut Ui) {
        let k = tk();
        hint(ui, t("Alt-Klick mit Kopierstempel oder Reparaturpinsel setzt die Quelle des gewählten Platzes.", "Alt-click with the clone stamp or healing brush sets the source of the selected slot."));
        ui.add_space(4.0);
        let cur = self.clones.cur;
        ui.horizontal(|ui| {
            for i in 0..self.clones.slots.len() {
                let used = if i == cur { self.clone_from.is_some() } else { self.clones.slots[i].from.is_some() };
                let (r, s) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
                let name = format!("{} {}", t("Quelle", "Source"), i + 1);
                s.widget_info(|| WidgetInfo::selected(Role::Button, true, i == cur, &name));
                ui.painter().rect(r, k.rad(0.6), if i == cur { k.soft } else { k.panel2 }, Stroke::new(1.0, if i == cur || s.hovered() { k.accent } else { k.border }), StrokeKind::Inside);
                ui.painter().text(r.center(), Align2::CENTER_CENTER, i + 1, semibold(12.0), if used { k.text } else { k.muted });
                if used {
                    ui.painter().circle_filled(r.right_top() + vec2(-6.0, 6.0), 2.0, k.accent2);
                }
                if s.on_hover_text(name).clicked() {
                    self.clone_slot(i);
                }
            }
        });
        ui.add_space(4.0);
        let pair = |ui: &mut Ui, n: &str, v: &mut P| {
            let mut ch = false;
            ui.horizontal(|ui| {
                ui.add_sized(vec2(64.0, 20.0), Label::new(RichText::new(n).size(11.5).color(k.muted)));
                for (v, a) in v.iter_mut().zip(["X", "Y"]) {
                    ch |= ui.add(DragValue::new(v).max_decimals(0).prefix(format!("{a} ")).suffix(" px")).on_hover_text(format!("{n} {a}")).changed();
                }
            });
            ch
        };
        match self.clone_from {
            Some(mut p) => {
                if pair(ui, t("Lage", "Position"), &mut p) {
                    self.clone_from = Some(p);
                    (self.clone_off, self.plane_off) = (None, None);
                }
                if let Some(mut o) = self.clone_off {
                    if pair(ui, t("Versatz", "Offset"), &mut o) {
                        self.clone_off = Some(o);
                    }
                }
            }
            None => hint(ui, t("Noch keine Quelle gesetzt.", "No source set yet.")),
        }
        slider(ui, t("Drehung", "Rotation"), &mut self.opt.clone_turn, -180.0..=180.0, "°");
        let mut s = self.opt.clone_scale * 100.0;
        if slider_log(ui, t("Skalierung", "Scale"), &mut s, 10.0..=400.0, "%").changed() {
            self.opt.clone_scale = s / 100.0;
        }
        ui.checkbox(&mut self.opt.aligned, t("Ausgerichtet", "Aligned"));
        if ui.button(t("Quelle zurücksetzen", "Reset Source")).clicked() {
            (self.clone_from, self.clone_off, self.plane_off) = (None, None, None);
            (self.opt.clone_turn, self.opt.clone_scale) = (0.0, 1.0);
        }
    }
    pub fn clone_slot(&mut self, i: usize) {
        let c = &mut self.clones;
        c.slots[c.cur] = Slot { from: self.clone_from, off: self.clone_off, turn: self.opt.clone_turn, scale: self.opt.clone_scale };
        c.cur = i.min(c.slots.len() - 1);
        let s = c.slots[c.cur];
        (self.clone_from, self.clone_off, self.plane_off) = (s.from, s.off, None);
        (self.opt.clone_turn, self.opt.clone_scale) = (s.turn, s.scale);
    }

    pub fn info_panel(&mut self, ui: &mut Ui) {
        let k = tk();
        let cursor = self.ui.cursor;
        let Some(d) = self.d() else { return };
        let at = cursor.map(|p| [p[0].floor() as i32, p[1].floor() as i32]).filter(|p| p[0] >= 0 && p[1] >= 0 && p[0] < d.doc.width as i32 && p[1] < d.doc.height as i32);
        let none = || "–".to_string();
        let mut rows: Vec<(&str, String)> = vec![];
        let mut col = None;
        let cell = at.map(|p| IRect::from_size(p[0], p[1], 1, 1));
        let c = cell.map(|r| d.comp.view(&d.doc, r, &Proof::default()).get(0, 0));
        let c = c.filter(|c| c[3] > 0);
        if let Some(c) = c {
            col = Some(Color32::from_rgb(c[0], c[1], c[2]));
        }
        rows.push(("RGB", c.map_or_else(none, |c| format!("{}  {}  {}", c[0], c[1], c[2]))));
        rows.push(("HSB", c.map_or_else(none, |c| {
            let h = rgb_to_hsv([c[0], c[1], c[2]].map(|v| v as f32 / 255.0));
            format!("{:.0}°  {:.0} %  {:.0} %", h[0], h[1] * 100.0, h[2] * 100.0)
        })));
        rows.push(("Hex", c.map_or_else(none, |c| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]))));
        if d.doc.color.is_cmyk() {
            let ink = cell.filter(|_| c.is_some()).map(|r| {
                let b = d.comp.render(&d.doc, r);
                let q = b.px(0, 0);
                [q[0], q[1], q[2], b.black(0, 0)].map(|v| (255.0 - v) / 2.55)
            });
            rows.push(("CMYK", ink.map_or_else(none, |v| format!("{:.0}  {:.0}  {:.0}  {:.0} %", v[0], v[1], v[2], v[3]))));
        }
        rows.push((t("Deckkraft", "Opacity"), c.map_or_else(none, |c| format!("{:.0} %", c[3] as f32 / 2.55))));
        let mut size: Vec<(&str, String)> = vec![("X, Y", cursor.map_or_else(none, |p| format!("{:.0}, {:.0} px", p[0].floor(), p[1].floor())))];
        if d.doc.selection.is_some() {
            let b = d.doc.selection_bounds();
            size.push((t("Auswahl", "Selection"), format!("{} × {} px", b.w(), b.h())));
        }
        if let Some(l) = d.doc.active_layer().filter(|l| l.pixels.w > 0) {
            size.push((t("Ebene", "Layer"), format!("{} × {} px", l.pixels.w, l.pixels.h)));
        }
        if let Some((a, b)) = self.ruler {
            size.push((t("Lineal", "Ruler"), format!("{:.1} px, {:.1}°", dist(a, b), (a[1] - b[1]).atan2(b[0] - a[0]).to_degrees())));
        }
        size.push((t("Dokument", "Document"), format!("{} × {} px", d.doc.width, d.doc.height)));
        let mm = 25.4 / d.doc.dpi.max(1.0);
        size.push((t("Druck", "Print"), format!("{:.1} × {:.1} mm", d.doc.width as f32 * mm, d.doc.height as f32 * mm)));
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
        ui.painter().rect(r, 4.0, col.unwrap_or(k.panel2), Stroke::new(1.0, k.border2), StrokeKind::Inside);
        for list in [rows, size] {
            ui.add_space(4.0);
            for (n, v) in list {
                let (r, s) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
                s.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{n}: {v}")));
                ui.painter().text(r.left_center(), Align2::LEFT_CENTER, n, FontId::proportional(11.5), k.muted);
                ui.painter().text(r.left_center() + vec2(78.0, 0.0), Align2::LEFT_CENTER, v, FontId::monospace(11.5), k.text);
            }
        }
        let Some(d) = self.d() else { return };
        if !d.doc.samplers.is_empty() {
            section(ui, t("Farbaufnehmer", "Color Samplers"));
            let side = self.opt.sample.max(1);
            for (i, p) in d.doc.samplers.iter().enumerate() {
                let r = IRect::from_size(p[0].floor() as i32 - side / 2, p[1].floor() as i32 - side / 2, side as u32, side as u32).intersect(&d.doc.rect());
                let mean = |b: &pixelflop_core::buffer::PixelBuf| {
                    let mut s = [0u32; 4];
                    b.data.as_chunks::<4>().0.iter().for_each(|c| (0..4).for_each(|i| s[i] += c[i] as u32));
                    s.map(|v| (v as f32 / (b.w * b.h).max(1) as f32).round() as u8)
                };
                let (mut s, mut c) = (String::from("–"), None);
                if !r.is_empty() {
                    let v = mean(&d.comp.view(&d.doc, r, &Proof::default()));
                    s = format!("{}  {}  {}   #{:02x}{:02x}{:02x}", v[0], v[1], v[2], v[0], v[1], v[2]);
                    if d.doc.color.is_cmyk() {
                        let b = d.comp.render(&d.doc, r);
                        let q = mean(&b);
                        let k = (0..b.h as i32).flat_map(|y| (0..b.w as i32).map(move |x| (x, y))).map(|(x, y)| b.black(x, y)).sum::<f32>() / (b.w * b.h) as f32;
                        let n = [q[0] as f32, q[1] as f32, q[2] as f32, k].map(|v| (255.0 - v) / 2.55);
                        s = format!("{:.0}  {:.0}  {:.0}  {:.0} %", n[0], n[1], n[2], n[3]);
                    }
                    c = Some(Color32::from_rgb(v[0], v[1], v[2]));
                }
                let (r, w) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
                w.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{}: {s}", i + 1)));
                ui.painter().text(r.left_center(), Align2::LEFT_CENTER, format!("{}", i + 1), FontId::proportional(11.5), k.muted);
                if let Some(c) = c {
                    ui.painter().rect(Rect::from_min_size(r.min + vec2(18.0, 3.0), vec2(22.0, 14.0)), 3.0, c, Stroke::new(1.0, k.border2), StrokeKind::Inside);
                }
                ui.painter().text(r.left_center() + vec2(48.0, 0.0), Align2::LEFT_CENTER, s, FontId::monospace(11.5), k.text);
            }
        }
        hint(ui, self.tool.tip());
    }
}
