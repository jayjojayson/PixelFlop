//! Bausteine der Oberfläche im Stil von PixelFlop.

use crate::icons::{self, Icon};
use crate::lang::t;
use crate::theme::{BRAND, semibold, tk};
use eframe::egui::*;
use pixelflop_core::adjust::{GradientStop, gradient_at};

/// Symbolknopf ohne Rahmen; aktiv in der Akzentfarbe.
pub fn icon_button(ui: &mut Ui, icon: Icon, size: f32, active: bool, tip: &str) -> Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    paint_icon_button(ui, r, &resp, icon, active);
    let on = ui.is_enabled();
    resp.widget_info(|| WidgetInfo::selected(Role::Button, on, active, tip));
    resp.on_hover_text(tip)
}
pub fn paint_icon_button(ui: &Ui, r: Rect, resp: &Response, icon: Icon, active: bool) {
    let k = tk();
    let p = ui.painter();
    if active {
        p.rect_filled(r, k.rad(0.9), k.soft);
    } else if resp.hovered() && ui.is_enabled() {
        p.rect_filled(r, k.rad(0.9), k.panel3);
    }
    let c = if !ui.is_enabled() {
        k.muted.gamma_multiply(0.5)
    } else if active {
        k.accent2
    } else if resp.hovered() {
        k.text
    } else {
        k.muted
    };
    icons::paint(p, r.shrink(r.width() * 0.2), icon, c);
}

/// Schrift und Zeichen auf der Akzentfarbe. Auf hellem Akzent, etwa bei „Lite Dark“, sind sie dunkel.
fn on_accent() -> Color32 {
    let k = tk();
    if k.accent.intensity() > 0.6 { if k.dark { k.bg } else { Color32::BLACK } } else { Color32::WHITE }
}
/// Farben für Kästchen und Punkte: gefüllt, wenn sie an sind, sonst zart getönt.
fn tint(ui: &mut Ui, full: bool) {
    let k = tk();
    let w = &mut ui.visuals_mut().widgets;
    for (v, glow) in [(&mut w.inactive, 0.0), (&mut w.hovered, 0.12), (&mut w.active, 0.12)] {
        v.bg_fill = if full { k.accent.lerp_to_gamma(k.accent2, glow * 4.0) } else { k.accent.gamma_multiply(0.14 + glow) };
        v.bg_stroke = Stroke::new(1.3, k.accent.gamma_multiply(if full { 1.0 } else { 0.7 }));
        v.fg_stroke = Stroke::new(2.0, on_accent());
    }
    // Die Schrift behält ihre Farbe, nur das Kästchen ist farbig.
    ui.visuals_mut().override_text_color = Some(k.text);
}
/// Kästchen in der Farbe des Themas, überall statt `ui.checkbox`.
pub fn tick(ui: &mut Ui, on: &mut bool, text: impl Into<WidgetText>) -> Response {
    tick_some(ui, on, false, text)
}
/// Dasselbe mit einem Strich, wenn nur ein Teil an ist.
pub fn tick_some(ui: &mut Ui, on: &mut bool, some: bool, text: impl Into<WidgetText>) -> Response {
    ui.scope(|ui| {
        tint(ui, *on || some);
        ui.add(Checkbox::new(on, text.into()).indeterminate(some))
    })
    .inner
}
/// Eins aus mehreren, überall statt `ui.radio`.
pub fn dot(ui: &mut Ui, on: bool, text: impl Into<WidgetText>) -> Response {
    ui.scope(|ui| {
        tint(ui, on);
        ui.add(RadioButton::new(on, text.into()))
    })
    .inner
}
/// Dasselbe für einen Wert, der beim Anklicken gesetzt wird.
pub fn dot_value<T: PartialEq>(ui: &mut Ui, v: &mut T, x: T, text: impl Into<WidgetText>) -> Response {
    let mut r = dot(ui, *v == x, text);
    if r.clicked() && *v != x {
        *v = x;
        r.mark_changed();
    }
    r
}

/// Hauptknopf eines Dialogs.
pub fn primary(ui: &mut Ui, text: &str) -> Response {
    let k = tk();
    let ink = if k.gradient { Color32::WHITE } else { on_accent() };
    let g = ui.painter().layout_no_wrap(text.into(), semibold(12.5), ink);
    let (r, resp) = ui.allocate_exact_size(vec2((g.size().x + 28.0).max(84.0), 29.0 * k.density.max(0.9)), Sense::click());
    let on = ui.is_enabled();
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, on, text));
    let p = ui.painter();
    let round = k.rad(0.85);
    if k.gradient {
        brand_rect(p, r, round, if resp.hovered() { 1.0 } else { 0.88 });
    } else {
        p.rect_filled(r, round, if resp.hovered() { k.accent2 } else { k.accent });
    }
    if resp.has_focus() {
        p.rect_stroke(r.expand(2.0), round, Stroke::new(1.5, k.accent2), StrokeKind::Outside);
    }
    p.galley(r.center() - g.size() / 2.0, g, ink);
    resp
}

/// Fläche mit dem blau-violetten Teil des Logo-Verlaufs.
pub fn brand_rect(p: &Painter, r: Rect, round: CornerRadius, light: f32) {
    let steps = 24;
    let rad = (round.nw as f32).min(r.height() / 2.0).min(r.width() / 2.0);
    let col = |t: f32| BRAND[1].lerp_to_gamma(BRAND[2], t).gamma_multiply(light).to_opaque();
    // Runde Enden als eigene Flächen, dazwischen ein weicher Verlauf.
    let (a, b) = (r.min.x + rad, r.max.x - rad);
    let clip = p.clip_rect();
    p.with_clip_rect(clip.intersect(r.expand(2.0).with_max_x(a))).rect_filled(r, rad, col(0.0));
    p.with_clip_rect(clip.intersect(r.expand(2.0).with_min_x(b))).rect_filled(r, rad, col(1.0));
    let mut m = Mesh::default();
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let x = a + (b - a) * t;
        m.colored_vertex(pos2(x, r.min.y), col(t));
        m.colored_vertex(pos2(x, r.max.y), col(t));
        if i > 0 {
            let n = i * 2;
            m.add_triangle(n - 2, n - 1, n);
            m.add_triangle(n - 1, n, n + 1);
        }
    }
    p.add(m);
}

/// „PixelFlop“ mit Verlauf im zweiten Wortteil.
pub fn wordmark(ui: &mut Ui, size: f32) {
    let k = tk();
    let p = ui.painter().clone();
    let a = p.layout_no_wrap("Pixel".into(), semibold(size), k.text);
    let letters = ["F", "l", "o", "p"].map(|s| p.layout_no_wrap(s.into(), semibold(size), Color32::WHITE));
    let w = a.size().x + letters.iter().map(|g| g.size().x).sum::<f32>();
    let (r, _) = ui.allocate_exact_size(vec2(w, a.size().y), Sense::hover());
    let mut x = r.min.x + a.size().x;
    p.galley(r.min, a, k.text);
    for (i, g) in letters.into_iter().enumerate() {
        let gw = g.size().x;
        p.galley_with_override_text_color(pos2(x, r.min.y), g, BRAND[1].lerp_to_gamma(BRAND[3], i as f32 / 3.0));
        x += gw;
    }
}

pub fn checker(p: &Painter, r: Rect, cell: f32) {
    let k = tk();
    let p = p.with_clip_rect(r.intersect(p.clip_rect()));
    p.rect_filled(r, 0.0, k.check1);
    let (nx, ny) = ((r.width() / cell).ceil() as i32, (r.height() / cell).ceil() as i32);
    for y in 0..ny {
        for x in 0..nx {
            if (x + y) % 2 == 1 {
                p.rect_filled(Rect::from_min_size(r.min + vec2(x as f32, y as f32) * cell, Vec2::splat(cell)), 0.0, k.check2);
            }
        }
    }
}

/// Schachbrett in einem beliebig gedrehten Viereck.
pub fn checker_quad(p: &Painter, q: [Pos2; 4], cell: f32) {
    let k = tk();
    let id = Id::unique(("checker", k.check1, k.check2));
    let tex = p.ctx().data(|d| d.get_temp::<TextureHandle>(id)).unwrap_or_else(|| {
        let o = TextureOptions { wrap_mode: TextureWrapMode::Repeat, ..TextureOptions::NEAREST };
        let t = p.ctx().load_texture("checker", ColorImage::new([2, 2], vec![k.check1, k.check2, k.check2, k.check1]), o);
        p.ctx().data_mut(|d| d.insert_temp(id, t.clone()));
        t
    });
    let mut m = Mesh::with_texture(tex.id());
    for c in q {
        let u = (c - q[0]) / (cell * 2.0);
        m.vertices.push(epaint::Vertex { pos: c, uv: pos2(u.x, u.y), color: Color32::WHITE });
    }
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    p.add(m);
}

pub fn c32(c: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3])
}
pub fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

/// Farbfeld zum Anklicken.
pub fn swatch(ui: &mut Ui, c: Color32, size: Vec2, name: &str) -> Response {
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    let k = tk();
    let on = ui.is_enabled();
    resp.widget_info(|| WidgetInfo::labeled(Role::ColorWell, on, name));
    if c.a() < 255 {
        checker(ui.painter(), r, 5.0);
    }
    let round = k.rad(0.45);
    ui.painter().rect(r, round, c, Stroke::new(if resp.hovered() { 2.0 } else { 1.0 }, if resp.hovered() { k.accent } else { k.border2 }), StrokeKind::Inside);
    resp
}

/// Farbknopf mit aufklappbarem Farbwähler. Gibt an, ob sich die Farbe geändert hat.
pub fn color_button(ui: &mut Ui, c: &mut [u8; 4], alpha: bool, name: &str) -> bool {
    let resp = swatch(ui, c32(*c), vec2(34.0, 22.0 * tk().density), name).on_hover_text(name);
    let mut changed = false;
    Popup::from_toggle_button_response(&resp).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.set_width(210.0);
        changed = crate::panels::color::picker(ui, c, 120.0, alpha);
    });
    changed
}
pub fn color3_button(ui: &mut Ui, c: &mut [u8; 3], name: &str) -> bool {
    let mut v = [c[0], c[1], c[2], 255];
    let ch = color_button(ui, &mut v, false, name);
    if ch {
        *c = [v[0], v[1], v[2]];
    }
    ch
}

/// Beschrifteter Regler über die ganze Breite: Name und Wert oben, Schiene darunter.
pub fn slider(ui: &mut Ui, name: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>, unit: &str) -> Response {
    slider_ex(ui, name, v, range, unit, false, None)
}
pub fn slider_log(ui: &mut Ui, name: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>, unit: &str) -> Response {
    slider_ex(ui, name, v, range, unit, true, None)
}
pub fn slider_ex(ui: &mut Ui, name: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>, unit: &str, log: bool, rail: Option<&[Color32]>) -> Response {
    let k = tk();
    let (lo, hi) = (*range.start(), *range.end());
    let dec = if hi - lo <= 10.0 { 2 } else { usize::from(hi - lo <= 50.0) };
    let w = ui.available_width();
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        let mut resp = ui
            .horizontal(|ui| {
                ui.set_width(w);
                let l = ui.label(RichText::new(name).color(k.muted).size(11.5));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().interact_size.y = 18.0;
                    ui.spacing_mut().button_padding = vec2(5.0, 1.0);
                    ui.add(DragValue::new(v).range(lo..=hi).speed((hi - lo) / 300.0).max_decimals(dec).suffix(if unit.is_empty() { String::new() } else { format!(" {unit}") }).update_while_editing(false)).labelled_by(l.id)
                })
                .inner
            })
            .inner;
        let (r, s) = ui.allocate_exact_size(vec2(w, 14.0), Sense::click_and_drag());
        let to = |v: f32| if log { ((v - lo + 1.0).ln() / (hi - lo + 1.0).ln()).clamp(0.0, 1.0) } else { ((v - lo) / (hi - lo)).clamp(0.0, 1.0) };
        let inner = r.shrink2(vec2(6.0, 0.0));
        if let Some(p) = s.interact_pointer_pos() {
            let t = ((p.x - inner.min.x) / inner.width()).clamp(0.0, 1.0);
            let n = if log { ((hi - lo + 1.0).ln() * t).exp() - 1.0 + lo } else { lo + (hi - lo) * t };
            let q = 10f32.powi(dec as i32);
            let n = ((n * q).round() / q).clamp(lo, hi);
            if n != *v {
                *v = n;
                resp.mark_changed();
            }
        }
        let p = ui.painter();
        let bar = Rect::from_center_size(inner.center(), vec2(inner.width(), 4.0));
        let x = inner.min.x + inner.width() * to(*v);
        if let Some(cols) = rail {
            h_gradient(p, bar, cols);
        } else {
            p.rect_filled(bar, 2.0, k.panel3);
            // Von der Null aus füllen, wenn der Bereich beide Vorzeichen hat.
            let x0 = inner.min.x + inner.width() * if lo < 0.0 && hi > 0.0 { to(0.0) } else { 0.0 };
            p.rect_filled(Rect::from_x_y_ranges(x0.min(x)..=x0.max(x), bar.y_range()), 2.0, k.accent.gamma_multiply(if ui.is_enabled() { 1.0 } else { 0.4 }));
        }
        let knob = if s.dragged() || s.hovered() { 6.5 } else { 5.5 };
        p.circle(pos2(x, inner.center().y), knob, if k.dark { Color32::WHITE } else { k.panel2 }, Stroke::new(1.5, if rail.is_some() { k.border2 } else { k.accent }));
        resp |= s;
        resp
    })
    .inner
}

pub fn h_gradient(p: &Painter, r: Rect, cols: &[Color32]) {
    let mut m = Mesh::default();
    let n = cols.len().max(2) - 1;
    for (i, c) in cols.iter().enumerate() {
        let x = r.min.x + r.width() * i as f32 / n as f32;
        m.colored_vertex(pos2(x, r.min.y), *c);
        m.colored_vertex(pos2(x, r.max.y), *c);
        if i > 0 {
            let j = i as u32 * 2;
            m.add_triangle(j - 2, j - 1, j);
            m.add_triangle(j - 1, j, j + 1);
        }
    }
    p.add(m);
}

pub fn gradient_bar(ui: &mut Ui, stops: &[GradientStop], size: Vec2, name: &str) -> Response {
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    let on = ui.is_enabled();
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, on, name));
    paint_gradient(ui.painter(), r, stops);
    let k = tk();
    ui.painter().rect_stroke(r, 2.0, Stroke::new(1.0, if resp.hovered() { k.accent } else { k.border2 }), StrokeKind::Outside);
    resp.on_hover_text(name)
}
pub fn paint_gradient(p: &Painter, r: Rect, stops: &[GradientStop]) {
    if stops.iter().any(|s| s.color[3] < 255) {
        checker(p, r, 5.0);
    }
    let cols: Vec<_> = (0..=40).map(|i| c32(gradient_at(stops, i as f32 / 40.0).map(|v| (v * 255.0 + 0.5) as u8))).collect();
    h_gradient(p, r, &cols);
}

/// Verlaufseditor: Marken ziehen, Klick auf die Leiste fügt hinzu, Rechtsklick entfernt.
pub fn gradient_editor(ui: &mut Ui, stops: &mut Vec<GradientStop>) -> bool {
    let k = tk();
    let mut changed = false;
    let w = ui.available_width().min(420.0);
    let (r, resp) = ui.allocate_exact_size(vec2(w, 40.0), Sense::click());
    let bar = Rect::from_min_size(r.min + vec2(7.0, 0.0), vec2(w - 14.0, 22.0));
    paint_gradient(ui.painter(), bar, stops);
    ui.painter().rect_stroke(bar, 3.0, Stroke::new(1.0, k.border2), StrokeKind::Outside);
    let id = ui.scope_id().with("stop");
    let mut sel: usize = ui.data(|d| d.get_temp(id)).unwrap_or(0).min(stops.len().saturating_sub(1));
    if resp.clicked() {
        if let Some(p) = resp.interact_pointer_pos() {
            let t = ((p.x - bar.min.x) / bar.width()).clamp(0.0, 1.0);
            let c = gradient_at(stops, t).map(|v| (v * 255.0 + 0.5) as u8);
            let i = stops.iter().position(|s| s.pos > t).unwrap_or(stops.len());
            stops.insert(i, GradientStop { pos: t, color: c });
            sel = i;
            changed = true;
        }
    }
    let mut remove = None;
    for i in 0..stops.len() {
        let x = bar.min.x + bar.width() * stops[i].pos;
        let h = Rect::from_center_size(pos2(x, bar.max.y + 9.0), vec2(13.0, 15.0));
        let s = ui.interact(h, id.with(i), Sense::click_and_drag());
        if s.clicked() || s.drag_started() {
            sel = i;
        }
        if s.dragged() {
            if let Some(p) = s.interact_pointer_pos() {
                let lo = if i > 0 { stops[i - 1].pos } else { 0.0 };
                let hi = stops.get(i + 1).map_or(1.0, |s| s.pos);
                stops[i].pos = ((p.x - bar.min.x) / bar.width()).clamp(lo, hi);
                changed = true;
            }
        }
        if s.secondary_clicked() && stops.len() > 2 {
            remove = Some(i);
        }
        let c = stops[i].color;
        ui.painter().rect(h.shrink(1.0), 3.0, Color32::from_rgb(c[0], c[1], c[2]), Stroke::new(if sel == i { 2.0 } else { 1.0 }, if sel == i { k.accent } else { k.border2 }), StrokeKind::Outside);
    }
    ui.horizontal(|ui| {
        if let Some(s) = stops.get_mut(sel) {
            changed |= color_button(ui, &mut s.color, true, crate::lang::t("Farbe der Marke", "Stop color"));
            let mut p = s.pos * 100.0;
            if ui.add(DragValue::new(&mut p).range(0.0..=100.0).suffix(" %").max_decimals(0)).changed() {
                s.pos = p / 100.0;
                changed = true;
                stops.sort_by(|a, b| a.pos.total_cmp(&b.pos));
            }
        }
        if stops.len() > 2 && icon_button(ui, Icon::Trash, 24.0, false, crate::lang::t("Marke entfernen", "Remove stop")).clicked() {
            remove = Some(sel);
        }
    });
    if let Some(i) = remove {
        stops.remove(i);
        sel = 0;
        changed = true;
    }
    ui.data_mut(|d| d.insert_temp(id, sel));
    changed
}

thread_local! {
    static STACKED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
/// Solange `f` läuft, stehen die Felder der Optionsleiste untereinander, Zahlen als Schieberegler.
pub fn stacked<R>(f: impl FnOnce() -> R) -> R {
    let old = STACKED.replace(true);
    let r = f();
    STACKED.set(old);
    r
}
pub fn is_stacked() -> bool {
    STACKED.get()
}
/// Zahlenfeld der Optionsleiste. Im Rechtsklick-Menü ein Schieberegler, außer bei Bereichen, die dafür zu weit sind.
pub fn number(ui: &mut Ui, label: &str, v: &mut f32, r: std::ops::RangeInclusive<f32>, unit: &str, dec: usize) -> bool {
    let (lo, hi) = (*r.start(), *r.end());
    if is_stacked() && hi - lo <= 4000.0 {
        return slider_ex(ui, label, v, r, unit, lo >= 0.0 && hi >= 300.0, None).changed();
    }
    let speed = (hi - lo).min(1000.0) / 300.0;
    let add = |ui: &mut Ui| {
        ui.label(RichText::new(label).color(tk().muted).size(11.5));
        ui.add(DragValue::new(v).range(r).speed(speed).max_decimals(dec).suffix(if unit.is_empty() { String::new() } else { format!(" {unit}") }).update_while_editing(false)).on_hover_text(label).changed()
    };
    if is_stacked() { ui.horizontal(add).inner } else { add(ui) }
}
/// Knöpfe, die auch im Rechtsklick-Menü nebeneinander stehen.
pub fn in_row<R>(ui: &mut Ui, f: impl FnOnce(&mut Ui) -> R) -> R {
    if is_stacked() { ui.horizontal_wrapped(f).inner } else { f(ui) }
}

/// Auswahlfeld für kleine Aufzählungen.
pub fn choice<T: PartialEq + Copy>(ui: &mut Ui, id: &str, v: &mut T, opts: &[(T, &str)], width: f32) -> bool {
    if is_stacked() {
        return crate::quick::chips(ui, v, opts);
    }
    let cur = opts.iter().find(|o| o.0 == *v).map_or("", |o| o.1);
    let mut changed = false;
    ComboBox::from_id_salt(id).width(width).selected_text(cur).show_ui(ui, |ui| {
        for (o, n) in opts {
            changed |= ui.selectable_value(v, *o, *n).changed();
        }
    });
    changed
}

/// Schriftliste mit Suche. `first` ist ein Eintrag ohne eigene Schrift, gemeldet als leerer Name.
pub fn font_button(ui: &mut Ui, id: &str, cur: &str, width: f32, first: Option<&str>, list: &[String]) -> Option<String> {
    let mut res = None;
    let b = ui.add(Button::new(RichText::new(cur).size(12.0)).min_size(vec2(width, 0.0)).truncate()).on_hover_text(t("Schriftfamilie", "Font family"));
    let sid = Id::unique(id);
    Popup::from_toggle_button_response(&b).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.set_width(230.0);
        let mut q: String = ui.data(|d| d.get_temp(sid)).unwrap_or_default();
        let e = ui.add(TextEdit::singleline(&mut q).hint_text(t("Schrift suchen", "Search fonts")).desired_width(f32::INFINITY));
        if b.clicked() {
            q.clear();
            e.request_focus();
        }
        let low = q.to_lowercase();
        let v: Vec<&str> = first.into_iter().chain(list.iter().map(|s| s.as_str())).filter(|f| f.to_lowercase().contains(&low)).collect();
        ScrollArea::vertical().max_height(300.0).show_rows(ui, 20.0, v.len(), |ui, r| {
            ui.set_width(ui.available_width());
            for f in &v[r] {
                if ui.selectable_label(*f == cur, *f).clicked() {
                    res = Some(if Some(*f) == first { String::new() } else { f.to_string() });
                    ui.close();
                }
            }
        });
        ui.data_mut(|d| d.insert_temp(sid, q));
    });
    res
}

pub fn section(ui: &mut Ui, text: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(text).font(semibold(11.5)).color(tk().text));
}
pub fn hint(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).color(tk().muted).size(11.5));
}

/// Kleine senkrechte Trennlinie für Leisten.
pub fn vline(ui: &mut Ui) {
    if is_stacked() {
        ui.add_space(3.0);
        return;
    }
    let (r, _) = ui.allocate_exact_size(vec2(9.0, 20.0), Sense::hover());
    ui.painter().vline(r.center().x, r.y_range(), Stroke::new(1.0, tk().border));
}
