//! Freie Verformungen auf der Leinwand: Formgitter, perspektivisches Verkrümmen und Fluchtpunkt.

use crate::app::App;
use crate::canvas::{Map, P, dist};
use crate::lang::t;
use crate::theme::{semibold, tk};
use crate::widgets::*;
use eframe::egui::*;
use pixelflop_core::buffer::{IRect, PixelBuf};
use pixelflop_core::mesh::{Pin, Planes, puppet, render_grid};
use pixelflop_core::transform::{self, invert, map, rect_to_quad};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum How {
    Puppet,
    Planes,
    Vanish,
}
enum Kind {
    Puppet { pins: Vec<Pin>, lines: bool },
    /// Erst liegen die Flächen auf dem Motiv, danach verformen ihre Ecken das Bild.
    Planes { p: Planes, warp: bool },
    /// Fläche in Perspektive, darauf der Inhalt der Ebene.
    Vanish { quad: [P; 4], at: P, size: f32, turn: f32 },
}
#[derive(Clone, Copy)]
enum Grab {
    Point(usize),
    Inside(P, P),
}
pub struct Mesh {
    kind: Kind,
    src: Arc<PixelBuf>,
    rect: IRect,
    grab: Option<Grab>,
}
/// Felder je Richtung beim Formgitter und bei Flächen.
const N: usize = 48;

/// Seitenverhältnis einer Fläche in Perspektive, geschätzt aus ihren Kanten.
fn ratio(q: &[P; 4]) -> f32 {
    ((dist(q[0], q[3]) + dist(q[1], q[2])) / (dist(q[0], q[1]) + dist(q[3], q[2])).max(1.0)).clamp(0.05, 20.0)
}
/// Abbildung von der Fläche (Breite 1) auf das Bild.
pub fn plane_map(q: &[P; 4]) -> [f32; 9] {
    rect_to_quad(1.0, ratio(q), q)
}

impl Mesh {
    pub fn new(how: How, src: Arc<PixelBuf>, rect: IRect, doc: [f32; 2], plane: Option<[P; 4]>) -> Self {
        let (x0, y0, x1, y1) = (rect.x0 as f32, rect.y0 as f32, rect.x1 as f32, rect.y1 as f32);
        let kind = match how {
            How::Puppet => Kind::Puppet { pins: vec![], lines: true },
            How::Planes => {
                let (w, h) = (x1 - x0, y1 - y0);
                let (l, r, o, u) = (x0 + w * 0.2, x0 + w * 0.5, y0 + h * 0.2, y1 - h * 0.2);
                Kind::Planes { p: Planes::one([[l, o], [r, o], [r, u], [l, u]]), warp: false }
            }
            How::Vanish => {
                let [w, h] = doc;
                let quad = plane.unwrap_or([[w * 0.2, h * 0.25], [w * 0.8, h * 0.25], [w * 0.8, h * 0.75], [w * 0.2, h * 0.75]]);
                Kind::Vanish { quad, at: [0.5, ratio(&quad) / 2.0], size: 0.5, turn: 0.0 }
            }
        };
        Self { kind, src, rect, grab: None }
    }
    pub fn name(&self) -> &'static str {
        match self.kind {
            Kind::Puppet { .. } => t("Formgitter", "Puppet Warp"),
            Kind::Planes { .. } => t("Perspektivisch verkrümmen", "Perspective Warp"),
            Kind::Vanish { .. } => t("Fluchtpunkt", "Vanishing Point"),
        }
    }
    pub fn plane(&self) -> Option<[P; 4]> {
        if let Kind::Vanish { quad, .. } = self.kind { Some(quad) } else { None }
    }
    pub fn changed(&self) -> bool {
        match &self.kind {
            Kind::Puppet { pins, .. } => pins.iter().any(|p| p.from != p.to),
            Kind::Planes { p, .. } => p.from != p.to,
            Kind::Vanish { .. } => true,
        }
    }
    fn nodes(&self) -> Vec<P> {
        let (w, h) = (self.rect.w() as f32, self.rect.h() as f32);
        (0..=N).flat_map(|j| (0..=N).map(move |i| (i, j))).map(|(i, j)| [self.rect.x0 as f32 + w * i as f32 / N as f32, self.rect.y0 as f32 + h * j as f32 / N as f32]).collect()
    }
    fn moved(&self) -> Vec<P> {
        let v = self.nodes();
        match &self.kind {
            Kind::Puppet { pins, .. } => v.iter().map(|p| puppet(pins, *p)).collect(),
            Kind::Planes { p, .. } => p.place(&v),
            Kind::Vanish { .. } => v,
        }
    }
    /// Ecken des Inhalts auf der Fläche, im Bild. `None`, wenn sie hinter dem Horizont lägen.
    fn content(&self) -> Option<[P; 4]> {
        let Kind::Vanish { quad, at, size, turn } = &self.kind else { return None };
        let h = plane_map(quad);
        let (hw, hh) = (size / 2.0, size / 2.0 * self.src.h as f32 / self.src.w as f32);
        let (s, c) = turn.to_radians().sin_cos();
        let q = [[-hw, -hh], [hw, -hh], [hw, hh], [-hw, hh]].map(|p| [at[0] + p[0] * c - p[1] * s, at[1] + p[0] * s + p[1] * c]);
        q.iter().all(|p| h[6] * p[0] + h[7] * p[1] + h[8] > 0.03 * h[8].abs()).then(|| q.map(|p| map(&h, p)))
    }
    /// Verformtes Bild mit seiner Lage; `None` heißt unverändert.
    pub fn render(&self) -> Option<(PixelBuf, i32, i32)> {
        if !self.changed() {
            return None;
        }
        if let Kind::Vanish { .. } = self.kind {
            return Some(self.content().map_or((PixelBuf::default(), 0, 0), |q| transform::warp_quad(&self.src, &q)));
        }
        Some(render_grid(&self.src, N, N, &self.moved())).filter(|r| r.0.w > 0)
    }
    pub fn press(&mut self, p: P, map_: Map, alt: bool) -> bool {
        let near = |q: P| map_.scr(q).distance(map_.scr(p));
        let hit = |v: &[P]| (0..v.len()).min_by(|a, b| near(v[*a]).total_cmp(&near(v[*b]))).filter(|i| near(v[*i]) < 14.0);
        self.grab = None;
        let grid = if matches!(self.kind, Kind::Puppet { .. }) { (self.nodes(), self.moved()) } else { (vec![], vec![]) };
        match &mut self.kind {
            Kind::Puppet { pins, .. } => match hit(&pins.iter().map(|p| p.to).collect::<Vec<_>>()) {
                Some(i) if alt => {
                    pins.remove(i);
                    return true;
                }
                Some(i) => self.grab = Some(Grab::Point(i)),
                None if alt => {}
                None => {
                    // Die Stelle im ungezogenen Bild suchen, die gerade unter dem Zeiger liegt.
                    let Some(i) = (0..grid.1.len()).min_by(|a, b| dist(grid.1[*a], p).total_cmp(&dist(grid.1[*b], p))) else { return false };
                    let step = (self.rect.w().max(self.rect.h()) as f32 / N as f32) * 1.5 + 2.0;
                    if dist(grid.1[i], p) > step {
                        return false;
                    }
                    let (a, b) = (grid.0[i], grid.1[i]);
                    pins.push(Pin { from: [a[0] + p[0] - b[0], a[1] + p[1] - b[1]], to: p });
                    self.grab = Some(Grab::Point(pins.len() - 1));
                }
            },
            Kind::Planes { p: v, .. } => self.grab = hit(&v.to).map(Grab::Point),
            Kind::Vanish { quad, at, .. } => {
                self.grab = hit(&quad[..]).map(Grab::Point).or_else(|| Some(Grab::Inside(map(&invert(&plane_map(quad))?, p), *at)));
            }
        }
        false
    }
    pub fn drag(&mut self, p: P) -> bool {
        match (&mut self.kind, self.grab) {
            (Kind::Puppet { pins, .. }, Some(Grab::Point(i))) => {
                if let Some(a) = pins.get_mut(i) {
                    a.to = p;
                }
            }
            (Kind::Planes { p: v, warp }, Some(Grab::Point(i))) => {
                v.to[i] = p;
                if !*warp {
                    v.from[i] = p;
                }
            }
            (Kind::Vanish { quad, .. }, Some(Grab::Point(i))) => {
                let old = quad[i];
                quad[i] = p;
                if !convex(quad) {
                    quad[i] = old;
                }
            }
            (Kind::Vanish { quad, at, .. }, Some(Grab::Inside(from, base))) => {
                let h = plane_map(quad);
                let Some(inv) = invert(&h) else { return false };
                // Jenseits des Horizonts gibt es auf der Fläche keinen Ort.
                let w = inv[6] * p[0] + inv[7] * p[1] + inv[8];
                if w * inv[8].signum() <= 0.0 && w * (inv[6] * quad[0][0] + inv[7] * quad[0][1] + inv[8]) <= 0.0 {
                    return false;
                }
                let q = map(&inv, p);
                *at = [base[0] + q[0] - from[0], base[1] + q[1] - from[1]];
            }
            _ => return false,
        }
        true
    }
    pub fn release(&mut self) {
        self.grab = None;
    }
    pub fn overlay(&self, p: &Painter, m: Map) {
        let k = tk();
        let line = |a: P, b: P, w: f32, a_: u8| {
            p.line_segment([m.scr(a), m.scr(b)], Stroke::new(w + 1.5, Color32::from_black_alpha(a_ / 2)));
            p.line_segment([m.scr(a), m.scr(b)], Stroke::new(w, Color32::from_white_alpha(a_)));
        };
        let knob = |q: P| {
            p.circle(m.scr(q), 5.5, k.accent, Stroke::new(1.5, Color32::WHITE));
        };
        match &self.kind {
            Kind::Puppet { pins, lines } => {
                if *lines {
                    let v = self.moved();
                    for s in (0..=N).step_by(6) {
                        for i in (0..N).step_by(3) {
                            line(v[s * (N + 1) + i], v[s * (N + 1) + i + 3], 0.8, 110);
                            line(v[i * (N + 1) + s], v[(i + 3) * (N + 1) + s], 0.8, 110);
                        }
                    }
                }
                pins.iter().for_each(|q| knob(q.to));
            }
            Kind::Planes { p: v, .. } => {
                for q in &v.quads {
                    let q = q.map(|i| v.to[i]);
                    let h = rect_to_quad(1.0, 1.0, &q);
                    for i in 0..=4 {
                        let f = i as f32 / 4.0;
                        let w = if i % 4 == 0 { 1.5 } else { 0.7 };
                        line(map(&h, [f, 0.0]), map(&h, [f, 1.0]), w, 200);
                        line(map(&h, [0.0, f]), map(&h, [1.0, f]), w, 200);
                    }
                }
                v.to.iter().for_each(|q| knob(*q));
            }
            Kind::Vanish { quad, .. } => {
                let h = rect_to_quad(1.0, 1.0, quad);
                for i in 0..=6 {
                    let f = i as f32 / 6.0;
                    let w = if i % 6 == 0 { 1.5 } else { 0.7 };
                    line(map(&h, [f, 0.0]), map(&h, [f, 1.0]), w, 170);
                    line(map(&h, [0.0, f]), map(&h, [1.0, f]), w, 170);
                }
                if let Some(q) = self.content() {
                    for i in 0..4 {
                        p.line_segment([m.scr(q[i]), m.scr(q[(i + 1) % 4])], Stroke::new(1.5, k.accent2));
                    }
                }
                quad.iter().for_each(|q| knob(*q));
            }
        }
    }
}
fn convex(q: &[P; 4]) -> bool {
    (0..4).all(|i| {
        let (a, b, c) = (q[i], q[(i + 1) % 4], q[(i + 2) % 4]);
        (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]) > 1.0
    })
}

impl App {
    pub fn mesh_options(&mut self, ui: &mut Ui) {
        let (mut ch, mut done, mut keep) = (false, 0, false);
        let drag = |ui: &mut Ui, n: &str, v: &mut f32, r: std::ops::RangeInclusive<f32>, unit: &str| {
            ui.label(RichText::new(n).size(11.5).color(tk().muted));
            ui.add(DragValue::new(v).range(r).speed(0.5).max_decimals(0).suffix(unit)).on_hover_text(n).changed()
        };
        if let Some(m) = self.warp.as_mut().and_then(|w| w.mesh.as_mut()) {
            ui.label(RichText::new(m.name()).font(semibold(12.5)));
            vline(ui);
            match &mut m.kind {
                Kind::Puppet { pins, lines } => {
                    ui.checkbox(lines, t("Gitter zeigen", "Show Mesh"));
                    if ui.add_enabled(!pins.is_empty(), Button::new(t("Pins entfernen", "Remove Pins"))).clicked() {
                        pins.clear();
                        ch = true;
                    }
                    hint(ui, t("Klick setzt einen Pin, Ziehen verformt, Alt-Klick entfernt ihn", "Click sets a pin, drag deforms, Alt-click removes it"));
                }
                Kind::Planes { p, warp } => {
                    let mut now = *warp;
                    choice(ui, "planes", &mut now, &[(false, t("1. Flächen anlegen", "1. Lay Out Planes")), (true, t("2. Verkrümmen", "2. Warp"))], 160.0);
                    if now != *warp {
                        if !now {
                            p.to.clone_from(&p.from);
                        }
                        (*warp, ch) = (now, true);
                    }
                    if *warp {
                        for (v, n) in [(true, t("Senkrecht ausrichten", "Straighten Verticals")), (false, t("Waagerecht ausrichten", "Straighten Horizontals"))] {
                            if ui.button(n).clicked() {
                                p.straighten(v);
                                ch = true;
                            }
                        }
                        if ui.button(t("Zurücksetzen", "Reset")).clicked() {
                            p.to.clone_from(&p.from);
                            ch = true;
                        }
                    } else {
                        if ui.add_enabled(p.quads.len() < 6, Button::new(t("Fläche anbauen", "Add Plane"))).clicked() {
                            p.add();
                        }
                        hint(ui, t("Ecken auf die Kanten des Motivs ziehen", "Drag the corners onto the edges of the subject"));
                    }
                }
                Kind::Vanish { size, turn, .. } => {
                    let mut s = *size * 100.0;
                    ch |= drag(ui, t("Größe", "Size"), &mut s, 2.0..=1000.0, " %");
                    *size = s / 100.0;
                    ch |= drag(ui, t("Drehung", "Rotation"), turn, -180.0..=180.0, "°");
                    if ui.button(t("Nur Fläche merken", "Keep Plane Only")).on_hover_text(t("Lässt die Ebene, wie sie war. Stempel und Reparaturpinsel können dann dieser Fläche folgen.", "Leaves the layer as it was. Clone Stamp and Healing Brush can then follow this plane.")).clicked() {
                        keep = true;
                    }
                    hint(ui, t("Ecken auf die Fläche legen, dann den Inhalt darin verschieben", "Put the corners on the plane, then move the content inside"));
                }
            }
            vline(ui);
            if primary(ui, t("Übernehmen", "Apply")).clicked() {
                done = 1;
            }
            if ui.button(t("Abbrechen", "Cancel")).clicked() {
                done = 2;
            }
        }
        if keep {
            let q = self.warp.as_ref().and_then(|w| w.mesh.as_ref()).and_then(|m| m.plane());
            self.cancel_warp();
            if let Some(d) = self.dm() {
                d.plane = q;
            }
            self.opt.in_plane = true;
            return;
        }
        if ch {
            self.show_warp();
        }
        match done {
            1 => self.commit_warp(),
            2 => self.cancel_warp(),
            _ => {}
        }
    }
}
