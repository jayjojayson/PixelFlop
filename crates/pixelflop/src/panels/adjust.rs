//! Regler für alle Korrekturen, gemeinsam genutzt von Einstellungsebenen und Dialogen.

use crate::app::UiState;
use crate::icons::Icon;
use crate::lang::{de, t};
use crate::theme::tk;
use crate::widgets::*;
use eframe::egui::*;
use pixelflop_core::adjust::{Adjustment, LevelsChannel, Lut3D, curve_lut, identity_curve};
use std::sync::Arc;

pub type Hist = [[u32; 256]; 4];

fn channel_color(c: usize) -> Color32 {
    match c {
        1 => Color32::from_rgb(235, 80, 80),
        2 => Color32::from_rgb(70, 190, 100),
        3 => Color32::from_rgb(80, 130, 250),
        _ => tk().text,
    }
}
/// `hist` enthält Rot, Grün, Blau und Helligkeit. Ohne Kanalangabe erscheinen alle überlagert.
pub fn paint_histogram(p: &Painter, r: Rect, hist: &Hist, ch: Option<usize>) {
    let k = tk();
    p.rect_filled(r, 2.0, k.panel3);
    let show: &[(usize, Color32)] = &match ch {
        None => vec![(3, k.muted.gamma_multiply(0.55)), (0, channel_color(1).gamma_multiply(0.4)), (1, channel_color(2).gamma_multiply(0.4)), (2, channel_color(3).gamma_multiply(0.4))],
        Some(0) => vec![(3, k.muted.gamma_multiply(0.6))],
        Some(c) => vec![(c - 1, channel_color(c).gamma_multiply(0.6))],
    };
    // Einzelne Spitzen (Schwarz, Weiß) sollen den Rest nicht platt drücken.
    let max = show
        .iter()
        .map(|(c, _)| {
            let mut v = hist[*c];
            v.sort_unstable();
            v[250].max(v[255] / 6)
        })
        .max()
        .unwrap_or(1)
        .max(1) as f32;
    for (c, col) in show {
        let mut m = Mesh::default();
        for (i, n) in hist[*c].iter().enumerate() {
            let x = r.min.x + r.width() * i as f32 / 255.0;
            let h = (*n as f32 / max).min(1.0).sqrt() * (r.height() - 3.0);
            m.colored_vertex(pos2(x, r.max.y), *col);
            m.colored_vertex(pos2(x, r.max.y - h), *col);
            if i > 0 {
                let j = i as u32 * 2;
                m.add_triangle(j - 2, j - 1, j);
                m.add_triangle(j - 1, j, j + 1);
            }
        }
        p.add(m);
    }
    p.rect_stroke(r, 2.0, Stroke::new(1.0, k.border), StrokeKind::Inside);
}

fn channels(ui: &mut Ui, v: &mut usize) {
    ui.horizontal(|ui| {
        for (i, n) in ["RGB", t("Rot", "Red"), t("Grün", "Green"), t("Blau", "Blue")].iter().enumerate() {
            ui.selectable_value(v, i, RichText::new(*n).size(11.5));
        }
    });
}

fn levels_ui(ui: &mut Ui, l: &mut LevelsChannel, hist: Option<&Hist>, ch: usize) -> bool {
    let k = tk();
    let w = ui.available_width();
    let mut changed = false;
    let (r, _) = ui.allocate_exact_size(vec2(w, 78.0), Sense::hover());
    let g = r.shrink2(vec2(6.0, 0.0));
    match hist {
        Some(h) => paint_histogram(ui.painter(), g, h, Some(ch)),
        None => _ = ui.painter().rect_filled(g, 2.0, k.panel3),
    }
    // Drei Marken: Schwarz, Mitte, Weiß.
    let (tr, _) = ui.allocate_exact_size(vec2(w, 14.0), Sense::hover());
    let x_of = |v: f32| g.min.x + g.width() * v / 255.0;
    let mid = l.in_black + (l.in_white - l.in_black) * 0.5f32.powf(l.gamma);
    for (i, (v, col)) in [(l.in_black, Color32::BLACK), (mid, Color32::GRAY), (l.in_white, Color32::WHITE)].into_iter().enumerate() {
        let c = pos2(x_of(v), tr.min.y + 6.0);
        let s = ui.interact(Rect::from_center_size(c, vec2(13.0, 15.0)), ui.scope_id().with(("lv", i)), Sense::drag());
        if s.dragged() {
            if let Some(p) = s.interact_pointer_pos() {
                let v = ((p.x - g.min.x) / g.width() * 255.0).clamp(0.0, 255.0).round();
                match i {
                    0 => l.in_black = v.min(l.in_white - 2.0).max(0.0),
                    2 => l.in_white = v.max(l.in_black + 2.0).min(255.0),
                    _ => {
                        let f = ((v - l.in_black) / (l.in_white - l.in_black)).clamp(0.01, 0.99);
                        l.gamma = ((f.ln() / 0.5f32.ln()).clamp(0.1, 9.99) * 100.0).round() / 100.0;
                    }
                }
                changed = true;
            }
        }
        ui.painter().add(Shape::convex_polygon(vec![c - vec2(0.0, 6.0), c + vec2(5.5, 5.0), c + vec2(-5.5, 5.0)], col, Stroke::new(1.0, if s.hovered() || s.dragged() { k.accent } else { k.border2 })));
    }
    ui.horizontal(|ui| {
        ui.label(RichText::new(t("Eingabe", "Input")).color(k.muted).size(11.5));
        changed |= ui.add(DragValue::new(&mut l.in_black).range(0.0..=253.0).max_decimals(0)).changed();
        changed |= ui.add(DragValue::new(&mut l.gamma).range(0.1..=9.99).speed(0.01).max_decimals(2)).changed();
        changed |= ui.add(DragValue::new(&mut l.in_white).range(2.0..=255.0).max_decimals(0)).changed();
    });
    ui.horizontal(|ui| {
        ui.label(RichText::new(t("Ausgabe", "Output")).color(k.muted).size(11.5));
        changed |= ui.add(DragValue::new(&mut l.out_black).range(0.0..=255.0).max_decimals(0)).changed();
        changed |= ui.add(DragValue::new(&mut l.out_white).range(0.0..=255.0).max_decimals(0)).changed();
    });
    l.in_white = l.in_white.max(l.in_black + 2.0);
    changed
}

pub fn curve_ui(ui: &mut Ui, pts: &mut Vec<[f32; 2]>, hist: Option<&Hist>, ch: usize) -> bool {
    let k = tk();
    let side = ui.available_width().min(260.0);
    let (r, s) = ui.allocate_exact_size(vec2(ui.available_width(), side), Sense::click_and_drag());
    let g = Rect::from_center_size(r.center(), Vec2::splat(side - 12.0));
    let p = ui.painter().clone();
    match hist {
        Some(h) => paint_histogram(&p, g, h, Some(ch)),
        None => _ = p.rect_filled(g, 2.0, k.panel3),
    }
    let line = Stroke::new(1.0, k.border2.gamma_multiply(0.7));
    for i in 1..4 {
        let f = i as f32 / 4.0;
        p.vline(g.min.x + g.width() * f, g.y_range(), line);
        p.hline(g.x_range(), g.min.y + g.height() * f, line);
    }
    p.line_segment([g.left_bottom(), g.right_top()], line);
    let to = |v: [f32; 2]| pos2(g.min.x + g.width() * v[0] / 255.0, g.max.y - g.height() * v[1] / 255.0);
    let id = ui.scope_id().with("curve-pt");
    let mut held: Option<usize> = ui.data(|d| d.get_temp(id)).flatten();
    let mut changed = false;
    if let Some(m) = s.interact_pointer_pos() {
        let v = [((m.x - g.min.x) / g.width() * 255.0).clamp(0.0, 255.0).round(), ((g.max.y - m.y) / g.height() * 255.0).clamp(0.0, 255.0).round()];
        let start = ui.input(|i| i.pointer.primary_pressed());
        if start {
            let near = pts.iter().position(|q| to(*q).distance(m) < 10.0);
            held = near.or_else(|| {
                if pts.len() >= 16 {
                    return None;
                }
                let i = pts.iter().position(|q| q[0] > v[0]).unwrap_or(pts.len());
                pts.insert(i, v);
                changed = true;
                Some(i)
            });
        } else if let Some(i) = held.filter(|i| *i < pts.len()) {
            // Weit aus dem Feld gezogen entfernt den Punkt.
            if !g.expand(30.0).contains(m) && pts.len() > 2 && i > 0 && i + 1 < pts.len() {
                pts.remove(i);
                held = None;
                changed = true;
            } else {
                let lo = if i > 0 { pts[i - 1][0] + 1.0 } else { 0.0 };
                let hi = pts.get(i + 1).map_or(255.0, |q| q[0] - 1.0);
                let n = [v[0].clamp(lo.min(hi), hi.max(lo)), v[1]];
                changed |= pts[i] != n;
                pts[i] = n;
            }
        }
    } else {
        held = None;
    }
    if s.secondary_clicked() {
        if let Some(m) = s.hover_pos().or_else(|| ui.input(|i| i.pointer.latest_pos())) {
            if let Some(i) = pts.iter().position(|q| to(*q).distance(m) < 10.0).filter(|_| pts.len() > 2) {
                pts.remove(i);
                changed = true;
            }
        }
    }
    ui.data_mut(|d| d.insert_temp(id, held));
    let col = channel_color(ch);
    let lut = curve_lut(pts);
    p.add(Shape::line((0..256).map(|i| to([i as f32, lut[i] * 255.0])).collect(), Stroke::new(1.8, col)));
    for (i, q) in pts.iter().enumerate() {
        p.circle(to(*q), 4.5, if held == Some(i) { k.accent } else { k.panel2 }, Stroke::new(1.5, col));
    }
    changed
}

/// Zeigt die Regler einer Korrektur. Gibt an, ob sich etwas geändert hat.
pub fn adjust_ui(ui: &mut Ui, a: &mut Adjustment, hist: Option<&Hist>, st: &mut UiState, error: &mut Option<String>) -> bool {
    let k = tk();
    let mut ch = false;
    let s = |ui: &mut Ui, n: &str, v: &mut f32, lo: f32, hi: f32, u: &str| slider(ui, n, v, lo..=hi, u).changed();
    match a {
        Adjustment::BrightnessContrast { brightness, contrast } => {
            ch |= s(ui, t("Helligkeit", "Brightness"), brightness, -150.0, 150.0, "");
            ch |= s(ui, t("Kontrast", "Contrast"), contrast, -100.0, 100.0, "");
        }
        Adjustment::Levels(l) => {
            channels(ui, &mut st.curve_channel);
            ch |= levels_ui(ui, &mut l[st.curve_channel.min(3)], hist, st.curve_channel);
            if ui.button(t("Zurücksetzen", "Reset")).clicked() {
                *l = Default::default();
                ch = true;
            }
        }
        Adjustment::Curves(c) => {
            channels(ui, &mut st.curve_channel);
            ch |= curve_ui(ui, &mut c[st.curve_channel.min(3)], hist, st.curve_channel);
            ui.horizontal(|ui| {
                if ui.button(t("Zurücksetzen", "Reset")).clicked() {
                    c[st.curve_channel.min(3)] = identity_curve();
                    ch = true;
                }
                for (n, p) in [
                    (t("S-Kurve", "S-Curve"), vec![[0.0, 0.0], [64.0, 48.0], [192.0, 208.0], [255.0, 255.0]]),
                    (t("Heller", "Lighter"), vec![[0.0, 0.0], [128.0, 160.0], [255.0, 255.0]]),
                    (t("Dunkler", "Darker"), vec![[0.0, 0.0], [128.0, 96.0], [255.0, 255.0]]),
                ] {
                    if ui.button(RichText::new(n).size(11.5)).clicked() {
                        c[st.curve_channel.min(3)] = p;
                        ch = true;
                    }
                }
            });
            hint(ui, t("Klick setzt einen Punkt, Herausziehen entfernt ihn.", "Click adds a point, drag it out to remove it."));
        }
        Adjustment::Exposure { exposure, offset, gamma } => {
            ch |= s(ui, t("Belichtung", "Exposure"), exposure, -5.0, 5.0, "EV");
            ch |= s(ui, t("Versatz", "Offset"), offset, -0.5, 0.5, "");
            ch |= s(ui, "Gamma", gamma, 0.1, 4.0, "");
        }
        Adjustment::Vibrance { vibrance, saturation } => {
            ch |= s(ui, t("Dynamik", "Vibrance"), vibrance, -100.0, 100.0, "");
            ch |= s(ui, t("Sättigung", "Saturation"), saturation, -100.0, 100.0, "");
        }
        Adjustment::HueSaturation { ranges, colorize } => {
            let names = [t("Standard", "Master"), t("Rottöne", "Reds"), t("Gelbtöne", "Yellows"), t("Grüntöne", "Greens"), t("Cyantöne", "Cyans"), t("Blautöne", "Blues"), t("Magentatöne", "Magentas")];
            let opts: Vec<(usize, &str)> = names.iter().copied().enumerate().collect();
            if *colorize {
                st.hue_range = 0;
            } else {
                choice(ui, "hue-range", &mut st.hue_range, &opts, 150.0);
            }
            let r = &mut ranges[st.hue_range.min(6)];
            let hue: Vec<Color32> = (0..=12).map(|i| hsl((i as f32 / 12.0 + 0.5) % 1.0, 0.8, 0.5)).collect();
            ch |= slider_ex(ui, t("Farbton", "Hue"), &mut r[0], -180.0..=180.0, "°", false, Some(&hue)).changed();
            ch |= s(ui, t("Sättigung", "Saturation"), &mut r[1], -100.0, 100.0, "");
            ch |= s(ui, t("Helligkeit", "Lightness"), &mut r[2], -100.0, 100.0, "");
            if ui.checkbox(colorize, t("Färben", "Colorize")).changed() {
                ranges[0] = if *colorize { [30.0, 25.0, 0.0] } else { [0.0; 3] };
                ch = true;
            }
        }
        Adjustment::ColorBalance { tones, preserve_luminosity } => {
            ui.horizontal(|ui| {
                for (i, n) in [t("Tiefen", "Shadows"), t("Mitteltöne", "Midtones"), t("Lichter", "Highlights")].iter().enumerate() {
                    ui.selectable_value(&mut st.tone, i, RichText::new(*n).size(11.5));
                }
            });
            let v = &mut tones[st.tone.min(2)];
            for (i, (n, a, b)) in [
                (t("Cyan – Rot", "Cyan – Red"), [0, 190, 200], [230, 60, 60]),
                (t("Magenta – Grün", "Magenta – Green"), [210, 60, 200], [60, 190, 80]),
                (t("Gelb – Blau", "Yellow – Blue"), [230, 210, 50], [70, 100, 240]),
            ]
            .into_iter()
            .enumerate()
            {
                ch |= slider_ex(ui, n, &mut v[i], -100.0..=100.0, "", false, Some(&[rgb(a), Color32::from_gray(130), rgb(b)])).changed();
            }
            ch |= ui.checkbox(preserve_luminosity, t("Luminanz erhalten", "Preserve Luminosity")).changed();
        }
        Adjustment::BlackWhite { weights, tint } => {
            for (i, n) in [t("Rottöne", "Reds"), t("Gelbtöne", "Yellows"), t("Grüntöne", "Greens"), t("Cyantöne", "Cyans"), t("Blautöne", "Blues"), t("Magentatöne", "Magentas")].iter().enumerate() {
                ch |= s(ui, n, &mut weights[i], -200.0, 300.0, "%");
            }
            ui.horizontal(|ui| {
                let mut on = tint.is_some();
                if ui.checkbox(&mut on, t("Farbton", "Tint")).changed() {
                    *tint = on.then_some([225, 211, 179]);
                    ch = true;
                }
                if let Some(c) = tint {
                    ch |= color3_button(ui, c, t("Tonungsfarbe", "Tint color"));
                }
            });
        }
        Adjustment::PhotoFilter { color, density, preserve_luminosity } => {
            ui.horizontal(|ui| {
                ch |= color3_button(ui, color, t("Filterfarbe", "Filter color"));
                for (n, c) in [(t("Warm (85)", "Warming (85)"), [236, 138, 0]), (t("Kalt (80)", "Cooling (80)"), [0, 109, 255]), ("Sepia", [172, 122, 51]), (t("Unterwasser", "Underwater"), [0, 194, 177])] {
                    if swatch(ui, rgb(c), Vec2::splat(20.0), n).on_hover_text(n).clicked() {
                        *color = c;
                        ch = true;
                    }
                }
            });
            ch |= s(ui, t("Dichte", "Density"), density, 1.0, 100.0, "%");
            ch |= ui.checkbox(preserve_luminosity, t("Luminanz erhalten", "Preserve Luminosity")).changed();
        }
        Adjustment::ChannelMixer { rows, monochrome } => {
            if ui.checkbox(monochrome, t("Monochrom", "Monochrome")).changed() {
                if *monochrome {
                    rows[0] = [40.0, 40.0, 20.0, 0.0];
                } else {
                    *rows = [[100.0, 0.0, 0.0, 0.0], [0.0, 100.0, 0.0, 0.0], [0.0, 0.0, 100.0, 0.0]];
                }
                ch = true;
            }
            let mut i = if *monochrome { 0 } else { st.tone.min(2) };
            if !*monochrome {
                choice(ui, "mixer", &mut i, &[(0, t("Ausgabe: Rot", "Output: Red")), (1, t("Ausgabe: Grün", "Output: Green")), (2, t("Ausgabe: Blau", "Output: Blue"))], 140.0);
                st.tone = i;
            }
            for (j, n) in [t("Rot", "Red"), t("Grün", "Green"), t("Blau", "Blue"), t("Konstante", "Constant")].iter().enumerate() {
                ch |= s(ui, n, &mut rows[i][j], -200.0, 200.0, "%");
            }
        }
        Adjustment::SelectiveColor { ranges, absolute } => {
            let names = [
                t("Rottöne", "Reds"), t("Gelbtöne", "Yellows"), t("Grüntöne", "Greens"), t("Cyantöne", "Cyans"), t("Blautöne", "Blues"), t("Magentatöne", "Magentas"), t("Weiß", "Whites"),
                t("Grautöne", "Neutrals"), t("Schwarz", "Blacks"),
            ];
            let opts: Vec<(usize, &str)> = names.iter().copied().enumerate().collect();
            choice(ui, "selective", &mut st.selective, &opts, 150.0);
            let r = &mut ranges[st.selective.min(8)];
            for (i, n) in ["Cyan", "Magenta", t("Gelb", "Yellow"), t("Schwarz", "Black")].iter().enumerate() {
                ch |= s(ui, n, &mut r[i], -100.0, 100.0, "%");
            }
            ch |= ui.checkbox(absolute, t("Absolut", "Absolute")).changed();
        }
        Adjustment::GradientMap { stops, reverse } => {
            if let Some(g) = crate::library::gradient_row(ui, vec2(36.0, 18.0)) {
                *stops = g;
                ch = true;
            }
            ch |= gradient_editor(ui, stops);
            ch |= ui.checkbox(reverse, t("Umkehren", "Reverse")).changed();
        }
        Adjustment::ColorLookup(l) => {
            hint(ui, &l.as_ref().map_or(t("Keine Farbtabelle geladen", "No lookup table loaded").to_string(), |l| l.name.clone()));
            if ui.button(t(".cube-Datei laden …", "Load .cube File…")).clicked() {
                if let Some(p) = rfd::FileDialog::new().add_filter("3D LUT", &["cube", "CUBE"]).pick_file() {
                    let name = p.file_stem().map_or_else(String::new, |s| s.to_string_lossy().into_owned());
                    match std::fs::read_to_string(&p).map_err(|e| e.to_string()).and_then(|s| Lut3D::parse_cube(&name, &s)) {
                        Ok(v) => {
                            *l = Some(Arc::new(v));
                            ch = true;
                        }
                        Err(e) => *error = Some(format!("{} {e}", t("Die Farbtabelle konnte nicht gelesen werden:", "The lookup table could not be read:"))),
                    }
                }
            }
        }
        Adjustment::Clarity { amount } => {
            ch |= s(ui, t("Stärke", "Amount"), amount, -100.0, 100.0, "%");
            hint(ui, t("Hebt Strukturen in den Mitteltönen hervor, negative Werte zeichnen weich.", "Brings out structure in the midtones, negative values soften."));
        }
        Adjustment::Dehaze { amount } => {
            ch |= s(ui, t("Stärke", "Amount"), amount, -100.0, 100.0, "%");
            hint(ui, t("Negative Werte fügen Dunst hinzu.", "Negative values add haze."));
        }
        Adjustment::ShadowsHighlights { shadows, highlights, radius } => {
            ch |= s(ui, t("Tiefen aufhellen", "Lift Shadows"), shadows, 0.0, 100.0, "%");
            ch |= s(ui, t("Lichter abdunkeln", "Recover Highlights"), highlights, 0.0, 100.0, "%");
            ch |= s(ui, t("Radius", "Radius"), radius, 1.0, 200.0, "px");
        }
        Adjustment::Grain { amount, size, roughness, color } => {
            ch |= s(ui, t("Stärke", "Amount"), amount, 0.0, 100.0, "%");
            ch |= s(ui, t("Korngröße", "Grain Size"), size, 1.0, 20.0, "px");
            ch |= s(ui, t("Unregelmäßigkeit", "Roughness"), roughness, 0.0, 100.0, "%");
            ch |= ui.checkbox(color, t("Farbiges Korn", "Colored Grain")).changed();
        }
        Adjustment::Invert => hint(ui, t("Diese Korrektur hat keine Einstellungen.", "This adjustment has no settings.")),
        Adjustment::Posterize { levels } => ch |= s(ui, t("Stufen", "Levels"), levels, 2.0, 64.0, ""),
        Adjustment::Threshold { level } => {
            if let Some(h) = hist {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 60.0), Sense::hover());
                let g = r.shrink2(vec2(6.0, 0.0));
                paint_histogram(ui.painter(), g, h, Some(0));
                ui.painter().vline(g.min.x + g.width() * *level / 255.0, g.y_range(), Stroke::new(1.5, k.accent));
            }
            ch |= s(ui, t("Schwelle", "Threshold Level"), level, 1.0, 255.0, "");
        }
    }
    let _ = (de(), Icon::Info);
    ch
}
fn hsl(h: f32, s: f32, l: f32) -> Color32 {
    let c = pixelflop_core::adjust::hsl_to_rgb([h, s, l]).map(|v| (v * 255.0) as u8);
    rgb(c)
}
