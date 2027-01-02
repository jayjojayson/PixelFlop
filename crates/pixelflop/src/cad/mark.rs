//! Beschriftung am Modell: setzen, verschieben und in Ansicht, gerendertes Bild und Strichzeichnung zeichnen.

use super::cmd::CadCmd;
use super::view::Eye;
use super::{CadDoc, Mode, Pick, num};
use crate::app::App;
use crate::icons::Icon;
use crate::lang::t;
use crate::theme::{semibold, tk};
use crate::widgets::{color3_button, hint, icon_button, rgb, section, slider};
use eframe::egui::*;
use pixelflop_cad::math::{V2, V3, add, cross, dist, dot, len, lerp, lerp2, mad, mul, sub, unit};
use pixelflop_cad::notes::{Anchor, Note, Snap, Sort, snap};
use pixelflop_cad::refs::BodyId;
use pixelflop_cad::view::Camera;
use pixelflop_core::buffer::PixelBuf;
use pixelflop_core::document::{Document, FillSpec, Layer, StrokePos};
use pixelflop_core::shape::{Anchor as Node, ShapeKind, ShapeSpec, SubPath};
use pixelflop_core::text::TextSpec;

/// Beschriftung, die gerade gesetzt wird.
#[derive(Clone)]
pub struct Marking {
    pub sort: Sort,
    /// Erste Stelle eines Maßes.
    pub first: Option<(Anchor, V3)>,
}
/// Was für eine Beschriftung zu zeichnen ist, in Punkten der Ansicht.
pub enum Ink {
    Line(V2, V2),
    Dot(V2),
    /// Pfeilspitze an der Stelle, zeigt in die Richtung.
    Tip(V2, V2),
    Sign { at: V2, text: String, round: bool },
}
pub struct Plan {
    /// Nummer der Beschriftung; Nummern der Stückliste haben keine.
    pub id: Option<u32>,
    pub color: [u8; 3],
    pub size: f32,
    pub ink: Vec<Ink>,
}
/// Schriftgröße eines Schilds in einer Ansicht üblicher Höhe.
const FONT: f32 = 12.5;
/// So viele Punkte hoch gilt ein Bild, das keine Ansicht ist.
const TALL: f32 = 720.0;

fn white(c: [u8; 3]) -> [u8; 4] {
    if u32::from(c[0]) * 3 + u32::from(c[1]) * 6 + u32::from(c[2]) > 1750 { [20, 22, 28, 255] } else { [255; 4] }
}
fn perp2(a: V2, b: V2) -> V2 {
    let d = [b[0] - a[0], b[1] - a[1]];
    let l = d[0].hypot(d[1]).max(1e-9);
    [d[0] / l, d[1] / l]
}
impl Plan {
    /// Rückt ein Schild ganz ins Bild, wenn seine Stelle am Modell dort zu sehen ist.
    fn keep(&self, at: V2, half: [f32; 2], min: V2, max: V2) -> V2 {
        let spot = self.ink.iter().find_map(|i| if let Ink::Line(a, _) = i { Some(*a) } else { None }).unwrap_or(at);
        if (0..2).any(|i| spot[i] < min[i] || spot[i] > max[i]) {
            return at;
        }
        std::array::from_fn(|i| {
            let m = f64::from(half[i]) + 4.0;
            if max[i] - min[i] > m * 2.0 { at[i].clamp(min[i] + m, max[i] - m) } else { at[i] }
        })
    }
}
impl CadDoc {
    /// Die Stelle im Raum, so wie das Bauteil gerade steht.
    fn spot_at(&self, a: &Anchor) -> Option<V3> {
        if self.hidden(a.body) {
            return None;
        }
        let st = self.design.state();
        let s = &st.body(self.design.model.asm.source(a.body)).ok()?.solid;
        let p = a.on(s);
        Some(if self.flat() { p } else { self.map(a.body).at(p) })
    }
    /// Stelle unter dem Zeiger: eine Ecke oder Kreismitte in der Nähe, sonst der Punkt selbst.
    fn anchor(&self, b: BodyId, p: V3, reach: f64) -> Option<(Anchor, V3)> {
        let st = self.design.state();
        let s = &st.body(self.design.model.asm.source(b)).ok()?.solid;
        let m = self.map(b);
        let (q, k) = snap(s, m.back().at(p), reach);
        Some((Anchor::new(b, s, q, k), m.at(q)))
    }
    pub fn note_length(&self, n: &Note) -> Option<f64> {
        Some(dist(self.spot_at(&n.a)?, self.spot_at(n.b.as_ref()?)?))
    }
    /// Alle sichtbaren Beschriftungen, mit `to` ins Bild gerechnet.
    pub fn note_plan(&self, to: &dyn Fn(V3) -> Option<V2>) -> Vec<Plan> {
        let mut out: Vec<Plan> = vec![];
        for n in self.design.model.notes.iter().filter(|n| self.labels && !n.hidden) {
            let ink = (|| {
                let a = self.spot_at(&n.a)?;
                let Some(b) = &n.b else {
                    let (p, q) = (to(a)?, to(add(a, n.off))?);
                    return Some(vec![Ink::Line(p, q), Ink::Dot(p), Ink::Sign { at: q, text: n.text.clone(), round: n.sort == Sort::Number }]);
                };
                let b = self.spot_at(b)?;
                let (p, q, pa, qb) = (to(a)?, to(b)?, to(add(a, n.off))?, to(add(b, n.off))?);
                let w = perp2(pa, qb);
                let l = format!("{} mm", num(dist(a, b)));
                let text = if n.text.is_empty() { l } else { n.text.replace("{}", &l) };
                Some(vec![Ink::Line(p, pa), Ink::Line(q, qb), Ink::Line(pa, qb), Ink::Tip(pa, [-w[0], -w[1]]), Ink::Tip(qb, w), Ink::Sign { at: lerp2(pa, qb, 0.5), text, round: false }])
            })();
            out.extend(ink.map(|ink| Plan { id: Some(n.id), color: n.color, size: n.size, ink }));
        }
        if self.numbers && !self.flat() {
            out.extend(super::assembly::part_spots(self).into_iter().filter_map(|(i, p)| Some(Plan { id: None, color: Note::BLUE, size: 1.0, ink: vec![Ink::Sign { at: to(p)?, text: i.to_string(), round: true }] })));
        }
        out
    }
    /// Vorgeschlagener Weg vom Modell weg, so wie die Kamera es gerade zeigt.
    fn note_off(&self, a: V3, b: Option<V3>, cam: &Camera) -> V3 {
        let e = self.extent();
        let (c, size) = (e.center(), len(e.size()).max(1.0));
        let [x, y, _] = cam.axes();
        let Some(b) = b else {
            let d = sub(a, c);
            let (u, v) = (dot(d, x), dot(d, y) + size * 0.06);
            let l = u.hypot(v).max(1e-9);
            return add(mul(x, u / l * size * 0.24), mul(y, v / l * size * 0.24));
        };
        let (w, out) = (unit(sub(b, a)), sub(lerp(a, b, 0.5), c));
        let rate = |v: V3| {
            // Gut ist, was im Bild quer zur Strecke steht und vom Modell weg zeigt.
            let seen = len(cross([dot(v, x), dot(v, y), 0.0], unit([dot(w, x), dot(w, y), 1e-9])));
            seen * (0.3 + (dot(v, out) / size * 2.0).clamp(-0.25, 1.0))
        };
        let all = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].into_iter().flat_map(|v| [v, mul(v, -1.0)]).map(|v| mad(v, w, -dot(v, w))).filter(|v| len(*v) > 0.3).map(unit);
        mul(all.max_by(|a, b| rate(*a).total_cmp(&rate(*b))).unwrap_or(y), size * 0.14)
    }
    /// Setzt eine Beschriftung und gibt ihre Nummer zurück.
    pub fn note_add(&mut self, sort: Sort, a: (Anchor, V3), b: Option<(Anchor, V3)>, text: Option<String>, cam: &Camera) -> u32 {
        let off = self.note_off(a.1, b.as_ref().map(|b| b.1), cam);
        let last = self.design.model.notes.iter().rev().find(|n| n.sort == sort).cloned();
        let text = text.unwrap_or_else(|| match sort {
            Sort::Text => t("Hinweis", "Note").into(),
            Sort::Size => String::new(),
            Sort::Number => (self.design.model.notes.iter().filter(|n| n.sort == sort).filter_map(|n| n.text.parse::<u32>().ok()).max().unwrap_or(0) + 1).to_string(),
        });
        let mut id = 0;
        self.design.edit(note_name(sort), |m| {
            id = m.id();
            let mut n = Note { id, text, b: b.map(|b| b.0), ..Note::new(sort, a.0, off) };
            if let Some(l) = last {
                (n.color, n.size) = (l.color, l.size);
            }
            m.notes.push(n);
        });
        self.labels = true;
        self.touch();
        id
    }
    /// Nächstgelegene Stelle auf einem sichtbaren Körper, für Angaben von außen.
    pub fn note_near(&self, p: V3) -> Option<(Anchor, V3)> {
        let st = self.here();
        let d = |s: &pixelflop_cad::solid::Solid| s.verts.iter().map(|v| dist(*v, p)).fold(f64::INFINITY, f64::min);
        let inside = |s: &pixelflop_cad::solid::Solid| { let b = s.bounds(); (0..3).map(|i| (b.min[i] - p[i]).max(p[i] - b.max[i]).max(0.0)).sum::<f64>() };
        let b = st.bodies.iter().filter(|b| !self.hidden(b.id)).min_by(|a, b| inside(&a.solid).total_cmp(&inside(&b.solid)).then(d(&a.solid).total_cmp(&d(&b.solid))))?;
        self.anchor(b.id, p, len(b.solid.bounds().size()) * 1e-3)
    }
    fn plan_for(&self, cam: &Camera, w: f64, h: f64, far: Option<f64>) -> Vec<Plan> {
        self.note_plan(&|p| far.map_or_else(|| cam.project(p, w, h), |f| cam.project_from(p, w, h, f)).map(|q| q.0))
    }
    /// Beschriftung als Gruppe aus Vektor- und Textebenen für ein Bild dieser Kamera.
    pub fn note_layer(&self, cam: &Camera, w: u32, h: u32, far: Option<f64>) -> Option<Layer> {
        note_layer(&self.plan_for(cam, f64::from(w), f64::from(h), far), w, h)
    }
}
pub fn note_layer(plans: &[Plan], w: u32, h: u32) -> Option<Layer> {
    if plans.is_empty() {
        return None;
    }
    let k = h as f32 / TALL;
    let spec = |path: Vec<SubPath>, fill: Option<[u8; 4]>, stroke: Option<[u8; 4]>| ShapeSpec { kind: ShapeKind::Path(path), w: w as f32, h: h as f32, matrix: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], fill: fill.map(FillSpec::Solid), stroke, stroke_width: 1.6 * k, stroke_pos: StrokePos::Center, dash: 0.0 };
    let (mut lines, mut signs) = (vec![], vec![]);
    for p in plans {
        let col = [p.color[0], p.color[1], p.color[2], 255];
        let z = k * p.size;
        let (mut run, mut full): (Vec<SubPath>, Vec<SubPath>) = (vec![], vec![]);
        let corner = |v: V2| Node::corner(v.map(|v| v as f32));
        let mut name = String::new();
        for i in &p.ink {
            match i {
                Ink::Line(a, b) => run.push(SubPath { anchors: vec![corner(*a), corner(*b)], closed: false, op: None }),
                Ink::Dot(a) => full.push(pill(a[0] as f32, a[1] as f32, 3.2 * k, 3.2 * k, 3.2 * k)),
                Ink::Tip(a, d) => full.push(SubPath { anchors: tip(*a, *d, f64::from(k)).map(corner).to_vec(), closed: true, op: None }),
                Ink::Sign { at, text, round } => {
                    let mut l = Layer::text(text.clone(), TextSpec { text: text.clone(), size: FONT * z, bold: true, color: white(p.color), ..Default::default() });
                    let b = l.content_bounds();
                    let (tw, th) = ((b.x1 - b.x0) as f32, FONT * z);
                    let hh = th * 0.5 + 4.5 * z;
                    let hw = if *round { hh.max(tw / 2.0 + 5.0 * z) } else { tw / 2.0 + 8.0 * z };
                    let [cx, cy] = p.keep(*at, [hw, hh], [0.0; 2], [f64::from(w), f64::from(h)]).map(|v| v as f32);
                    // Die Hinweislinie endet am Schild, auch wenn es gerückt ist.
                    if let (Some(Ink::Dot(_)), Some(l)) = (p.ink.get(1), run.last_mut()) {
                        l.anchors[1] = Node::corner([cx, cy]);
                    }
                    signs.push(Layer::shape(format!("{} {text}", t("Schild", "Sign")), spec(vec![pill(cx, cy, hw, hh, if *round { hh } else { 5.0 * z })], Some(col), None)));
                    l.translate((cx - (b.x0 + b.x1) as f32 / 2.0).round() as i32, (cy - (b.y0 + b.y1) as f32 / 2.0).round() as i32);
                    signs.push(l);
                    name.clone_from(text);
                }
            }
        }
        if !run.is_empty() {
            lines.push(Layer::shape(format!("{} {name}", t("Linie", "Line")), spec(run, None, Some(col))));
        }
        if !full.is_empty() {
            lines.push(Layer::shape(format!("{} {name}", t("Spitzen", "Tips")), spec(full, Some(col), None)));
        }
    }
    lines.extend(signs);
    let mut g = Layer::group(t("Beschriftung", "Labels"), lines);
    if let pixelflop_core::document::LayerKind::Group { open, .. } = &mut g.kind {
        *open = false;
    }
    Some(g)
}
/// Beschriftung über einer Vorschau in diesem Rechteck.
pub fn preview(d: &CadDoc, cam: &Camera, far: f64, q: Rect, p: &Painter) {
    let (w, h) = (f64::from(q.width()), f64::from(q.height()));
    paint(d, &|v| cam.project_from(v, w, h, far).map(|x| q.min + vec2(x.0[0] as f32, x.0[1] as f32)), &p.with_clip_rect(q), q.height() / TALL, None, Some(q));
}
/// Drückt die Beschriftung fest in ein Bild.
pub fn stamp(b: PixelBuf, l: Option<Layer>) -> PixelBuf {
    let Some(l) = l else { return b };
    let (w, h) = (b.w, b.h);
    pixelflop_core::compose::Compositor::default().flatten(&Document::from_layers(w, h, 144.0, vec![Layer::raster("", b, 0, 0), l]))
}
/// Rechteck mit runden Ecken um eine Mitte.
fn pill(cx: f32, cy: f32, hw: f32, hh: f32, r: f32) -> SubPath {
    let r = r.min(hw).min(hh);
    let h = r * 0.5523;
    let mut v = vec![];
    for (sx, sy, flip) in [(1.0f32, -1.0f32, false), (1.0, 1.0, true), (-1.0, 1.0, false), (-1.0, -1.0, true)] {
        // Zwei Punkte je Ecke, im Uhrzeigersinn
        let (x, y) = (cx + sx * hw, cy + sy * hh);
        let a = ([x - sx * r, y], [x - sx * (r - h), y]);
        let b = ([x, y + -sy * r], [x, y - sy * (r - h)]);
        let (p, q) = if flip { (b, a) } else { (a, b) };
        v.push(Node { p: p.0, hin: p.0, hout: p.1 });
        v.push(Node { p: q.0, hin: q.1, hout: q.0 });
    }
    SubPath { anchors: v, closed: true, op: None }
}
fn tip(a: V2, d: V2, k: f64) -> [V2; 3] {
    let (l, b) = (9.0 * k, 3.2 * k);
    let s = [a[0] - d[0] * l, a[1] - d[1] * l];
    [a, [s[0] - d[1] * b, s[1] + d[0] * b], [s[0] + d[1] * b, s[1] - d[0] * b]]
}
pub fn note_name(s: Sort) -> &'static str {
    match s {
        Sort::Text => CadCmd::NoteText.name(),
        Sort::Size => CadCmd::NoteSize.name(),
        Sort::Number => CadCmd::NoteNumber.name(),
    }
}
/// Zeichnet die Beschriftung in die Ansicht und gibt die Flächen der Schilder zurück.
/// `k` ist die Größe gegenüber der Ansicht, für Vorschauen; in `keep` bleiben alle Schilder ganz sichtbar.
pub fn paint(d: &CadDoc, to: &dyn Fn(V3) -> Option<Pos2>, p: &Painter, k: f32, on: Option<u32>, keep: Option<Rect>) -> Vec<(u32, Rect)> {
    let to = |v: V3| to(v).map(|q| [f64::from(q.x), f64::from(q.y)]);
    let pos = |v: V2| pos2(v[0] as f32, v[1] as f32);
    let mut out = vec![];
    let plans = d.note_plan(&to);
    for pass in 0..2 {
        for n in &plans {
            let (c, z) = (rgb(n.color), n.size * k);
            for i in &n.ink {
                match i {
                    Ink::Line(a, b) if pass == 0 && !(keep.is_some() && matches!(n.ink.get(1), Some(Ink::Dot(_)))) => _ = p.line_segment([pos(*a), pos(*b)], Stroke::new((1.6 * k).max(0.6), c)),
                    Ink::Dot(a) if pass == 0 => _ = p.circle_filled(pos(*a), 3.2 * k, c),
                    Ink::Tip(a, w) if pass == 0 => _ = p.add(Shape::convex_polygon(tip(*a, *w, f64::from(k)).map(pos).to_vec(), c, Stroke::NONE)),
                    Ink::Sign { at, text, round } if pass == 1 => {
                        let g = p.layout_no_wrap(text.clone(), semibold(FONT * z), crate::widgets::c32(white(n.color)));
                        let hh = FONT * z * 0.5 + 4.5 * z;
                        let hw = if *round { hh.max(g.size().x / 2.0 + 5.0 * z) } else { g.size().x / 2.0 + 8.0 * z };
                        let mut at = *at;
                        if let Some(q) = keep {
                            at = n.keep(at, [hw, hh], [q.min.x, q.min.y].map(f64::from), [q.max.x, q.max.y].map(f64::from));
                            if let [Ink::Line(a, _), Ink::Dot(_), ..] = &n.ink[..] {
                                p.line_segment([pos(*a), pos(at)], Stroke::new((1.6 * k).max(0.6), c));
                            }
                        }
                        let r = Rect::from_center_size(pos(at), vec2(hw * 2.0, hh * 2.0));
                        let round = if *round { hh } else { 5.0 * z };
                        p.rect_filled(r, round, c);
                        if n.id.is_some() && n.id == on {
                            p.rect_stroke(r.expand(2.5), round + 2.5, Stroke::new(1.5, tk().accent2), StrokeKind::Inside);
                        }
                        p.galley(r.center() - g.size() / 2.0, g, Color32::WHITE);
                        out.extend(n.id.map(|i| (i, r)));
                    }
                    _ => {}
                }
            }
        }
    }
    out
}
/// Schilder anklicken und verschieben, neue Stellen setzen.
pub fn work(d: &mut CadDoc, eye: &Eye, p: &Painter, ui: &Ui, signs: &[(u32, Rect)], clicked: bool) -> Option<CadCmd> {
    if let Mode::Mark(m) = &d.mode {
        let m = m.clone();
        let c = rgb(Note::BLUE);
        let spot = d.hover.as_ref().and_then(|(h, w)| match h {
            Pick::Face(b, _) | Pick::Edge(b, _) => d.anchor(*b, *w, eye.px() * 12.0),
            _ => None,
        });
        if let Some(q) = spot.as_ref().and_then(|s| eye.to(s.1)) {
            if let Some(f) = m.first.as_ref().and_then(|f| eye.to(f.1)) {
                p.line_segment([f, q], Stroke::new(1.6, c));
                p.circle_filled(f, 4.0, c);
            }
            let firm = spot.as_ref().is_some_and(|s| s.0.snap != Snap::Free);
            p.circle(q, if firm { 6.0 } else { 4.0 }, if firm { Color32::WHITE } else { c }, Stroke::new(2.0, c));
        }
        let (true, Some(s)) = (clicked, spot) else { return None };
        let cam = eye.cam;
        match (m.sort, m.first) {
            (Sort::Size, None) => {
                if let Mode::Mark(m) = &mut d.mode {
                    m.first = Some(s);
                }
            }
            (Sort::Size, Some(f)) if dist(f.1, s.1) < 1e-6 => {}
            (sort, f) => {
                let (a, b) = match f {
                    Some(f) => (f, Some(s)),
                    None => (s, None),
                };
                d.note = Some(d.note_add(sort, a, b, None, &cam));
                // Ein Hinweis will gleich beschriftet werden, Maße und Nummern kommen meist zu mehreren.
                d.mode = if sort == Sort::Text { Mode::Idle } else { Mode::Mark(Marking { sort, first: None }) };
                d.write = sort == Sort::Text;
            }
        }
        return None;
    }
    if !matches!(d.mode, Mode::Idle) || ui.ctx().any_popup_open() {
        return None;
    }
    let mut drop = false;
    for (id, r) in signs {
        let x = ui.interact(*r, Id::unique(("cad-note", *id)), Sense::click_and_drag()).on_hover_cursor(CursorIcon::Grab);
        x.widget_info(|| WidgetInfo::labeled(Role::Button, true, t("Beschriftung", "Labels")));
        if x.clicked() || x.drag_started() || x.secondary_clicked() {
            d.note = Some(*id);
            d.sel.clear();
            d.rev += 1;
        }
        if x.double_clicked() {
            d.write = true;
        }
        if x.dragged() && x.drag_delta() != Vec2::ZERO {
            let ([a, b, _], s, v) = (d.cam.axes(), eye.px(), x.drag_delta());
            let by = add(mul(a, f64::from(v.x) * s), mul(b, -f64::from(v.y) * s));
            let n = d.design.model.notes.iter().find(|n| n.id == *id).cloned();
            // Eine Maßlinie bleibt neben ihrer Strecke.
            let w = n.as_ref().and_then(|n| Some(unit(sub(d.spot_at(n.b.as_ref()?)?, d.spot_at(&n.a)?))));
            let by = w.map_or(by, |w| mad(by, w, -dot(by, w)));
            d.design.tweak(t("Beschriftung verschieben", "Move Label"), |m| if let Some(n) = m.notes.iter_mut().find(|n| n.id == *id) { n.off = add(n.off, by) });
            d.touch();
        }
        x.context_menu(|ui| {
            if ui.button(t("Beschriften", "Edit Text")).clicked() {
                d.write = true;
                ui.close();
            }
            if ui.button(t("Löschen", "Delete")).clicked() {
                drop = true;
                ui.close();
            }
        });
    }
    if drop {
        d.note_drop();
    }
    None
}
impl CadDoc {
    /// Löscht die gewählte Beschriftung.
    pub fn note_drop(&mut self) -> bool {
        let Some(id) = self.note.take() else { return false };
        self.design.edit(t("Beschriftung löschen", "Delete Label"), |m| m.notes.retain(|n| n.id != id));
        self.touch();
        true
    }
}
impl App {
    /// Eigenschaften der gewählten Beschriftung.
    pub(super) fn label_ui(&mut self, ui: &mut Ui) {
        let k = tk();
        let Some(d) = self.mm() else { return };
        let Some(n) = d.note.and_then(|i| d.design.model.notes.iter().find(|n| n.id == i)).cloned() else { return };
        section(ui, note_name(n.sort));
        let change = |d: &mut CadDoc, f: &dyn Fn(&mut Note)| {
            d.design.tweak(t("Beschriftung ändern", "Change Label"), |m| if let Some(x) = m.notes.iter_mut().find(|x| x.id == n.id) { f(x) });
            d.touch();
        };
        let mut text = n.text.clone();
        let len = d.note_length(&n).map(|l| format!("{} mm", num(l))).unwrap_or_default();
        let e = ui.add(TextEdit::singleline(&mut text).hint_text(len).desired_width(ui.available_width() - 14.0));
        if std::mem::take(&mut d.write) {
            e.request_focus();
            if let Some(mut s) = TextEdit::load_state(ui.ctx(), e.id) {
                s.cursor.set_char_range(Some(text::CCursorRange::two(text::CCursor::new(0), text::CCursor::new(text.chars().count()))));
                s.store(ui.ctx(), e.id);
            }
        }
        if e.changed() {
            change(d, &|x| x.text.clone_from(&text));
        }
        if n.sort == Sort::Size {
            hint(ui, t("Ohne Text steht hier die gemessene Länge; {} fügt sie in einen Text ein.", "Without text the measured length is shown; {} inserts it into a text."));
        }
        let (mut c, mut z) = (n.color, n.size * 100.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(t("Farbe", "Color")).color(k.muted));
            if color3_button(ui, &mut c, t("Farbe", "Color")) {
                change(d, &|x| x.color = c);
            }
            for c in super::menu::PALETTE {
                if crate::widgets::swatch(ui, rgb(c), Vec2::splat(13.0), &format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])).clicked() {
                    change(d, &|x| x.color = c);
                }
            }
        });
        if slider(ui, t("Schriftgröße", "Font size"), &mut z, 50.0..=300.0, "%").changed() {
            change(d, &|x| x.size = z / 100.0);
        }
        hint(ui, t("Das Schild lässt sich in der Ansicht verschieben.", "Drag the sign in the view to move it."));
        ui.horizontal(|ui| {
            if ui.button(t("Löschen", "Delete")).clicked() {
                d.note_drop();
            }
            if crate::widgets::primary(ui, t("Fertig", "Done")).clicked() {
                d.note = None;
            }
        });
    }
    /// Liste aller Beschriftungen des Modells.
    pub(super) fn notes_ui(&mut self, ui: &mut Ui) {
        let Some(d) = self.mm() else { return };
        if d.design.model.notes.is_empty() {
            return;
        }
        section(ui, t("Beschriftung", "Labels"));
        let (mut pick, mut eye) = (None, None);
        for n in &d.design.model.notes {
            ui.horizontal(|ui| {
                if icon_button(ui, if n.hidden { Icon::EyeOff } else { Icon::Eye }, 20.0, false, if n.hidden { t("Einblenden", "Show") } else { t("Ausblenden", "Hide") }).clicked() {
                    eye = Some(n.id);
                }
                let text = match n.sort {
                    _ if d.spot_at(&n.a).is_none() => format!("{} ({})", n.text, t("ohne Körper", "no body")),
                    Sort::Size if n.text.is_empty() => d.note_length(n).map_or_else(String::new, |l| format!("{} mm", num(l))),
                    _ => n.text.clone(),
                };
                if ui.selectable_label(false, format!("{} · {text}", note_name(n.sort))).clicked() {
                    pick = Some(n.id);
                }
            });
        }
        if let Some(i) = eye {
            d.design.edit(t("Sichtbarkeit", "Visibility"), |m| m.notes.iter_mut().filter(|n| n.id == i).for_each(|n| n.hidden = !n.hidden));
            d.touch();
        }
        if pick.is_some() {
            (d.note, d.labels) = (pick, true);
        }
    }
    /// Angaben, während eine Beschriftung gesetzt wird.
    pub(super) fn marking_ui(&mut self, ui: &mut Ui) {
        let Some(d) = self.mm() else { return };
        let Mode::Mark(m) = &d.mode else { return };
        section(ui, note_name(m.sort));
        hint(ui, marking_hint(m));
        ui.add_space(6.0);
        if crate::widgets::primary(ui, t("Fertig", "Done")).clicked() {
            d.mode = Mode::Idle;
            d.rev += 1;
        }
    }
}
pub fn marking_hint(m: &Marking) -> &'static str {
    match (m.sort, &m.first) {
        (Sort::Size, None) => t("Erste Stelle anklicken; Ecken und Kreismitten fangen den Zeiger", "Click the first spot; corners and circle centers attract the pointer"),
        (Sort::Size, Some(_)) => t("Zweite Stelle anklicken", "Click the second spot"),
        (Sort::Text, _) => t("Stelle anklicken, auf die der Hinweis zeigt", "Click the spot the note points to"),
        (Sort::Number, _) => t("Stellen der Reihe nach anklicken", "Click the spots one after another"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sign_stays_inside_the_picture() {
        let plan = |a: V2| Plan { id: None, color: Note::BLUE, size: 1.0, ink: vec![Ink::Line(a, [398.0, 100.0]), Ink::Dot(a)] };
        let (min, max) = ([0.0; 2], [400.0, 300.0]);
        assert_eq!(plan([340.0, 140.0]).keep([398.0, 100.0], [20.0, 8.0], min, max), [376.0, 100.0]);
        assert_eq!(plan([200.0, 140.0]).keep([200.0, 90.0], [20.0, 8.0], min, max), [200.0, 90.0]);
        // Liegt die Stelle außerhalb, bleibt auch das Schild draußen.
        assert_eq!(plan([440.0, 140.0]).keep([460.0, 100.0], [20.0, 8.0], min, max), [460.0, 100.0]);
    }
}
