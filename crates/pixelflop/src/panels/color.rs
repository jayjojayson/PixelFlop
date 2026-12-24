//! Farbwähler: Fläche für Sättigung und Helligkeit, Farbtonleiste, Hex und RGB.

use crate::icons::Icon;
use crate::lang::t;
use crate::theme::tk;
use crate::widgets::{checker, h_gradient, icon_button};
use eframe::egui::*;
use pixelflop_core::adjust::{hsv_to_rgb, rgb_to_hsv};

fn hsv(h: f32, s: f32, v: f32) -> Color32 {
    let c = hsv_to_rgb([h, s, v]).map(|v| (v * 255.0 + 0.5) as u8);
    Color32::from_rgb(c[0], c[1], c[2])
}
pub fn parse_hex(s: &str) -> Option<[u8; 3]> {
    let s = s.trim().trim_start_matches('#');
    let full: String = match s.len() {
        3 if s.is_ascii() => s.chars().flat_map(|c| [c, c]).collect(),
        6 if s.is_ascii() => s.into(),
        _ => return None,
    };
    let v = u32::from_str_radix(&full, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

/// Zeichnet den Wähler in voller Breite. Gibt an, ob sich die Farbe geändert hat.
pub fn picker(ui: &mut Ui, c: &mut [u8; 4], height: f32, alpha: bool) -> bool {
    let k = tk();
    let id = ui.scope_id().with("hsv");
    let before = *c;
    // Farbton merken, sonst ginge er bei Grau und Schwarz verloren.
    let stored: Option<([f32; 3], [u8; 3])> = ui.data(|d| d.get_temp(id));
    let mut v = match stored {
        Some((v, rgb)) if rgb == [c[0], c[1], c[2]] => v,
        _ => {
            let mut v = rgb_to_hsv([c[0], c[1], c[2]].map(|v| v as f32 / 255.0));
            if let Some((o, _)) = stored {
                if v[1] == 0.0 || v[2] == 0.0 {
                    v[0] = o[0];
                }
            }
            v
        }
    };
    let w = ui.available_width();
    let mut picked = false;

    let (r, s) = ui.allocate_exact_size(vec2(w, height), Sense::click_and_drag());
    s.widget_info(|| WidgetInfo::labeled(Role::Canvas, true, t("Sättigung und Helligkeit", "Saturation and brightness")));
    if let Some(p) = s.interact_pointer_pos() {
        v[1] = ((p.x - r.min.x) / r.width()).clamp(0.0, 1.0);
        v[2] = 1.0 - ((p.y - r.min.y) / r.height()).clamp(0.0, 1.0);
        picked = true;
    }
    let (nx, ny) = (12u32, 12u32);
    let mut m = Mesh::default();
    for y in 0..=ny {
        for x in 0..=nx {
            let (fx, fy) = (x as f32 / nx as f32, y as f32 / ny as f32);
            m.colored_vertex(r.min + vec2(fx * r.width(), fy * r.height()), hsv(v[0], fx, 1.0 - fy));
            if x < nx && y < ny {
                let i = y * (nx + 1) + x;
                m.add_triangle(i, i + 1, i + nx + 1);
                m.add_triangle(i + 1, i + nx + 1, i + nx + 2);
            }
        }
    }
    ui.painter().add(m);
    ui.painter().rect_stroke(r, 0.0, Stroke::new(1.0, k.border2), StrokeKind::Inside);
    let q = r.min + vec2(v[1] * r.width(), (1.0 - v[2]) * r.height());
    let p = ui.painter().with_clip_rect(r.expand(6.0).intersect(ui.clip_rect()));
    p.circle_stroke(q, 6.0, Stroke::new(3.0, Color32::from_black_alpha(120)));
    p.circle_stroke(q, 6.0, Stroke::new(1.5, Color32::WHITE));

    let bar = |ui: &mut Ui, name: &str, val: &mut f32, cols: &[Color32], chk: bool| {
        let (r, s) = ui.allocate_exact_size(vec2(w, 14.0), Sense::click_and_drag());
        s.widget_info(|| WidgetInfo::labeled(Role::Slider, true, name));
        let b = r.shrink2(vec2(0.0, 2.0));
        if chk {
            checker(ui.painter(), b, 5.0);
        }
        h_gradient(ui.painter(), b, cols);
        let mut ch = false;
        if let Some(p) = s.interact_pointer_pos() {
            *val = ((p.x - b.min.x) / b.width()).clamp(0.0, 1.0);
            ch = true;
        }
        let x = (b.min.x + *val * b.width()).clamp(b.min.x + 3.0, b.max.x - 3.0);
        ui.painter().rect(Rect::from_center_size(pos2(x, b.center().y), vec2(6.0, 14.0)), 2.0, Color32::WHITE, Stroke::new(1.0, Color32::from_black_alpha(140)), StrokeKind::Inside);
        ch
    };
    let hues: Vec<Color32> = (0..=12).map(|i| hsv(i as f32 / 12.0, 1.0, 1.0)).collect();
    picked |= bar(ui, t("Farbton", "Hue"), &mut v[0], &hues, false);
    if picked {
        // Der Rand der Leiste ist wieder Rot; knapp darunter bleibt die Marke dort stehen.
        v[0] = v[0].min(0.9999);
        let o = hsv_to_rgb(v).map(|v| (v * 255.0 + 0.5) as u8);
        (c[0], c[1], c[2]) = (o[0], o[1], o[2]);
    }
    if alpha {
        let solid = Color32::from_rgb(c[0], c[1], c[2]);
        let mut a = c[3] as f32 / 255.0;
        if bar(ui, t("Deckkraft", "Opacity"), &mut a, &[Color32::TRANSPARENT, solid], true) {
            c[3] = (a * 255.0 + 0.5) as u8;
        }
    }

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.spacing_mut().button_padding = vec2(4.0, 1.0);
        let hid = id.with("hex");
        let now = format!("{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
        let mut s: String = ui.data(|d| d.get_temp(hid)).unwrap_or_else(|| now.clone());
        ui.label(RichText::new("#").color(k.muted));
        let e = ui.add(TextEdit::singleline(&mut s).desired_width(62.0).margin(Margin::symmetric(5, 3)).align(Align2::LEFT_CENTER).char_limit(7));
        if e.has_focus() {
            if let (true, Some(n)) = (e.changed(), parse_hex(&s)) {
                (c[0], c[1], c[2]) = (n[0], n[1], n[2]);
            }
            ui.data_mut(|d| d.insert_temp(hid, s));
        } else {
            ui.data_mut(|d| d.remove_temp::<String>(hid));
        }
        let left = ui.available_width();
        for (i, n) in ["R", "G", "B"].iter().enumerate() {
            ui.spacing_mut().interact_size.x = ((left - 26.0) / 3.0 - 15.0).clamp(26.0, 44.0);
            ui.label(RichText::new(*n).size(11.0).color(k.muted));
            ui.add(DragValue::new(&mut c[i]).speed(1.0));
        }
        if icon_button(ui, Icon::Duplicate, 20.0, false, t("Hexwert kopieren", "Copy hex value")).clicked() {
            ui.ctx().copy_text(format!("#{now}"));
        }
    });
    if [c[0], c[1], c[2]] != [before[0], before[1], before[2]] && !picked {
        let n = rgb_to_hsv([c[0], c[1], c[2]].map(|v| v as f32 / 255.0));
        v = if n[1] == 0.0 { [v[0], n[1], n[2]] } else { n };
    }
    ui.data_mut(|d| d.insert_temp(id, (v, [c[0], c[1], c[2]])));
    *c != before
}

#[cfg(test)]
mod tests {
    use super::parse_hex;
    #[test]
    fn hex_input() {
        assert_eq!(parse_hex("#4f8cff"), Some([0x4f, 0x8c, 0xff]));
        assert_eq!(parse_hex("fa0"), Some([0xff, 0xaa, 0]));
        assert_eq!(parse_hex("äöü"), None);
        assert_eq!(parse_hex("12"), None);
    }
}
