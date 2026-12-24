//! Vereinfacht ein Dokument für Programme, die nur Pixelebenen, Gruppen und Masken kennen.

use super::{Note, Result};
use crate::blend::BlendMode;
use crate::buffer::{IRect, Mask, PixelBuf};
use crate::color::{self, Intent, Mode};
use crate::compose::Compositor;
use crate::document::{Document, Layer, LayerKind, LayerMask};
use std::sync::Arc;

/// Was das Zielformat aufnehmen kann.
pub struct Can {
    pub cmyk: bool,
    pub masks: bool,
    pub group_masks: bool,
}

struct Job<'a> {
    doc: &'a Document,
    comp: Compositor,
    can: &'a Can,
    notes: Vec<Note>,
}

/// Dokument aus Pixelebenen in RGB (oder CMYK, wenn das Format es kann), dazu das Gesamtbild.
pub fn plain(doc: &Document, can: &Can) -> Result<(Document, PixelBuf, Vec<Note>)> {
    let mut own = doc.clone();
    let keep = own.color.mode == Mode::Rgb && own.depth < 32 || can.cmyk && own.color.is_cmyk();
    if !keep {
        let comp = Compositor::default();
        own.change_mode(color::srgb(), Intent::Relative, &comp, "Bild");
        own.settle();
    }
    let mut j = Job { doc: &own, comp: Compositor::default(), can, notes: vec![] };
    let layers = j.list(&own.layers);
    let notes = j.notes;
    let whole = j.comp.flatten(&own);
    let mut out = Document { layers, selection: None, channels: vec![], ..own.clone() };
    out.active = out.layers.last().map_or(0, |l| l.id);
    out.selected = vec![out.active];
    Ok((out, whole, notes))
}

impl Job<'_> {
    fn note(&mut self, n: Note) {
        if !self.notes.contains(&n) {
            self.notes.push(n);
        }
    }
    /// Zeichnet eine Ebene für sich allein, ohne ihre Mischung mit dem Bild darunter.
    fn alone(&self, l: &Layer, mask: bool) -> PixelBuf {
        let mut c = l.clone();
        (c.visible, c.opacity, c.clip, c.blend) = (true, 1.0, false, BlendMode::Normal);
        if !mask {
            (c.mask, c.vector) = (None, None);
        }
        self.comp.render_layers(self.doc, &[c], self.doc.rect())
    }
    fn raster(l: &Layer, p: &PixelBuf, x: i32, y: i32) -> Layer {
        let b = p.content_bounds();
        let mut o = Layer::raster(l.name.clone(), p.crop(b), x + b.x0.max(0), y + b.y0.max(0));
        Self::props(l, &mut o);
        o
    }
    fn props(l: &Layer, o: &mut Layer) {
        (o.visible, o.opacity, o.blend, o.label) = (l.visible, l.opacity, l.blend, l.label);
        (o.lock_alpha, o.lock_pixels, o.lock_position) = (l.lock_alpha, l.lock_pixels, l.lock_position);
    }
    fn list(&mut self, ls: &[Layer]) -> Vec<Layer> {
        let mut out = vec![];
        let mut base: Option<usize> = None;
        for (i, l) in ls.iter().enumerate() {
            if !l.clip {
                base = Some(i);
            }
            let Some(mut o) = self.layer(l) else { continue };
            if let (true, Some(b)) = (l.clip, base) {
                // Die Schnittmaske wird fest eingerechnet.
                let below = self.alone(&ls[b], true);
                if let LayerKind::Group { .. } = o.kind {
                    let p = self.alone(l, true);
                    o = Self::raster(l, &p, 0, 0);
                }
                let (x, y) = (o.x, o.y);
                Arc::make_mut(&mut o.pixels).map_alpha(&|px, py, a| a * below.px(px + x, py + y)[3] / 255.0);
            }
            out.push(o);
        }
        out
    }
    fn layer(&mut self, l: &Layer) -> Option<Layer> {
        let veiled = l.mask.as_ref().is_some_and(|m| m.enabled) || l.vector.as_ref().is_some_and(|v| v.enabled);
        let styled = l.style.as_ref().is_some_and(|s| s.visible && s.any());
        let mut o = match &l.kind {
            LayerKind::Adjustment(_) => {
                self.note(Note::AdjustmentsNotSaved);
                return None;
            }
            LayerKind::Group { children, open } => {
                if styled || veiled && !self.can.group_masks {
                    self.note(Note::Merged);
                    let p = self.alone(l, true);
                    return Some(Self::raster(l, &p, 0, 0));
                }
                let mut list = self.list(children);
                if let Some(b) = &l.board {
                    crop(&mut list, b.rect);
                    if let Some(c) = b.color {
                        let mut p = self.doc.blank(b.rect.w().max(0) as u32, b.rect.h().max(0) as u32);
                        let t = self.doc.color.tint(c);
                        for (mut row, black) in p.planes() {
                            (0..row.len()).for_each(|x| row.put(x, t.px));
                            if let Some(mut k) = black {
                                (0..k.len()).for_each(|x| k.put(x, t.black()));
                            }
                        }
                        list.insert(0, Layer::raster("Papier", p, b.rect.x0, b.rect.y0));
                    }
                }
                let mut g = Layer::group(l.name.clone(), list);
                Self::props(l, &mut g);
                if let LayerKind::Group { open: o, .. } = &mut g.kind {
                    *o = *open;
                }
                g
            }
            _ if styled => {
                self.note(Note::StylesBaked);
                let p = self.alone(l, true);
                return Some(Self::raster(l, &p, 0, 0));
            }
            LayerKind::Fill(_) => Self::raster(l, &self.alone(l, false), 0, 0),
            _ => {
                if !l.is_raster() {
                    self.note(Note::ShapesAsPixels);
                }
                let mut p = l.pixels.clone();
                self.doc.adopt(&mut p);
                Self::raster(l, &p, l.x, l.y)
            }
        };
        o.opacity = l.opacity * l.fill;
        if l.vector.as_ref().is_some_and(|v| v.enabled) || l.mask.is_some() {
            // Pixel- und Vektormaske zusammen als eine Pixelmaske in Dokumentgröße.
            let (w, h) = (self.doc.width, self.doc.height);
            let on = l.mask.as_ref().is_none_or(|m| m.enabled);
            let mut full = l.clone();
            if let (Some(m), None) = (&mut full.mask, &l.vector) {
                m.enabled = true;
            }
            let veil = full.veil();
            let mut m = Mask::new(w, h, 0);
            for (i, v) in m.data.iter_mut().enumerate() {
                *v = (veil.at((i as u32 % w) as i32, (i as u32 / w) as i32) * 255.0 + 0.5) as u8;
            }
            if self.can.masks && !(o.is_group() && !self.can.group_masks) {
                let mut m = LayerMask::new(m);
                m.outside = l.mask.as_ref().map_or(0, |m| m.outside);
                m.enabled = on || l.vector.is_some();
                o.mask = Some(m);
            } else if on || l.vector.is_some() {
                let (x, y) = (o.x, o.y);
                Arc::make_mut(&mut o.pixels).map_alpha(&|px, py, a| a * m.get(px + x, py + y) as f32 / 255.0);
            }
        }
        Some(o)
    }
}

/// Beschneidet Ebenen auf eine Zeichenfläche.
fn crop(ls: &mut [Layer], r: IRect) {
    for l in ls {
        if let Some(c) = l.children_mut() {
            crop(c, r);
            continue;
        }
        let p = l.rect().intersect(&r);
        l.pixels = Arc::new(l.pixels.crop(p.translate(-l.x, -l.y)));
        (l.x, l.y) = (p.x0, p.y0);
    }
}

/// Vorschaubild mit begrenzter Kantenlänge.
pub fn thumb(p: &PixelBuf, side: u32) -> PixelBuf {
    let f = (side as f32 / p.w.max(p.h) as f32).min(1.0);
    crate::transform::resample(p, ((p.w as f32 * f) as u32).max(1), ((p.h as f32 * f) as u32).max(1), crate::transform::Resample::Bicubic)
}
