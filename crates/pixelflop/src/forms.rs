//! Verkrümmen, Vektormasken, Formen verrechnen und gespeicherte Pfade.

use crate::app::App;
use crate::canvas::{Map, P, dist};
use crate::commands::Cmd;
use crate::icons::Icon;
use crate::lang::{de, loc, t};
use crate::theme::{semibold, tk};
use crate::tools::Tool;
use crate::widgets::*;
use eframe::egui::*;
use pixelflop_core::document::{Document, Layer, LayerId, LayerKind, SavedPath, SmartObject};
use pixelflop_core::shape::{self, BoolOp, ShapeKind, SubPath, VectorMask};
use pixelflop_core::transform;
use pixelflop_core::warp::{Bend, Warp};

/// Wohin Änderungen am sichtbaren Pfad gehen.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum PathHome {
    #[default]
    Work,
    Saved(usize),
    Shape(LayerId),
    Mask(LayerId),
}

/// Laufendes Verkrümmen einer Ebene.
pub struct WarpMode {
    pub orig: Document,
    pub id: LayerId,
    quad: [P; 4],
    pub warp: Warp,
    bend: Option<Bend>,
    amount: f32,
    /// Pixelebenen werden am Ende wieder zu Pixeln.
    bake: bool,
    grab: Option<(usize, P, Warp)>,
    /// Formgitter, Flächen oder Fluchtpunkt statt des einfachen Netzes.
    pub mesh: Option<Box<crate::mesh::Mesh>>,
}
impl WarpMode {
    fn place(&self, q: P) -> P {
        transform::map(&transform::rect_to_quad(1.0, 1.0, &self.quad), q)
    }
}

pub fn bool_ops() -> [(BoolOp, Icon, &'static str); 4] {
    [
        (BoolOp::Add, Icon::AddTo, t("Hinzufügen", "Add")),
        (BoolOp::Subtract, Icon::Subtract, t("Abziehen", "Subtract")),
        (BoolOp::Intersect, Icon::Intersect, t("Schnittmenge", "Intersect")),
        (BoolOp::Exclude, Icon::Exclude, t("Überlappung ausschließen", "Exclude Overlap")),
    ]
}

/// Teilpfade einer Ebene; bereits Verrechnetes wird zu einem festen Umriss.
fn plain_subs(l: &Layer) -> Vec<SubPath> {
    let LayerKind::Shape(s) = &l.kind else { return vec![] };
    let v = s.doc_subs();
    if v.iter().skip(1).any(|s| s.op.is_some()) { shape::combined(&v).map_or(vec![], |p| shape::subpaths(&p)) } else { v }
}

/// Verrechnet mehrere Formebenen zu einer. Die unterste gibt Farbe und Kontur vor.
pub fn combine_layers(d: &mut Document, op: BoolOp) -> bool {
    let ids = d.selected_roots();
    let ls: Vec<&Layer> = ids.iter().filter_map(|i| d.layer(*i)).collect();
    if ls.len() < 2 || ls.iter().any(|l| !matches!(l.kind, LayerKind::Shape(_))) {
        return false;
    }
    let LayerKind::Shape(first) = &ls[0].kind else { return false };
    let mut subs = first.doc_subs();
    for l in &ls[1..] {
        let mut v = plain_subs(l);
        if let Some(f) = v.first_mut() {
            f.op = Some(op);
        }
        subs.extend(v);
    }
    let (w, h, base) = (d.width as f32, d.height as f32, ids[0]);
    for i in &ids[1..] {
        d.remove_layer(*i);
    }
    let Some(l) = d.layer_mut(base) else { return false };
    if let LayerKind::Shape(s) = &mut l.kind {
        set_subs(s, subs, w, h);
    }
    l.rerender();
    d.select_layer(base);
    true
}
fn set_subs(s: &mut shape::ShapeSpec, subs: Vec<SubPath>, w: f32, h: f32) {
    s.kind = ShapeKind::Path(subs);
    (s.w, s.h, s.matrix) = (w, h, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
}

impl App {
    // ---- Verkrümmen ----

    pub fn start_warp(&mut self) {
        self.finish_modes();
        let Some(d) = self.dm() else { return };
        let Some(l) = d.doc.active_layer() else { return };
        let ok = l.has_pixels() && l.pixels.w > 0 && !l.lock_pixels && !l.lock_position;
        if !ok {
            self.toast(t("Verkrümmen lassen sich einzelne Ebenen mit Inhalt, die nicht gesperrt sind.", "Only single, unlocked layers with content can be warped."));
            return;
        }
        let id = l.id;
        let bake = l.is_raster();
        let mut orig = d.doc.clone();
        if let Some(l) = orig.layer_mut(id) {
            if bake {
                l.trim();
            }
            if !matches!(l.kind, LayerKind::Smart(_)) {
                l.kind = LayerKind::Smart(SmartObject { source: l.pixels.clone(), quad: transform::rect_quad(l.rect()), warp: None, filters: vec![] });
            }
        }
        let Some(LayerKind::Smart(s)) = orig.layer(id).map(|l| &l.kind) else { return };
        if s.source.w == 0 {
            return;
        }
        let (quad, warp) = (s.quad, s.warp.as_deref().copied().unwrap_or_default());
        self.warp = Some(WarpMode { orig, id, quad, warp, bend: None, amount: 0.5, bake, grab: None, mesh: None });
        self.show_warp();
    }
    /// Beginnt eine der freien Verformungen. Die Ebene wird dabei zu Pixeln.
    pub fn start_mesh(&mut self, how: crate::mesh::How) {
        self.finish_modes();
        let Some(d) = self.dm() else { return };
        let ok = d.doc.active_layer().is_some_and(|l| l.has_pixels() && l.pixels.w > 0 && !l.lock_pixels && !l.lock_position);
        if !ok {
            self.toast(t("Verkrümmen lassen sich einzelne Ebenen mit Inhalt, die nicht gesperrt sind.", "Only single, unlocked layers with content can be warped."));
            return;
        }
        let mut orig = d.doc.clone();
        let (id, plane) = (orig.active, d.plane);
        let Some(l) = orig.layer_mut(id) else { return };
        l.rasterize();
        l.trim();
        if l.pixels.w == 0 {
            return;
        }
        let quad = transform::rect_quad(l.rect());
        let mesh = crate::mesh::Mesh::new(how, l.pixels.clone(), l.rect(), [d.doc.width as f32, d.doc.height as f32], plane);
        self.warp = Some(WarpMode { orig, id, quad, warp: Warp::default(), bend: None, amount: 0.5, bake: true, grab: None, mesh: Some(Box::new(mesh)) });
        self.show_warp();
    }
    pub fn show_warp(&mut self) {
        let App { warp: Some(w), docs, cur, .. } = self else { return };
        let Some(d) = docs.get_mut(*cur) else { return };
        d.doc = w.orig.clone();
        if let (Some(m), Some(l)) = (&w.mesh, d.doc.layer_mut(w.id)) {
            if let Some((p, x, y)) = m.render() {
                (l.pixels, l.x, l.y) = (std::sync::Arc::new(p), x, y);
            }
            d.touch_all();
            return;
        }
        if let Some(l) = d.doc.layer_mut(w.id) {
            if let LayerKind::Smart(s) = &mut l.kind {
                s.warp = (!w.warp.is_flat()).then(|| Box::new(w.warp));
            }
            l.rerender();
        }
        d.touch_all();
    }
    pub fn commit_warp(&mut self) {
        let Some(w) = self.warp.take() else { return };
        let Some(d) = self.dm() else { return };
        if let Some(m) = &w.mesh {
            if let Some(q) = m.plane() {
                d.plane = Some(q);
            }
            if m.changed() {
                d.commit(m.name());
                d.touch_all();
            } else {
                d.goto(d.hist.pos);
            }
            return;
        }
        if w.warp.is_flat() && w.bake {
            d.goto(d.hist.pos);
            return;
        }
        if w.bake {
            if let Some(l) = d.doc.layer_mut(w.id) {
                l.rasterize();
            }
        }
        d.commit(t("Verkrümmen", "Warp"));
        d.touch_all();
    }
    pub fn cancel_warp(&mut self) {
        self.warp = None;
        if let Some(d) = self.dm() {
            d.goto(d.hist.pos);
        }
    }
    pub fn warp_press(&mut self, p: P, map: Map, dbl: bool) {
        if self.warp.as_ref().is_some_and(|w| w.mesh.is_some()) {
            let alt = self.ctx.input(|i| i.modifiers.alt);
            if let Some(m) = self.warp.as_mut().and_then(|w| w.mesh.as_mut()) {
                if m.press(p, map, alt) {
                    self.show_warp();
                }
            }
            return;
        }
        if dbl {
            self.commit_warp();
            return;
        }
        let Some(w) = &mut self.warp else { return };
        let near = |i: &usize| map.scr(w.place(w.warp.pts[*i])).distance(map.scr(p));
        let hit = (0..16).min_by(|a, b| near(a).total_cmp(&near(b))).filter(|i| near(i) < 14.0);
        w.grab = hit.map(|i| (i, p, w.warp));
    }
    pub fn warp_drag(&mut self, p: P) {
        let Some(w) = &mut self.warp else { return };
        if let Some(m) = &mut w.mesh {
            if m.drag(p) {
                self.show_warp();
            }
            return;
        }
        let Some((i, from, base)) = w.grab else { return };
        // Mausweg in das Netz zurückrechnen, damit gedrehte Objekte richtig folgen.
        let Some(inv) = transform::invert(&transform::rect_to_quad(1.0, 1.0, &w.quad)) else { return };
        let (a, b) = (transform::map(&inv, from), transform::map(&inv, p));
        w.warp = base;
        w.warp.drag(i, [b[0] - a[0], b[1] - a[1]]);
        w.bend = None;
        self.show_warp();
    }
    pub fn warp_release(&mut self) {
        if let Some(w) = &mut self.warp {
            w.grab = None;
            if let Some(m) = &mut w.mesh {
                m.release();
            }
        }
    }
    pub fn warp_overlay(&self, p: &Painter, map: Map) {
        let Some(w) = &self.warp else { return };
        if let Some(m) = &w.mesh {
            m.overlay(p, map);
            return;
        }
        let k = tk();
        let at = |u: f32, v: f32| map.scr(w.place(w.warp.at(u, v)));
        for i in 0..4 {
            let f = i as f32 / 3.0;
            for flip in [false, true] {
                let v: Vec<Pos2> = (0..=24).map(|j| if flip { at(j as f32 / 24.0, f) } else { at(f, j as f32 / 24.0) }).collect();
                p.add(Shape::line(v.clone(), Stroke::new(2.5, Color32::from_black_alpha(90))));
                p.add(Shape::line(v, Stroke::new(1.0, Color32::WHITE)));
            }
        }
        for i in 0..16 {
            let (x, y) = (i % 4, i / 4);
            let corner = (x == 0 || x == 3) && (y == 0 || y == 3);
            let c = map.scr(w.place(w.warp.pts[i]));
            if corner {
                p.rect(Rect::from_center_size(c, Vec2::splat(9.0)), 2.0, Color32::WHITE, Stroke::new(1.5, k.accent), StrokeKind::Middle);
            } else {
                p.circle(c, 4.0, Color32::WHITE, Stroke::new(1.5, k.accent));
            }
        }
    }
    pub fn warp_options(&mut self, ui: &mut Ui) {
        if self.warp.as_ref().is_some_and(|w| w.mesh.is_some()) {
            self.mesh_options(ui);
            return;
        }
        ui.label(RichText::new(t("Verkrümmen", "Warp")).font(semibold(12.5)));
        vline(ui);
        let mut done = 0;
        if let Some(w) = &mut self.warp {
            let mut list: Vec<(Option<Bend>, &str)> = vec![(None, t("Eigene Form", "Custom"))];
            list.extend(Bend::ALL.map(|b| (Some(b), loc(b.name(de())))));
            let mut ch = choice(ui, "warp-kind", &mut w.bend, &list, 120.0);
            if w.bend.is_some() {
                let mut v = w.amount * 100.0;
                ui.label(RichText::new(t("Stärke", "Bend")).size(11.5).color(tk().muted));
                ch |= ui.add(DragValue::new(&mut v).range(-100.0..=100.0).suffix(" %").max_decimals(0).speed(0.5)).on_hover_text(t("Stärke", "Bend")).changed();
                w.amount = v / 100.0;
            }
            if let (true, Some(b)) = (ch, w.bend) {
                w.warp = Warp::bend(b, w.amount, dist(w.quad[0], w.quad[1]) / dist(w.quad[0], w.quad[3]).max(0.01));
            }
            if ui.button(t("Zurücksetzen", "Reset")).clicked() {
                (w.warp, w.bend, ch) = (Warp::default(), None, true);
            }
            vline(ui);
            if primary(ui, t("Übernehmen", "Apply")).clicked() {
                done = 1;
            }
            if ui.button(t("Abbrechen", "Cancel")).clicked() {
                done = 2;
            }
            if ch {
                self.show_warp();
            }
        }
        match done {
            1 => self.commit_warp(),
            2 => self.cancel_warp(),
            _ => {}
        }
    }

    // ---- Vektormasken und Verknüpfen ----

    pub fn form_cmd(&mut self, c: Cmd) {
        let name = c.name();
        let work = self.d().map_or(vec![], |d| d.path_work.clone());
        let ok = match c {
            Cmd::VecReveal => self.edit(&name, |d, _| {
                let r = d.rect();
                let s = shape::subpaths(&match tiny_rect(r.w() as f32, r.h() as f32) {
                    Some(p) => p,
                    None => return false,
                });
                add_vector(d, s)
            }),
            Cmd::VecFromPath => {
                if work.iter().all(|s| s.anchors.len() < 2) {
                    self.toast(t("Zuerst einen Pfad zeichnen, etwa mit dem Zeichenstift oder einer Form im Modus „Pfad“.", "Draw a path first, for example with the pen or a shape in Path mode."));
                    return;
                }
                self.edit(&name, |d, _| add_vector(d, work))
            }
            Cmd::VecToggle | Cmd::VecDelete => self.edit(&name, |d, _| {
                let Some(l) = d.active_mut() else { return false };
                let Some(v) = &mut l.vector else { return false };
                if c == Cmd::VecToggle { v.enabled = !v.enabled } else { l.vector = None }
                true
            }),
            Cmd::VecRaster => self.edit(&name, |d, _| {
                let full = d.rect();
                let Some(l) = d.active_mut() else { return false };
                if l.vector.is_none() {
                    return false;
                }
                let veil = l.veil();
                let mut m = pixelflop_core::buffer::Mask::new(full.w() as u32, full.h() as u32, 0);
                for y in 0..full.h() {
                    for x in 0..full.w() {
                        m.set(x, y, (veil.at(x, y) * 255.0 + 0.5) as u8);
                    }
                }
                l.vector = None;
                l.mask = Some(pixelflop_core::document::LayerMask::new(m));
                true
            }),
            Cmd::LinkLayers => {
                if !self.edit(&name, |d, _| d.toggle_link()) {
                    self.toast(t("Zum Verknüpfen mindestens zwei Ebenen markieren.", "Select at least two layers to link."));
                }
                return;
            }
            Cmd::Combine(op) => {
                if !self.edit(&name, |d, _| combine_layers(d, op)) {
                    self.toast(t("Zum Verrechnen mindestens zwei Formebenen markieren.", "Select at least two shape layers to combine."));
                }
                return;
            }
            _ => return,
        };
        if ok && matches!(c, Cmd::VecReveal | Cmd::VecFromPath) {
            if let Some(d) = self.dm() {
                d.path_home = PathHome::Mask(d.doc.active);
                d.path_reload();
            }
        }
        if !ok {
            self.toast(t("Das ist für diese Ebene nicht möglich.", "This is not possible for this layer."));
        }
    }

    // ---- Pfade ----

    /// Zeigt den Pfad einer Form oder Vektormaske zum Bearbeiten.
    pub fn edit_path_of(&mut self, home: PathHome) {
        if let Some(d) = self.dm() {
            if d.path_home == PathHome::Work && !d.path_work.is_empty() {
                // Der Arbeitspfad darf dabei nicht verloren gehen.
                d.path_spare = std::mem::take(&mut d.path_work);
            }
            d.path_home = home;
            d.path_reload();
        }
        if !matches!(self.tool, Tool::Pen | Tool::PathSelect) {
            self.set_tool(Tool::PathSelect);
        }
    }
    /// Schreibt den bearbeiteten Pfad dorthin zurück, woher er kam.
    pub fn path_changed(&mut self) {
        let Some(d) = self.d() else { return };
        if d.pen_open || d.path_home == PathHome::Work {
            return;
        }
        let (home, subs) = (d.path_home, d.path_work.clone());
        self.tweak(t("Pfad bearbeiten", "Edit Path"), |d| {
            let (w, h) = (d.width as f32, d.height as f32);
            match home {
                PathHome::Saved(i) => {
                    if let Some(p) = d.paths.get_mut(i) {
                        p.subs = subs;
                    }
                }
                PathHome::Shape(id) => {
                    if let Some(l) = d.layer_mut(id) {
                        if let LayerKind::Shape(s) = &mut l.kind {
                            set_subs(s, subs, w, h);
                        }
                        l.rerender();
                    }
                }
                PathHome::Mask(id) => {
                    if let Some(v) = d.layer_mut(id).and_then(|l| l.vector.as_mut()) {
                        v.path = subs;
                        v.refresh();
                    }
                }
                PathHome::Work => {}
            }
        });
    }
    /// Liste der Pfade im Paneel „Pfade“.
    pub fn path_list(&mut self, ui: &mut Ui) {
        let k = tk();
        let Some(d) = self.d() else { return };
        let home = d.path_home;
        let mut list: Vec<(PathHome, String, Vec<SubPath>)> = d.doc.paths.iter().enumerate().map(|(i, p)| (PathHome::Saved(i), p.name.clone(), p.subs.clone())).collect();
        if let Some(l) = d.doc.active_layer() {
            if let LayerKind::Shape(s) = &l.kind {
                list.push((PathHome::Shape(l.id), format!("{}: {}", t("Form", "Shape"), l.name), s.doc_subs()));
            }
            if let Some(v) = &l.vector {
                list.push((PathHome::Mask(l.id), format!("{}: {}", t("Vektormaske", "Vector Mask"), l.name), v.path.clone()));
            }
        }
        let work = if home == PathHome::Work { &d.path_work } else { &d.path_spare };
        if !work.is_empty() {
            list.push((PathHome::Work, t("Arbeitspfad", "Work Path").into(), work.clone()));
        }
        let size = vec2(d.doc.width as f32, d.doc.height as f32);
        let (mut go, mut del) = (None, None);
        if list.is_empty() {
            hint(ui, t("Noch kein Pfad. Zeichne einen mit dem Zeichenstift (P) oder wandle eine Auswahl um.", "No path yet. Draw one with the pen (P) or convert a selection."));
        }
        for (h, name, subs) in &list {
            let (r, s) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0 * k.density), Sense::click());
            let on = *h == home;
            s.widget_info(|| WidgetInfo::selected(Role::Button, true, on, name));
            if on || s.hovered() {
                ui.painter().rect_filled(r, k.rad(0.6), if on { k.soft } else { k.panel3 });
            }
            let f = 26.0 / size.x.max(size.y);
            let tr = Rect::from_center_size(r.left_center() + vec2(18.0, 0.0), size * f);
            ui.painter().rect(tr, 1.0, Color32::from_gray(235), Stroke::new(1.0, k.border2), StrokeKind::Outside);
            for sp in subs {
                let v: Vec<Pos2> = crate::canvas::flat(sp).iter().map(|q| tr.min + vec2(q[0], q[1]) * f).collect();
                ui.painter().with_clip_rect(tr.intersect(ui.clip_rect())).add(Shape::line(v, Stroke::new(1.0, Color32::from_gray(30))));
            }
            ui.painter().with_clip_rect(r.intersect(ui.clip_rect())).text(r.left_center() + vec2(38.0, 0.0), Align2::LEFT_CENTER, name, FontId::proportional(12.0), k.text);
            if s.clicked() {
                go = Some(*h);
            }
            let saved = if let PathHome::Saved(i) = h { Some(*i) } else { None };
            s.context_menu(|ui| {
                if let Some(i) = saved {
                    let mut n = name.clone();
                    if ui.add(TextEdit::singleline(&mut n).desired_width(150.0)).changed() {
                        self.tweak(t("Pfad umbenennen", "Rename Path"), |d| if let Some(p) = d.paths.get_mut(i) { p.name = n });
                    }
                    if ui.button(t("Pfad löschen", "Delete Path")).clicked() {
                        del = Some(i);
                        ui.close();
                    }
                }
            });
        }
        if let Some(h) = go {
            if h == PathHome::Work {
                if let Some(d) = self.dm() {
                    d.leave_path();
                }
            } else {
                self.edit_path_of(h);
            }
        }
        if let Some(i) = del {
            if let Some(d) = self.dm() {
                d.leave_path();
            }
            self.edit(t("Pfad löschen", "Delete Path"), |d, _| {
                d.paths.remove(i);
                true
            });
        }
        if self.d().is_some_and(|d| d.path_home != PathHome::Saved(usize::MAX) && !matches!(d.path_home, PathHome::Saved(_)) && !d.path_work.is_empty()) && ui.button(t("Pfad speichern", "Save Path")).clicked() {
            self.save_path();
        }
    }
    pub fn save_path(&mut self) {
        let Some(subs) = self.d().map(|d| d.path_work.clone()).filter(|p| !p.is_empty()) else { return };
        self.edit(t("Pfad speichern", "Save Path"), |d, _| {
            let mut n = d.paths.len() + 1;
            let name = |n: usize| format!("{} {n}", t("Pfad", "Path"));
            while d.paths.iter().any(|p| p.name == name(n)) {
                n += 1;
            }
            d.paths.push(SavedPath { name: name(n), subs });
            true
        });
        if let Some(d) = self.dm() {
            if d.path_home == PathHome::Work {
                d.path_work.clear();
                d.path_spare.clear();
            }
            d.path_home = PathHome::Saved(d.doc.paths.len() - 1);
            d.path_reload();
        }
    }
    /// Knöpfe für die Art, wie der nächste Bestandteil verrechnet wird.
    pub fn op_buttons(&mut self, ui: &mut Ui, first: &str) {
        if icon_button(ui, Icon::New, 26.0, self.opt.path_op.is_none(), first).clicked() {
            self.opt.path_op = None;
        }
        for (o, i, n) in bool_ops() {
            if icon_button(ui, i, 26.0, self.opt.path_op == Some(o), n).clicked() {
                self.opt.path_op = Some(o);
            }
        }
    }
}

fn tiny_rect(w: f32, h: f32) -> Option<shape::Path> {
    let c = [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]].map(shape::Anchor::corner).to_vec();
    shape::subpaths_to_path(&[SubPath { anchors: c, closed: true, op: None }])
}
fn add_vector(d: &mut Document, mut s: Vec<SubPath>) -> bool {
    s.retain(|s| s.anchors.len() > 1);
    // Eine Maske braucht eine Fläche.
    s.iter_mut().for_each(|s| s.closed = true);
    let Some(l) = d.active_mut() else { return false };
    l.vector = Some(VectorMask::new(s));
    true
}
