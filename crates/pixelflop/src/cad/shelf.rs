//! Bibliothek fertiger Oberflächen: eine Box mit Vorschaubildern, die sich auf Körper ziehen lassen.

use super::{CadDoc, Pick, view};
use crate::app::App;
use crate::lang::{de, loc, t};
use crate::theme::{semibold, tk};
use crate::widgets::{choice, hint};
use eframe::egui::*;
use pixelflop_cad::math::Map;
use pixelflop_cad::coats::{COATS, Sort};
use pixelflop_cad::make::{Prim, primitive};
use pixelflop_cad::math::Frame as Base;
use pixelflop_cad::model::{Look, Model};
use pixelflop_cad::refs::BodyId;
use pixelflop_cad::skin::{Finish, Tex};
use pixelflop_cad::trace::{Part, Shot, render};
use pixelflop_cad::view::{Camera, Item};
use std::sync::Arc;

#[derive(Default)]
pub struct Shelf {
    pub open: bool,
    /// Statt der Oberflächen stehen Geschosse und Räume in der Box.
    pub rooms: bool,
    pub plan: super::building::Plan,
    sort: Option<Sort>,
    pics: Vec<Option<TextureHandle>>,
    /// Oberfläche, die gerade gezogen wird.
    pub drag: Option<usize>,
}
/// Größe der Vorschaubilder in Bildpunkten.
const SIDE: usize = 128;

/// Kleines gerendertes Muster: eine Kugel, für den Bau ein Block.
fn sample(i: usize) -> Option<ColorImage> {
    let c = COATS.get(i)?;
    let size = c.skin.map_or(40.0, |s| s.1 * if c.sort == Sort::Wood { 1.2 } else { 1.0 });
    let solid = if c.sort == Sort::House { primitive(Prim::Box, [size, size, size], &Base::XY, 1) } else { primitive(Prim::Sphere, [size * 1.5, 0.0, 0.0], &Base::XY, 1) }.ok()?;
    let mut l = Look::default();
    c.put(&mut l);
    let b = solid.bounds();
    let mut item = Item::new(Arc::new(solid), c.color.map(|v| f32::from(v) / 255.0));
    item.tex = l.skin.as_ref().and_then(|s| Tex::new(s, c.color, &Model::default(), &b)).map(|x| (Arc::new(x), Map::ONE));
    let f = Finish::of(Some(&l));
    (item.gloss, item.metal, item.clear) = (f.gloss, f.metal, f.clear);
    let mut cam = Camera { persp: true, yaw: 0.6, pitch: 0.45, ..Default::default() };
    cam.fit(&b, 1.0);
    cam.span *= if c.sort == Sort::House { 1.05 } else { 0.72 };
    let shot = Shot { w: SIDE, h: SIDE, rays: 24, floor: false, transparent: true, ..Default::default() };
    let px = render(&[Part { item, finish: f }], &cam, &shot, &|_| true)?;
    Some(ColorImage::from_rgba_unmultiplied([SIDE, SIDE], &px))
}
impl CadDoc {
    /// Körper, auf denen eine gezogene Oberfläche an dieser Stelle landet. Ein gewählter Körper nimmt die übrigen gewählten mit.
    fn under(&self, at: Pos2, r: Rect) -> Vec<BodyId> {
        let found = view::hits(self, &self.shown(), &view::Eye { cam: self.cam, r }, at).into_iter().find_map(|(p, _)| match p {
            Pick::Face(b, _) | Pick::Edge(b, _) | Pick::Body(b) => Some(b),
            _ => None,
        });
        let sel = self.picked_bodies();
        found.map_or_else(Vec::new, |b| if sel.contains(&b) { sel } else { vec![b] })
    }
}
impl App {
    fn coat(&mut self, i: usize, bodies: &[BodyId]) {
        let (Some(c), Some(d)) = (COATS.get(i), self.mm()) else { return };
        let src: Vec<BodyId> = bodies.iter().map(|b| d.design.model.asm.source(*b)).collect();
        d.design.edit(t("Oberfläche", "Finish"), |m| src.iter().for_each(|b| c.put(m.look_mut(*b))));
        d.touch();
    }
    fn coat_pic(&mut self, i: &usize) -> Option<TextureId> {
        let s = &mut self.cad.shelf;
        s.pics.resize(COATS.len(), None);
        s.pics[*i].as_ref().map(|t| t.id())
    }
    /// Inhalt der Box.
    pub(super) fn coats_ui(&mut self, ui: &mut Ui) {
        let k = tk();
        let sel = self.m().map(|d| d.picked_bodies()).unwrap_or_default();
        let look = self.m().and_then(|d| sel.first().and_then(|b| d.look(*b))).cloned();
        let mut sort = self.cad.shelf.sort;
        let list: Vec<(Option<Sort>, &str)> = std::iter::once((None, t("Alle", "All"))).chain(Sort::ALL.iter().map(|s| (Some(*s), loc(s.name(de()))))).collect();
        let w = ui.available_width();
        choice(ui, "cad-shelf", &mut sort, &list, w - 8.0);
        self.cad.shelf.sort = sort;
        hint(ui, t("Auf einen Körper ziehen oder bei gewähltem Körper anklicken.", "Drag onto a body, or click with a body selected."));
        ui.add_space(2.0);
        let mut made = false;
        let mut hit = None;
        ScrollArea::vertical().id_salt("cad-coats").auto_shrink([false, true]).show(ui, |ui| {
            let w = ui.available_width() - 6.0;
            let n = (w / 58.0).floor().max(2.0);
            let cell = vec2(w / n, w / n + 24.0);
            for s in Sort::ALL.into_iter().filter(|s| sort.is_none_or(|x| x == *s)) {
                if sort.is_none() {
                    ui.add_space(4.0);
                    ui.label(RichText::new(loc(s.name(de()))).font(semibold(11.5)).color(k.muted));
                }
                let all: Vec<usize> = (0..COATS.len()).filter(|i| COATS[*i].sort == s).collect();
                for row in all.chunks(n as usize) {
                    let (line, _) = ui.allocate_exact_size(vec2(w, cell.y), Sense::hover());
                    if !ui.is_rect_visible(line) {
                        continue;
                    }
                    for (x, i) in row.iter().enumerate() {
                        let c = &COATS[*i];
                        let name = loc(c.name(de()));
                        let r = Rect::from_min_size(line.min + vec2(x as f32 * cell.x, 0.0), cell).shrink(1.5);
                        let resp = ui.interact(r, Id::unique(("cad-coat", *i)), Sense::click_and_drag());
                        let on = look.as_ref().is_some_and(|l| c.on(l));
                        resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on, name));
                        if resp.hovered() || on {
                            ui.painter().rect(r, k.rad(0.5), if on { k.accent.gamma_multiply(0.25) } else { k.panel3 }, if on { Stroke::new(1.0, k.accent) } else { Stroke::NONE }, StrokeKind::Inside);
                        }
                        let q = Rect::from_min_size(r.min, Vec2::splat(r.width())).shrink(3.0);
                        match self.coat_pic(i) {
                            Some(t) => _ = ui.painter().image(t, q, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE),
                            // Ein Bild je Durchgang, damit das Öffnen nicht stockt.
                            None if !made => {
                                made = true;
                                self.cad.shelf.pics[*i] = sample(*i).map(|p| ui.ctx().load_texture("cad-coat", p, TextureOptions::LINEAR));
                            }
                            None => _ = ui.painter().circle_filled(q.center(), q.width() * 0.4, k.panel3),
                        }
                        let mut job = text::LayoutJob::simple(name.into(), FontId::proportional(9.5), if on { k.text } else { k.muted }, r.width() - 2.0);
                        job.halign = Align::Center;
                        job.wrap.max_rows = 2;
                        let g = ui.painter().layout_job(job);
                        ui.painter().galley(pos2(r.center().x, r.min.y + r.width() - 1.0), g, k.muted);
                        if resp.drag_started() {
                            self.cad.shelf.drag = Some(*i);
                        }
                        if resp.clicked() {
                            hit = Some(*i);
                        }
                        resp.on_hover_text(name).on_hover_cursor(CursorIcon::Grab);
                    }
                }
            }
        });
        if made {
            ui.ctx().request_repaint();
        }
        if let Some(i) = hit {
            if sel.is_empty() { self.toast(t("Zuerst einen Körper wählen oder die Oberfläche auf ihn ziehen.", "Select a body first, or drag the surface onto it.")) } else { self.coat(i, &sel) }
        }
    }
    /// Zieht eine Oberfläche über die Ansicht und legt sie beim Loslassen auf.
    pub(super) fn shelf_drag(&mut self, ctx: &Context, r: Rect) {
        let Some(i) = self.cad.shelf.drag else { return };
        let (at, up, stop) = ctx.input(|i| (i.pointer.latest_pos(), !i.pointer.any_down(), i.key_pressed(Key::Escape)));
        let Some(at) = at.filter(|_| !stop) else { return self.cad.shelf.drag = None };
        let free = r.contains(at) && !self.cad.cards.iter().any(|c| c.contains(at));
        let on = self.m().filter(|_| free).map(|d| d.under(at, r)).unwrap_or_default();
        if up {
            self.cad.shelf.drag = None;
            if let Some(d) = self.mm() {
                d.hover = None;
            }
            if !on.is_empty() {
                self.coat(i, &on);
            }
            return;
        }
        if let Some(d) = self.mm() {
            d.hover = on.first().map(|b| (Pick::Body(*b), [0.0; 3]));
        }
        let k = tk();
        let p = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::unique("cad-coat-drag")));
        let q = Rect::from_center_size(at + vec2(22.0, 22.0), Vec2::splat(44.0));
        p.circle(q.center(), 24.0, k.panel2, Stroke::new(if on.is_empty() { 1.0 } else { 2.0 }, if on.is_empty() { k.border2 } else { k.accent }));
        if let Some(t) = self.coat_pic(&i) {
            p.image(t, q, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
        }
        ctx.set_cursor_icon(CursorIcon::Grabbing);
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_surface_has_a_picture() {
        let all: Vec<ColorImage> = (0..COATS.len()).map(|i| sample(i).unwrap()).collect();
        assert!(all.iter().all(|p| p.pixels().iter().filter(|c| c.a() > 30).count() > SIDE * SIDE / 4));
        if let Some(dir) = std::env::var_os("PIXELFLOP_SHOTS") {
            const N: usize = 10;
            let mut out = vec![0u8; SIDE * N * SIDE * all.len().div_ceil(N) * 4];
            for (i, p) in all.iter().enumerate() {
                for (j, c) in p.pixels().iter().enumerate() {
                    let at = ((i / N * SIDE + j / SIDE) * SIDE * N + i % N * SIDE + j % SIDE) * 4;
                    out[at..at + 4].copy_from_slice(&c.to_srgba_unmultiplied());
                }
            }
            std::fs::write(std::path::Path::new(&dir).join("coats.rgba"), out).unwrap();
        }
    }
}
