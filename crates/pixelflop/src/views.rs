//! Ansicht drehen und spiegeln, mehrere Bilder nebeneinander und Mustervorschau.

use crate::app::App;
use crate::canvas::Map;
use crate::doc::View;
use crate::lang::{de, loc, t};
use crate::more::Extra;
use crate::theme::{semibold, tk};
use eframe::egui::*;
use pixelflop_core::color::Vision;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Split {
    #[default]
    Off,
    Columns,
    Rows,
    Grid,
}
struct Window {
    uid: u64,
    view: Option<View>,
}
/// Fenster nebeneinander. Das aktive arbeitet mit der Ansicht seines Bildes, die übrigen merken sich ihre eigene.
#[derive(Default)]
pub struct Windows {
    pub split: Split,
    list: Vec<Window>,
    cur: usize,
    /// Zoom, Lage und Drehung gelten für alle.
    pub linked: bool,
}
impl Windows {
    pub fn len(&self) -> usize {
        self.list.len()
    }
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }
    pub fn cur(&self) -> usize {
        self.cur
    }
}

const MOST: usize = 6;

/// Teilt eine Fläche in `n` Felder.
fn fields(r: Rect, n: usize, how: Split, gap: f32) -> Vec<Rect> {
    let cols = match how {
        Split::Off => return vec![r],
        Split::Columns => n,
        Split::Rows => 1,
        Split::Grid => (n as f32).sqrt().ceil() as usize,
    };
    let rows = n.div_ceil(cols);
    let h = (r.height() - gap * (rows - 1) as f32) / rows as f32;
    (0..n)
        .map(|i| {
            let (x, y) = (i % cols, i / cols);
            // Eine unvollständige letzte Reihe füllt die ganze Breite.
            let here = if y + 1 == rows { n - y * cols } else { cols };
            let w = (r.width() - gap * (here - 1) as f32) / here as f32;
            Rect::from_min_size(r.min + vec2(x as f32 * (w + gap), y as f32 * (h + gap)), vec2(w, h))
        })
        .collect()
}

impl View {
    /// Strecke auf dem Schirm in physischen Pixeln als Strecke im Bild.
    pub fn back(&self, d: Vec2) -> [f32; 2] {
        let (s, c) = self.angle.sin_cos();
        let (x, y) = ((d.x * c + d.y * s) / self.zoom, (d.y * c - d.x * s) / self.zoom);
        [if self.flip { -x } else { x }, y]
    }
    /// Schiebt das Bild unter dem Zeiger mit.
    pub fn pan(&mut self, d: Vec2) {
        let v = self.back(d);
        self.center = [self.center[0] - v[0], self.center[1] - v[1]];
    }
    /// Zoomt so, dass der Punkt `off` neben der Mitte stehen bleibt.
    pub fn zoom_at(&mut self, z: f32, off: Vec2) {
        let a = self.back(off);
        self.zoom = z.clamp(0.01, 64.0);
        let b = self.back(off);
        self.center = [self.center[0] + a[0] - b[0], self.center[1] + a[1] - b[1]];
    }
    /// Rad, Trackpad und Zoomgeste.
    pub fn navigate(&mut self, ui: &Ui, rect: Rect, size: [f32; 2]) {
        let (scroll, zoom, at, alt, touch) = ui.input(|i| (i.smooth_scroll_delta(), i.zoom_delta(), i.pointer.hover_pos(), i.modifiers.alt, i.multi_touch()));
        let ppp = ui.pixels_per_point();
        if let Some(m) = touch {
            self.pan(m.translation_delta * ppp);
            self.zoom_at(self.zoom * m.zoom_delta, (m.center_pos - rect.center()) * ppp);
            self.center = [0, 1].map(|i| self.center[i].clamp(-size[i] * 0.5, size[i] * 1.5));
            return;
        }
        let off = (at.unwrap_or(rect.center()) - rect.center()) * ppp;
        if zoom != 1.0 {
            self.zoom_at(self.zoom * zoom, off);
        } else if alt && scroll.y != 0.0 {
            self.zoom_at(self.zoom * (scroll.y / 160.0).exp(), off);
        } else if scroll != Vec2::ZERO {
            self.pan(scroll * ppp);
        }
        // Das Bild darf nicht ganz aus dem Fenster wandern.
        self.center = [0, 1].map(|i| self.center[i].clamp(-size[i] * 0.5, size[i] * 1.5));
    }
    /// Dreht um den Punkt `off` neben der Mitte.
    pub fn turn_at(&mut self, angle: f32, off: Vec2) {
        let a = self.back(off);
        self.angle = tidy(angle);
        let b = self.back(off);
        self.center = [self.center[0] + a[0] - b[0], self.center[1] + a[1] - b[1]];
    }
    /// Drehgeste mit zwei Fingern. Kleine Drehungen beim Zoomen zählen nicht, gerade Lagen rasten ein.
    pub fn twist(&mut self, ui: &Ui, rect: Rect, t: &mut Twist) {
        let (d, now, at, touch) = ui.input(|i| (i.rotation_delta(), i.time, i.pointer.hover_pos(), i.multi_touch()));
        if d == 0.0 {
            return;
        }
        // Auf dem Touchbildschirm endet die Geste mit den Fingern, auf dem Trackpad nach einer kurzen Pause.
        let start = touch.map(|m| m.start_time);
        if start != t.start || start.is_none() && now - t.last > 0.4 {
            *t = Twist { last: now, start, sum: 0.0, raw: None };
        }
        (t.last, t.sum) = (now, t.sum + d);
        let raw = match t.raw {
            Some(r) => r + d,
            None if t.sum.abs() > 0.15 => self.angle + d,
            None => return,
        };
        t.raw = Some(raw);
        let right = (raw / std::f32::consts::FRAC_PI_2).round() * std::f32::consts::FRAC_PI_2;
        let at = touch.map(|m| m.center_pos).or(at).unwrap_or(rect.center());
        self.turn_at(if (raw - right).abs() < 0.06 { right } else { raw }, (at - rect.center()) * ui.pixels_per_point());
    }
}
/// Zustand der Drehgeste.
#[derive(Clone, Copy, Default)]
pub struct Twist {
    last: f64,
    start: Option<f64>,
    sum: f32,
    /// Winkel ohne Einrasten, sobald die Geste greift.
    raw: Option<f32>,
}
/// Geste mit mehreren Fingern.
#[derive(Clone, Copy)]
pub struct Fingers {
    pub since: f64,
    pub most: usize,
    /// Zurückgelegter Weg, um Antippen zu erkennen.
    pub way: f32,
}

impl App {
    pub fn view_cmd(&mut self, x: Extra) {
        let turn = |a: &mut App, d: f32| {
            if let Some(v) = a.dm().and_then(|d| d.view.as_mut()) {
                v.angle = tidy(v.angle + d.to_radians());
            }
        };
        match x {
            Extra::TurnCw => turn(self, 15.0),
            Extra::TurnCcw => turn(self, -15.0),
            Extra::TurnReset => {
                if let Some(v) = self.dm().and_then(|d| d.view.as_mut()) {
                    (v.angle, v.flip) = (0.0, false);
                }
            }
            Extra::MirrorView => {
                if let Some(v) = self.dm().and_then(|d| d.view.as_mut()) {
                    // Um die Mitte des Fensters gespiegelt, also auch mit umgekehrter Drehung.
                    v.flip ^= true;
                    v.angle = tidy(-v.angle);
                }
            }
            Extra::Repeat => {
                if let Some(d) = self.dm() {
                    d.repeat ^= true;
                }
            }
            Extra::Vision(i) => {
                if let (Some(v), Some(d)) = (Vision::ALL.get(i).copied(), self.dm()) {
                    d.vision = if d.vision == v { Vision::Normal } else { v };
                    d.touch_all();
                }
            }
            Extra::TileOff => self.split(Split::Off),
            Extra::TileColumns => self.split(Split::Columns),
            Extra::TileRows => self.split(Split::Rows),
            Extra::TileGrid => self.split(Split::Grid),
            Extra::NewWindow => {
                let Some((uid, view)) = self.d().map(|d| (d.uid, d.view)) else { return };
                self.sync_windows();
                if self.wins.is_empty() {
                    self.wins.list.push(Window { uid, view });
                    self.wins.cur = 0;
                }
                if self.wins.len() >= MOST {
                    self.toast(t("Mehr Fenster passen nicht nebeneinander.", "No more windows fit side by side."));
                    return;
                }
                let at = self.wins.cur + 1;
                self.wins.list.insert(at, Window { uid, view });
                if self.wins.split == Split::Off {
                    self.wins.split = Split::Columns;
                }
            }
            Extra::LinkViews => self.wins.linked ^= true,
            _ => {}
        }
    }
    pub fn view_mark(&self, x: Extra) -> Option<bool> {
        let d = self.d();
        Some(match x {
            Extra::MirrorView => d.and_then(|d| d.view).is_some_and(|v| v.flip),
            Extra::Repeat => d.is_some_and(|d| d.repeat),
            Extra::Vision(i) => d.is_some_and(|d| Vision::ALL.get(i) == Some(&d.vision)),
            Extra::TileOff => self.wins.split == Split::Off,
            Extra::TileColumns => self.wins.split == Split::Columns,
            Extra::TileRows => self.wins.split == Split::Rows,
            Extra::TileGrid => self.wins.split == Split::Grid,
            Extra::LinkViews => self.wins.linked,
            _ => return None,
        })
    }

    /// Verteilt die offenen Bilder auf Fenster.
    fn split(&mut self, how: Split) {
        self.sync_windows();
        self.wins.split = how;
        if how == Split::Off {
            self.wins.list.clear();
            self.wins.cur = 0;
            return;
        }
        if self.wins.is_empty() {
            let Some(uid) = self.d().map(|d| d.uid) else { return };
            self.wins.list.push(Window { uid, view: None });
            self.wins.cur = 0;
        }
        for d in &self.docs {
            if self.wins.list.len() < MOST && !self.wins.list.iter().any(|w| w.uid == d.uid) {
                self.wins.list.push(Window { uid: d.uid, view: d.view.map(|v| View { fit: true, ..v }) });
            }
        }
        for (i, w) in self.wins.list.iter_mut().enumerate() {
            if let Some(v) = &mut w.view {
                v.fit = true;
            }
            if i == self.wins.cur {
                if let Some(v) = self.docs.iter_mut().find(|d| d.uid == w.uid).and_then(|d| d.view.as_mut()) {
                    v.fit = true;
                }
            }
        }
        if self.wins.len() < 2 {
            self.toast(t("Öffne ein zweites Bild oder wähle „Neues Fenster“ für dasselbe Bild.", "Open a second image or choose “New Window” for the same image."));
        }
    }
    /// Bringt die Fenster mit den offenen Bildern in Einklang.
    fn sync_windows(&mut self) {
        let Some(uid) = self.d().map(|d| d.uid) else {
            self.wins.list.clear();
            return;
        };
        let w = &mut self.wins;
        let mine = w.list.get(w.cur).map(|x| x.uid);
        let mut at = w.cur;
        let docs = &self.docs;
        let mut i = 0;
        w.list.retain(|x| {
            let keep = docs.iter().any(|d| d.uid == x.uid);
            if !keep && i < w.cur {
                at -= 1;
            }
            i += 1;
            keep
        });
        w.cur = at.min(w.list.len().saturating_sub(1));
        // Kacheln geschlossener Fenster freigeben.
        let n = w.list.len().max(1);
        self.docs.iter_mut().for_each(|d| d.tiles.only(n));
        if w.list.is_empty() || w.list[w.cur].uid == uid {
            return;
        }
        // Ein anderes Bild wurde gewählt: sein Fenster nach vorn, sonst übernimmt es das aktive.
        if let Some(i) = w.list.iter().position(|x| x.uid == uid) {
            if let Some(d) = self.docs.iter().find(|d| Some(d.uid) == mine) {
                w.list[w.cur].view = d.view;
            }
            w.cur = i;
            let v = w.list[i].view;
            if let (Some(v), Some(d)) = (v, self.dm()) {
                d.view = Some(v);
            }
        } else {
            let c = w.cur;
            w.list[c] = Window { uid, view: None };
        }
    }
    fn focus_window(&mut self, i: usize) {
        self.finish_modes();
        let c = self.wins.cur;
        let old = self.wins.list.get(c).map(|w| w.uid);
        if let (Some(uid), Some(v)) = (old, self.d().map(|d| d.view)) {
            if self.d().is_some_and(|d| d.uid == uid) {
                self.wins.list[c].view = v;
            }
        }
        let Some((uid, view)) = self.wins.list.get(i).map(|w| (w.uid, w.view)) else { return };
        self.wins.cur = i;
        if let Some(at) = self.docs.iter().position(|d| d.uid == uid) {
            self.cur = at;
            self.docs[at].view = view;
        }
        if self.tool == crate::tools::Tool::Crop {
            self.start_crop();
        }
    }

    /// Die Arbeitsfläche: ein Fenster oder mehrere.
    pub fn work_area(&mut self, ui: &mut Ui) {
        self.sync_windows();
        if self.wins.split == Split::Off || self.wins.len() < 2 {
            self.canvas(ui);
            return;
        }
        let k = tk();
        let area = ui.available_rect_before_wrap();
        ui.allocate_rect(area, Sense::hover());
        let list = fields(area, self.wins.len(), self.wins.split, 4.0);
        let mut focus = None;
        let head = 22.0 * k.density;
        for (i, r) in list.iter().enumerate() {
            let on = i == self.wins.cur;
            let bar = r.with_max_y(r.min.y + head);
            let body = r.with_min_y(r.min.y + head);
            let uid = self.wins.list[i].uid;
            let zoom = if on { self.d().and_then(|d| d.view) } else { self.wins.list[i].view };
            let title = self.docs.iter().find(|d| d.uid == uid).map_or(String::new(), |d| d.title.clone());
            ui.painter().rect_filled(bar, 0.0, if on { k.soft } else { k.bar2 });
            let text = format!("{title} · {:.0} %", zoom.map_or(100.0, |v| v.zoom * 100.0));
            let s = ui.interact(bar, ui.scope_id().with(("window", i)), Sense::click());
            s.widget_info(|| WidgetInfo::selected(Role::Button, true, on, &text));
            ui.painter().with_clip_rect(bar.with_max_x(bar.max.x - 26.0)).text(bar.left_center() + vec2(10.0, 0.0), Align2::LEFT_CENTER, &text, if on { semibold(11.5) } else { FontId::proportional(11.5) }, if on { k.text } else { k.muted });
            let xr = Rect::from_center_size(bar.right_center() - vec2(13.0, 0.0), Vec2::splat(18.0));
            let x = ui.interact(xr, s.id.with("x"), Sense::click()).on_hover_text(t("Fenster schließen", "Close Window"));
            crate::widgets::paint_icon_button(ui, xr, &x, crate::icons::Icon::Close, false);
            if x.clicked() && self.dialog.is_none() {
                focus = Some((i, true));
            } else if s.clicked() && !on {
                focus = Some((i, false));
            }
            let mut ui = ui.new_child(UiBuilder::new().max_rect(body).id_salt(("canvas", i)));
            ui.set_clip_rect(body.intersect(ui.clip_rect()));
            if on {
                self.canvas(&mut ui);
                ui.painter().rect_stroke(*r, 0.0, Stroke::new(1.0, k.accent), StrokeKind::Inside);
            } else if self.side_window(&mut ui, i, body) {
                focus = Some((i, false));
            }
        }
        if self.wins.linked {
            self.link_views();
        }
        match focus {
            Some((i, false)) => self.focus_window(i),
            Some((i, true)) => {
                if i == self.wins.cur {
                    self.focus_window(if i > 0 { i - 1 } else { 1 });
                }
                self.wins.list.remove(i);
                if self.wins.cur > i {
                    self.wins.cur -= 1;
                }
                if self.wins.len() < 2 {
                    self.split(Split::Off);
                }
            }
            None => {}
        }
    }
    /// Zeichnet ein ruhendes Fenster. `true`, wenn es angeklickt wurde.
    fn side_window(&mut self, ui: &mut Ui, i: usize, rect: Rect) -> bool {
        crate::layout::backdrop(ui.painter(), rect);
        let ppp = ui.pixels_per_point();
        let s = ui.interact(rect, ui.scope_id().with("side"), Sense::click_and_drag());
        let w = &mut self.wins.list[i];
        let Some(d) = self.docs.iter_mut().find(|d| d.uid == w.uid) else { return false };
        let size = [d.doc.width as f32, d.doc.height as f32];
        if w.view.is_none_or(|v| v.fit) {
            w.view = Some(App::fit_view(d, w.view, rect, ppp));
        }
        let Some(v) = &mut w.view else { return false };
        if s.contains_pointer() && self.dialog.is_none() {
            v.navigate(ui, rect, size);
        }
        let map = Map::new(rect, *v, ppp);
        let p = ui.painter().with_clip_rect(rect);
        map.sheet(&p, rect, size, !d.repeat);
        if d.paint(&p, &|q| map.scr(q), map.seen(rect), v.zoom, i + 1) {
            ui.ctx().request_repaint();
        }
        self.dialog.is_none() && s.is_pointer_button_down_on()
    }
    /// Überträgt Zoom, Drehung und Lage des aktiven Fensters auf die übrigen.
    fn link_views(&mut self) {
        let Some((v, w, h)) = self.d().and_then(|d| Some((d.view?, d.doc.width as f32, d.doc.height as f32))) else { return };
        let at = [v.center[0] / w, v.center[1] / h];
        for (i, o) in self.wins.list.iter_mut().enumerate() {
            let Some(d) = self.docs.iter().find(|d| d.uid == o.uid).filter(|_| i != self.wins.cur) else { continue };
            o.view = Some(View { center: [at[0] * d.doc.width as f32, at[1] * d.doc.height as f32], fit: false, ..v });
        }
    }
}

/// Winkel zwischen −180° und 180°, winzige Reste werden null.
pub fn tidy(a: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    let a = (a + PI).rem_euclid(TAU) - PI;
    if a.abs() < 1e-4 { 0.0 } else { a }
}
pub fn vision_name(i: usize) -> &'static str {
    Vision::ALL.get(i).map_or("", |v| loc(v.name(de())))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn zoom_keeps_the_point_below_the_pointer() {
        let mut v = View { angle: 0.7, flip: true, ..View::new(1.5, [100.0, 50.0]) };
        let r = Rect::from_min_size(pos2(10.0, 20.0), vec2(400.0, 300.0));
        let at = pos2(90.0, 260.0);
        let off = (at - r.center()) * 2.0;
        let below = |v: &View| [v.center[0] + v.back(off)[0], v.center[1] + v.back(off)[1]];
        let before = below(&v);
        v.zoom_at(6.0, off);
        assert!(crate::canvas::dist(below(&v), before) < 0.001);
        // Die Karte liegt auf ganzen Gerätepixeln, daher höchstens ein halber je Richtung daneben.
        let m = Map::new(r, v, 2.0);
        let gap = m.scr(before) - at;
        assert!(gap.x.abs() <= 0.251 && gap.y.abs() <= 0.251, "{gap:?}");
        let q = m.scr([7.0, 9.0]);
        assert!(crate::canvas::dist(m.doc(q), [7.0, 9.0]) < 0.01);
    }
    #[test]
    fn fields_fill_the_area() {
        let r = Rect::from_min_size(pos2(0.0, 0.0), vec2(300.0, 200.0));
        let v = fields(r, 3, Split::Grid, 0.0);
        assert_eq!(v[2], Rect::from_min_max(pos2(0.0, 100.0), pos2(300.0, 200.0)));
        assert_eq!(fields(r, 3, Split::Columns, 0.0).len(), 3);
    }
}
