//! Leinwand: Ansicht, Mausbedienung aller Werkzeuge und Einblendungen über dem Bild.

use crate::app::App;
use crate::actions::{self, Step};
use crate::commands::Cmd;
use crate::doc::{Doc, Grey, Target, View};
use crate::lang::t;
use crate::mouse::{self, Btn, Job, Place};
use crate::theme::{semibold, tk};
use crate::tools::{MarqueeStyle, PaintSet, ShapeMode, Tool};
use crate::widgets::{checker, checker_quad};
use eframe::egui::*;
use pixelflop_core::adjust::GradientStop;
use pixelflop_core::buffer::{IRect, Mask, PixelBuf, luma};
use pixelflop_core::color::{Proof, to_screen};
use pixelflop_core::document::{Document, FillSpec, GradientSpec, Layer, LayerId, LayerKind, size_ok};
use pixelflop_core::paint::{self, Liquify, PaintKind, Stroke as Brushing, Symmetry};
use pixelflop_core::selection::{self, Combine};
use pixelflop_core::shape::{subpaths, Anchor, ShapeKind, ShapeSpec, SubPath};
use pixelflop_core::text::TextSpec;
use pixelflop_core::transform::{self, Homography};
use std::sync::Arc;

pub type P = [f32; 2];

/// Laufende Mausaktion.
#[allow(clippy::large_enum_variant)]
pub enum Act {
    None,
    Pan(View, Pos2),
    Turn(View, Pos2),
    ZoomDrag { from: Pos2, at: P, zoom: f32, moved: bool },
    Paint(Painting),
    Marquee { from: P, to: P, mode: Combine, held: Modifiers },
    Lasso { pts: Vec<P>, mode: Combine, magnet: Option<Arc<PixelBuf>> },
    Poly { pts: Vec<P>, mode: Combine },
    Quick { img: Arc<PixelBuf>, acc: Mask, base: Option<Arc<Mask>>, sub: bool, last: P },
    MoveSel { from: P, base: Arc<Mask> },
    Move(Moving),
    CropDrag { h: usize, from: P, rect: [f32; 4] },
    XfDrag { h: Handle, from: P, quad: [P; 4] },
    Gradient { from: P, to: P },
    Shape { from: P, to: P },
    TextBox { from: P, to: P },
    Pen { sub: usize, i: usize },
    PenFree(Vec<P>),
    Curve { sub: usize, i: usize },
    PathDrag { sub: usize, i: usize, part: u8 },
    Ruler,
    RedEye { from: P, to: P },
    Guide { horizontal: bool, i: usize },
    Pick { back: bool },
    PatchDrag { from: P, base: Arc<Mask> },
    PerspNew { from: P },
    Persp { corner: Option<usize>, from: P, quad: [P; 4] },
    AreaNew { from: P, to: P },
    AreaDrag { what: crate::extras::Area, h: usize, from: P, rect: IRect, orig: Box<Document> },
    PinDrag { i: usize, from: P, what: crate::extras::Pin },
    Warp,
}

pub struct Painting {
    stroke: Brushing,
    /// Zwischenpuffer, wenn in eine Maske gemalt wird, mit ihrer Lage.
    mask: Option<(PixelBuf, i32, i32)>,
    grey: Option<Grey>,
    name: String,
    last: P,
    /// Der Strich zum Aufzeichnen in eine Aktion.
    track: Box<actions::Stroke>,
}
pub struct Moving {
    from: P,
    orig: Document,
    ids: Vec<LayerId>,
    /// Schwebender Ausschnitt und die Ebene, aus der er stammt.
    float: Option<(LayerId, LayerId)>,
    copy: bool,
    moved: bool,
    snap: (Option<f32>, Option<f32>),
    /// Umriss der Ebenen vor dem Verschieben, einmal berechnet.
    area: Option<IRect>,
}

pub struct Crop {
    pub rect: [f32; 4],
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Handle {
    Corner(usize),
    Edge(usize),
    Inside,
    Outside,
}
pub struct Transform {
    pub orig: Document,
    pub ids: Vec<LayerId>,
    float: Option<(LayerId, LayerId)>,
    /// Statt Ebenen wird diese Auswahl verformt.
    sel: Option<Arc<Mask>>,
    /// Ausgangsrechteck: Ecke und Größe.
    pub rect: [f32; 4],
    pub quad: [P; 4],
}

impl Transform {
    pub fn of_selection(orig: Document, sel: Arc<Mask>, b: IRect) -> Self {
        Self { orig, ids: vec![], float: None, sel: Some(sel), rect: [b.x0 as f32, b.y0 as f32, b.w() as f32, b.h() as f32], quad: transform::rect_quad(b) }
    }
    fn matrix(&self) -> Homography {
        let [x, y, w, h] = self.rect;
        transform::mul(&transform::rect_to_quad(w, h, &self.quad), &transform::affine([1.0, 0.0, 0.0, 1.0, -x, -y]))
    }
    /// Mitte, Größe in Prozent und Winkel.
    pub fn values(&self) -> [f32; 5] {
        let q = &self.quad;
        let c = center(q);
        let (ux, uy) = (q[1][0] - q[0][0], q[1][1] - q[0][1]);
        let (vx, vy) = (q[3][0] - q[0][0], q[3][1] - q[0][1]);
        let flip = if ux * vy - uy * vx < 0.0 { -1.0 } else { 1.0 };
        [c[0], c[1], ux.hypot(uy) / self.rect[2] * 100.0, flip * vx.hypot(vy) / self.rect[3] * 100.0, uy.atan2(ux).to_degrees()]
    }
    pub fn set_values(&mut self, v: [f32; 5]) {
        let (s, c) = v[4].to_radians().sin_cos();
        let (w, h) = (self.rect[2] * v[2] / 200.0, self.rect[3] * v[3] / 200.0);
        self.quad = [[-w, -h], [w, -h], [w, h], [-w, h]].map(|p| [v[0] + p[0] * c - p[1] * s, v[1] + p[0] * s + p[1] * c]);
    }
}
fn center(q: &[P; 4]) -> P {
    [q.iter().map(|p| p[0]).sum::<f32>() / 4.0, q.iter().map(|p| p[1]).sum::<f32>() / 4.0]
}
pub fn dist(a: P, b: P) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}
fn snap45(a: P, b: P) -> P {
    let d = dist(a, b);
    let w = ((b[1] - a[1]).atan2(b[0] - a[0]) / std::f32::consts::FRAC_PI_4).round() * std::f32::consts::FRAC_PI_4;
    [a[0] + d * w.cos(), a[1] + d * w.sin()]
}
/// Rechteck aus zwei Punkten, wahlweise mit festem Verhältnis und aus der Mitte.
pub fn drag_rect(a: P, b: P, ratio: Option<f32>, from_center: bool) -> [f32; 4] {
    let (mut w, mut h) = (b[0] - a[0], b[1] - a[1]);
    if let Some(r) = ratio {
        let m = w.abs().max(h.abs() * r);
        w = m * if w < 0.0 { -1.0 } else { 1.0 };
        h = m / r * if h < 0.0 { -1.0 } else { 1.0 };
    }
    let (x0, y0) = if from_center { (a[0] - w, a[1] - h) } else { (a[0], a[1]) };
    let (x1, y1) = (a[0] + w, a[1] + h);
    [x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)]
}

/// Umrechnung zwischen Dokument und Bildschirm.
#[derive(Clone, Copy)]
pub struct Map {
    origin: Pos2,
    /// Bildschirmpunkte je Bildpixel.
    pub s: f32,
    /// Drehung und Spiegelung ohne Maßstab: Spalten für x und y des Bildes.
    x: Vec2,
    y: Vec2,
    /// Liegen die Kanten des Bildes schräg?
    pub turned: bool,
}
impl Map {
    pub fn new(r: Rect, v: View, ppp: f32) -> Self {
        let s = v.zoom / ppp;
        let (sn, cs) = v.angle.sin_cos();
        let f = if v.flip { -1.0 } else { 1.0 };
        let (x, y) = if v.turned() { (vec2(cs * f, sn * f), vec2(-sn, cs)) } else { (vec2(f, 0.0), vec2(0.0, 1.0)) };
        let o = r.center() - (x * v.center[0] + y * v.center[1]) * s;
        // Auf ganze Gerätepixel legen, sonst flimmert das Bild beim Verschieben.
        Self { origin: pos2((o.x * ppp).round() / ppp, (o.y * ppp).round() / ppp), s, x, y, turned: v.turned() }
    }
    pub fn scr(&self, p: P) -> Pos2 {
        self.origin + (self.x * p[0] + self.y * p[1]) * self.s
    }
    pub fn doc(&self, p: Pos2) -> P {
        let v = (p - self.origin) / self.s;
        [v.dot(self.x), v.dot(self.y)]
    }
    /// Dieselbe Umrechnung mit verschobenem Nullpunkt des Bildes.
    pub fn moved(self, by: P) -> Self {
        Self { origin: self.scr(by), ..self }
    }
    pub fn quad(&self, r: [f32; 4]) -> [Pos2; 4] {
        [[r[0], r[1]], [r[2], r[1]], [r[2], r[3]], [r[0], r[3]]].map(|p| self.scr(p))
    }
    /// Winkel einer Richtung des Bildes auf dem Schirm.
    pub fn angle(&self, a: f32) -> f32 {
        let v = self.x * a.cos() + self.y * a.sin();
        v.y.atan2(v.x)
    }
    /// Alles, was von der Bildebene in `r` zu sehen ist.
    pub fn seen_f(&self, r: Rect) -> [f32; 4] {
        let q = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()].map(|p| self.doc(p));
        q.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |a, p| [a[0].min(p[0]), a[1].min(p[1]), a[2].max(p[0]), a[3].max(p[1])])
    }
    pub fn seen(&self, r: Rect) -> IRect {
        let v = self.seen_f(r);
        IRect::new(v[0].floor() as i32, v[1].floor() as i32, v[2].ceil() as i32 + 1, v[3].ceil() as i32 + 1)
    }
    /// Schatten und Schachbrett unter dem Bild.
    pub fn sheet(&self, p: &Painter, rect: Rect, [w, h]: [f32; 2], single: bool) {
        if !single {
            checker(p, rect, 8.0);
        } else if self.turned {
            let q = self.quad([0.0, 0.0, w, h]);
            let dark = Color32::from_black_alpha(if tk().dark { 18 } else { 8 });
            for i in 1..7 {
                let e = i as f32 * 3.0;
                p.add(Shape::Path(epaint::PathShape { points: q.iter().map(|c| *c + vec2(0.0, 4.0)).collect(), closed: true, fill: Color32::TRANSPARENT, stroke: Stroke::new(e * 2.0, dark).into() }));
            }
            checker_quad(p, q, 8.0);
        } else {
            let img = Rect::from_two_pos(self.scr([0.0, 0.0]), self.scr([w, h]));
            p.add(Shadow { offset: [0, 6], blur: 26, spread: 0, color: Color32::from_black_alpha(if tk().dark { 110 } else { 45 }) }.as_shape(img, 0.0));
            checker(p, img.intersect(rect.expand(16.0)), 8.0);
        }
    }
}

impl App {
    // ---- Ansicht ----

    pub fn zoom_to(&mut self, z: f32, at: Option<Pos2>) {
        let (Some(r), ppp) = (self.ui.canvas, self.ctx.pixels_per_point()) else { return };
        let Some(v) = self.dm().and_then(|d| d.view.as_mut()) else { return };
        v.zoom_at(z, (at.unwrap_or(r.center()) - r.center()) * ppp);
    }
    pub fn zoom_step(&mut self, up: bool) {
        const STEPS: [f32; 22] = [0.01, 0.02, 0.03, 0.05, 0.0833, 0.125, 0.1667, 0.25, 0.3333, 0.5, 0.6667, 1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0, 16.0, 32.0, 64.0];
        let Some(z) = self.d().and_then(|d| d.view).map(|v| v.zoom) else { return };
        let n = if up { STEPS.iter().find(|s| **s > z * 1.01) } else { STEPS.iter().rev().find(|s| **s < z * 0.99) };
        if let Some(n) = n {
            self.zoom_to(*n, None);
        }
    }
    pub fn refit(&mut self, really: bool) {
        if let (true, Some(v)) = (really, self.dm().and_then(|d| d.view.as_mut())) {
            v.fit = true;
        }
    }
    /// Zeigt das ganze Bild; Drehung und Spiegelung der bisherigen Ansicht bleiben.
    pub fn fit_view(d: &Doc, old: Option<View>, r: Rect, ppp: f32) -> View {
        let (dw, dh) = (d.doc.width as f32, d.doc.height as f32);
        let old = View { center: [dw / 2.0, dh / 2.0], fit: false, ..old.unwrap_or(View::new(1.0, [0.0; 2])) };
        let [w, h] = old.span(dw, dh);
        let z = ((r.width() - 48.0).max(40.0) * ppp / w).min((r.height() - 48.0).max(40.0) * ppp / h);
        // Kleine Bilder in Originalgröße, winzige so groß, dass man etwas sieht.
        View { zoom: if z > 1.0 { if w.max(h) < 200.0 { z.floor().clamp(1.0, 16.0) } else { 1.0 } } else { z }, ..old }
    }

    // ---- Auswahl ----

    /// Setzt eine neue Auswahl nach Verknüpfungsart und weicher Kante der Optionsleiste.
    pub fn select(&mut self, name: &str, m: Mask, mode: Combine) {
        let m = if self.opt.feather > 0.0 { m.blur(self.opt.feather) } else { m };
        self.edit(name, |d, _| {
            d.selection = selection::combine(d.selection.as_deref(), m, mode).map(Arc::new);
            true
        });
    }
    pub fn mode(&self, m: Modifiers) -> Combine {
        match (m.shift, m.alt) {
            (true, true) => Combine::Intersect,
            (true, false) => Combine::Add,
            (false, true) => Combine::Subtract,
            _ => self.opt.combine,
        }
    }
    /// Bild in Dokumentgröße, das Zauberstab und Co. auswerten.
    pub fn sample_image(&self, all: bool) -> Option<PixelBuf> {
        let d = self.d()?;
        if all {
            return Some(d.comp.view(&d.doc, d.doc.rect(), &Proof::default()));
        }
        let l = d.doc.active_layer()?;
        let mut b = d.doc.blank(d.doc.width, d.doc.height);
        let mut p = l.pixels.clone();
        d.doc.adopt(&mut p);
        b.blit(&p, l.x, l.y);
        Some(to_screen(b, &d.doc.color, &Proof::default()))
    }
    fn pick(&mut self, p: P, back: bool) {
        let Some((c, ink)) = self.probe(p) else { return };
        // Beim Loslassen werden die genauen Druckanteile gemerkt.
        self.picked = ink.map(|i| (back, i)).or(self.picked);
        if back { self.bg = c } else { self.fg = c }
    }
    /// Farbe des Gesamtbilds an dieser Stelle, bei Druckfarben mit ihren Anteilen.
    fn probe(&self, p: P) -> Option<([u8; 4], Option<[f32; 4]>)> {
        let n = self.opt.sample;
        let d = self.d()?;
        let r = IRect::from_size(p[0].floor() as i32 - n / 2, p[1].floor() as i32 - n / 2, n as u32, n as u32).intersect(&d.doc.rect());
        if r.is_empty() {
            return None;
        }
        let b = d.comp.render(&d.doc, r);
        let (mut s, mut a) = ([0f32; 4], 0f32);
        for (x, y) in (0..b.h as i32).flat_map(|y| (0..b.w as i32).map(move |x| (x, y))) {
            let q = b.px(x, y);
            for (s, v) in s.iter_mut().zip([q[0], q[1], q[2], b.black(x, y)]) {
                *s += v * q[3];
            }
            a += q[3];
        }
        if a <= 0.0 {
            return None;
        }
        let v = s.map(|v| v / a);
        let setup = &d.doc.color;
        Some(if setup.is_cmyk() {
            let ink = v.map(|v| (255.0 - v) / 2.55);
            let c = setup.rgb_of(ink);
            ([c[0], c[1], c[2], 255], Some(ink))
        } else {
            let mut one = d.doc.blank(1, 1);
            one.put(0, 0, [v[0], v[1], v[2], 255.0]);
            if setup.translates() {
                one = to_screen(one, setup, &d.proof());
            }
            one.set_depth(8);
            let c = one.get(0, 0);
            ([c[0], c[1], c[2], 255], None)
        })
    }

    // ---- Verschieben ----

    /// Hebt bei bestehender Auswahl den Inhalt als schwebende Ebene ab.
    fn lift(doc: &mut Document) -> Option<(LayerId, LayerId)> {
        let l = doc.active_layer()?;
        if doc.selection.is_none() || !l.is_raster() || l.lock_pixels || l.lock_alpha || doc.selected.len() > 1 {
            return None;
        }
        let (src, blend, opacity) = (l.id, l.blend, l.opacity);
        let sel = doc.selection.clone();
        if !doc.layer_via(true, "") {
            return None;
        }
        doc.selection = sel;
        let f = doc.active_mut()?;
        (f.blend, f.opacity) = (blend, opacity);
        f.trim();
        Some((src, f.id))
    }
    /// Setzt den schwebenden Ausschnitt wieder in seine Ebene ein.
    fn drop_float(doc: &mut Document, (src, float): (LayerId, LayerId)) {
        let Some(f) = doc.remove_layer(float) else { return };
        if let Some(l) = doc.layer_mut(src) {
            l.ensure_covers(f.rect());
            let (ox, oy) = (f.x - l.x, f.y - l.y);
            let p = Arc::make_mut(&mut l.pixels);
            paint::stamp(p, &f.pixels, (ox, oy), false, &|_, _| 1.0);
        }
        doc.select_layer(src);
    }
    pub fn shift_selection(doc: &mut Document, dx: i32, dy: i32) {
        let r = doc.rect().translate(-dx, -dy);
        if let Some(s) = &doc.selection {
            let m = s.crop(r, 0);
            doc.selection = (!m.is_blank()).then(|| Arc::new(m));
        }
    }
    /// Bereich, den Ebenen samt Effekten bedecken; `None` heißt alles.
    fn extent(doc: &Document, ids: &[LayerId]) -> Option<IRect> {
        let mut r = IRect::EMPTY;
        for i in ids {
            let mut all = false;
            doc.layer(*i)?.walk(&mut |l| {
                if matches!(l.kind, LayerKind::Adjustment(_) | LayerKind::Fill(_)) || l.mask.is_some() {
                    all = true;
                }
                let m = l.style.as_ref().map_or(1, |s| s.margin() + 1);
                if l.pixels.w > 0 {
                    r = r.union(&l.rect().expand(m));
                }
            });
            if all || doc.layer(*i)?.style.is_some() && doc.layer(*i)?.is_group() {
                return None;
            }
        }
        Some(r)
    }
    pub fn nudge(&mut self, dx: i32, dy: i32) {
        if let Some(x) = &mut self.xf {
            x.quad.iter_mut().for_each(|p| *p = [p[0] + dx as f32, p[1] + dy as f32]);
            self.render_transform();
            return;
        }
        let Some(d) = self.d() else { return };
        if self.tool.selects() && d.doc.selection.is_some() {
            self.tweak(t("Auswahl verschieben", "Move Selection"), |d| Self::shift_selection(d, dx, dy));
            return;
        }
        if self.tool != Tool::Move {
            return;
        }
        let lift = d.doc.selection.is_some();
        self.tweak(t("Verschieben", "Move"), |d| {
            if lift {
                if let Some(f) = Self::lift(d) {
                    if let Some(l) = d.layer_mut(f.1) {
                        l.translate(dx, dy);
                    }
                    Self::drop_float(d, f);
                    Self::shift_selection(d, dx, dy);
                    return;
                }
            }
            for i in d.selected_roots() {
                if let Some(l) = d.layer_mut(i).filter(|l| !l.lock_position) {
                    l.translate(dx, dy);
                }
            }
        });
    }
    /// Oberste sichtbare Ebene mit Inhalt an dieser Stelle.
    fn layer_at(doc: &Document, p: P) -> Option<LayerId> {
        fn go(v: &[Layer], x: i32, y: i32) -> Option<LayerId> {
            for l in v.iter().rev().filter(|l| l.visible) {
                if let Some(c) = l.children() {
                    if let Some(i) = go(c, x, y) {
                        return Some(i);
                    }
                } else if l.has_pixels() && l.pixels.get(x - l.x, y - l.y)[3] > 12 && l.mask.as_ref().is_none_or(|m| !m.enabled || m.at(x, y) > 12) {
                    return Some(l.id);
                }
            }
            None
        }
        go(&doc.layers, p[0].floor() as i32, p[1].floor() as i32)
    }
    fn start_move(&mut self, p: P, m: Modifiers) {
        let auto = self.opt.auto_select != (m.command && self.tool == Tool::Move);
        let snap_on = m.alt;
        let Some(d) = self.dm() else { return };
        if auto && d.doc.selection.is_none() {
            if let Some(id) = Self::layer_at(&d.doc, p) {
                if m.shift && !d.doc.selected.contains(&id) {
                    d.doc.selected.push(id);
                    d.doc.active = id;
                } else if !d.doc.selected.contains(&id) {
                    d.select_layer(id);
                }
            }
        }
        let mut orig = d.doc.clone();
        let ids = orig.moving();
        if ids.iter().any(|i| orig.layer(*i).is_some_and(|l| l.lock_position)) {
            self.toast(t("Die Position dieser Ebene ist gesperrt.", "The position of this layer is locked."));
            return;
        }
        let float = Self::lift(&mut orig);
        let ids = float.map_or(ids, |f| vec![f.1]);
        self.act = Act::Move(Moving { from: p, orig, ids, float, copy: snap_on, moved: false, snap: (None, None), area: None });
    }
    fn drag_move(&mut self, p: P, m: Modifiers, map: Map) {
        let snap_on = self.set.snap && !m.ctrl;
        let App { act: Act::Move(mv), docs, cur, .. } = self else { return };
        let Some(d) = docs.get_mut(*cur) else { return };
        let (mut dx, mut dy) = (p[0] - mv.from[0], p[1] - mv.from[1]);
        if !mv.moved && dx.hypot(dy) * map.s < 3.0 {
            return;
        }
        if !mv.moved {
            mv.moved = true;
            if mv.copy {
                // Kopie statt Original bewegen; bei schwebendem Inhalt bleibt das Original stehen.
                if let Some((src, _)) = mv.float {
                    if let (Some(o), Some(t)) = (d.doc.layer(src).cloned(), mv.orig.layer_mut(src)) {
                        *t = o;
                    }
                } else {
                    let mut new = vec![];
                    for i in &mv.ids {
                        if let Some(mut l) = mv.orig.layer(*i).map(Layer::duplicate) {
                            l.name = format!("{} {}", l.name, t("Kopie", "copy"));
                            mv.orig.active = *i;
                            new.push(mv.orig.insert_above_active(l));
                        }
                    }
                    mv.orig.selected.clone_from(&new);
                    mv.ids = new;
                }
            }
        }
        if m.shift {
            if dx.abs() > dy.abs() { dy = 0.0 } else { dx = 0.0 }
        }
        mv.snap = (None, None);
        if snap_on {
            let (ids, orig) = (&mv.ids, &mv.orig);
            let b = *mv.area.get_or_insert_with(|| ids.iter().filter_map(|i| orig.layer(*i)).fold(IRect::EMPTY, |r, l| r.union(&l.content_bounds())));
            if !b.is_empty() {
                let o = &mv.orig;
                let tol = 6.0 / map.s;
                let fit = |lo: i32, hi: i32, d: f32, size: f32, guides: &[f32]| {
                    let mut best: Option<(f32, f32)> = None;
                    for e in [lo as f32, (lo + hi) as f32 / 2.0, hi as f32] {
                        for g in [0.0, size / 2.0, size].into_iter().chain(guides.iter().copied()) {
                            let off = g - (e + d);
                            if off.abs() < tol && best.is_none_or(|b| off.abs() < b.0.abs()) {
                                best = Some((off, g));
                            }
                        }
                    }
                    best
                };
                if let (Some(s), true) = (fit(b.x0, b.x1, dx, o.width as f32, &o.guides_v), dx != 0.0) {
                    dx += s.0;
                    mv.snap.0 = Some(s.1);
                }
                if let (Some(s), true) = (fit(b.y0, b.y1, dy, o.height as f32, &o.guides_h), dy != 0.0) {
                    dy += s.0;
                    mv.snap.1 = Some(s.1);
                }
            }
        }
        let before = Self::extent(&d.doc, &mv.ids);
        let (dx, dy) = (dx.round() as i32, dy.round() as i32);
        d.doc = mv.orig.clone();
        for i in &mv.ids {
            if let Some(l) = d.doc.layer_mut(*i) {
                l.translate(dx, dy);
            }
        }
        if mv.float.is_some() {
            Self::shift_selection(&mut d.doc, dx, dy);
        }
        match (before, Self::extent(&d.doc, &mv.ids)) {
            (Some(a), Some(b)) if !a.is_empty() => d.touch(a.union(&b)),
            _ => d.touch_all(),
        }
    }
    fn end_move(&mut self, mv: Moving) {
        let Some(d) = self.dm() else { return };
        if !mv.moved {
            // Ein Klick wählt höchstens eine Ebene aus.
            let (a, s) = (d.doc.active, d.doc.selected.clone());
            d.doc = d.hist.now().clone();
            if d.doc.layer(a).is_some() {
                (d.doc.active, d.doc.selected) = (a, s);
            }
            return;
        }
        if let Some(f) = mv.float {
            Self::drop_float(&mut d.doc, f);
        } else if !mv.copy {
            actions::note_change(d.hist.now(), &d.doc);
        }
        d.commit(if mv.copy { t("Kopie verschieben", "Move Copy") } else { t("Verschieben", "Move") });
        d.touch_all();
    }

    // ---- Malen ----

    fn paint_kind(&mut self, l: &Layer, p: P) -> Option<PaintKind> {
        let tool = self.tool;
        Some(match tool {
            Tool::Brush => PaintKind::Brush,
            Tool::Pencil => PaintKind::Pencil,
            Tool::Eraser => PaintKind::Eraser,
            Tool::Mixer => {
                let [wet, load, mix] = self.opt.mixer;
                PaintKind::Mixer { wet, load, mix }
            }
            Tool::PatternStamp => {
                // Ausgerichtet beginnt das Muster immer am Bildrand, sonst am Strich.
                let (ox, oy) = if self.opt.aligned { (-l.x, -l.y) } else { ((p[0] as i32) - l.x, (p[1] as i32) - l.y) };
                PaintKind::Pattern { tile: self.pattern_tile()?, ox, oy }
            }
            Tool::EraserBg => {
                let c = self.d()?.doc.color.tint(self.fg).px;
                PaintKind::BackgroundEraser {
                    tolerance: self.opt.bg_tolerance,
                    sample: self.opt.bg_sample,
                    contiguous: self.opt.bg_contiguous,
                    protect: self.opt.bg_protect.then_some([c[0], c[1], c[2]]),
                }
            }
            Tool::ColorReplace => PaintKind::ColorReplace,
            Tool::SpotHeal => PaintKind::SpotHeal,
            Tool::Blur => PaintKind::Blur,
            Tool::Sharpen => PaintKind::Sharpen,
            Tool::Smudge => PaintKind::Smudge,
            Tool::Liquify => PaintKind::Liquify(self.opt.liquify),
            Tool::Dodge => PaintKind::Dodge(self.opt.tone),
            Tool::Burn => PaintKind::Burn(self.opt.tone),
            Tool::Sponge => PaintKind::Sponge { saturate: self.opt.saturate },
            Tool::HistoryBrush => {
                let d = self.d()?;
                let old = d.hist.doc(d.brush_source)?;
                let Some(o) = old.layer(l.id).filter(|o| o.has_pixels()) else {
                    self.toast(t("Diese Ebene gab es im markierten Protokollschritt noch nicht.", "This layer did not exist in the marked history state."));
                    return None;
                };
                PaintKind::History(Arc::new(o.pixels.crop(l.rect().translate(-o.x, -o.y))))
            }
            Tool::ArtHistory => {
                let d = self.d()?;
                // Gemalt wird aus dem markierten Stand, so wie das ganze Bild damals aussah.
                let old = d.hist.doc(d.brush_source)?;
                let source = Arc::new(d.comp.render(&old, l.rect()));
                PaintKind::ArtHistory { source, set: self.opt.art }
            }
            Tool::Stamp | Tool::Heal if self.opt.in_plane && self.d().is_some_and(|d| d.plane.is_some()) => self.clone_in_plane(l, p, tool == Tool::Heal)?,
            Tool::Stamp | Tool::Heal => {
                let Some(from) = self.clone_from else {
                    self.toast(t("Zuerst mit gedrückter Alt-Taste eine Quelle anklicken.", "Alt-click a source first."));
                    return None;
                };
                let off = match (self.opt.aligned, self.clone_off) {
                    (true, Some(o)) => o,
                    _ => [from[0] - p[0], from[1] - p[1]],
                };
                self.clone_off = Some(off);
                let d = self.d()?;
                let source = if self.opt.all_layers { Arc::new(d.comp.render(&d.doc, l.rect())) } else { l.pixels.clone() };
                let (source, dx, dy) = match self.clone_map(from, off) {
                    Some(to) => (Arc::new(crate::panels::info::turned(&source, &to, l.x as f32, l.y as f32)), 0, 0),
                    None => (source, off[0].round() as i32, off[1].round() as i32),
                };
                if tool == Tool::Stamp { PaintKind::Clone { source, dx, dy } } else { PaintKind::Heal { source, dx, dy } }
            }
            _ => return None,
        })
    }
    pub fn start_paint(&mut self, p: P, pressure: f32, line: bool) {
        self.finish_modes();
        let tool = self.tool;
        if tool == Tool::Correct && !self.aim_correction() {
            return;
        }
        let pick = tool == Tool::SelectBrush;
        let alt = self.ctx.input(|i| i.modifiers.alt);
        let erase = self.opt.erase || (alt || pick && self.opt.combine == Combine::Subtract) && (pick || tool == Tool::Correct);
        let brush = self.opt.brush(tool);
        let mask = !pick && tool != Tool::Correct && self.d().is_some_and(|d| d.grey().is_some());
        let set = PaintSet { erase, ..self.opt.paint_set() };
        let mut track = Box::new(actions::Stroke { tool: format!("{tool:?}"), brush: brush.clone(), set, mask, offset: None, points: vec![], pens: vec![] });
        let (fg, bg) = (self.fg, self.bg);
        let name = tool.name().to_string();
        let uid = self.d().map(|d| d.uid);
        let mirrors = |x: i32, y: i32, a: &App| match a.d() {
            Some(d) if tool.mirrors() => {
                let (w, h) = (d.doc.width as f32, d.doc.height as f32);
                let mut v = a.opt.symmetry.mirrors([w / 2.0 - x as f32, h / 2.0 - y as f32]);
                if d.repeat {
                    v.extend(paint::Mirror::around(w, h));
                }
                v
            }
            _ => vec![],
        };
        let from = if line { self.last_paint.filter(|l| Some(l.0) == uid).map(|l| l.1) } else { None };
        if let Some(target) = self.d().and_then(|d| if pick { Some(Grey::Quick) } else { d.grey() }) {
            let grey = |c: [u8; 4]| {
                let v = luma(c[0], c[1], c[2]);
                [v, v, v, 255]
            };
            let (kind, color) = match tool {
                Tool::Correct | Tool::SelectBrush => (PaintKind::Brush, if erase { [0, 0, 0, 255] } else { [255; 4] }),
                Tool::Brush => (PaintKind::Brush, grey(fg)),
                Tool::Pencil => (PaintKind::Pencil, grey(fg)),
                Tool::Mixer => {
                    let [wet, load, mix] = self.opt.mixer;
                    (PaintKind::Mixer { wet, load, mix }, grey(fg))
                }
                Tool::Eraser => (PaintKind::Brush, grey(bg)),
                Tool::Blur => (PaintKind::Blur, grey(fg)),
                Tool::Sharpen => (PaintKind::Sharpen, grey(fg)),
                Tool::Smudge => (PaintKind::Smudge, grey(fg)),
                Tool::Liquify => (PaintKind::Liquify(self.opt.liquify), grey(fg)),
                Tool::Dodge => (PaintKind::Dodge(self.opt.tone), grey(fg)),
                Tool::Burn => (PaintKind::Burn(self.opt.tone), grey(fg)),
                _ => {
                    self.toast(t("Dieses Werkzeug arbeitet nicht auf Masken. Klicke im Ebenenpaneel auf das Bild der Ebene.", "This tool does not work on masks. Click the layer image in the Layers panel."));
                    return;
                }
            };
            let Some(d) = self.dm() else { return };
            let full = d.doc.rect();
            if pick && d.doc.selection.is_none() {
                // Ohne Auswahl beginnt man mit nichts, nicht mit allem.
                d.doc.selection = Some(Arc::new(Mask::new(d.doc.width, d.doc.height, 0)));
            }
            if target == Grey::Mask {
                let Some(m) = d.doc.active_mut().and_then(|l| l.mask.as_mut()) else { return };
                let r = IRect::from_size(m.x, m.y, m.data.w, m.data.h);
                let u = r.union(&full);
                if u != r {
                    m.data = Arc::new(m.data.crop(u.translate(-m.x, -m.y), m.outside));
                    (m.x, m.y) = (u.x0, u.y0);
                }
            }
            let Some((m, x, y)) = target.get(&d.doc) else { return };
            let buf = m.to_pixels();
            let mut s = Brushing::new(kind, brush, color, Arc::new(buf.clone()));
            s.back = grey(bg).into();
            if target != Grey::Quick {
                s.selection = d.doc.selection.as_ref().map(|s| s.crop(buf.rect().translate(x, y), 0));
            }
            s.mirrors = mirrors(x, y, self);
            self.act = Act::Paint(Painting { stroke: s, mask: Some((buf, x, y)), grey: Some(target), name, last: p, track });
        } else {
            let ok = self.d().and_then(|d| d.doc.active_layer()).is_some_and(|l| l.is_raster() && !l.lock_pixels && l.visible);
            if !ok {
                self.explain_pixels();
                return;
            }
            // Bis hier nur gelesen; jetzt Platz bis zum Bildrand schaffen.
            let adds = matches!(tool, Tool::Brush | Tool::Pencil | Tool::Mixer | Tool::Stamp | Tool::PatternStamp | Tool::Smudge | Tool::Liquify | Tool::Blur | Tool::HistoryBrush | Tool::ArtHistory | Tool::Heal | Tool::SpotHeal);
            let Some(d) = self.dm() else { return };
            let full = d.doc.rect();
            let Some(l) = d.doc.active_mut() else { return };
            if adds && !l.lock_alpha {
                l.ensure_covers(full);
            }
            let l = l.clone();
            if l.pixels.w == 0 {
                self.toast(t("Diese Ebene ist leer.", "This layer is empty."));
                return;
            }
            let Some(kind) = self.paint_kind(&l, p) else {
                if let Some(d) = self.dm() {
                    d.doc = d.hist.now().clone();
                }
                return;
            };
            if matches!(tool, Tool::Stamp | Tool::Heal) {
                track.offset = self.clone_off;
            }
            let c = self.d().map_or(fg.into(), |d| d.doc.color.tint(fg));
            let mut s = Brushing::new(kind, brush, c, l.pixels.clone());
            s.back = self.d().map_or(bg.into(), |d| d.doc.color.tint(bg));
            s.lock_alpha = l.lock_alpha;
            s.selection = self.d().and_then(|d| d.doc.selection.as_ref()).map(|s| s.crop(l.rect(), 0));
            s.mirrors = mirrors(l.x, l.y, self);
            self.act = Act::Paint(Painting { stroke: s, mask: None, grey: None, name, last: p, track });
        }
        if let Some(d) = self.dm() {
            d.forget_ants();
        }
        if let Some(f) = from {
            self.paint_to(f, pressure);
        }
        self.paint_to(p, pressure);
    }
    pub fn paint_to(&mut self, p: P, pressure: f32) {
        let App { act: Act::Paint(pt), docs, cur, ui, .. } = self else { return };
        let Some(d) = docs.get_mut(*cur) else { return };
        pt.last = p;
        pt.stroke.pen = ui.pen;
        if pt.track.brush.tilt > 0.0 || pt.track.brush.barrel {
            pt.track.pens.push([ui.pen.tilt[0], ui.pen.tilt[1], ui.pen.turn].map(|v| (v * 1000.0).round() / 1000.0));
        }
        pt.track.points.push([p[0], p[1], pressure].map(|v| (v * 100.0).round() / 100.0));
        if let Some((buf, x, y)) = &mut pt.mask {
            let r = pt.stroke.to(buf, [p[0] - *x as f32, p[1] - *y as f32], pressure);
            if let Some(g) = pt.grey {
                g.patch(&mut d.doc, buf, r);
            }
            for r in pt.stroke.parts.iter().filter(|r| !r.is_empty()) {
                d.touch(r.translate(*x, *y));
            }
            return;
        }
        let Some(l) = d.doc.active_mut() else { return };
        let (x, y) = (l.x, l.y);
        let r = pt.stroke.to(Arc::make_mut(&mut l.pixels), [p[0] - x as f32, p[1] - y as f32], pressure);
        let m = l.style.as_ref().map_or(0, |s| s.margin());
        if !r.is_empty() {
            for r in pt.stroke.parts.iter().filter(|r| !r.is_empty()) {
                d.touch(r.translate(x, y).expand(m));
            }
        }
    }
    /// Malt einen aufgezeichneten Strich noch einmal.
    pub fn replay(&mut self, s: actions::Stroke) {
        let Some(tool) = Tool::ALL.iter().copied().find(|t| t.paints() && format!("{t:?}") == s.tool) else {
            self.toast(t("Dieses Malwerkzeug gibt es hier nicht.", "This painting tool does not exist here."));
            return;
        };
        let Some(first) = s.points.first().copied() else { return };
        self.finish_modes();
        let keep = (self.tool, self.opt.brush(tool), self.opt.paint_set(), self.clone_from, self.clone_off);
        let aim = self.d().map(|d| d.target);
        self.tool = tool;
        *self.opt.brush_mut(tool) = s.brush;
        self.opt.use_paint_set(&s.set);
        if let Some(o) = s.offset {
            (self.opt.aligned, self.clone_from, self.clone_off) = (true, Some([first[0] + o[0], first[1] + o[1]]), Some(o));
        }
        if let Some(d) = self.dm() {
            if s.mask != d.grey().is_some() {
                d.target = if s.mask { Target::Mask } else { Target::Pixels };
            }
        }
        if s.mask && self.d().is_some_and(|d| d.grey().is_none()) {
            self.toast(t("Die aktive Ebene hat keine Maske.", "The active layer has no mask."));
        } else {
            let pen = self.ui.pen;
            for (i, p) in s.points.iter().enumerate() {
                self.ui.pen = s.pens.get(i).map_or_else(Default::default, |v| pixelflop_core::paint::Pen { tilt: [v[0], v[1]], turn: v[2] });
                if i == 0 {
                    self.start_paint([p[0], p[1]], p[2], false);
                } else {
                    self.paint_to([p[0], p[1]], p[2]);
                }
            }
            self.ui.pen = pen;
            if let Act::Paint(pt) = std::mem::replace(&mut self.act, Act::None) {
                self.end_paint(pt);
            }
        }
        *self.opt.brush_mut(tool) = keep.1;
        self.opt.use_paint_set(&keep.2);
        (self.tool, self.clone_from, self.clone_off) = (keep.0, keep.3, keep.4);
        if let (Some(d), Some(a)) = (self.dm(), aim) {
            d.target = a;
        }
    }
    fn end_paint(&mut self, mut pt: Painting) {
        let Some(d) = self.docs.get_mut(self.cur) else { return };
        // Nur der Strich hat sich geändert. Masken und Ebenenstile wirken weiter, dort wird alles neu gerechnet.
        let mut area = None;
        if let Some((buf, ..)) = &mut pt.mask {
            let r = pt.stroke.catch_up(buf);
            let r = r.union(&pt.stroke.finish(buf));
            if let Some(g) = pt.grey {
                g.patch(&mut d.doc, buf, r);
            }
        } else {
            let plain = d.doc.all_layers().iter().all(|l| l.style.is_none()) && pixelflop_core::near::reach(&d.doc) == 0;
            if let Some(l) = d.doc.active_mut() {
                pt.stroke.catch_up(Arc::make_mut(&mut l.pixels));
                pt.stroke.finish(Arc::make_mut(&mut l.pixels));
                area = plain.then(|| pt.stroke.touched.translate(l.x, l.y).expand(2));
            }
        }
        if pt.stroke.touched.is_empty() {
            d.doc = d.hist.now().clone();
            return;
        }
        if pt.track.tool == "SelectBrush" && d.doc.selection.as_ref().is_some_and(|s| s.is_blank()) {
            d.doc.selection = None;
        }
        d.commit(&pt.name);
        match area {
            Some(r) => d.touch(r),
            None => d.touch_all(),
        }
        self.last_paint = Some((d.uid, pt.last));
        self.note_colors();
        // Striche in Perspektive hängen an der Fläche dieses Bilds und lassen sich nicht übertragen.
        if !(self.opt.in_plane && self.plane_off.is_some() && matches!(self.tool, Tool::Stamp | Tool::Heal)) {
            actions::note(Step::Paint(pt.track));
        }
    }

    // ---- Transformieren ----

    pub fn start_transform(&mut self) {
        let Some(d) = self.dm() else { return };
        let mut orig = d.doc.clone();
        let float = Self::lift(&mut orig);
        let ids = float.map_or_else(|| orig.moving(), |f| vec![f.1]);
        let locked = ids.iter().any(|i| orig.layer(*i).is_some_and(|l| l.lock_position || l.lock_pixels));
        let b = ids.iter().filter_map(|i| orig.layer(*i)).fold(IRect::EMPTY, |r, l| r.union(&l.content_bounds()));
        if locked || b.is_empty() {
            self.toast(if locked { t("Diese Ebene ist gesperrt.", "This layer is locked.") } else { t("Hier gibt es nichts zu transformieren.", "There is nothing to transform.") });
            return;
        }
        d.doc = orig.clone();
        d.touch_all();
        self.act = Act::None;
        self.xf = Some(Transform { orig, ids, float, sel: None, rect: [b.x0 as f32, b.y0 as f32, b.w() as f32, b.h() as f32], quad: transform::rect_quad(b) });
    }
    pub fn render_transform(&mut self) {
        let App { xf: Some(x), docs, cur, .. } = self else { return };
        let Some(d) = docs.get_mut(*cur) else { return };
        if let Some(s) = &x.sel {
            let r = x.rect.map(|v| v as i32);
            d.doc.selection = Some(Arc::new(crate::more::warp_mask(s, IRect::new(r[0], r[1], r[0] + r[2], r[1] + r[3]), &x.quad)));
            return;
        }
        let h = x.matrix();
        d.doc = x.orig.clone();
        for i in &x.ids {
            if let Some(l) = d.doc.layer_mut(*i) {
                transform::transform_layer(l, &h);
            }
        }
        d.touch_all();
    }
    pub fn commit_transform(&mut self) {
        let Some(x) = self.xf.take() else { return };
        self.act = Act::None;
        let Some(d) = self.docs.get_mut(self.cur) else { return };
        let same = x.quad.iter().zip([[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]).all(|(q, k)| dist(*q, [x.rect[0] + k[0] * x.rect[2], x.rect[1] + k[1] * x.rect[3]]) < 0.01);
        if same {
            d.goto(d.hist.pos);
            return;
        }
        if x.sel.is_some() {
            if d.doc.selection.as_ref().is_some_and(|s| s.is_blank()) {
                d.doc.selection = None;
            }
            d.commit(crate::more::Extra::TransformSel.name());
            return;
        }
        self.last_xf = Some(x.matrix());
        if let Some(f) = x.float {
            Self::drop_float(&mut d.doc, f);
            d.doc.selection = None;
        } else {
            actions::note(Step::Transform(x.matrix()));
        }
        d.commit(t("Frei transformieren", "Free Transform"));
        d.touch_all();
    }
    pub fn cancel_transform(&mut self) {
        self.xf = None;
        self.act = Act::None;
        if let Some(d) = self.dm() {
            d.goto(d.hist.pos);
        }
    }
    fn xf_handle(x: &Transform, map: Map, at: Pos2) -> Handle {
        let q = x.quad.map(|p| map.scr(p));
        for (i, c) in q.iter().enumerate() {
            if c.distance(at) < 9.0 {
                return Handle::Corner(i);
            }
        }
        for i in 0..4 {
            let m = q[i] + (q[(i + 1) % 4] - q[i]) * 0.5;
            if m.distance(at) < 9.0 {
                return Handle::Edge(i);
            }
        }
        // Umlaufsinn prüfen, damit es auch gespiegelt stimmt.
        let side = |i: usize| (q[(i + 1) % 4] - q[i]).rot90().dot(at - q[i]);
        let s = [side(0), side(1), side(2), side(3)];
        if s.iter().all(|v| *v <= 0.0) || s.iter().all(|v| *v >= 0.0) { Handle::Inside } else { Handle::Outside }
    }
    fn drag_transform(&mut self, h: Handle, from: P, q0: [P; 4], p: P, m: Modifiers) {
        let Some(x) = &mut self.xf else { return };
        let (w, ht) = (x.rect[2], x.rect[3]);
        let d = [p[0] - from[0], p[1] - from[1]];
        let c = center(&q0);
        match h {
            Handle::Inside => {
                let d = if m.shift { if d[0].abs() > d[1].abs() { [d[0], 0.0] } else { [0.0, d[1]] } } else { d };
                x.quad = q0.map(|q| [q[0] + d[0], q[1] + d[1]]);
            }
            Handle::Outside => {
                let a = |p: P| (p[1] - c[1]).atan2(p[0] - c[0]);
                let mut r = a(p) - a(from);
                if m.shift {
                    let s = 15f32.to_radians();
                    r = (r / s).round() * s;
                }
                let (s, k) = r.sin_cos();
                x.quad = q0.map(|q| {
                    let (dx, dy) = (q[0] - c[0], q[1] - c[1]);
                    [c[0] + dx * k - dy * s, c[1] + dx * s + dy * k]
                });
            }
            // Mit Strg/Cmd frei verzerren, mit zusätzlichem Alt perspektivisch.
            Handle::Corner(i) if m.command => {
                x.quad = q0;
                x.quad[i] = [q0[i][0] + d[0], q0[i][1] + d[1]];
                if m.alt {
                    let j = i ^ 1;
                    x.quad[j] = [q0[j][0] - d[0], q0[j][1] + d[1]];
                }
            }
            Handle::Edge(i) if m.command => {
                x.quad = q0;
                for j in [i, (i + 1) % 4] {
                    x.quad[j] = [q0[j][0] + d[0], q0[j][1] + d[1]];
                }
            }
            Handle::Corner(_) | Handle::Edge(_) => {
                let hm = transform::rect_to_quad(w, ht, &q0);
                let Some(inv) = transform::invert(&hm) else { return };
                let l = transform::map(&inv, p);
                let corners = [[0.0, 0.0], [w, 0.0], [w, ht], [0.0, ht]];
                let (g, edge) = match h {
                    Handle::Corner(i) => (corners[i], None),
                    Handle::Edge(i) => ([(corners[i][0] + corners[(i + 1) % 4][0]) / 2.0, (corners[i][1] + corners[(i + 1) % 4][1]) / 2.0], Some(i)),
                    _ => return,
                };
                let o = if m.alt { [w / 2.0, ht / 2.0] } else { [w - g[0], ht - g[1]] };
                let ratio = |a: f32, b: f32| if b.abs() < 1e-3 { 1.0 } else { a / b };
                let (mut fx, mut fy) = (ratio(l[0] - o[0], g[0] - o[0]), ratio(l[1] - o[1], g[1] - o[1]));
                match edge {
                    Some(i) => {
                        if i % 2 == 0 { fx = 1.0 } else { fy = 1.0 }
                        if m.shift {
                            let f = if i % 2 == 0 { fy } else { fx };
                            (fx, fy) = (f, f);
                        }
                    }
                    // Von sich aus proportional, Umschalt gibt frei.
                    None if !m.shift => {
                        let (vx, vy) = (g[0] - o[0], g[1] - o[1]);
                        let f = ((l[0] - o[0]) * vx + (l[1] - o[1]) * vy) / (vx * vx + vy * vy).max(1e-6);
                        (fx, fy) = (f, f);
                    }
                    None => {}
                }
                let min = |f: f32, s: f32| if (f * s).abs() < 1.0 { f.signum() / s.max(1.0) } else { f };
                (fx, fy) = (min(fx, w), min(fy, ht));
                x.quad = corners.map(|k| transform::map(&hm, [o[0] + (k[0] - o[0]) * fx, o[1] + (k[1] - o[1]) * fy]));
            }
        }
        self.render_transform();
    }

    // ---- Freistellen ----

    pub fn start_crop(&mut self) {
        self.crop = self.d().map(|d| {
            let b = if d.doc.selection.is_some() { d.doc.selection_bounds() } else { d.doc.rect() };
            Crop { rect: [b.x0 as f32, b.y0 as f32, b.x1 as f32, b.y1 as f32] }
        });
        self.fit_crop_ratio();
    }
    pub fn fit_crop_ratio(&mut self) {
        if let (Some(c), Some([a, b])) = (&mut self.crop, self.opt.crop_ratio) {
            let r = a / b;
            let [x0, y0, x1, y1] = c.rect;
            let (w, h) = (x1 - x0, y1 - y0);
            let (nw, nh) = if w / h > r { (h * r, h) } else { (w, w / r) };
            let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
            c.rect = [cx - nw / 2.0, cy - nh / 2.0, cx + nw / 2.0, cy + nh / 2.0];
        }
    }
    pub fn commit_crop(&mut self) {
        let Some(c) = self.crop.take() else { return };
        let r = IRect::new(c.rect[0].round() as i32, c.rect[1].round() as i32, c.rect[2].round() as i32, c.rect[3].round() as i32);
        if r.w() < 1 || r.h() < 1 || !size_ok(r.w() as u32, r.h() as u32) {
            return;
        }
        let del = self.opt.crop_delete;
        let changed = self.d().is_some_and(|d| d.doc.rect() != r);
        if changed {
            actions::note(Step::Crop { rect: [r.x0, r.y0, r.x1, r.y1], delete: del });
            self.edit(t("Freistellen", "Crop"), |d, _| {
                d.set_canvas(r, del);
                d.selection = None;
                true
            });
            self.refit(true);
        }
        self.start_crop();
    }

    // ---- Text ----

    fn text_at(&mut self, p: P, width: Option<f32>) {
        self.finish_modes();
        let Some(d) = self.dm() else { return };
        if width.is_none() {
            // Klick auf vorhandenen Text bearbeitet ihn.
            let hit = d.doc.all_layers().iter().rev().find(|l| l.visible && matches!(l.kind, LayerKind::Text(_)) && l.rect().expand(4).contains(p[0] as i32, p[1] as i32)).map(|l| l.id);
            if let Some(id) = hit {
                d.select_layer(id);
                self.text = Some(id);
                self.text_focus = true;
                return;
            }
        }
        let mut s = self.next_text();
        s.box_width = width;
        let up = if width.is_some() { s.size } else { 0.0 };
        s.matrix = [1.0, 0.0, 0.0, 1.0, p[0].round(), (p[1] + up).round()];
        // Ein Klick auf den Arbeitspfad setzt den Text darauf.
        if let (None, Some(d)) = (width, self.d()) {
            let near = d.view.map_or(1.0, |v| v.zoom).max(0.01);
            if let Some((_, at)) = pixelflop_core::text::nearest(&d.path_work, p).filter(|n| n.0 < 7.0 / near) {
                (s.matrix, s.flow) = ([1.0, 0.0, 0.0, 1.0, 0.0, 0.0], Some(at));
            }
        }
        let Some(d) = self.dm() else { return };
        let id = d.doc.insert_above_active(Layer::text("Text", s));
        d.target = Target::Pixels;
        self.text = Some(id);
        self.text_focus = true;
    }
    /// Leerer Text mit Größe und Schrift des zuletzt bearbeiteten.
    pub fn next_text(&self) -> TextSpec {
        let last = self.ctx.data(|m| m.get_temp::<TextSpec>(Id::unique("last-text")));
        let h = self.d().map_or(1000, |d| d.doc.height) as f32;
        let mut s = last.unwrap_or_else(|| TextSpec { size: (h / 14.0).clamp(12.0, 400.0).round(), ..Default::default() });
        let look = s.look_at(0);
        s.set_look(look);
        s.spans.clear();
        s.text = String::new();
        s.color = self.fg;
        (s.box_width, s.flow) = (None, None);
        s.pars.clear();
        s
    }
    pub fn end_text(&mut self) {
        let Some(id) = self.text.take() else { return };
        self.text_sel = None;
        let Some(d) = self.docs.get_mut(self.cur) else { return };
        let empty = match d.doc.layer(id).map(|l| &l.kind) {
            Some(LayerKind::Text(s)) => {
                let s = s.clone();
                let e = s.text.trim().is_empty();
                if !e {
                    self.ctx.data_mut(|m| m.insert_temp(Id::unique("last-text"), s));
                }
                e
            }
            _ => true,
        };
        if empty {
            let was = d.hist.now().layer(id).is_some();
            if was {
                d.doc.remove_layer(id);
                d.commit(t("Textebene löschen", "Delete Text Layer"));
            } else {
                d.goto(d.hist.pos);
            }
        } else if &d.doc != d.hist.now() {
            match (d.hist.now().layer(id), d.doc.layer(id)) {
                (None, Some(l)) => actions::note(Step::Add { name: l.name.clone(), kind: l.kind.clone() }),
                _ => actions::note_change(d.hist.now(), &d.doc),
            }
            d.commit("Text");
        }
        d.touch_all();
    }
    /// Eingabefeld unter dem Text, das Bild zeigt das Ergebnis sofort.
    fn text_ui(&mut self, ctx: &Context, map: Map) {
        let Some(id) = self.text else { return };
        let focus = std::mem::take(&mut self.text_focus);
        let Some(canvas) = self.ui.canvas else { return };
        let Some(d) = self.docs.get_mut(self.cur) else { return };
        let Some(l) = d.doc.layer_mut(id) else {
            self.text = None;
            return;
        };
        let r = l.rect();
        let LayerKind::Text(s) = &mut l.kind else { return };
        let origin = [s.matrix[4], s.matrix[5]];
        let below = if r.is_empty() { origin } else { [r.x0 as f32, r.y1 as f32] };
        let at = map.scr(below) + vec2(0.0, 12.0);
        let at = pos2(at.x.clamp(canvas.min.x + 8.0, (canvas.max.x - 330.0).max(canvas.min.x)), at.y.clamp(canvas.min.y + 8.0, (canvas.max.y - 120.0).max(canvas.min.y)));
        let k = tk();
        let (mut changed, mut done) = (false, false);
        let old_sel = self.text_sel;
        let mut sel = old_sel;
        // Unterschneiden von Hand: Alt und Pfeil rücken das Zeichen vor der Schreibmarke oder die Markierung.
        let push = ctx.input_mut(|i| {
            let mut n = 0.0;
            for (k, d) in [(Key::ArrowLeft, -10.0), (Key::ArrowRight, 10.0)] {
                n += d * i.count_and_consume_key(Modifiers::ALT, k) as f32;
            }
            n
        });
        let cur = self.typo.cursor;
        if let (true, Some(r)) = (push != 0.0, old_sel.or(cur.checked_sub(1).map(|a| (a, cur)))) {
            let old = s.look_at(r.0);
            let mut new = old.clone();
            new.tracking = (new.tracking + push).clamp(-200.0, 800.0);
            s.restyle(Some(r), &old, &new);
            changed = true;
        }
        let mut typed = s.text.clone();
        // Das Feld zeigt die Formate an, soweit die Oberflächenschrift das kann.
        let segs = s.segments();
        let mut look = |ui: &Ui, b: &dyn TextBuffer, wrap: f32| {
            let mut job = text::LayoutJob { wrap: text::TextWrapping { max_width: wrap, ..Default::default() }, ..Default::default() };
            let n = b.as_str().chars().count();
            let mut cuts: Vec<usize> = segs.iter().flat_map(|s| [s.from, s.to]).chain(old_sel.map(|s| [s.0, s.1]).into_iter().flatten()).chain([0, n]).filter(|c| *c <= n).collect();
            cuts.sort_unstable();
            cuts.dedup();
            for c in cuts.windows(2) {
                let part: String = b.as_str().chars().skip(c[0]).take(c[1] - c[0]).collect();
                let l = segs.iter().find(|s| c[0] < s.to).map_or(&segs[0].look, |s| &s.look);
                let line = Stroke::new(1.0, k.text);
                job.append(&part, 0.0, TextFormat {
                    font_id: if l.bold { crate::theme::semibold(14.0) } else { FontId::proportional(14.0) },
                    color: k.text,
                    italics: l.italic,
                    underline: if l.underline { line } else { Stroke::NONE },
                    strikethrough: if l.strike { line } else { Stroke::NONE },
                    background: if old_sel.is_some_and(|s| s.0 <= c[0] && c[1] <= s.1) { k.soft } else { Color32::TRANSPARENT },
                    ..Default::default()
                });
            }
            if n == 0 {
                job.append("", 0.0, TextFormat { font_id: FontId::proportional(14.0), color: k.text, ..Default::default() });
            }
            ui.fonts_mut(|f| f.layout_job(job))
        };
        Area::new(Id::unique("text-edit")).order(Order::Foreground).fixed_pos(at).show(ctx, |ui| {
            Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_width(300.0);
                let o = TextEdit::multiline(&mut typed).id(Id::unique("text-field")).desired_rows(2).desired_width(f32::INFINITY).hint_text(t("Text eingeben", "Type here")).layouter(&mut look).show(ui);
                let e = &o.response;
                if focus {
                    e.request_focus();
                }
                changed |= e.changed();
                if let Some((a, b)) = self.typo.pick.take() {
                    let mut st = o.state.clone();
                    st.cursor.set_char_range(Some(text::CCursorRange::two(text::CCursor::new(a), text::CCursor::new(b))));
                    st.store(ctx, e.id);
                    e.request_focus();
                    sel = (a < b).then_some((a, b));
                    self.typo.cursor = b;
                    return;
                }
                // Ohne Tastaturfokus bleibt die Markierung stehen, damit sich Formate wählen lassen.
                if let (true, Some(r)) = (e.has_focus(), o.cursor_range) {
                    self.typo.cursor = usize::from(r.primary.index);
                    let r = r.as_sorted_char_range();
                    sel = (r.start < r.end).then_some((usize::from(r.start), usize::from(r.end)));
                }
                ui.horizontal(|ui| {
                    let n = if sel.is_some() { t("Formate gelten für die Markierung", "Formats apply to the selection") } else { t("Teile markieren, um sie eigens zu formatieren", "Select parts to format them separately") };
                    ui.label(RichText::new(n).size(11.0).color(k.muted));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| done = crate::widgets::primary(ui, t("Fertig", "Done")).clicked());
                });
            });
        });
        self.text_sel = sel;
        if changed {
            s.retype(typed);
            let first = s.text.lines().find(|l| !l.trim().is_empty()).unwrap_or("Text").trim().chars().take(28).collect::<String>();
            l.rerender();
            l.name = first;
            d.touch_all();
        }
        if done || ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.end_text();
        }
    }

    // ---- Formen ----

    fn shape_spec(&self, a: P, b: P, m: Modifiers) -> Option<ShapeSpec> {
        let o = &self.opt;
        let kind = match self.tool {
            Tool::ShapeRect => ShapeKind::Rect { radius: o.radius },
            Tool::Frame if o.frame_round => ShapeKind::Ellipse,
            Tool::Frame => ShapeKind::Rect { radius: 0.0 },
            Tool::ShapeEllipse => ShapeKind::Ellipse,
            Tool::ShapeTriangle => ShapeKind::Triangle,
            Tool::ShapePolygon => ShapeKind::Polygon { sides: o.sides, inner: 1.0 },
            Tool::ShapeStar => ShapeKind::Polygon { sides: o.star_points, inner: o.star_inner },
            Tool::ShapeLine => ShapeKind::Line,
            Tool::ShapeArrow => ShapeKind::Arrow,
            Tool::ShapeHeart => ShapeKind::Heart,
            Tool::ShapeBubble => ShapeKind::Bubble,
            Tool::ShapeOwn => ShapeKind::Path(vec![]),
            _ => return None,
        };
        let fill = if o.shape_fill_fg { Some(self.fg) } else { o.shape_fill };
        let own = if self.tool == Tool::ShapeOwn { Some(self.figure()?) } else { None };
        let (x, y, w, h) = if self.tool == Tool::ShapeLine {
            let b = if m.shift { snap45(a, b) } else { b };
            (a[0], a[1], b[0] - a[0], b[1] - a[1])
        } else {
            let ratio = own.as_ref().map_or(1.0, |o| o.1 / o.2);
            let r = drag_rect(a, b, m.shift.then_some(ratio), m.alt).map(f32::round);
            (r[0], r[1], r[2] - r[0], r[3] - r[1])
        };
        if w.abs().max(h.abs()) < 1.0 {
            return None;
        }
        let line = self.tool == Tool::ShapeLine;
        let kind = match own {
            Some((mut p, pw, ph)) => {
                pixelflop_core::shape::map_subs(&mut p, &|q| [q[0] / pw * w, q[1] / ph * h]);
                ShapeKind::Path(p)
            }
            None => kind,
        };
        Some(ShapeSpec {
            kind,
            w,
            h,
            matrix: [1.0, 0.0, 0.0, 1.0, x, y],
            fill: fill.filter(|_| !line).map(FillSpec::Solid),
            stroke: if line { o.shape_stroke.or(Some(self.fg)) } else { o.shape_stroke },
            stroke_width: o.shape_stroke_width,
            stroke_pos: o.shape_stroke_pos,
            dash: o.shape_dash,
        })
    }
    fn finish_shape(&mut self, a: P, b: P, m: Modifiers) {
        let Some(s) = self.shape_spec(a, b, m) else { return };
        let name = self.tool.name();
        if self.tool == Tool::Frame {
            self.edit(name, |d, _| {
                let n = d.next_name(name);
                d.add_frame(&n, s.doc_subs()).is_some()
            });
            return;
        }
        match self.opt.shape_mode {
            ShapeMode::Layer => {
                actions::note(Step::Add { name: name.into(), kind: LayerKind::Shape(s.clone()) });
                // Auf eine aktive Formebene angewandt entsteht keine neue Ebene.
                let on_shape = self.d().and_then(|d| d.doc.active_layer()).is_some_and(|l| matches!(l.kind, LayerKind::Shape(_)));
                let op = self.opt.path_op.filter(|_| on_shape);
                self.edit(name, |d, _| {
                    let base = d.active;
                    let id = d.insert_above_active(Layer::shape(name, s));
                    if let Some(op) = op {
                        d.selected = vec![base, id];
                        return crate::forms::combine_layers(d, op);
                    }
                    true
                });
            }
            ShapeMode::Pixels => {
                self.edit_pixels(name, |d, _| {
                    let mut l = Layer::shape("", s);
                    d.adopt(&mut l.pixels);
                    let r = d.rect();
                    let sel = d.selection.clone();
                    let Some(t) = d.active_mut().filter(|t| t.is_raster() && !t.lock_pixels) else { return false };
                    if !t.lock_alpha {
                        t.ensure_covers(r);
                    }
                    let (ox, oy, la) = (l.x - t.x, l.y - t.y, t.lock_alpha);
                    let p = Arc::make_mut(&mut t.pixels);
                    paint::stamp(p, &l.pixels, (ox, oy), la, &|x, y| sel.as_ref().map_or(1.0, |s| s.get(x + l.x, y + l.y) as f32 / 255.0));
                    true
                });
            }
            ShapeMode::Path => {
                let op = self.opt.path_op;
                if let (Some(d), Some(path)) = (self.dm(), s.doc_path()) {
                    let mut v = subpaths(&path);
                    if let (Some(f), false) = (v.first_mut(), d.path_work.is_empty()) {
                        f.op = op;
                    }
                    d.path_work.extend(v);
                }
                self.path_changed();
            }
        }
    }

    // ---- Tasten der Leinwand ----

    pub fn canvas_key(&mut self, key: Key, m: Modifiers) -> bool {
        if m.command {
            return false;
        }
        if self.xf.is_some() {
            match key {
                Key::Enter => self.commit_transform(),
                Key::Escape => self.cancel_transform(),
                _ => return false,
            }
            return true;
        }
        if self.warp.is_some() && matches!(key, Key::Enter | Key::Escape) {
            if key == Key::Enter { self.commit_warp() } else { self.cancel_warp() }
            return true;
        }
        if self.extra_key(key) {
            return true;
        }
        if self.crop.is_some() && matches!(key, Key::Enter | Key::Escape) {
            if key == Key::Enter { self.commit_crop() } else { self.start_crop() }
            return true;
        }
        if let Act::Poly { pts, mode } = &mut self.act {
            match key {
                Key::Enter => {
                    let (p, m) = (std::mem::take(pts), *mode);
                    self.act = Act::None;
                    self.finish_polygon(p, m);
                }
                Key::Escape => self.act = Act::None,
                Key::Backspace | Key::Delete => {
                    pts.pop();
                    if pts.is_empty() {
                        self.act = Act::None;
                    }
                }
                _ => return false,
            }
            return true;
        }
        if key == Key::Escape && !matches!(self.act, Act::None) {
            self.act = Act::None;
            if let Some(d) = self.dm() {
                d.goto(d.hist.pos);
            }
            return true;
        }
        if matches!(self.tool, Tool::Pen | Tool::PenCurve | Tool::PathSelect) {
            let bend = self.tool == Tool::PenCurve;
            let Some(d) = self.dm() else { return false };
            match key {
                Key::Enter | Key::Escape if d.pen_open => d.pen_open = false,
                Key::Backspace | Key::Delete if !d.path_work.is_empty() => {
                    let hit = d.pen_sel.take().or_else(|| if bend { Some((d.path_work.len().checked_sub(1)?, d.path_work.last()?.anchors.len().checked_sub(1)?)) } else { None });
                    if let Some((s, i)) = hit {
                        let mut on = Self::curve_flags(d, s);
                        if let Some(sp) = d.path_work.get_mut(s).filter(|sp| i < sp.anchors.len()) {
                            sp.anchors.remove(i);
                            sp.closed &= sp.anchors.len() > 1;
                            if bend {
                                on.remove(i);
                                sp.round_at(&on, i.min(on.len().saturating_sub(1)));
                                sp.round_at(&on, i.saturating_sub(1));
                                d.curve = (s, on);
                            }
                        }
                    } else if let Some(s) = d.path_work.last_mut() {
                        s.anchors.pop();
                    }
                    d.path_work.retain(|s| !s.anchors.is_empty());
                    d.pen_open &= !d.path_work.is_empty();
                }
                _ => return false,
            }
            self.path_changed();
            return true;
        }
        false
    }
    fn finish_polygon(&mut self, pts: Vec<P>, mode: Combine) {
        let Some(d) = self.d() else { return };
        if pts.len() < 3 {
            if mode == Combine::Replace {
                self.run(Cmd::Deselect);
            }
            return;
        }
        let m = selection::polygon(d.doc.width, d.doc.height, &pts);
        self.select(self.tool.name(), m, mode);
    }

    // ---- Maus ----

    pub fn canvas(&mut self, ui: &mut Ui) {
        let outer = ui.available_rect_before_wrap();
        ui.allocate_rect(outer, Sense::hover());
        let ruler = if self.set.rulers { 20.0 } else { 0.0 };
        let rect = Rect::from_min_max(outer.min + vec2(ruler, ruler), outer.max);
        self.ui.canvas = Some(rect);
        crate::layout::backdrop(ui.painter(), outer);
        let ppp = ui.pixels_per_point();
        let resp = ui.interact(rect, ui.scope_id().with("canvas"), Sense::click_and_drag());
        resp.widget_info(|| WidgetInfo::labeled(Role::Canvas, true, t("Leinwand", "Canvas")));
        let Some(d) = self.docs.get_mut(self.cur) else { return };
        if d.view.is_none_or(|v| v.fit) {
            d.view = Some(Self::fit_view(d, d.view, rect, ppp));
        }
        let fingers = self.touching(ui, rect, &resp);
        self.navigate(ui, rect, &resp);
        let Some(view) = self.d().and_then(|d| d.view) else { return };
        let map = Map::new(rect, view, ppp);
        // In der Mustervorschau arbeitet man in jeder Kachel wie in der mittleren.
        if !fingers {
            self.pointer(ui, rect, &resp, map.moved(self.ui.fold));
            self.mouse_taps(&resp);
            let fold = map.moved(self.ui.fold);
            self.quick_menu(ui, &resp, &|p| fold.doc(p));
        }

        // Bild
        let play = self.play_texture().or_else(|| self.motion_texture());
        let skin = self.onion_texture();
        let veil = (self.tool == Tool::SelectBrush && self.opt.veil).then_some(self.opt.veil_color).map(|c| [c[0], c[1], c[2]]);
        let Some(d) = self.docs.get_mut(self.cur) else { return };
        let Some(view) = d.view else { return };
        d.show_veil(veil.filter(|_| d.doc.selection.is_some()));
        let map = Map::new(rect, view, ppp);
        let p = ui.painter().with_clip_rect(rect);
        let (w, h) = (d.shown().width as f32, d.shown().height as f32);
        map.sheet(&p, rect, [w, h], !d.repeat);
        if d.paint(&p, &|q| map.scr(q), map.seen(rect), view.zoom, 0) {
            ui.ctx().request_repaint();
        }
        if let Some(tex) = play {
            map.sheet(&p, rect, [w, h], true);
            let mut m = Mesh::with_texture(tex);
            for (q, uv) in map.quad([0.0, 0.0, w, h]).into_iter().zip([[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]) {
                m.vertices.push(epaint::Vertex { pos: q, uv: uv.into(), color: Color32::WHITE });
            }
            m.add_triangle(0, 1, 2);
            m.add_triangle(0, 2, 3);
            p.add(m);
            if self.set.rulers {
                self.rulers(ui, outer, rect, map);
            }
            return;
        }
        if let Some(tex) = skin {
            let mut m = Mesh::with_texture(tex);
            for (q, uv) in map.quad([0.0, 0.0, w, h]).into_iter().zip([[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]) {
                m.vertices.push(epaint::Vertex { pos: q, uv: uv.into(), color: Color32::WHITE });
            }
            m.add_triangle(0, 1, 2);
            m.add_triangle(0, 2, 3);
            p.add(m);
        }
        if d.repeat {
            let q = map.quad([0.0, 0.0, w, h]).to_vec();
            p.add(Shape::closed_line(q, Stroke::new(1.0, tk().accent.gamma_multiply(0.7))));
        }
        let map = map.moved(self.ui.fold);
        self.overlays(ui, &p, rect, map, view);
        if self.set.rulers {
            self.rulers(ui, outer, rect, map);
        }
        self.text_ui(ui.ctx(), map);
        self.note_ui(ui.ctx(), map);
    }

    /// Verschieben und Zoomen mit Rad, Trackpad und Leertaste.
    fn navigate(&mut self, ui: &mut Ui, rect: Rect, resp: &Response) {
        let turns = self.set.turn_gesture;
        let mut twist = self.ui.twist;
        let tapped = pixelflop_sys::tapped();
        if let (true, Some(d)) = (resp.contains_pointer() && self.dialog.is_none(), self.dm()) {
            let size = [d.doc.width as f32, d.doc.height as f32];
            if let Some(v) = &mut d.view {
                v.navigate(ui, rect, size);
                if turns {
                    v.twist(ui, rect, &mut twist);
                }
                if tapped {
                    // Doppeltippen mit zwei Fingern: zwischen ganzem Bild und Originalgröße wechseln.
                    if (v.zoom - 1.0).abs() < 0.01 {
                        v.fit = true;
                    } else {
                        let at = ui.input(|i| i.pointer.hover_pos()).unwrap_or(rect.center());
                        v.zoom_at(1.0, (at - rect.center()) * ui.pixels_per_point());
                    }
                    ui.ctx().request_repaint();
                }
            }
        }
        self.ui.twist = twist;
    }
    /// Gesten mit mehreren Fingern auf dem Touchbildschirm. Solange sie laufen, malt der erste Finger nicht.
    fn touching(&mut self, ui: &Ui, rect: Rect, resp: &Response) -> bool {
        let (now, info, any) = ui.input(|i| (i.time, i.multi_touch(), i.any_touches()));
        if let Some(m) = info {
            if self.ui.fingers.is_none() {
                if !rect.contains(m.center_pos) || self.dialog.is_some() || !resp.contains_pointer() {
                    return false;
                }
                // Der erste Finger hat vielleicht schon einen Strich begonnen; der war nicht gemeint.
                if !matches!(std::mem::replace(&mut self.act, Act::None), Act::None) {
                    if let Some(d) = self.dm() {
                        d.doc = d.hist.now().clone();
                        d.touch_all();
                    }
                }
                self.ui.fingers = Some(crate::views::Fingers { since: now, most: 0, way: 0.0 });
            }
            if let Some(f) = &mut self.ui.fingers {
                f.most = f.most.max(m.num_touches);
                f.way += m.translation_delta.length() + (m.zoom_delta - 1.0).abs() * 100.0 + m.rotation_delta.abs() * 60.0;
            }
            return true;
        }
        let Some(f) = self.ui.fingers else { return false };
        if !any {
            self.ui.fingers = None;
            // Kurz angetippt: mit zwei Fingern rückgängig, mit drei wiederholen.
            if now - f.since < 0.35 && f.way < 12.0 {
                self.run(if f.most >= 3 { Cmd::Redo } else { Cmd::Undo });
            }
        }
        true
    }

    fn pointer(&mut self, ui: &mut Ui, rect: Rect, resp: &Response, map: Map) {
        let ctx = ui.ctx().clone();
        let (m, space, pos, down, up, held, dbl) = ctx.input(|i| {
            (
                i.modifiers,
                i.key_down(Key::Space),
                i.pointer.latest_pos(),
                i.pointer.button_pressed(PointerButton::Primary),
                i.pointer.button_released(PointerButton::Primary),
                mouse::mods(i),
                i.pointer.button_double_clicked(PointerButton::Primary),
            )
        });
        let typing = ctx.text_edit_focused();
        let free = self.dialog.is_none();
        // Bei offenem Menü schließt ein Klick nur das Menü.
        let over = resp.contains_pointer() && free && self.ui.quick.is_none();
        let Some(pos) = pos else { return };
        let mut p = map.doc(pos);
        let mut map = map;
        // Zwischen den Mausaktionen folgt der Nullpunkt der Kachel unter dem Zeiger.
        if let Some(d) = self.d().filter(|_| matches!(self.act, Act::None)) {
            let new = if d.repeat && self.xf.is_none() && self.crop.is_none() {
                let q = [self.ui.fold[0] + p[0], self.ui.fold[1] + p[1]];
                let (w, h) = (d.doc.width as f32, d.doc.height as f32);
                [(q[0] / w).floor() * w, (q[1] / h).floor() * h]
            } else {
                [0.0; 2]
            };
            if new != self.ui.fold {
                map = map.moved([new[0] - self.ui.fold[0], new[1] - self.ui.fold[1]]);
                self.ui.fold = new;
                p = map.doc(pos);
            }
        }
        if down && !free && resp.contains_pointer() {
            self.pick_range(p);
        }
        self.ui.cursor = (over && rect.contains(pos)).then_some(p);
        if over {
            self.cursor_icon(&ctx, pos, map, m, space && !typing);
        }
        // Tasten der Mausbelegung; während links ein Werkzeug arbeitet, bleiben die anderen still.
        let held = if typing { held & !mouse::SPACE } else { held };
        let job = ctx.input(|i| {
            let b = Btn::ALL.into_iter().find(|b| i.pointer.button_pressed(b.egui()))?;
            if b != Btn::Left && i.pointer.primary_down() { None } else { mouse::now().job(Place::Image, b, held, true, None) }
        });
        if (down || job.is_some()) && over && rect.contains(pos) {
            if let Some(id) = ctx.memory(|m| m.focused()) {
                ctx.memory_mut(|m| m.surrender_focus(id));
            }
            let view = self.d().and_then(|d| d.view);
            if job == Some(Job::Pan) || job.is_none() && self.tool == Tool::Hand {
                if let Some(v) = view {
                    self.act = Act::Pan(v, pos);
                }
            } else if let (Some(j), Some(v)) = (job, view) {
                self.act = if j == Job::Turn { Act::Turn(v, pos) } else { Act::ZoomDrag { from: pos, at: p, zoom: v.zoom, moved: true } };
            } else if self.tool == Tool::RotateView {
                if dbl {
                    self.view_cmd(crate::more::Extra::TurnReset);
                } else if let Some(v) = self.d().and_then(|d| d.view) {
                    self.act = Act::Turn(v, pos);
                }
            } else if let (Some(v), true) = (view, matches!(self.act, Act::None) && self.beside(pos, map, m)) {
                self.act = Act::Pan(v, pos);
                self.ui.aside = Some(pos);
            } else {
                let f = self.pressure(&ctx);
                self.press(p, pos, m, map, dbl, f);
            }
            // Bei kurzem Antippen liegen Drücken und Loslassen im selben Bild.
            if up {
                self.release(p, pos, m, map);
            }
            return;
        }
        let other_up = matches!(self.act, Act::Pan(..) | Act::Turn(..) | Act::ZoomDrag { .. }) && ctx.input(|i| Btn::ALL[1..].iter().any(|b| i.pointer.button_released(b.egui())));
        // Ein Klick neben das Bild ohne Bewegung wirkt weiter wie das Werkzeug, etwa zum Aufheben der Auswahl.
        if let Some(from) = self.ui.aside.filter(|_| matches!(self.act, Act::Pan(..))) {
            if from.distance(pos) >= 4.0 {
                self.ui.aside = None;
            } else if up {
                self.ui.aside = None;
                self.act = Act::None;
                if !self.tool.has_brush() {
                    self.press(p, pos, m, map, dbl, 1.0);
                }
                self.release(p, pos, m, map);
                return;
            } else {
                return;
            }
        }
        if up || other_up {
            self.drag(&ctx, p, pos, m, map);
            self.release(p, pos, m, map);
        } else if ctx.input(|i| i.pointer.any_down() && i.events.iter().any(|e| matches!(e, Event::PointerMoved(_) | Event::ModifiersChanged(_)))) {
            self.drag(&ctx, p, pos, m, map);
        } else if self.tool == Tool::Liquify && self.opt.liquify != Liquify::Push {
            if let Act::Paint(pt) = &self.act {
                let q = pt.last;
                let f = self.pressure(&ctx);
                self.paint_to(q, f);
                ctx.request_repaint_after(std::time::Duration::from_millis(16));
            }
        }
    }

    /// Liegt der Punkt so weit neben dem Bild, dass Ziehen die Ansicht verschiebt? Auswahlen, Formen und Striche dürfen
    /// weiter knapp neben dem Bild beginnen, Werkzeuge mit weiten Wegen wie der Verlauf überall.
    fn beside(&self, pos: Pos2, map: Map, m: Modifiers) -> bool {
        use Tool::*;
        let Some(d) = self.d() else { return false };
        if m.any() || d.repeat || self.xf.is_some() || self.warp.is_some() || self.text.is_some() || self.crop.is_some() {
            return false;
        }
        let q = map.doc(pos);
        let away = |v: f32, n: u32| (-v).max(v - n as f32).max(0.0);
        let far = away(q[0], d.doc.width).hypot(away(q[1], d.doc.height)) * map.s;
        let edge = match self.tool {
            Gradient | Pen | PenCurve | PenFree | PathSelect | Crop | PerspCrop | Slice | Artboard | Zoom | Hand | RotateView => return false,
            Move if self.guide_at(q, map).is_some() => return false,
            Move | Wand | Eyedropper | Sampler | Note | Count | RedEye | Bucket | EraserMagic | MarqueeRow | MarqueeCol => 0.0,
            t if t.has_brush() => 48.0 + self.opt.brush(t).size / 2.0 * map.s,
            _ => 48.0,
        };
        far > edge
    }
    /// Hilfslinie unter dem Zeiger: waagerecht und Nummer.
    fn guide_at(&self, p: P, map: Map) -> Option<(bool, usize)> {
        let d = self.d().filter(|_| self.set.guides)?;
        let near = |v: &[f32], c: f32| v.iter().position(|g| (g - c).abs() * map.s < 4.0);
        near(&d.doc.guides_v, p[0]).map(|i| (false, i)).or_else(|| near(&d.doc.guides_h, p[1]).map(|i| (true, i)))
    }

    fn cursor_icon(&self, ctx: &Context, pos: Pos2, map: Map, m: Modifiers, space: bool) {
        use CursorIcon as C;
        let icon = if matches!(self.act, Act::Pan(..)) {
            C::Grabbing
        } else if space || matches!(self.tool, Tool::Hand | Tool::RotateView) || matches!(self.act, Act::None) && self.beside(pos, map, m) {
            C::Grab
        } else if let Some(x) = &self.xf {
            match Self::xf_handle(x, map, pos) {
                Handle::Inside => C::Move,
                Handle::Outside => C::Alias,
                Handle::Corner(i) => if i % 2 == 0 { C::ResizeNwSe } else { C::ResizeNeSw },
                Handle::Edge(i) => if i % 2 == 0 { C::ResizeVertical } else { C::ResizeHorizontal },
            }
        } else if self.warp.is_some() {
            C::Default
        } else if self.tool.has_brush() && !(m.alt && matches!(self.tool, Tool::Brush | Tool::Pencil | Tool::Mixer)) {
            let b = self.opt.brush(self.tool);
            if b.size * map.s < 5.0 { C::Crosshair } else { C::None }
        } else {
            match self.tool {
                Tool::Move => C::Move,
                Tool::Text => C::Text,
                Tool::Zoom => if m.alt { C::ZoomOut } else { C::ZoomIn },
                Tool::PathSelect => C::Default,
                Tool::Crop => match self.crop_handle(pos, map) {
                    0 | 4 => C::ResizeNwSe,
                    2 | 6 => C::ResizeNeSw,
                    1 | 5 => C::ResizeVertical,
                    3 | 7 => C::ResizeHorizontal,
                    8 => C::Move,
                    _ => C::Crosshair,
                },
                Tool::Artboard | Tool::Slice => self.area_cursor(pos, map),
                Tool::Patch | Tool::ContentMove if self.d().and_then(|d| d.doc.selection.as_ref()).is_some_and(|s| {
                    let q = map.doc(pos);
                    s.get(q[0].floor() as i32, q[1].floor() as i32) > 127
                }) => C::Move,
                _ => C::Crosshair,
            }
        };
        ctx.set_cursor_icon(icon);
    }

    /// Griffe des Freistellrahmens im Uhrzeigersinn ab links oben, 8 innen, 9 außen.
    fn crop_handle(&self, pos: Pos2, map: Map) -> usize {
        let Some(c) = &self.crop else { return 9 };
        let [x0, y0, x1, y1] = c.rect;
        let (mx, my) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let pts = [[x0, y0], [mx, y0], [x1, y0], [x1, my], [x1, y1], [mx, y1], [x0, y1], [x0, my]];
        if let Some(i) = pts.iter().position(|q| map.scr(*q).distance(pos) < 11.0) {
            return i;
        }
        let q = map.doc(pos);
        if q[0] > x0 && q[0] < x1 && q[1] > y0 && q[1] < y1 { 8 } else { 9 }
    }

    fn press(&mut self, p: P, pos: Pos2, m: Modifiers, map: Map, dbl: bool, force: f32) {
        if let Some(x) = &self.xf {
            if dbl {
                self.commit_transform();
                return;
            }
            self.act = Act::XfDrag { h: Self::xf_handle(x, map, pos), from: p, quad: x.quad };
            return;
        }
        if self.warp.is_some() {
            self.act = Act::Warp;
            self.warp_press(p, map, dbl);
            return;
        }
        if self.text.is_some() {
            self.end_text();
            // Der Klick neben den Text beendet nur die Eingabe.
            return;
        }
        // Hilfslinien mit dem Verschieben-Werkzeug greifen.
        if self.tool == Tool::Move {
            if let Some((horizontal, i)) = self.guide_at(p, map) {
                self.act = Act::Guide { horizontal, i };
                return;
            }
        }
        // Strg/Cmd leiht sich das Verschieben-Werkzeug aus.
        if m.command && !matches!(self.tool, Tool::Move | Tool::Hand | Tool::RotateView | Tool::Zoom | Tool::Pen | Tool::PathSelect | Tool::Crop | Tool::PerspCrop | Tool::Slice | Tool::Artboard | Tool::Note | Tool::Count | Tool::Sampler | Tool::Text) && matches!(self.act, Act::None) {
            self.start_move(p, Modifiers { command: false, ..m });
            return;
        }
        if self.extra_press(p, pos, m, map, dbl) {
            return;
        }
        let mode = self.mode(m);
        let in_sel = self.d().is_some_and(|d| d.doc.selection.as_ref().is_some_and(|s| s.get(p[0].floor() as i32, p[1].floor() as i32) > 127));
        match self.tool {
            Tool::Move => self.start_move(p, m),
            Tool::MarqueeRect | Tool::MarqueeEllipse => {
                if let (true, Combine::Replace, Some(base)) = (in_sel, mode, self.d().and_then(|d| d.doc.selection.clone())) {
                    self.act = Act::MoveSel { from: p, base };
                    return;
                }
                self.act = Act::Marquee { from: p, to: p, mode, held: m };
            }
            Tool::MarqueeRow | Tool::MarqueeCol => {
                let Some(d) = self.d() else { return };
                let (w, h) = (d.doc.width, d.doc.height);
                let (x, y) = (p[0].floor() as i32, p[1].floor() as i32);
                let r = if self.tool == Tool::MarqueeRow { IRect::from_size(0, y, w, 1) } else { IRect::from_size(x, 0, 1, h) };
                self.select(self.tool.name(), selection::rect(w, h, r), mode);
            }
            Tool::Lasso | Tool::LassoMagnet => {
                if let (true, Combine::Replace, Some(base)) = (in_sel && self.tool == Tool::Lasso, mode, self.d().and_then(|d| d.doc.selection.clone())) {
                    self.act = Act::MoveSel { from: p, base };
                    return;
                }
                let magnet = if self.tool == Tool::LassoMagnet { self.sample_image(true).map(Arc::new) } else { None };
                self.act = Act::Lasso { pts: vec![p], mode, magnet };
            }
            Tool::LassoPoly => {
                if let Act::Poly { pts, mode } = &mut self.act {
                    let close = dbl || pts.first().is_some_and(|f| dist(*f, p) * map.s < 8.0);
                    if !close {
                        pts.push(p);
                        return;
                    }
                    let (v, md) = (std::mem::take(pts), *mode);
                    self.act = Act::None;
                    self.finish_polygon(v, md);
                } else {
                    self.act = Act::Poly { pts: vec![p], mode };
                }
            }
            Tool::QuickSelect => {
                let Some(img) = self.sample_image(self.opt.all_layers) else { return };
                let Some(d) = self.d() else { return };
                let base = if m.alt || m.shift || self.opt.combine != Combine::Replace { d.doc.selection.clone() } else { None };
                let acc = Mask::new(img.w, img.h, 0);
                self.act = Act::Quick { img: Arc::new(img), acc, base, sub: mode == Combine::Subtract, last: p };
                self.quick_step(p);
            }
            Tool::Wand => {
                let Some(img) = self.sample_image(self.opt.all_layers) else { return };
                let mk = selection::wand(&img, p[0].floor() as i32, p[1].floor() as i32, self.opt.tolerance, self.opt.contiguous, self.opt.antialias);
                if mk.is_blank() {
                    if mode == Combine::Replace {
                        self.run(Cmd::Deselect);
                    }
                } else {
                    self.select(self.tool.name(), mk, mode);
                }
            }
            Tool::Crop => {
                if dbl {
                    self.commit_crop();
                    return;
                }
                let h = self.crop_handle(pos, map);
                if let Some(c) = &self.crop {
                    self.act = Act::CropDrag { h, from: p, rect: c.rect };
                } else {
                    self.start_crop();
                }
            }
            Tool::Eyedropper => {
                self.pick(p, m.alt);
                self.act = Act::Pick { back: m.alt };
            }
            Tool::Ruler => {
                self.ruler = Some((p, p));
                self.act = Act::Ruler;
            }
            Tool::RedEye => self.act = Act::RedEye { from: p, to: p },
            Tool::Brush | Tool::Pencil | Tool::Mixer if m.alt => {
                self.pick(p, false);
                self.act = Act::Pick { back: false };
            }
            Tool::Stamp | Tool::Heal if m.alt => {
                self.clone_from = Some(p);
                (self.clone_off, self.plane_off) = (None, None);
                self.toast(t("Quelle gesetzt.", "Source set."));
            }
            x if x.paints() => self.start_paint(p, force, m.shift),
            Tool::EraserMagic | Tool::Bucket => self.flood(p),
            Tool::Gradient => self.act = Act::Gradient { from: p, to: p },
            Tool::Pen => self.pen_press(p, map),
            Tool::PenCurve => self.curve_press(p, m, map, dbl),
            Tool::PenFree => self.act = Act::PenFree(vec![p]),
            Tool::PathSelect => self.path_press(p, map),
            Tool::Text => self.act = Act::TextBox { from: p, to: p },
            x if x.is_shape() || x == Tool::Frame => self.act = Act::Shape { from: p, to: p },
            Tool::Zoom => self.act = Act::ZoomDrag { from: pos, at: p, zoom: self.d().and_then(|d| d.view).map_or(1.0, |v| v.zoom), moved: false },
            _ => {}
        }
    }

    fn quick_step(&mut self, p: P) {
        let r = (self.opt.brush(Tool::QuickSelect).size / 2.0).max(2.0);
        let tol = self.opt.tolerance as f32;
        let App { act: Act::Quick { img, acc, base, sub, last }, docs, cur, .. } = self else { return };
        *last = p;
        let e = (r * 3.0) as i32 + 6;
        let win = IRect::new(p[0] as i32 - e, p[1] as i32 - e, p[0] as i32 + e, p[1] as i32 + e).intersect(&img.rect());
        if win.is_empty() {
            return;
        }
        let part = selection::quick_select(&img.crop(win), p[0] - win.x0 as f32, p[1] - win.y0 as f32, r, tol);
        for y in 0..win.h() {
            for x in 0..win.w() {
                let v = part.get(x, y);
                if v > acc.get(x + win.x0, y + win.y0) {
                    acc.set(x + win.x0, y + win.y0, v);
                }
            }
        }
        if let Some(d) = docs.get_mut(*cur) {
            let mode = if *sub { Combine::Subtract } else { Combine::Add };
            d.doc.selection = selection::combine(base.as_deref(), acc.clone(), mode).map(Arc::new);
        }
    }

    fn drag(&mut self, ctx: &Context, p: P, pos: Pos2, m: Modifiers, map: Map) {
        let ppp = ctx.pixels_per_point();
        match &mut self.act {
            Act::None | Act::Poly { .. } => {}
            Act::Pan(v, from) => {
                let (mut v, d) = (*v, pos - *from);
                v.pan(d * ppp);
                if let Some(doc) = self.dm() {
                    doc.view = Some(v);
                }
            }
            Act::Turn(v, from) => {
                let (v, from) = (*v, *from);
                let Some(r) = self.ui.canvas else { return };
                let c = r.center();
                let by = (pos - c).angle() - (from - c).angle();
                let mut a = v.angle + by;
                if m.shift {
                    a = (a / 15f32.to_radians()).round() * 15f32.to_radians();
                }
                if let Some(doc) = self.dm() {
                    doc.view = Some(View { angle: crate::views::tidy(a), ..v });
                }
            }
            Act::ZoomDrag { from, zoom, moved, .. } => {
                let dx = pos.x - from.x;
                *moved |= dx.abs() > 4.0;
                if *moved {
                    let (z, f) = (*zoom * (dx / 120.0).exp(), *from);
                    self.zoom_to(z, Some(f));
                }
            }
            Act::Paint(_) => {
                // Alle Zwischenpunkte des Bildes nutzen, sonst werden schnelle Striche eckig.
                let pts: Vec<Pos2> = ctx.input(|i| i.events.iter().filter_map(|e| if let Event::PointerMoved(q) = e { Some(*q) } else { None }).collect());
                let f = self.pressure(ctx);
                let last = if let Act::Paint(pt) = &self.act { pt.last } else { p };
                let axis = (p[0] - last[0]).abs() >= (p[1] - last[1]).abs();
                for q in pts {
                    let mut q = map.doc(q);
                    if m.shift {
                        if axis { q[1] = last[1] } else { q[0] = last[0] }
                    }
                    self.paint_to(q, f);
                }
            }
            Act::Marquee { to, .. } | Act::Gradient { to, .. } | Act::Shape { to, .. } | Act::TextBox { to, .. } | Act::RedEye { to, .. } => *to = p,
            Act::Lasso { pts, magnet, .. } => {
                let q = magnet.as_ref().map_or(p, |img| edge_near(img, p, (12.0 / map.s).clamp(3.0, 40.0)));
                if pts.last().is_none_or(|l| dist(*l, q) * map.s > 1.5) {
                    pts.push(q);
                }
            }
            Act::Quick { last, .. } => {
                let (a, step) = (*last, (self.opt.brush(Tool::QuickSelect).size / 4.0).max(2.0));
                let n = (dist(a, p) / step).floor() as i32;
                // Lange Wege nur grob abtasten, damit die Bedienung flüssig bleibt.
                let n = n.min(6);
                for i in 1..=n {
                    let k = i as f32 / n as f32;
                    self.quick_step([a[0] + (p[0] - a[0]) * k, a[1] + (p[1] - a[1]) * k]);
                }
            }
            Act::MoveSel { from, base } => {
                let (dx, dy) = ((p[0] - from[0]).round() as i32, (p[1] - from[1]).round() as i32);
                let b = base.clone();
                if let Some(d) = self.dm() {
                    d.doc.selection = Some(b);
                    Self::shift_selection(&mut d.doc, dx, dy);
                }
            }
            Act::Move(_) => self.drag_move(p, m, map),
            Act::CropDrag { h, from, rect } => {
                let (h, from, r) = (*h, *from, *rect);
                self.drag_crop(h, from, r, p, m);
            }
            Act::XfDrag { h, from, quad } => {
                let (h, from, quad) = (*h, *from, *quad);
                self.drag_transform(h, from, quad, p, m);
            }
            Act::Pen { sub, i } => {
                let (sub, i) = (*sub, *i);
                if let Some(a) = self.dm().and_then(|d| d.path_work.get_mut(sub)).and_then(|s| s.anchors.get_mut(i)) {
                    let q = if m.shift { snap45(a.p, p) } else { p };
                    if dist(a.p, q) * map.s > 3.0 {
                        a.hout = q;
                        a.hin = [2.0 * a.p[0] - q[0], 2.0 * a.p[1] - q[1]];
                    }
                }
            }
            Act::Curve { sub, i } => {
                let (sub, i) = (*sub, *i);
                self.curve_move(sub, i, p);
            }
            Act::PenFree(pts) => {
                if pts.last().is_none_or(|l| dist(*l, p) * map.s > 2.0) {
                    pts.push(p);
                }
            }
            Act::PathDrag { sub, i, part } => {
                let (sub, i, part) = (*sub, *i, *part);
                if let Some(a) = self.dm().and_then(|d| d.path_work.get_mut(sub)).and_then(|s| s.anchors.get_mut(i)) {
                    let mirror = |q: P| [2.0 * a.p[0] - q[0], 2.0 * a.p[1] - q[1]];
                    match part {
                        0 => {
                            let (dx, dy) = (p[0] - a.p[0], p[1] - a.p[1]);
                            for v in [&mut a.p, &mut a.hin, &mut a.hout] {
                                *v = [v[0] + dx, v[1] + dy];
                            }
                        }
                        1 => {
                            a.hin = p;
                            if !m.alt {
                                a.hout = mirror(p);
                            }
                        }
                        _ => {
                            a.hout = p;
                            if !m.alt {
                                a.hin = mirror(p);
                            }
                        }
                    }
                }
            }
            Act::Ruler => {
                if let Some(r) = &mut self.ruler {
                    r.1 = if m.shift { snap45(r.0, p) } else { p };
                }
            }
            Act::Guide { horizontal, i } => {
                let (h, i) = (*horizontal, *i);
                if let Some(d) = self.dm() {
                    let (v, c) = if h { (&mut d.doc.guides_h, p[1]) } else { (&mut d.doc.guides_v, p[0]) };
                    if let Some(g) = v.get_mut(i) {
                        *g = c.round();
                    }
                }
            }
            Act::Pick { back } => {
                let b = *back;
                self.pick(p, b);
            }
            Act::Warp => self.warp_drag(p),
            _ => self.extra_drag(p, m),
        }
    }

    fn drag_crop(&mut self, h: usize, from: P, r0: [f32; 4], p: P, m: Modifiers) {
        let ratio = match (self.opt.crop_ratio, m.shift) {
            (Some([a, b]), _) => Some(a / b),
            (None, true) => Some((r0[2] - r0[0]) / (r0[3] - r0[1]).max(1.0)),
            _ => None,
        };
        let bounds = self.d().map(|d| [d.doc.width as f32, d.doc.height as f32]).unwrap_or([0.0; 2]);
        let near = |v: f32, e: f32| if (v - e).abs() < e.max(100.0) * 0.008 { e } else { v };
        let p = if self.set.snap { [near(near(p[0], 0.0), bounds[0]), near(near(p[1], 0.0), bounds[1])] } else { p };
        let Some(c) = &mut self.crop else { return };
        let [mut x0, mut y0, mut x1, mut y1] = r0;
        match h {
            8 => {
                let (dx, dy) = (p[0] - from[0], p[1] - from[1]);
                c.rect = [x0 + dx, y0 + dy, x1 + dx, y1 + dy];
                return;
            }
            9 => {
                if dist(from, p) > 2.0 {
                    c.rect = drag_rect(from, p, ratio, m.alt);
                }
                return;
            }
            // Ecken: gegenüberliegende Ecke bleibt stehen.
            0 | 2 | 4 | 6 => {
                let o = match h {
                    0 => [x1, y1],
                    2 => [x0, y1],
                    4 => [x0, y0],
                    _ => [x1, y0],
                };
                c.rect = drag_rect(o, p, ratio, false);
            }
            _ => {
                match h {
                    1 => y0 = p[1],
                    5 => y1 = p[1],
                    3 => x1 = p[0],
                    _ => x0 = p[0],
                }
                if let Some(r) = ratio {
                    if h == 1 || h == 5 {
                        let (cx, w) = ((x0 + x1) / 2.0, (y1 - y0).abs() * r);
                        (x0, x1) = (cx - w / 2.0, cx + w / 2.0);
                    } else {
                        let (cy, hh) = ((y0 + y1) / 2.0, (x1 - x0).abs() / r);
                        (y0, y1) = (cy - hh / 2.0, cy + hh / 2.0);
                    }
                }
                c.rect = [x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)];
            }
        }
        if c.rect[2] - c.rect[0] < 1.0 {
            c.rect[2] = c.rect[0] + 1.0;
        }
        if c.rect[3] - c.rect[1] < 1.0 {
            c.rect[3] = c.rect[1] + 1.0;
        }
    }

    fn marquee_rect(&self, a: P, b: P, m: Modifiers, held: Modifiers) -> [f32; 4] {
        // Beim Drücken gehaltene Tasten wählten die Verknüpfung, danach gedrückte formen das Rechteck.
        let had = self.d().is_some_and(|d| d.doc.selection.is_some());
        let square = m.shift && (!held.shift || !had);
        let mid = m.alt && (!held.alt || !had);
        let [x, y] = self.opt.marquee_size;
        match self.opt.marquee {
            MarqueeStyle::Fixed => [b[0].floor(), b[1].floor(), b[0].floor() + x.max(1.0), b[1].floor() + y.max(1.0)],
            MarqueeStyle::Ratio => drag_rect(a, b, Some(x.max(0.01) / y.max(0.01)), mid),
            MarqueeStyle::Free => drag_rect(a, b, square.then_some(1.0), mid),
        }
    }

    fn release(&mut self, p: P, pos: Pos2, m: Modifiers, map: Map) {
        if matches!(self.act, Act::Poly { .. }) {
            return;
        }
        let _ = pos;
        if let (Some((back, ink)), Some(d)) = (self.picked.take(), self.dm()) {
            let c = d.doc.color.remember(ink);
            let c = [c[0], c[1], c[2], 255];
            if back { self.bg = c } else { self.fg = c }
        }
        match std::mem::replace(&mut self.act, Act::None) {
            Act::Paint(pt) => self.end_paint(pt),
            Act::ZoomDrag { from, moved: false, .. } => {
                let z = self.d().and_then(|d| d.view).map_or(1.0, |v| v.zoom);
                self.zoom_to(if m.alt { z / 1.5 } else { z * 1.5 }, Some(from));
            }
            Act::Marquee { from, to, mode, held } => {
                let Some(d) = self.d() else { return };
                let (w, h) = (d.doc.width, d.doc.height);
                if dist(from, to) * map.s < 3.0 && self.opt.marquee != MarqueeStyle::Fixed {
                    if mode == Combine::Replace && d.doc.selection.is_some() {
                        self.run(Cmd::Deselect);
                    }
                    return;
                }
                let r = self.marquee_rect(from, to, m, held);
                if self.tool == Tool::ObjectSelect {
                    let hint = selection::rect(w, h, IRect::new(r[0].round() as i32, r[1].round() as i32, r[2].round() as i32, r[3].round() as i32));
                    self.select_object(hint, mode);
                    return;
                }
                let mask = if self.tool == Tool::MarqueeEllipse {
                    selection::ellipse(w, h, r[0], r[1], r[2], r[3])
                } else {
                    selection::rect(w, h, IRect::new(r[0].round() as i32, r[1].round() as i32, r[2].round() as i32, r[3].round() as i32))
                };
                actions::note(Step::Select { ellipse: self.tool == Tool::MarqueeEllipse, rect: r, mode });
                self.select(self.tool.name(), mask, mode);
            }
            Act::Lasso { pts, mode, .. } if self.tool == Tool::ObjectSelect && pts.len() > 2 => {
                if let Some(d) = self.d() {
                    let hint = selection::polygon(d.doc.width, d.doc.height, &pts);
                    self.select_object(hint, mode);
                }
            }
            Act::Lasso { pts, mode, .. } => self.finish_polygon(pts, mode),
            Act::Warp => self.warp_release(),
            Act::Pen { .. } | Act::PathDrag { .. } | Act::Curve { .. } => self.path_changed(),
            a @ (Act::PatchDrag { .. } | Act::PerspNew { .. } | Act::Persp { .. } | Act::AreaNew { .. } | Act::AreaDrag { .. } | Act::PinDrag { .. }) => self.extra_release(a, p, m, map),
            Act::Quick { .. } => {
                if let Some(d) = self.dm() {
                    d.commit(Tool::QuickSelect.name());
                }
            }
            Act::MoveSel { from, .. } => {
                let moved = dist(from, p) * map.s >= 1.0;
                if !moved {
                    self.run(Cmd::Deselect);
                } else if let Some(d) = self.dm() {
                    d.commit(t("Auswahl verschieben", "Move Selection"));
                }
            }
            Act::Move(mv) => self.end_move(mv),
            Act::Gradient { from, to } => {
                let to = if m.shift { snap45(from, to) } else { to };
                if dist(from, to) >= 1.0 {
                    self.apply_gradient(from, to);
                }
            }
            Act::Shape { from, to } => self.finish_shape(from, to, m),
            Act::TextBox { from, to } => {
                let wide = (to[0] - from[0]).abs() * map.s > 24.0;
                let at = if wide { [from[0].min(to[0]), from[1].min(to[1])] } else { from };
                self.text_at(at, wide.then(|| (to[0] - from[0]).abs()));
            }
            Act::RedEye { from, to } => {
                let r = dist(from, to).max(4.0);
                self.edit_pixels(Tool::RedEye.name(), |d, _| {
                    let Some(l) = d.active_mut().filter(|l| l.is_raster() && !l.lock_pixels && l.pixels.w > 0) else { return false };
                    let c = [from[0] - l.x as f32, from[1] - l.y as f32];
                    paint::red_eye(Arc::make_mut(&mut l.pixels), c, r, 0.6);
                    true
                });
            }
            Act::PenFree(pts) if pts.len() > 2 => {
                let closed = dist(pts[0], pts[pts.len() - 1]) * map.s < 12.0;
                let op = self.opt.path_op;
                if let Some(d) = self.dm() {
                    let op = op.filter(|_| !d.path_work.is_empty());
                    d.path_work.push(SubPath { op, ..smooth_path(&pts, 2.0 / map.s, closed) });
                }
                self.path_changed();
            }
            Act::Guide { horizontal, i } => {
                if let Some(d) = self.dm() {
                    let lim = if horizontal { d.doc.height } else { d.doc.width } as f32;
                    let v = if horizontal { &mut d.doc.guides_h } else { &mut d.doc.guides_v };
                    if v.get(i).is_some_and(|g| *g < 0.0 || *g > lim) {
                        v.remove(i);
                    }
                    if &d.doc != d.hist.now() {
                        d.commit(t("Hilfslinie", "Guide"));
                    }
                }
            }
            _ => {}
        }
    }

    fn flood(&mut self, p: P) {
        let Some(img) = self.sample_image(self.opt.all_layers) else { return };
        let (x, y, o) = (p[0].floor() as i32, p[1].floor() as i32, &self.opt);
        let drawn = self.tool == Tool::Bucket && o.contiguous && (o.fill_gap >= 1.0 || o.fill_under > 0.0);
        let m = if drawn { selection::ink_area(&img, x, y, o.tolerance, o.fill_gap, o.fill_under) } else { selection::wand(&img, x, y, o.tolerance, o.contiguous, o.antialias) };
        let (fg, bg, op, name) = (self.fg, self.bg, o.fill_opacity, self.tool.name());
        if self.tool == Tool::Bucket {
            use crate::tools::BucketKind;
            let kind = o.fill_kind;
            let rim = (kind != BucketKind::Area).then(|| selection::rim(&m, o.fill_rim));
            self.edit_pixels(name, |d, _| {
                // Zusammen bekommt die Fläche die Vordergrund- und der Rand die Hintergrundfarbe.
                let area = kind != BucketKind::Rim && d.fill_mask(&m, fg, op);
                rim.is_some_and(|r| d.fill_mask(&r, if kind == BucketKind::Both { bg } else { fg }, op)) || area
            });
            return;
        }
        self.edit_pixels(name, |d, _| {
            let sel = d.selection.clone();
            d.selection = selection::combine(sel.as_deref(), m, if sel.is_some() { Combine::Intersect } else { Combine::Replace }).map(Arc::new);
            let ok = d.selection.is_some() && d.clear_pixels();
            d.selection = sel;
            ok
        });
    }
    pub fn gradient_spec(&self) -> GradientSpec {
        let o = &self.opt;
        let stops = match o.gradient_live {
            1 => vec![GradientStop { pos: 0.0, color: self.fg }, GradientStop { pos: 1.0, color: self.bg }],
            2 => vec![GradientStop { pos: 0.0, color: self.fg }, GradientStop { pos: 1.0, color: [self.fg[0], self.fg[1], self.fg[2], 0] }],
            _ => o.gradient.clone(),
        };
        GradientSpec { kind: o.gradient_kind, stops, reverse: o.gradient_reverse, dither: o.gradient_dither }
    }
    fn apply_gradient(&mut self, a: P, b: P) {
        let g = self.gradient_spec();
        let op = self.opt.fill_opacity;
        let name = Tool::Gradient.name();
        if let Some(target) = self.d().and_then(|d| d.grey()) {
            self.edit(name, |d, _| {
                let (w, h) = (d.width, d.height);
                // Den Verlauf auf einer Hilfsebene rechnen und als Helligkeit in die Maske übernehmen.
                if let (Grey::Mask, Some(m)) = (target, d.active_mut().and_then(|l| l.mask.as_mut())) {
                    let r = IRect::new(0, 0, w as i32, h as i32).translate(-m.x, -m.y);
                    m.data = Arc::new(m.data.crop(r, m.outside));
                    (m.x, m.y) = (0, 0);
                }
                let Some((base, ..)) = target.get(d) else { return false };
                let mut h = Document::from_layers(d.width, d.height, 72.0, vec![Layer::raster("", base.to_pixels(), 0, 0)]);
                if target != Grey::Quick {
                    h.selection.clone_from(&d.selection);
                }
                if !h.gradient_active(&g, a, b, op) {
                    return false;
                }
                target.set(d, Mask::from_luma(&h.layers[0].pixels))
            });
            return;
        }
        self.edit_pixels(name, |d, _| d.gradient_active(&g, a, b, op));
    }

    fn pen_press(&mut self, p: P, map: Map) {
        let op = self.opt.path_op;
        let Some(d) = self.dm() else { return };
        if d.pen_open {
            let n = d.path_work.len() - 1;
            let s = &mut d.path_work[n];
            if s.anchors.len() > 1 && dist(s.anchors[0].p, p) * map.s < 9.0 {
                s.closed = true;
                d.pen_open = false;
                self.act = Act::Pen { sub: n, i: 0 };
                return;
            }
            s.anchors.push(Anchor::corner(p));
            self.act = Act::Pen { sub: n, i: s.anchors.len() - 1 };
        } else {
            let op = op.filter(|_| !d.path_work.is_empty());
            d.path_work.push(SubPath { anchors: vec![Anchor::corner(p)], closed: false, op });
            d.pen_open = true;
            self.act = Act::Pen { sub: d.path_work.len() - 1, i: 0 };
        }
    }
    /// Welche Punkte eines Teilpfads der Kurvenstift rundet.
    fn curve_flags(d: &Doc, sub: usize) -> Vec<bool> {
        let Some(s) = d.path_work.get(sub) else { return vec![] };
        if d.curve.0 == sub && d.curve.1.len() == s.anchors.len() { d.curve.1.clone() } else { s.smooth() }
    }
    fn curve_press(&mut self, p: P, m: Modifiers, map: Map, dbl: bool) {
        let op = self.opt.path_op;
        let Some(d) = self.dm() else { return };
        let last = d.path_work.len().saturating_sub(1);
        // Solange ein Pfad offen ist, geht es nur um ihn.
        let subs = if d.pen_open { last..d.path_work.len() } else { 0..d.path_work.len() };
        let near = |q: P| dist(q, p) * map.s < 9.0;
        let hit = subs.clone().rev().find_map(|s| d.path_work[s].anchors.iter().rposition(|a| near(a.p)).map(|i| (s, i)));
        if let Some((sub, i)) = hit {
            let mut on = Self::curve_flags(d, sub);
            let n = on.len();
            let s = &mut d.path_work[sub];
            if m.alt || dbl {
                on[i] = !on[i];
                s.round_at(&on, i);
            } else if d.pen_open && i == 0 && n > 2 {
                s.closed = true;
                d.pen_open = false;
                s.round_at(&on, 0);
            }
            (d.pen_sel, d.curve) = (Some((sub, i)), (sub, on));
            self.act = Act::Curve { sub, i };
            return;
        }
        d.pen_sel = None;
        let line = subs.filter_map(|s| d.path_work[s].nearest(p).map(|(i, e)| (s, i, e))).filter(|h| h.2 * map.s < 6.0).min_by(|a, b| a.2.total_cmp(&b.2));
        let (sub, i) = match line {
            Some((s, i, _)) => (s, i + 1),
            None if d.pen_open => (last, d.path_work[last].anchors.len()),
            None => {
                let op = op.filter(|_| !d.path_work.is_empty());
                d.path_work.push(SubPath { anchors: vec![], closed: false, op });
                d.pen_open = true;
                (d.path_work.len() - 1, 0)
            }
        };
        let mut on = Self::curve_flags(d, sub);
        on.insert(i, !m.alt);
        let s = &mut d.path_work[sub];
        s.anchors.insert(i, Anchor::corner(p));
        s.round_at(&on, i);
        d.curve = (sub, on);
        if line.is_some() {
            d.pen_sel = Some((sub, i));
        }
        self.act = Act::Curve { sub, i };
    }
    fn curve_move(&mut self, sub: usize, i: usize, p: P) {
        let Some(d) = self.dm() else { return };
        let on = Self::curve_flags(d, sub);
        let Some(s) = d.path_work.get_mut(sub) else { return };
        if let Some(a) = s.anchors.get_mut(i).filter(|a| a.p != p) {
            *a = Anchor::corner(p);
            s.round_at(&on, i);
        }
        d.curve = (sub, on);
    }
    fn path_press(&mut self, p: P, map: Map) {
        let Some(d) = self.dm() else { return };
        let near = |q: P| dist(q, p) * map.s < 8.0;
        let mut hit = None;
        for (s, sp) in d.path_work.iter().enumerate() {
            for (i, a) in sp.anchors.iter().enumerate() {
                let part = if near(a.p) { Some(0) } else if near(a.hin) { Some(1) } else if near(a.hout) { Some(2) } else { None };
                if let Some(part) = part {
                    hit = Some((s, i, part));
                }
            }
        }
        d.pen_sel = hit.map(|h| (h.0, h.1));
        if let Some((sub, i, part)) = hit {
            self.act = Act::PathDrag { sub, i, part };
        }
    }

    // ---- Einblendungen ----

    fn overlays(&mut self, ui: &Ui, p: &Painter, rect: Rect, map: Map, view: View) {
        let k = tk();
        let ctx = ui.ctx();
        let line = |a: Pos2, b: Pos2| {
            p.line_segment([a, b], Stroke::new(2.5, Color32::from_black_alpha(110)));
            p.line_segment([a, b], Stroke::new(1.0, Color32::WHITE));
        };
        let poly = |pts: &[P], closed: bool| {
            let v: Vec<Pos2> = pts.iter().map(|q| map.scr(*q)).collect();
            let sh = |s: Stroke| if closed { Shape::closed_line(v.clone(), s) } else { Shape::line(v.clone(), s) };
            p.add(sh(Stroke::new(2.5, Color32::from_black_alpha(110))));
            p.add(sh(Stroke::new(1.0, Color32::WHITE)));
        };
        let knob = |c: Pos2| {
            p.rect(Rect::from_center_size(c, Vec2::splat(8.0)), 2.0, Color32::WHITE, Stroke::new(1.5, k.accent), StrokeKind::Middle);
        };
        let label = |at: Pos2, text: String| {
            let g = p.layout_no_wrap(text, FontId::proportional(11.5), Color32::WHITE);
            let r = Rect::from_min_size(at + vec2(16.0, 16.0), g.size()).expand2(vec2(7.0, 4.0));
            p.rect_filled(r, 5.0, Color32::from_black_alpha(190));
            p.galley(r.min + vec2(7.0, 4.0), g, Color32::WHITE);
        };

        // Schnur zwischen Zeiger und nachlaufendem Pinsel
        if let (Act::Paint(pt), Some(c)) = (&self.act, self.ui.cursor) {
            let at = pt.mask.as_ref().map_or_else(|| self.d().and_then(|d| d.doc.active_layer()).map_or([0, 0], |l| [l.x, l.y]), |m| [m.1, m.2]);
            if let Some(h) = pt.stroke.hook() {
                line(map.scr([h[0] + at[0] as f32, h[1] + at[1] as f32]), map.scr(c));
            }
        }

        // Raster und Hilfslinien
        let Some([dw, dh]) = self.d().map(|d| [d.shown().width as f32, d.shown().height as f32]) else { return };
        let seen = map.seen_f(rect);
        let vis = [seen[0].max(0.0), seen[1].max(0.0), seen[2].min(dw), seen[3].min(dh)];
        let on = vis[2] > vis[0] && vis[3] > vis[1];
        let across = |r: [f32; 4], s: Stroke, x: Option<f32>, y: Option<f32>| {
            if let Some(x) = x {
                p.line_segment([map.scr([x, r[1]]), map.scr([x, r[3]])], s);
            }
            if let Some(y) = y {
                p.line_segment([map.scr([r[0], y]), map.scr([r[2], y])], s);
            }
        };
        if self.set.pixel_grid && view.zoom >= 8.0 && on {
            let c = Color32::from_rgba_unmultiplied(128, 128, 128, 70);
            for x in vis[0].ceil() as i32..=vis[2] as i32 {
                across(vis, Stroke::new(1.0, c), Some(x as f32), None);
            }
            for y in vis[1].ceil() as i32..=vis[3] as i32 {
                across(vis, Stroke::new(1.0, c), None, Some(y as f32));
            }
        }
        if self.set.grid && on {
            let mut g = self.set.grid_size as f32;
            while g * map.s < 7.0 {
                g *= 2.0;
            }
            let c = Color32::from_rgba_unmultiplied(120, 150, 210, 90);
            for i in (vis[0] / g).ceil() as i32..=(vis[2] / g) as i32 {
                across(vis, Stroke::new(1.0, c), Some(i as f32 * g), None);
            }
            for i in (vis[1] / g).ceil() as i32..=(vis[3] / g) as i32 {
                across(vis, Stroke::new(1.0, c), None, Some(i as f32 * g));
            }
        }
        let paths = self.pane_shown(crate::dock::Pane::Paths);
        let Some(d) = self.docs.get_mut(self.cur) else { return };
        let quick = d.quick;
        if self.set.guides {
            let c = Stroke::new(1.0, Color32::from_rgb(0x22, 0xd3, 0xee));
            for g in &d.doc.guides_v {
                across(seen, c, Some(*g), None);
            }
            for g in &d.doc.guides_h {
                across(seen, c, None, Some(*g));
            }
        }

        // Laufende Ameisen
        let hide = self.xf.as_ref().is_some_and(|x| x.sel.is_none()) || self.warp.is_some() || quick;
        if d.shown().selection.is_some() && !hide {
            let phase = (ctx.time() * 12.0) as f32 % 8.0;
            let ants = d.ants();
            // Sehr feine Umrisse würden die Anzeige überlasten; dann nur jede n-te Strecke.
            let skip = ants.len() / 24_000 + 1;
            for s in ants.iter().step_by(skip) {
                let (a, b) = (map.scr([s[0][0] as f32, s[0][1] as f32]), map.scr([s[1][0] as f32, s[1][1] as f32]));
                if !Rect::from_two_pos(a, b).expand(1.0).intersects(rect) {
                    continue;
                }
                p.line_segment([a, b], Stroke::new(1.0, Color32::WHITE));
                let len = a.distance(b);
                let dir = (b - a) / len.max(0.01);
                // Dunkle Striche, deren Lage nur vom Ort abhängt, damit sie über Ecken laufen.
                let start = (a.x + a.y - phase).rem_euclid(8.0);
                let sign = if dir.x + dir.y >= 0.0 { 1.0 } else { -1.0 };
                let mut at = if sign > 0.0 { -start } else { start - 4.0 };
                while at > 0.0 {
                    at -= 8.0;
                }
                while at < len {
                    let (x, y) = (at.max(0.0), (at + 4.0).min(len));
                    if y > x {
                        p.line_segment([a + dir * x, a + dir * y], Stroke::new(1.0, Color32::BLACK));
                    }
                    at += 8.0;
                }
            }
            ctx.request_repaint_after_secs(0.08);
        }

        // Pfad
        let show_path = matches!(self.tool, Tool::Pen | Tool::PenCurve | Tool::PenFree | Tool::PathSelect) || self.tool.is_shape() || paths;
        if show_path {
            let edit = matches!(self.tool, Tool::Pen | Tool::PenCurve | Tool::PathSelect);
            // Beim Kurvenstift zeigt die Linie schon vor dem Klick, wie sie sich legt.
            if let (Tool::PenCurve, true, Act::None, Some(c), Some(s)) = (self.tool, d.pen_open, &self.act, self.ui.cursor, d.path_work.last()) {
                let mut on = Self::curve_flags(d, d.path_work.len() - 1);
                let mut s = s.clone();
                if s.anchors.iter().all(|a| dist(a.p, c) * map.s >= 9.0) {
                    s.anchors.push(Anchor::corner(c));
                    on.push(true);
                    s.round_at(&on, on.len() - 1);
                    for i in on.len().saturating_sub(3)..on.len() - 1 {
                        let (a, b) = (&s.anchors[i], &s.anchors[i + 1]);
                        p.add(epaint::CubicBezierShape::from_points_stroke([a.p, a.hout, b.hin, b.p].map(|q| map.scr(q)), false, Color32::TRANSPARENT, Stroke::new(1.5, k.accent2.gamma_multiply(0.5))));
                    }
                }
            }
            for (si, s) in d.path_work.iter().enumerate() {
                let n = s.anchors.len();
                let segs = if s.closed { n } else { n.saturating_sub(1) };
                for i in 0..segs {
                    let (a, b) = (&s.anchors[i], &s.anchors[(i + 1) % n]);
                    let pts = [a.p, a.hout, b.hin, b.p].map(|q| map.scr(q));
                    p.add(epaint::CubicBezierShape::from_points_stroke(pts, false, Color32::TRANSPARENT, Stroke::new(3.0, Color32::from_black_alpha(90))));
                    p.add(epaint::CubicBezierShape::from_points_stroke(pts, false, Color32::TRANSPARENT, Stroke::new(1.5, k.accent2)));
                }
                if edit {
                    for (i, a) in s.anchors.iter().enumerate() {
                        let on = d.pen_sel == Some((si, i)) || (d.pen_open && si + 1 == d.path_work.len() && i + 1 == n);
                        let c = map.scr(a.p);
                        for h in [a.hin, a.hout] {
                            if dist(h, a.p) > 0.01 && (on || self.tool == Tool::PathSelect) {
                                p.line_segment([c, map.scr(h)], Stroke::new(1.0, k.accent));
                                p.circle(map.scr(h), 3.5, Color32::WHITE, Stroke::new(1.0, k.accent));
                            }
                        }
                        p.rect(Rect::from_center_size(c, Vec2::splat(7.0)), 1.0, if on { k.accent } else { Color32::WHITE }, Stroke::new(1.0, k.accent), StrokeKind::Middle);
                    }
                }
            }
        }

        let m = ctx.input(|i| i.modifiers);
        let cursor = ctx.input(|i| i.pointer.latest_pos()).unwrap_or_default();
        match &self.act {
            Act::Marquee { from, to, held, .. } => {
                let r = self.marquee_rect(*from, *to, m, *held);
                if self.tool == Tool::MarqueeEllipse {
                    let c = [(r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0];
                    let v: Vec<P> = (0..96).map(|i| (i as f32 * std::f32::consts::TAU / 96.0).sin_cos()).map(|(s, k)| [c[0] + k * (r[2] - r[0]) / 2.0, c[1] + s * (r[3] - r[1]) / 2.0]).collect();
                    poly(&v, true);
                } else {
                    poly(&[[r[0], r[1]], [r[2], r[1]], [r[2], r[3]], [r[0], r[3]]], true);
                }
                label(cursor, format!("{:.0} × {:.0} px", r[2] - r[0], r[3] - r[1]));
            }
            Act::Lasso { pts, .. } | Act::PenFree(pts) if pts.len() > 1 => poly(pts, false),
            Act::Poly { pts, .. } => {
                let mut v = pts.clone();
                v.push(map.doc(cursor));
                poly(&v, false);
                if let Some(f) = pts.first() {
                    p.circle(map.scr(*f), 4.0, Color32::WHITE, Stroke::new(1.5, k.accent));
                }
            }
            Act::Gradient { from, to } => {
                let to = if m.shift { snap45(*from, *to) } else { *to };
                line(map.scr(*from), map.scr(to));
                knob(map.scr(*from));
                knob(map.scr(to));
            }
            Act::Shape { from, to } => {
                if let Some(path) = self.shape_spec(*from, *to, m).and_then(|s| s.doc_path()) {
                    for s in subpaths(&path) {
                        let v = flat(&s);
                        poly(&v, false);
                    }
                }
                let r = drag_rect(*from, *to, m.shift.then_some(1.0), m.alt);
                label(cursor, format!("{:.0} × {:.0} px", r[2] - r[0], r[3] - r[1]));
            }
            Act::TextBox { from, to } if dist(*from, *to) * map.s > 4.0 => {
                let r = drag_rect(*from, *to, None, false);
                poly(&[[r[0], r[1]], [r[2], r[1]], [r[2], r[3]], [r[0], r[3]]], true);
            }
            Act::RedEye { from, to } => {
                p.circle_stroke(map.scr(*from), dist(*from, *to) * map.s, Stroke::new(1.5, k.danger));
            }
            Act::Move(mv) if mv.moved => {
                let c = Stroke::new(1.0, Color32::from_rgb(0xf0, 0x50, 0x9a));
                if let Some(x) = mv.snap.0 {
                    across(seen, c, Some(x), None);
                }
                if let Some(y) = mv.snap.1 {
                    across(seen, c, None, Some(y));
                }
                let q = map.doc(cursor);
                label(cursor, format!("{:+.0}, {:+.0} px", q[0] - mv.from[0], q[1] - mv.from[1]));
            }
            _ => {}
        }

        if let (Tool::Ruler, Some((a, b))) = (self.tool, self.ruler) {
            line(map.scr(a), map.scr(b));
            knob(map.scr(a));
            knob(map.scr(b));
        }
        if let Some(c) = self.crop.as_ref().filter(|_| self.tool == Tool::Crop) {
            let shade = Color32::from_black_alpha(150);
            let [x0, y0, x1, y1] = c.rect;
            let mut m = Mesh::default();
            for part in [[seen[0], seen[1], seen[2], y0], [seen[0], y1, seen[2], seen[3]], [seen[0], y0, x0, y1], [x1, y0, seen[2], y1]] {
                if part[2] > part[0] && part[3] > part[1] {
                    let i = m.vertices.len() as u32;
                    map.quad(part).iter().for_each(|q| m.colored_vertex(*q, shade));
                    m.add_triangle(i, i + 1, i + 2);
                    m.add_triangle(i, i + 2, i + 3);
                }
            }
            p.add(m);
            for i in 1..3 {
                let f = i as f32 / 3.0;
                across(c.rect, Stroke::new(1.0, Color32::from_white_alpha(70)), Some(x0 + (x1 - x0) * f), Some(y0 + (y1 - y0) * f));
            }
            let q = map.quad(c.rect);
            p.add(Shape::closed_line(q.to_vec(), Stroke::new(1.5, Color32::WHITE)));
            for i in 0..4 {
                knob(q[i]);
                knob(q[i] + (q[(i + 1) % 4] - q[i]) * 0.5);
            }
            if matches!(self.act, Act::CropDrag { .. }) {
                label(cursor, format!("{:.0} × {:.0} px", c.rect[2] - c.rect[0], c.rect[3] - c.rect[1]));
            }
        }
        if let Some(x) = &self.xf {
            poly(&x.quad, true);
            for i in 0..4 {
                let (a, b) = (map.scr(x.quad[i]), map.scr(x.quad[(i + 1) % 4]));
                knob(a);
                knob(a + (b - a) * 0.5);
            }
            let c = map.scr(center(&x.quad));
            p.circle_stroke(c, 4.0, Stroke::new(1.5, k.accent));
        }

        self.extra_overlays(ui, p, rect, map);
        self.warp_overlay(p, map);

        // Symmetrieachsen
        if let (true, Some(d)) = (self.tool.mirrors() && self.opt.symmetry != Symmetry::Off, self.d()) {
            let (w, h) = (d.doc.width as f32, d.doc.height as f32);
            let (c, far) = ([w / 2.0, h / 2.0], w.hypot(h));
            let axes: Vec<f32> = match self.opt.symmetry {
                Symmetry::Off => vec![],
                Symmetry::Vertical => vec![0.0, 0.5],
                Symmetry::Horizontal => vec![0.25, 0.75],
                Symmetry::Both => vec![0.0, 0.25, 0.5, 0.75],
                Symmetry::Radial(n) | Symmetry::Mandala(n) => (0..n).map(|i| i as f32 / n as f32).collect(),
            };
            let clip = p.with_clip_rect(Rect::from_points(&map.quad([0.0, 0.0, w, h])).intersect(p.clip_rect()));
            for a in axes {
                let (s, q) = (a * std::f32::consts::TAU).sin_cos();
                clip.line_segment([map.scr(c), map.scr([c[0] + s * far, c[1] - q * far])], Stroke::new(1.0, k.accent.gamma_multiply(0.6)));
            }
        }

        // Pinselumriss
        let over = self.ui.cursor.is_some() && self.xf.is_none() && self.warp.is_none();
        let alt_pick = m.alt && matches!(self.tool, Tool::Brush | Tool::Pencil | Tool::Mixer);
        let pans = matches!(self.act, Act::Pan(..)) || matches!(self.act, Act::None) && self.beside(cursor, map, m);
        if over && !pans && self.tool.has_brush() && !alt_pick && !ctx.input(|i| i.key_down(Key::Space)) {
            let b = self.opt.brush(self.tool);
            let r = b.size / 2.0 * map.s;
            if r >= 2.5 {
                let mut e = epaint::EllipseShape::stroke(cursor, vec2(r, r * b.roundness.max(0.05)), Stroke::new(1.0, Color32::from_black_alpha(170))).with_angle(map.angle(b.angle.to_radians()));
                p.add(e);
                e.radius -= Vec2::splat(1.0);
                e.stroke = Stroke::new(1.0, Color32::from_white_alpha(220));
                p.add(e);
            }
        }
        // Lupe der Pipette
        if let (true, Some(q), Some(d)) = (over && self.opt.loupe && (alt_pick || self.tool == Tool::Eyedropper), self.ui.cursor, self.d()) {
            let cell = (70.0 / self.opt.sample as f32).clamp(2.5, 9.0);
            let side = (Self::LOUPE * 2.0 / cell).ceil() as i32 | 1;
            let r = IRect::from_size(q[0].floor() as i32 - side / 2, q[1].floor() as i32 - side / 2, side as u32, side as u32);
            if let (false, Some((c, _))) = (r.intersect(&d.doc.rect()).is_empty(), self.probe(q)) {
                let b = d.comp.view(&d.doc, r, &Proof { screen: crate::system::screen(), ..d.proof() });
                let full = d.doc.rect();
                let px = |x: i32, y: i32| {
                    let v = b.get(x, y);
                    let inside = full.x0 <= x + r.x0 && x + r.x0 < full.x1 && full.y0 <= y + r.y0 && y + r.y0 < full.y1;
                    if inside { Color32::from_gray(150).blend(Color32::from_rgba_unmultiplied(v[0], v[1], v[2], v[3])) } else { k.bar2 }
                };
                let far = Self::LOUPE + 40.0;
                let at = cursor + vec2(0.0, if cursor.y - far - Self::LOUPE < rect.min.y { far } else { -far });
                let back = matches!(self.act, Act::Pick { back: true }) || (m.alt && !alt_pick);
                Self::loupe(p, at, cell, side, self.opt.sample, &px, c, if back { self.bg } else { self.fg });
            }
        }
        if let (Tool::Stamp | Tool::Heal, Some(src)) = (self.tool, self.clone_from) {
            let at = match (&self.act, self.clone_off, self.ui.cursor) {
                (Act::Paint(pt), Some(o), _) => [pt.last[0] + o[0], pt.last[1] + o[1]],
                (_, Some(o), Some(c)) if self.opt.aligned => [c[0] + o[0], c[1] + o[1]],
                _ => src,
            };
            // Bei gedrehter Quelle wandert das Kreuz entsprechend.
            let at = match self.clone_off.and_then(|o| Some((o, self.clone_map(src, o)?))) {
                Some((o, to)) if at != src => pixelflop_core::transform::map(&to, [at[0] - o[0], at[1] - o[1]]),
                _ => at,
            };
            let c = map.scr(at);
            for (a, b) in [(vec2(-7.0, 0.0), vec2(7.0, 0.0)), (vec2(0.0, -7.0), vec2(0.0, 7.0))] {
                line(c + a, c + b);
            }
        }
        if quick {
            p.text(rect.left_top() + vec2(14.0, 12.0), Align2::LEFT_TOP, t("Maskierungsmodus", "Quick Mask Mode"), semibold(12.0), k.danger);
        }
    }

    /// Halbmesser der Lupe ohne ihren Ring.
    const LOUPE: f32 = 56.0;
    /// Vergrößerte Bildpunkte in einem Ring, der oben die neue und unten die bisherige Farbe zeigt.
    #[allow(clippy::too_many_arguments)]
    fn loupe(p: &Painter, c: Pos2, cell: f32, side: i32, area: i32, px: &dyn Fn(i32, i32) -> Color32, new: [u8; 4], old: [u8; 4]) {
        let r = Self::LOUPE;
        let mut m = Mesh::default();
        for (x, y) in (0..side).flat_map(|y| (0..side).map(move |x| (x, y))) {
            let q = c + vec2((x - side / 2) as f32, (y - side / 2) as f32) * cell;
            if q.distance(c) < r + 4.0 {
                m.add_colored_rect(Rect::from_center_size(q, Vec2::splat(cell)), px(x, y));
            }
        }
        p.add(m);
        let half = |from: f32, color: [u8; 4]| {
            let v = (0..=48).map(|i| c + Vec2::angled(from + i as f32 / 48.0 * std::f32::consts::PI) * (r + 6.0)).collect();
            p.add(Shape::line(v, Stroke::new(13.0, Color32::from_rgb(color[0], color[1], color[2]))));
        };
        half(std::f32::consts::PI, new);
        half(0.0, old);
        for (r, w) in [(r, Color32::from_white_alpha(200)), (r + 12.5, Color32::from_white_alpha(200)), (r + 13.5, Color32::from_black_alpha(150))] {
            p.circle_stroke(c, r, Stroke::new(1.0, w));
        }
        let mid = Rect::from_center_size(c, Vec2::splat(cell * area as f32));
        p.rect_stroke(mid.expand(1.0), 0.0, Stroke::new(1.0, Color32::BLACK), StrokeKind::Outside);
        p.rect_stroke(mid, 0.0, Stroke::new(1.0, Color32::WHITE), StrokeKind::Outside);
        let g = p.layout_no_wrap(format!("#{:02X}{:02X}{:02X}", new[0], new[1], new[2]), FontId::monospace(11.5), Color32::WHITE);
        let b = Rect::from_center_size(c + vec2(0.0, r - 14.0), g.size() + vec2(12.0, 4.0));
        p.rect_filled(b, 5.0, Color32::from_black_alpha(190));
        p.galley(b.min + vec2(6.0, 2.0), g, Color32::WHITE);
    }
    /// Nimmt das Ergebnis der Aufnahme vom Bildschirm an und zeigt die Lupe, wo das System keine hat.
    pub fn screen_pick_tick(&mut self, ctx: &Context) {
        use pixelflop_sys::pick::{self, Picked};
        match pick::take() {
            Some(Picked::Color([r, g, b])) => {
                if self.pick_back { self.bg = [r, g, b, 255] } else { self.fg = [r, g, b, 255] }
                self.note_colors();
            }
            Some(Picked::Missing) => self.toast(t("Dieses System bietet keine Farbaufnahme vom Bildschirm an.", "This system does not offer picking colors from the screen.")),
            _ => {}
        }
        if let Some(a) = pick::around().filter(|a| a.side > 0 && a.px.len() == a.side * a.side) {
            let at = self.ui.canvas.unwrap_or(ctx.content_rect()).center();
            let p = ctx.layer_painter(eframe::egui::LayerId::new(Order::Tooltip, Id::unique("screen-loupe")));
            let px = |x: i32, y: i32| {
                let c = a.px[y as usize * a.side + x as usize];
                Color32::from_rgb(c[0], c[1], c[2])
            };
            let c = a.px[a.px.len() / 2];
            Self::loupe(&p, at, 9.0, a.side as i32, 1, &px, [c[0], c[1], c[2], 255], if self.pick_back { self.bg } else { self.fg });
        }
    }
    pub fn pick_screen(&mut self) {
        self.pick_back = self.ctx.input(|i| i.modifiers.alt);
        pixelflop_sys::pick::start();
    }

    fn rulers(&mut self, ui: &mut Ui, outer: Rect, rect: Rect, map: Map) {
        let k = tk();
        let p = ui.painter().clone();
        let top = Rect::from_min_max(pos2(rect.min.x, outer.min.y), pos2(outer.max.x, rect.min.y));
        let left = Rect::from_min_max(pos2(outer.min.x, rect.min.y), pos2(rect.min.x, outer.max.y));
        p.rect_filled(Rect::from_min_max(outer.min, pos2(outer.max.x, rect.min.y)), 0.0, k.bar2);
        p.rect_filled(left, 0.0, k.bar2);
        // Teilstriche in glatten Schritten.
        let mut step = 1.0f32;
        for f in [2.0, 2.5, 2.0].iter().cycle() {
            if step * map.s >= 60.0 {
                break;
            }
            step *= f;
        }
        let font = FontId::proportional(9.5);
        let c = Stroke::new(1.0, k.border2);
        let v = map.seen_f(rect);
        let (a, b) = ([v[0], v[1]], [v[2], v[3]]);
        let minor = step / 5.0;
        let cursor = self.ui.cursor.map(|q| map.scr(q));
        let pt = p.with_clip_rect(top.intersect(p.clip_rect()));
        // Schräg liegende Bilder haben keine Teilung, die zu den Linealen passt.
        let ticks = |a: f32, b: f32| if map.turned { 0..0 } else { (a / minor).floor() as i64..(b / minor).ceil() as i64 + 1 };
        for i in ticks(a[0], b[0]) {
            let v = i as f32 * minor;
            let x = map.scr([v, 0.0]).x;
            let big = i % 5 == 0;
            pt.vline(x, top.max.y - if big { 9.0 } else { 4.0 }..=top.max.y, c);
            if big {
                pt.text(pos2(x + 3.0, top.min.y + 2.0), Align2::LEFT_TOP, format!("{v:.0}"), font.clone(), k.muted);
            }
        }
        let pl = p.with_clip_rect(left.intersect(p.clip_rect()));
        for i in ticks(a[1], b[1]) {
            let v = i as f32 * minor;
            let y = map.scr([0.0, v]).y;
            let big = i % 5 == 0;
            pl.hline(left.max.x - if big { 9.0 } else { 4.0 }..=left.max.x, y, c);
            if big {
                let g = pl.layout_no_wrap(format!("{v:.0}"), font.clone(), k.muted);
                pl.add(epaint::TextShape::new(pos2(left.min.x + 2.0, y - 3.0), g, k.muted).with_angle(-std::f32::consts::FRAC_PI_2));
            }
        }
        if let Some(q) = cursor {
            pt.vline(q.x, top.y_range(), Stroke::new(1.0, k.accent));
            pl.hline(left.x_range(), q.y, Stroke::new(1.0, k.accent));
        }
        p.hline(outer.x_range(), rect.min.y, Stroke::new(1.0, k.border));
        p.vline(rect.min.x, outer.y_range(), Stroke::new(1.0, k.border));
        // Neue Hilfslinien aus dem Lineal ziehen.
        for (r, horizontal) in [(top, true), (left, false)] {
            let s = ui.interact(r, ui.scope_id().with(("ruler", horizontal)), Sense::drag()).on_hover_cursor(if horizontal { CursorIcon::ResizeVertical } else { CursorIcon::ResizeHorizontal });
            if s.drag_started() && self.dialog.is_none() {
                self.set.guides = true;
                if let Some(d) = self.docs.get_mut(self.cur) {
                    let v = if horizontal { &mut d.doc.guides_h } else { &mut d.doc.guides_v };
                    v.push(-1.0);
                    self.act = Act::Guide { horizontal, i: v.len() - 1 };
                }
            }
        }
    }
}

impl App {
    /// Stiftdruck: als Berührung gemeldet oder direkt vom Tablett, sonst voller Druck. Merkt sich dabei die Lage des Stifts.
    fn pressure(&mut self, ctx: &Context) -> f32 {
        let pen = pixelflop_sys::pen();
        self.ui.pen = pen.map_or_else(Default::default, |p| pixelflop_core::paint::Pen { tilt: p.tilt, turn: p.turn });
        ctx.input(|i| i.events.iter().rev().find_map(|e| if let Event::Touch { force: Some(f), .. } = e { Some(*f) } else { None })).or(pen.map(|p| p.pressure)).unwrap_or(1.0)
    }
}

/// Stelle mit der stärksten Kante in der Nähe.
fn edge_near(img: &PixelBuf, p: P, r: f32) -> P {
    let l = |x: i32, y: i32| {
        let c = img.get_clamped(x, y);
        luma(c[0], c[1], c[2]) as f32
    };
    let (cx, cy, n) = (p[0] as i32, p[1] as i32, r as i32);
    let mut best = (12.0, p);
    for y in cy - n..=cy + n {
        for x in cx - n..=cx + n {
            let d = ((x - cx) as f32).hypot((y - cy) as f32);
            if d > r {
                continue;
            }
            let g = (l(x + 1, y) - l(x - 1, y)).hypot(l(x, y + 1) - l(x, y - 1)) * (1.0 - 0.6 * d / r);
            if g > best.0 {
                best = (g, [x as f32 + 0.5, y as f32 + 0.5]);
            }
        }
    }
    best.1
}

/// Vereinfacht eine Freihandlinie und legt glatte Kurven hindurch.
fn smooth_path(pts: &[P], tol: f32, closed: bool) -> SubPath {
    fn rdp(v: &[P], tol: f32, out: &mut Vec<P>) {
        let (a, b) = (v[0], v[v.len() - 1]);
        let len = dist(a, b).max(1e-6);
        let far = v[1..v.len() - 1].iter().enumerate().map(|(i, p)| {
            let d = if len < 0.001 { dist(a, *p) } else { ((b[0] - a[0]) * (a[1] - p[1]) - (a[0] - p[0]) * (b[1] - a[1])).abs() / len };
            (i + 1, d)
        });
        match far.max_by(|x, y| x.1.total_cmp(&y.1)) {
            Some((i, d)) if d > tol => {
                rdp(&v[..=i], tol, out);
                rdp(&v[i..], tol, out);
            }
            _ => out.push(a),
        }
    }
    let mut v = vec![];
    // Geschlossene Linien haben gleiche Endpunkte, deshalb in zwei Hälften.
    let mid = pts.len() / 2;
    rdp(&pts[..=mid], tol, &mut v);
    rdp(&pts[mid..], tol, &mut v);
    if !closed {
        v.push(pts[pts.len() - 1]);
    }
    let n = v.len();
    let anchors = (0..n)
        .map(|i| {
            let p = v[i];
            if !closed && (i == 0 || i + 1 == n) {
                return Anchor::corner(p);
            }
            let (a, b) = (v[(i + n - 1) % n], v[(i + 1) % n]);
            let t = [(b[0] - a[0]) / 6.0, (b[1] - a[1]) / 6.0];
            Anchor { p, hin: [p[0] - t[0], p[1] - t[1]], hout: [p[0] + t[0], p[1] + t[1]] }
        })
        .collect();
    SubPath { anchors, closed, op: None }
}

/// Linienzug eines Teilpfads für die Vorschau; geschlossene enden wieder am Anfang.
pub fn flat(s: &SubPath) -> Vec<P> {
    let n = s.anchors.len();
    let mut v = vec![];
    for i in 0..if s.closed { n } else { n.saturating_sub(1) } {
        let (a, b) = (&s.anchors[i], &s.anchors[(i + 1) % n]);
        let straight = dist(a.p, a.hout) < 0.01 && dist(b.p, b.hin) < 0.01;
        for j in 0..if straight { 1 } else { 12 } {
            let t = j as f32 / 12.0;
            let u = 1.0 - t;
            let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
            v.push([0, 1].map(|c| w[0] * a.p[c] + w[1] * a.hout[c] + w[2] * b.hin[c] + w[3] * b.p[c]));
        }
    }
    if let Some(l) = if s.closed { s.anchors.first() } else { s.anchors.last() } {
        v.push(l.p);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transform_values_round_trip() {
        let mut x = Transform { orig: Document::new(10, 10, 72.0, None, ""), ids: vec![], float: None, sel: None, rect: [10.0, 20.0, 100.0, 50.0], quad: [[10.0, 20.0], [110.0, 20.0], [110.0, 70.0], [10.0, 70.0]] };
        for (a, b) in x.values().iter().zip([60.0, 45.0, 100.0, 100.0, 0.0]) {
            assert!((a - b).abs() < 1e-3);
        }
        x.set_values([5.0, 6.0, 150.0, 80.0, 30.0]);
        for (a, b) in x.values().iter().zip([5.0, 6.0, 150.0, 80.0, 30.0]) {
            assert!((a - b).abs() < 1e-3, "{a} {b}");
        }
    }
    #[test]
    fn drag_rect_keeps_ratio_and_center() {
        assert_eq!(drag_rect([10.0, 10.0], [0.0, 30.0], None, false), [0.0, 10.0, 10.0, 30.0]);
        let r = drag_rect([0.0, 0.0], [10.0, 4.0], Some(1.0), true);
        assert_eq!(r, [-10.0, -10.0, 10.0, 10.0]);
    }
    #[test]
    fn freehand_path_is_simplified() {
        let pts: Vec<P> = (0..200).map(|i| [i as f32, (i as f32 / 20.0).sin() * 20.0]).collect();
        let s = smooth_path(&pts, 1.0, false);
        assert!(s.anchors.len() < 40 && s.anchors.len() > 5);
        assert_eq!(s.anchors.last().map(|a| a.p), pts.last().copied());
    }
}
