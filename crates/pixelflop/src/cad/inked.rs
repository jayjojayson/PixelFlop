//! Strichzeichnung: Die Ansicht wird zu Vektorebenen mit Umriss, Kanten und verdeckten Linien, etwa für Anleitungen.

use super::cad_stem;
use super::cmd::CadCmd;
use super::looks::CadAsk;
use crate::app::App;
use crate::dialogs::{Dialog, End, field, footer};
use crate::lang::{de, msg, t};
use crate::more::Ask;
use crate::theme::tk;
use crate::widgets::{color3_button, hint, slider, tick};
use eframe::egui::*;
use pixelflop_cad::error::Error;
use pixelflop_cad::ink::{Line, Run, lines};
use pixelflop_cad::math::{V2, cross2, dot2, sub2};
use pixelflop_cad::solid::Solid;
use pixelflop_cad::view::Camera;
use pixelflop_core::document::{Document, FillSpec, Layer, StrokePos};
use pixelflop_core::shape::{Anchor, ShapeKind, ShapeSpec, SubPath};
use std::sync::Arc;

#[derive(Clone)]
pub struct InkAsk {
    pub size: [usize; 2],
    /// Breite der Kanten; der Umriss ist um `rim` kräftiger.
    pub wide: f32,
    pub rim: f32,
    pub color: [u8; 3],
    pub hidden: bool,
    pub soft: bool,
    /// Weißer Grund statt durchsichtig.
    pub paper: bool,
    pub(super) seen: Option<(u64, [usize; 2], bool, bool)>,
    pub(super) runs: Arc<Result<Vec<Run>, Error>>,
}
impl Default for InkAsk {
    fn default() -> Self {
        InkAsk { size: [1920, 1280], wide: 2.5, rim: 2.0, color: [24, 26, 32], hidden: true, soft: false, paper: true, seen: None, runs: Arc::new(Ok(vec![])) }
    }
}
impl InkAsk {
    /// Kamera so, dass der Ausschnitt des Fensters auch in ein schmaleres Bild passt.
    fn cam(&self, mut c: Camera, view: Option<Rect>) -> Camera {
        if let Some(r) = view {
            let (a, b) = (f64::from(r.width() / r.height().max(1.0)), self.size[0] as f64 / self.size[1] as f64);
            c.span *= (a / b).max(1.0);
        }
        c
    }
    fn style(&self, l: Line) -> (f32, [u8; 4], f32) {
        let [r, g, b] = self.color;
        match l {
            Line::Rim => (self.wide * self.rim, [r, g, b, 255], 0.0),
            Line::Edge => (self.wide, [r, g, b, 255], 0.0),
            Line::Soft => (self.wide * 0.5, [r, g, b, 150], 0.0),
            Line::Hidden => (self.wide * 0.7, [r, g, b, 150], self.wide * 3.0),
        }
    }
    /// Dokument mit einer Formebene je Linienart.
    pub fn document(&self, runs: &[Run]) -> Document {
        let [w, h] = self.size.map(|v| v as u32);
        let mut list = vec![];
        if self.paper {
            list.push(Layer::new(t("Papier", "Paper"), pixelflop_core::document::LayerKind::Fill(FillSpec::Solid([255; 4]))));
        }
        for (l, name) in [(Line::Hidden, t("Verdeckte Linien", "Hidden lines")), (Line::Soft, t("Weiche Übergänge", "Soft transitions")), (Line::Edge, t("Kanten", "Edges")), (Line::Rim, t("Umriss", "Outline"))] {
            let subs: Vec<SubPath> = linked(runs.iter().filter(|r| r.line == l).map(|r| r.pts.clone()).collect()).iter().map(|p| path(p)).collect();
            if subs.is_empty() {
                continue;
            }
            let (wide, color, dash) = self.style(l);
            list.push(Layer::shape(name, ShapeSpec { kind: ShapeKind::Path(subs), w: w as f32, h: h as f32, matrix: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], fill: None, stroke: Some(color), stroke_width: wide, stroke_pos: StrokePos::Center, dash }));
        }
        Document::from_layers(w, h, 144.0, list)
    }
}
/// Hängt Züge aneinander, die sich an einem Ende treffen. So bekommen Ecken eine Gehrung und der Umriss wird ein Pfad.
fn linked(mut l: Vec<Vec<V2>>) -> Vec<Vec<V2>> {
    let key = |p: V2| p.map(|v| (v * 20.0).round() as i64);
    let mut ends: std::collections::HashMap<[i64; 2], Vec<usize>> = Default::default();
    for (i, r) in l.iter().enumerate() {
        for p in [r[0], r[r.len() - 1]] {
            ends.entry(key(p)).or_default().push(i);
        }
    }
    let mut out = vec![];
    for i in 0..l.len() {
        let mut run = std::mem::take(&mut l[i]);
        if run.is_empty() {
            continue;
        }
        for _ in 0..2 {
            loop {
                let end = run[run.len() - 1];
                // Nur wo genau zwei Enden liegen, ist klar, wie es weitergeht.
                let at = ends.get(&key(end)).filter(|v| v.len() == 2);
                let Some(j) = at.and_then(|v| v.iter().copied().find(|j| !l[*j].is_empty())) else { break };
                let mut next = std::mem::take(&mut l[j]);
                if key(next[0]) != key(end) {
                    next.reverse();
                }
                run.extend(next.into_iter().skip(1));
            }
            run.reverse();
        }
        out.push(run);
    }
    out
}
/// Pfad durch die Punkte; flache Knicke werden zu Bögen.
fn path(p: &[V2]) -> SubPath {
    let closed = p.len() > 3 && (p[0][0] - p[p.len() - 1][0]).hypot(p[0][1] - p[p.len() - 1][1]) < 0.1;
    let p = if closed { &p[..p.len() - 1] } else { p };
    let n = p.len();
    let mut s = SubPath { anchors: p.iter().map(|q| Anchor::corner(q.map(|v| v as f32))).collect(), closed, op: None };
    let smooth: Vec<bool> = (0..n)
        .map(|i| {
            if !closed && (i == 0 || i + 1 == n) {
                return false;
            }
            let (a, b) = (sub2(p[i], p[(i + n - 1) % n]), sub2(p[(i + 1) % n], p[i]));
            let turn = cross2(a, b).atan2(dot2(a, b)).abs();
            (0.002..0.5).contains(&turn)
        })
        .collect();
    for i in 0..n {
        if smooth[i] {
            s.round_at(&smooth, i);
        }
    }
    s
}

impl super::CadDoc {
    fn solids(&self) -> Vec<Arc<Solid>> {
        self.render_parts().into_iter().map(|p| p.item.solid).collect()
    }
    /// Strichzeichnung dieser Kamera als neues Dokument.
    pub fn inked(&self, a: &InkAsk, cam: &Camera) -> Result<Document, Error> {
        let mut doc = a.document(&lines(&self.solids(), cam, a.size.map(|v| v as f64), a.hidden, a.soft)?);
        doc.layers.extend(self.note_layer(cam, a.size[0] as u32, a.size[1] as u32, None));
        Ok(doc)
    }
}
impl App {
    pub fn ink_start(&mut self) {
        let Some(d) = self.m() else { return };
        if d.extent().is_empty() {
            return self.toast(t("Es gibt noch keinen Körper.", "There is no body yet."));
        }
        self.dialog = Some(Dialog::Ask(Ask::Cad(CadAsk::Ink(Box::default()))));
    }
    pub fn ink_ui(&mut self, ui: &mut Ui, a: &mut InkAsk) -> End {
        let k = tk();
        let view = self.ui.canvas;
        let Some(d) = self.m() else { return End::Cancel };
        let key = (d.rev, a.size, a.hidden, a.soft);
        if a.seen != Some(key) {
            a.seen = Some(key);
            a.runs = Arc::new(lines(&d.solids(), &a.cam(d.goal.unwrap_or(d.cam), view), a.size.map(|v| v as f64), a.hidden, a.soft));
        }
        let (b, _) = ui.allocate_exact_size(vec2(ui.available_width(), 300.0), Sense::hover());
        let s = Vec2::new(a.size[0] as f32, a.size[1] as f32);
        let f = (b.width() / s.x).min(b.height() / s.y);
        let q = Rect::from_center_size(b.center(), s * f);
        ui.painter().rect_filled(b, k.rad(0.6), k.panel3);
        if a.paper { _ = ui.painter().rect_filled(q, 0.0, Color32::WHITE) } else { crate::widgets::checker(ui.painter(), q, 8.0) };
        let p = ui.painter().with_clip_rect(q);
        match &*a.runs {
            Ok(l) => {
                for line in [Line::Hidden, Line::Soft, Line::Edge, Line::Rim] {
                    let (w, c, dash) = a.style(line);
                    let pen = Stroke::new((w * f).max(0.5), Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3]));
                    for r in l.iter().filter(|r| r.line == line) {
                        let pts: Vec<Pos2> = r.pts.iter().map(|v| q.min + vec2(v[0] as f32, v[1] as f32) * f).collect();
                        if dash > 0.0 { p.extend(Shape::dashed_line(&pts, pen, (dash * f).max(3.0), (dash * f * 0.7).max(2.0))) } else { _ = p.add(Shape::line(pts, pen)) }
                    }
                }
            }
            Err(e) => _ = p.text(q.center(), Align2::CENTER_CENTER, msg(e.message(de())), FontId::proportional(13.0), k.danger),
        }
        super::mark::preview(d, &a.cam(d.goal.unwrap_or(d.cam), view), pixelflop_cad::view::FAR, q, ui.painter());
        ui.add_space(8.0);
        ui.columns(2, |c| {
            let ui = &mut c[0];
            for (n, v) in [(t("Breite", "Width"), 0), (t("Höhe", "Height"), 1)] {
                field(ui, n, |ui| _ = ui.add_sized(vec2(110.0, 24.0), DragValue::new(&mut a.size[v]).range(64..=8000).suffix(" px")));
            }
            slider(ui, t("Linienbreite", "Line width"), &mut a.wide, 0.5..=12.0, " px");
            slider(ui, t("Umriss kräftiger", "Stronger outline"), &mut a.rim, 1.0..=5.0, " ×");
            let ui = &mut c[1];
            tick(ui, &mut a.hidden, t("Verdeckte Linien gestrichelt", "Dashed hidden lines"));
            tick(ui, &mut a.soft, t("Weiche Übergänge", "Soft transitions"));
            tick(ui, &mut a.paper, t("Weißes Papier", "White paper"));
            ui.horizontal(|ui| {
                color3_button(ui, &mut a.color, t("Linienfarbe", "Line color"));
                ui.label(t("Linienfarbe", "Line color"));
            });
            hint(ui, t("Jede Linienart wird eine eigene Vektorebene, die sich danach weiter bearbeiten lässt.", "Each kind of line becomes its own vector layer that stays editable."));
        });
        footer(ui, t("Als Bild öffnen", "Open as Image"), a.runs.as_ref().as_ref().is_ok_and(|l| !l.is_empty()))
    }
    pub fn ink_done(&mut self, a: &InkAsk) {
        let view = self.ui.canvas;
        let Some(d) = self.m() else { return };
        let title = cad_stem(&d.title);
        match d.inked(a, &a.cam(d.goal.unwrap_or(d.cam), view)) {
            Ok(doc) => self.add_doc(doc, title, None, CadCmd::Inked.name()),
            Err(e) => self.cad_fail(&e),
        }
    }
}
