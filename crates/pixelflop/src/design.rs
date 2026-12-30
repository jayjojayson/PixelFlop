//! Eigene Farben, Schrift und Maße über dem gewählten Theme.

use crate::app::App;
use crate::dialogs::field;
use crate::lang::t;
use crate::theme::{self, Theme, Tokens, tk};
use crate::widgets::*;
use eframe::egui::*;
use pixelflop_core::text;
use serde::{Deserialize, Serialize};

/// Was vom Theme abweicht. Ohne Wert gilt das Theme.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub accent: Option<[u8; 3]>,
    /// Farbe der Paneele; Leisten, Felder und Linien richten sich danach.
    pub base: Option<[u8; 3]>,
    pub text: Option<[u8; 3]>,
    /// Fläche rund um das Bild.
    pub canvas: Option<[u8; 3]>,
    /// −50 bis 100
    pub contrast: f32,
    pub radius: Option<u8>,
    pub density: Option<f32>,
    pub lines: Option<bool>,
    pub font: String,
    pub font_size: f32,
    pub still: bool,
}
impl Default for Look {
    fn default() -> Self {
        Self { accent: None, base: None, text: None, canvas: None, contrast: 0.0, radius: None, density: None, lines: None, font: String::new(), font_size: 1.0, still: false }
    }
}
impl Look {
    /// Werte aus einer von Hand geänderten Datei in den erlaubten Bereich holen.
    pub fn clean(&mut self) {
        let fix = |v: f32, a: f32, b: f32, d: f32| if v.is_finite() { v.clamp(a, b) } else { d };
        self.contrast = fix(self.contrast, -50.0, 100.0, 0.0);
        self.font_size = fix(self.font_size, 0.8, 1.3, 1.0);
        self.radius = self.radius.map(|r| r.min(16));
        self.density = self.density.map(|d| fix(d, 0.8, 1.3, 1.0));
    }
}

/// Ein unter eigenem Namen gesichertes Aussehen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Design {
    pub name: String,
    pub theme: Theme,
    #[serde(default)]
    pub look: Look,
}

fn col(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}
fn rgb(c: Color32) -> [u8; 3] {
    [c.r(), c.g(), c.b()]
}
fn mix(a: Color32, b: Color32, k: f32) -> Color32 {
    let m = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * k).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}
fn light(c: Color32) -> f32 {
    let f = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
}
/// Kontrastverhältnis zweier Farben, 1 bis 21.
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

impl Tokens {
    pub fn styled(theme: Theme, l: &Look) -> Tokens {
        let mut k = Tokens::of(theme);
        if let Some(b) = l.base {
            let b = col(b);
            // Bei dieser Helligkeit heben sich Weiß und Schwarz gleich gut ab.
            let dark = light(b) < 0.179;
            // Abstufungen aus einem Theme derselben Helligkeit übernehmen.
            let from = if dark == k.dark { k } else { Tokens::of(if dark { Theme::Dark } else { Theme::Light }) };
            let shift = |c: Color32| {
                let f = |c: u8, p: u8, b: u8| (b as i32 + c as i32 - p as i32).clamp(0, 255) as u8;
                Color32::from_rgb(f(c.r(), from.panel.r(), b.r()), f(c.g(), from.panel.g(), b.g()), f(c.b(), from.panel.b(), b.b()))
            };
            let keep = k;
            k = Tokens {
                bg: shift(from.bg),
                panel: b,
                panel2: shift(from.panel2),
                panel3: shift(from.panel3),
                border: shift(from.border),
                border2: shift(from.border2),
                bar1: shift(from.bar1),
                bar2: shift(from.bar2),
                view1: shift(from.view1),
                view2: shift(from.view2),
                radius: keep.radius,
                gap: keep.gap,
                density: keep.density,
                gradient: keep.gradient,
                lines: keep.lines,
                ..from
            };
            let end = if dark { Color32::WHITE } else { Color32::BLACK };
            if contrast(k.text, b) < 7.0 {
                k.text = end;
            }
            if contrast(k.muted, b) < 4.5 {
                k.muted = mix(b, k.text, 0.85);
            }
        }
        if let Some(c) = l.text {
            k.text = col(c);
            k.muted = mix(k.panel, k.text, 0.7);
        }
        let end = if k.dark { Color32::WHITE } else { Color32::BLACK };
        if let Some(a) = l.accent {
            let a = col(a);
            k.accent = a;
            // Als Schrift und Symbol muss der Akzent auf den Paneelen lesbar bleiben.
            k.accent2 = (0..=10).map(|i| mix(a, end, i as f32 / 10.0)).find(|c| contrast(*c, k.panel) >= 4.5).unwrap_or(end);
            k.soft = Color32::from_rgba_unmultiplied(a.r(), a.g(), a.b(), if k.dark { 48 } else { 33 });
            k.gradient = false;
        }
        let c = l.contrast / 100.0;
        if c > 0.0 {
            k.text = mix(k.text, end, c);
            k.muted = mix(k.muted, k.text, c * 0.8);
            k.border = mix(k.border, k.text, c * 0.35);
            k.border2 = mix(k.border2, k.text, c * 0.45);
        } else if c < 0.0 {
            k.text = mix(k.text, k.panel, -c * 0.3);
            k.muted = mix(k.muted, k.panel, -c * 0.25);
            k.border = mix(k.border, k.panel, -c);
            k.border2 = mix(k.border2, k.panel, -c);
        }
        if let Some(v) = l.canvas {
            (k.view1, k.view2) = (col(v), col(v));
        }
        k.radius = l.radius.unwrap_or(k.radius);
        k.density = l.density.unwrap_or(k.density);
        k.lines = l.lines.unwrap_or(k.lines);
        k.still = l.still;
        k
    }
}

/// Farbe, die auch „wie im Theme“ sein kann.
fn color_row(ui: &mut Ui, name: &str, v: &mut Option<[u8; 3]>, theme: Color32) -> bool {
    let mut ch = false;
    field(ui, name, |ui| {
        let mut c = v.unwrap_or(rgb(theme));
        if color3_button(ui, &mut c, name) {
            *v = Some(c);
            ch = true;
        }
        if v.is_some() {
            if ui.small_button(t("Wie im Theme", "As in theme")).clicked() {
                *v = None;
                ch = true;
            }
        } else {
            hint(ui, t("wie im Theme", "as in theme"));
        }
    });
    ch
}

impl App {
    /// Theme, das jetzt gilt: das gewählte oder, wenn gewünscht, das passende zu Hell oder Dunkel im System.
    pub fn sync_theme(&mut self) {
        if self.set.follow_system {
            let night = self.ctx.system_theme().is_none_or(|t| t == eframe::egui::Theme::Dark);
            self.set.theme = if night { self.set.night } else { self.set.day };
        }
        // Die Farben hängen am Thread, nicht am Kontext.
        if tk() != Tokens::styled(self.set.theme, &self.set.look) {
            theme::apply(&self.ctx, self.set.theme, &self.set.look);
        }
    }

    pub fn design_ui(&mut self, ui: &mut Ui) {
        let mut l = self.set.look.clone();
        let base = Tokens::of(self.set.theme);
        ui.columns_const(|[a, b]| {
            section(a, t("Farben", "Colors"));
            a.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                for c in [0x4f8cff, 0x22b8cf, 0x2fb67c, 0xe0a030, 0xf0703c, 0xe5484d, 0xf0509a, 0xa855f7] {
                    let v = [(c >> 16) as u8, (c >> 8) as u8, c as u8];
                    let r = swatch(ui, col(v), Vec2::splat(20.0), t("Akzentfarbe", "Accent color"));
                    if l.accent == Some(v) {
                        ui.painter().rect_stroke(r.rect.expand(1.5), 4.0, Stroke::new(1.5, tk().text), StrokeKind::Outside);
                    }
                    if r.clicked() {
                        l.accent = Some(v);
                    }
                }
            });
            color_row(a, t("Akzent", "Accent"), &mut l.accent, base.accent);
            color_row(a, t("Oberfläche", "Interface"), &mut l.base, base.panel);
            let k = Tokens::styled(self.set.theme, &Look { text: None, canvas: None, ..l.clone() });
            color_row(a, t("Schrift", "Text"), &mut l.text, k.text);
            color_row(a, t("Um das Bild", "Around image"), &mut l.canvas, k.view1);
            slider(a, t("Kontrast", "Contrast"), &mut l.contrast, -50.0..=100.0, "%");

            section(b, t("Schrift", "Type"));
            field(b, t("Schriftart", "Font"), |ui| {
                let shown = if l.font.is_empty() { t("Systemschrift", "System font").to_string() } else { l.font.clone() };
                if let Some(f) = font_button(ui, "ui-font", &shown, 150.0, Some(t("Systemschrift", "System font")), text::readable_families()) {
                    l.font = f;
                }
            });
            field(b, t("Schriftgröße", "Font size"), |ui| {
                let mut z = (l.font_size * 100.0).round() as i32;
                if choice(ui, "font-size", &mut z, &[(80, "80 %"), (90, "90 %"), (100, "100 %"), (110, "110 %"), (120, "120 %"), (130, "130 %")], 110.0) {
                    l.font_size = z as f32 / 100.0;
                }
            });
            section(b, t("Form", "Shape"));
            field(b, t("Ecken", "Corners"), |ui| {
                choice(ui, "corners", &mut l.radius, &[(None, t("Wie im Theme", "As in theme")), (Some(0), t("Eckig", "Square")), (Some(4), t("Leicht rund", "Slightly round")), (Some(8), t("Rund", "Round")), (Some(14), t("Sehr rund", "Very round"))], 130.0);
            });
            field(b, t("Abstände", "Spacing"), |ui| {
                let mut d = l.density.map(|d| (d * 100.0).round() as i32);
                if choice(ui, "density", &mut d, &[(None, t("Wie im Theme", "As in theme")), (Some(86), t("Kompakt", "Compact")), (Some(100), "Normal"), (Some(118), t("Großzügig", "Spacious"))], 130.0) {
                    l.density = d.map(|d| d as f32 / 100.0);
                }
            });
            field(b, t("Trennlinien", "Dividers"), |ui| {
                choice(ui, "lines", &mut l.lines, &[(None, t("Wie im Theme", "As in theme")), (Some(true), t("An", "On")), (Some(false), t("Aus", "Off"))], 130.0);
            });
            crate::widgets::tick(b, &mut l.still, t("Bewegungen verringern", "Reduce motion"));
        });
        let now = Tokens::styled(self.set.theme, &l);
        if contrast(now.text, now.panel) < 4.5 {
            ui.colored_label(tk().danger, t("Diese Schriftfarbe ist auf der Oberfläche schlecht zu lesen.", "This text color is hard to read on the interface color."));
        }
        if l != self.set.look {
            let fonts = l.font != self.set.look.font || l.font_size != self.set.look.font_size;
            self.set.look = l;
            if fonts {
                theme::fonts(&self.ctx, &self.set.look);
            }
            self.ctx.request_repaint();
        }

    }
    pub fn designs_ui(&mut self, ui: &mut Ui) {
        let id = Id::unique("design-name");
        let (mut use_it, mut drop_it) = (None, None);
        if !self.set.designs.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for (i, d) in self.set.designs.iter().enumerate() {
                    let on = d.theme == self.set.theme && d.look == self.set.look;
                    if ui.selectable_label(on, &d.name).clicked() {
                        use_it = Some(d.clone());
                    }
                    if ui.small_button("×").on_hover_text(t("Design löschen", "Delete design")).clicked() {
                        drop_it = Some(i);
                    }
                }
            });
        }
        if let Some(i) = drop_it {
            self.set.designs.remove(i);
        }
        if let Some(d) = use_it {
            self.set.follow_system = false;
            (self.set.theme, self.set.look) = (d.theme, d.look);
            theme::fonts(&self.ctx, &self.set.look);
        }
        ui.horizontal(|ui| {
            let mut n: String = ui.data(|d| d.get_temp(id)).unwrap_or_default();
            ui.add(TextEdit::singleline(&mut n).hint_text(t("Name des Designs", "Design name")).desired_width(200.0));
            if ui.add_enabled(!n.trim().is_empty(), Button::new(t("Aktuelles Design sichern", "Save current design"))).clicked() {
                let name = n.trim().to_string();
                self.set.designs.retain(|d| d.name != name);
                self.set.designs.push(Design { name, theme: self.set.theme, look: self.set.look.clone() });
                n.clear();
            }
            ui.data_mut(|d| d.insert_temp(id, n));
            if ui.add_enabled(self.set.look != Look::default(), Button::new(t("Alles wie im Theme", "Reset to theme"))).clicked() {
                self.set.look = Look::default();
                theme::fonts(&self.ctx, &self.set.look);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_colors_stay_readable() {
        for th in Theme::ALL {
            assert!(Tokens::styled(th, &Look::default()) == Tokens::of(th));
            for v in 0..64u32 {
                let b = [(v & 3) as u8 * 85, (v >> 2 & 3) as u8 * 85, (v >> 4) as u8 * 85];
                let k = Tokens::styled(th, &Look { base: Some(b), accent: Some([b[1], b[2], b[0]]), ..Default::default() });
                assert!(contrast(k.text, k.panel) >= 4.5, "{th:?} {b:?}");
                assert!(contrast(k.muted, k.panel) >= 3.0, "{th:?} {b:?}");
                assert!(contrast(k.accent2, k.panel) >= 4.4, "{th:?} {b:?}");
            }
        }
    }
}
