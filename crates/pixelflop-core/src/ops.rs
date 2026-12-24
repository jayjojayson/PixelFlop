//! Arbeitsschritte, die mehrere Bausteine verbinden: Kopieren, Füllen, Zusammenfügen, Ausrichten.

use crate::adjust::{Adjustment, apply_to_pixels, mix_selected};
use crate::blend::BlendMode;
use crate::buffer::{IRect, Mask, PixelBuf, Rgba};
use crate::compose::{Compositor, gradient_color};
use crate::document::*;
use crate::filters;
use crate::paint::paint_over;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlignTo {
    Left,
    CenterH,
    Right,
    Top,
    CenterV,
    Bottom,
}

impl Document {
    /// Ersetzt die Pixel der aktiven Rasterebene, begrenzt auf die Auswahl.
    fn replace_pixels(&mut self, f: impl FnOnce(&PixelBuf) -> PixelBuf) -> bool {
        let sel = self.selection.clone();
        let Some(l) = self.active_mut().filter(|l| l.is_raster() && !l.lock_pixels && l.pixels.w > 0) else { return false };
        let mut n = f(&l.pixels);
        if let Some(s) = sel {
            n = mix_selected(&l.pixels, &n, &s, (l.x, l.y));
        }
        if l.lock_alpha {
            n.data.chunks_exact_mut(4).zip(l.pixels.data.chunks_exact(4)).for_each(|(n, o)| n[3] = o[3]);
        }
        l.pixels = Arc::new(n);
        true
    }
    pub fn adjust_active(&mut self, a: &Adjustment) -> bool {
        self.replace_pixels(|p| apply_to_pixels(p, a))
    }
    pub fn map_active(&mut self, f: impl FnOnce(&PixelBuf) -> PixelBuf) -> bool {
        self.replace_pixels(f)
    }
    /// Filter auf die aktive Ebene. Bei Smartobjekten wird er als Smartfilter angehängt.
    pub fn filter_active(&mut self, id: &str, v: &[f32], fg: Rgba, bg: Rgba) -> bool {
        let doc = self.rect();
        let sel = self.selection.is_some();
        let render = filters::find(id).is_some_and(|f| f.group == filters::Group::Render) || id == "offset";
        let Some(l) = self.active_mut() else { return false };
        if let LayerKind::Smart(s) = &mut l.kind {
            s.filters.push(SmartFilter { id: id.into(), params: v.to_vec(), fg, bg, enabled: true });
            l.rerender();
            return true;
        }
        if !l.is_raster() || l.lock_pixels {
            return false;
        }
        // Renderfilter füllen das ganze Bild, Weichzeichner brauchen Platz für ihren Rand.
        if render {
            l.ensure_covers(doc);
        } else if !sel && !l.lock_alpha {
            let b = l.content_bounds();
            if !b.is_empty() {
                l.ensure_covers(b.expand(filters::margin(id, v)).intersect(&doc.union(&l.rect())));
            }
        }
        self.replace_pixels(|p| filters::apply(id, p, v, fg, bg))
    }

    /// Ausgewählter Teil der aktiven Ebene mit Lage im Dokument.
    pub fn copy_pixels(&self) -> Option<(PixelBuf, i32, i32)> {
        let l = self.active_layer().filter(|l| l.has_pixels())?;
        cut_out(&l.pixels, (l.x, l.y), self.selection.as_deref())
    }
    pub fn copy_merged(&self, c: &Compositor) -> Option<(PixelBuf, i32, i32)> {
        cut_out(&c.flatten(self), (0, 0), self.selection.as_deref())
    }
    /// Löscht den ausgewählten Inhalt. Ohne Auswahl wird die ganze Ebene geleert.
    pub fn clear_pixels(&mut self) -> bool {
        let sel = self.selection.clone();
        let Some(l) = self.active_mut().filter(|l| l.is_raster() && !l.lock_pixels && !l.lock_alpha) else { return false };
        let (ox, oy, w) = (l.x, l.y, l.pixels.w as usize);
        let p = Arc::make_mut(&mut l.pixels);
        for (i, px) in p.data.chunks_exact_mut(4).enumerate() {
            let s = sel.as_ref().map_or(255, |s| s.get((i % w) as i32 + ox, (i / w) as i32 + oy)) as u32;
            px[3] = (px[3] as u32 * (255 - s) / 255) as u8;
        }
        true
    }
    pub fn fill_active(&mut self, color: Rgba, opacity: f32) -> bool {
        let sel = self.selection.clone();
        self.paint_each(&|x, y, b, la| {
            let s = sel.as_ref().map_or(1.0, |s| s.get(x, y) as f32 / 255.0);
            paint_over(b, color, opacity * s, la)
        })
    }
    /// Füllt eine Maske (Dokumentkoordinaten) mit einer Farbe, zusätzlich begrenzt auf die Auswahl.
    pub fn fill_mask(&mut self, m: &Mask, color: Rgba, opacity: f32) -> bool {
        let sel = self.selection.clone();
        self.paint_each(&|x, y, b, la| {
            let a = m.get(x, y);
            if a == 0 {
                return b;
            }
            let s = sel.as_ref().map_or(1.0, |s| s.get(x, y) as f32 / 255.0);
            paint_over(b, color, a as f32 / 255.0 * opacity * s, la)
        })
    }
    pub fn gradient_active(&mut self, g: &GradientSpec, a: [f32; 2], b: [f32; 2], opacity: f32) -> bool {
        let sel = self.selection.clone();
        self.paint_each(&|x, y, p, la| {
            let s = sel.as_ref().map_or(1.0, |s| s.get(x, y) as f32 / 255.0);
            if s <= 0.0 {
                return p;
            }
            let c = gradient_color(g, [x as f32 + 0.5, y as f32 + 0.5], a, b).map(|v| (v * 255.0 + 0.5) as u8);
            paint_over(p, c, opacity * s, la)
        })
    }
    fn paint_each(&mut self, f: &(dyn Fn(i32, i32, Rgba, bool) -> Rgba + Sync)) -> bool {
        use rayon::prelude::*;
        let r = self.rect();
        let Some(l) = self.active_mut().filter(|l| l.is_raster() && !l.lock_pixels) else { return false };
        if !l.lock_alpha {
            l.ensure_covers(r);
        }
        let (ox, oy, w, la) = (l.x, l.y, l.pixels.w as usize, l.lock_alpha);
        if w == 0 {
            return false;
        }
        Arc::make_mut(&mut l.pixels).data.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
            for (x, p) in row.chunks_exact_mut(4).enumerate() {
                let (dx, dy) = (x as i32 + ox, y as i32 + oy);
                if r.contains(dx, dy) {
                    let c = f(dx, dy, [p[0], p[1], p[2], p[3]], la);
                    p.copy_from_slice(&c);
                }
            }
        });
        true
    }

    /// Neue Ebene durch Kopie oder Ausschneiden (Strg+J, Strg+Umschalt+J).
    pub fn layer_via(&mut self, cut: bool, name: &str) -> bool {
        if self.selection.is_none() {
            let Some(mut l) = self.active_layer().map(Layer::duplicate) else { return false };
            if !cut {
                l.name = name.into();
                self.insert_above_active(l);
                return true;
            }
            return false;
        }
        let Some((p, x, y)) = self.copy_pixels() else { return false };
        if cut && !self.clear_pixels() {
            return false;
        }
        self.insert_above_active(Layer::raster(name, p, x, y));
        self.selection = None;
        true
    }

    /// Rendert Ebenen zu einer Rasterebene.
    fn bake(&self, c: &Compositor, layers: &[Layer], name: &str) -> Layer {
        let r = layers.iter().fold(self.rect(), |r, l| r.union(&l.rect().intersect(&self.rect().expand(4000))));
        let p = c.render_layers(self, layers, r);
        let mut l = Layer::raster(name, p, r.x0, r.y0);
        l.trim();
        l
    }
    /// Fügt markierte Ebenen zusammen, bei einer einzelnen mit der darunter.
    pub fn merge(&mut self, c: &Compositor) -> bool {
        let mut ids = self.selected_roots();
        if ids.len() == 1 {
            let Some(l) = self.layer(ids[0]) else { return false };
            if !l.is_group() {
                let Some(p) = self.path_of(ids[0]) else { return false };
                let Some((i, parents)) = p.split_last() else { return false };
                if *i == 0 {
                    return false;
                }
                let Some(s) = self.siblings_mut(parents) else { return false };
                ids.insert(0, s[i - 1].id);
            }
        }
        let Some(base) = ids.first().and_then(|i| self.layer(*i)) else { return false };
        // Die unterste Ebene behält ihren Mischmodus und ihre Deckkraft.
        let (name, blend, opacity) = (base.name.clone(), base.blend, base.opacity);
        let solo = ids.len() == 1;
        let mut set: Vec<Layer> = ids.iter().filter_map(|i| self.layer(*i).cloned()).collect();
        if !solo {
            set[0].blend = if set[0].is_group() { BlendMode::PassThrough } else { BlendMode::Normal };
            set[0].opacity = 1.0;
            set[0].visible = true;
        }
        let clip = set[0].clip;
        set[0].clip = false;
        let mut l = self.bake(c, &set, &name);
        if !solo && blend != BlendMode::PassThrough {
            l.blend = blend;
            l.opacity = opacity;
        }
        l.clip = clip;
        let id = l.id;
        self.active = ids[ids.len() - 1];
        self.insert_above_active(l);
        for i in ids {
            self.remove_layer(i);
        }
        self.select_layer(id);
        true
    }
    pub fn merge_visible(&mut self, c: &Compositor, name: &str) {
        let l = self.bake(c, &self.layers, name);
        let id = l.id;
        let at = self.layers.iter().position(|l| l.visible).unwrap_or(0);
        self.layers.retain(|l| !l.visible);
        self.layers.insert(at.min(self.layers.len()), l);
        self.select_layer(id);
    }
    /// Reduziert auf eine Hintergrundebene, transparente Stellen werden weiß.
    pub fn flatten(&mut self, c: &Compositor, name: &str) {
        let mut p = c.flatten(self);
        p.data.chunks_exact_mut(4).for_each(|q| {
            let r = paint_over([255; 4], [q[0], q[1], q[2], q[3]], 1.0, false);
            q.copy_from_slice(&r);
        });
        let l = Layer::raster(name, p, 0, 0);
        let id = l.id;
        self.layers = vec![l];
        self.select_layer(id);
    }
    /// Neue Ebene mit dem sichtbaren Gesamtbild (Strg+Alt+Umschalt+E).
    pub fn stamp_visible(&mut self, c: &Compositor, name: &str) {
        let l = Layer::raster(name, c.flatten(self), 0, 0);
        self.insert_above_active(l);
    }

    pub fn mask_from_selection(&mut self, reveal: bool) -> bool {
        let (w, h) = (self.width, self.height);
        let sel = self.selection.take();
        let Some(l) = self.active_mut() else { return false };
        let mut m = match &sel {
            Some(s) => (**s).clone(),
            None => Mask::new(w, h, 255),
        };
        let mut outside = if sel.is_some() { 0 } else { 255 };
        if !reveal {
            m.invert();
            outside = 255 - outside;
        }
        let mut lm = LayerMask::new(m);
        lm.outside = outside;
        l.mask = Some(lm);
        true
    }
    /// Verrechnet die Maske mit den Pixeln und entfernt sie.
    pub fn apply_mask(&mut self) -> bool {
        let Some(l) = self.active_mut() else { return false };
        if l.is_group() || matches!(l.kind, LayerKind::Adjustment(_) | LayerKind::Fill(_)) {
            return false;
        }
        let Some(m) = l.mask.take() else { return false };
        l.rasterize();
        let (ox, oy, w) = (l.x, l.y, l.pixels.w.max(1) as usize);
        for (i, p) in Arc::make_mut(&mut l.pixels).data.chunks_exact_mut(4).enumerate() {
            p[3] = (p[3] as u32 * m.at((i % w) as i32 + ox, (i / w) as i32 + oy) as u32 / 255) as u8;
        }
        true
    }
    pub fn to_smart(&mut self, c: &Compositor) -> bool {
        let Some(l) = self.active_layer().cloned() else { return false };
        if matches!(l.kind, LayerKind::Smart(_) | LayerKind::Adjustment(_)) {
            return false;
        }
        let mut src = l.clone();
        (src.opacity, src.fill, src.visible, src.clip) = (1.0, 1.0, true, false);
        src.blend = if l.is_group() { BlendMode::PassThrough } else { BlendMode::Normal };
        // Maske und Stil bleiben an der Ebene und damit bearbeitbar.
        if !l.is_group() {
            src.mask = None;
            src.style = None;
        }
        let b = self.bake(c, &[src], "");
        if b.pixels.w == 0 {
            return false;
        }
        let quad = crate::transform::rect_quad(b.rect());
        let Some(t) = self.active_mut() else { return false };
        if t.is_group() {
            t.mask = None;
            t.style = None;
        }
        if t.blend == BlendMode::PassThrough {
            t.blend = BlendMode::Normal;
        }
        t.kind = LayerKind::Smart(SmartObject { source: b.pixels.clone(), quad, filters: vec![] });
        t.rerender();
        true
    }

    /// Richtet markierte Ebenen aus: aneinander, eine einzelne an der Auswahl oder am Dokument.
    pub fn align(&mut self, to: AlignTo) -> bool {
        let ids = self.selected_roots();
        let bounds: Vec<_> = ids.iter().map(|i| (*i, self.layer(*i).map_or(IRect::EMPTY, Layer::content_bounds))).filter(|b| !b.1.is_empty()).collect();
        let area = if self.selection.is_some() || bounds.len() < 2 {
            self.selection_bounds()
        } else {
            bounds.iter().fold(IRect::EMPTY, |r, b| r.union(&b.1))
        };
        for (id, b) in &bounds {
            let (dx, dy) = match to {
                AlignTo::Left => (area.x0 - b.x0, 0),
                AlignTo::Right => (area.x1 - b.x1, 0),
                AlignTo::CenterH => ((area.x0 + area.x1 - b.x0 - b.x1) / 2, 0),
                AlignTo::Top => (0, area.y0 - b.y0),
                AlignTo::Bottom => (0, area.y1 - b.y1),
                AlignTo::CenterV => (0, (area.y0 + area.y1 - b.y0 - b.y1) / 2),
            };
            if let Some(l) = self.layer_mut(*id).filter(|l| !l.lock_position) {
                l.translate(dx, dy);
            }
        }
        !bounds.is_empty()
    }
    /// Verteilt die Mittelpunkte gleichmäßig.
    pub fn distribute(&mut self, horizontal: bool) -> bool {
        let mid = |b: IRect| if horizontal { (b.x0 + b.x1) / 2 } else { (b.y0 + b.y1) / 2 };
        let mut v: Vec<_> = self.selected_roots().iter().filter_map(|i| self.layer(*i).map(|l| (*i, mid(l.content_bounds())))).collect();
        if v.len() < 3 {
            return false;
        }
        v.sort_by_key(|b| b.1);
        let (a, n) = (v[0].1, v.len() as i32 - 1);
        let span = v[v.len() - 1].1 - a;
        for (i, (id, m)) in v.iter().enumerate() {
            let d = a + span * i as i32 / n - m;
            if let Some(l) = self.layer_mut(*id) {
                if horizontal { l.translate(d, 0) } else { l.translate(0, d) }
            }
        }
        true
    }
}

fn cut_out(p: &PixelBuf, off: (i32, i32), sel: Option<&Mask>) -> Option<(PixelBuf, i32, i32)> {
    let full = p.rect().translate(off.0, off.1);
    let r = sel.map_or(full, |s| s.bounds().intersect(&full));
    if r.is_empty() {
        return None;
    }
    let mut o = p.crop(r.translate(-off.0, -off.1));
    if let Some(s) = sel {
        let w = o.w as usize;
        for (i, q) in o.data.chunks_exact_mut(4).enumerate() {
            q[3] = (q[3] as u32 * s.get((i % w) as i32 + r.x0, (i / w) as i32 + r.y0) as u32 / 255) as u8;
        }
    }
    (!o.content_bounds().is_empty()).then_some((o, r.x0, r.y0))
}
