//! Rechnet den Ebenenbaum zu einem Bild zusammen.
//!
//! Gerechnet wird in Streifen, die unabhängig voneinander auf allen Prozessorkernen laufen.

use crate::adjust::{Compiled, gradient_at};
use crate::blend::{BlendMode, blend};
use crate::buffer::{IRect, PixelBuf};
use crate::document::*;
use crate::style::{Piece, StyleRender, render_style};
use rayon::prelude::*;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

const BAND: i32 = 48;

struct CacheEntry {
    pixels: Arc<PixelBuf>,
    x: i32,
    y: i32,
    mask: Option<LayerMask>,
    style: Box<LayerStyle>,
    doc: IRect,
    render: Arc<StyleRender>,
}

/// Hält gerenderte Ebenenstile vor, bis sich Ebene oder Stil ändern.
#[derive(Default)]
pub struct Compositor {
    cache: Mutex<HashMap<LayerId, CacheEntry>>,
}

/// Vormultiplizierte Farben eines Streifens.
struct Band {
    r: IRect,
    px: Vec<[f32; 4]>,
}
impl Band {
    fn new(r: IRect) -> Self {
        Self { r, px: vec![[0.0; 4]; r.w() as usize * r.h() as usize] }
    }
    #[inline]
    fn row(&mut self, y: i32) -> &mut [[f32; 4]] {
        let w = self.r.w() as usize;
        let o = (y - self.r.y0) as usize * w;
        &mut self.px[o..o + w]
    }
}

struct Ctx<'a> {
    doc: IRect,
    styles: &'a HashMap<LayerId, Arc<StyleRender>>,
    adj: &'a HashMap<LayerId, Compiled>,
}

#[inline]
fn noise(x: i32, y: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 13;
    (h & 0xffff) as f32 / 65536.0
}

/// Mischt eine vormultiplizierte Quelle auf den vormultiplizierten Hintergrund.
#[inline]
fn over(b: &mut [f32; 4], s: [f32; 4], k: f32, mode: BlendMode, x: i32, y: i32) {
    let mut sa = s[3] * k;
    if sa <= 0.0 {
        return;
    }
    let mut k = k;
    if mode == BlendMode::Dissolve {
        if noise(x, y) >= sa {
            return;
        }
        k = 1.0 / s[3];
        sa = 1.0;
    }
    let ba = b[3];
    if matches!(mode, BlendMode::Normal | BlendMode::Dissolve | BlendMode::PassThrough) || ba <= 0.0 {
        for i in 0..3 {
            b[i] = s[i] * k + b[i] * (1.0 - sa);
        }
    } else {
        let cb = [b[0] / ba, b[1] / ba, b[2] / ba];
        let cs = [s[0] / s[3], s[1] / s[3], s[2] / s[3]];
        let m = blend(mode, cb, cs);
        for i in 0..3 {
            b[i] = cs[i] * sa * (1.0 - ba) + b[i] * (1.0 - sa) + sa * ba * m[i];
        }
    }
    b[3] = sa + ba * (1.0 - sa);
}

#[inline]
fn premul(p: [u8; 4]) -> [f32; 4] {
    let a = p[3] as f32 / 255.0;
    let k = a / 255.0;
    [p[0] as f32 * k, p[1] as f32 * k, p[2] as f32 * k, a]
}

/// Position 0 bis 1 im Verlauf für Start und Ende in Pixeln.
pub fn gradient_t(kind: GradientKind, p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let d = [b[0] - a[0], b[1] - a[1]];
    let v = [p[0] - a[0], p[1] - a[1]];
    let len2 = (d[0] * d[0] + d[1] * d[1]).max(1e-6);
    let u = (v[0] * d[0] + v[1] * d[1]) / len2;
    let w = (v[1] * d[0] - v[0] * d[1]) / len2;
    match kind {
        GradientKind::Linear => u,
        GradientKind::Radial => (u * u + w * w).sqrt(),
        GradientKind::Angle => (w.atan2(u) / std::f32::consts::TAU).rem_euclid(1.0),
        GradientKind::Reflected => u.abs(),
        GradientKind::Diamond => u.abs() + w.abs(),
    }
}

pub fn gradient_color(g: &GradientSpec, p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> [f32; 4] {
    let mut t = gradient_t(g.kind, p, a, b).clamp(0.0, 1.0);
    if g.reverse {
        t = 1.0 - t;
    }
    let mut c = gradient_at(&g.stops, t);
    if g.dither {
        let n = (noise(p[0] as i32, p[1] as i32) - 0.5) / 255.0;
        c.iter_mut().take(3).for_each(|v| *v = (*v + n).clamp(0.0, 1.0));
    }
    c
}

/// Farbe einer Füllung an einer Stelle; `area` ist die Bezugsfläche für Verläufe.
pub fn fill_color(f: &FillSpec, x: i32, y: i32, area: IRect) -> [f32; 4] {
    match f {
        FillSpec::Solid(c) => c.map(|v| v as f32 / 255.0),
        FillSpec::Gradient { gradient, angle, scale } => {
            let c = [(area.x0 + area.x1) as f32 / 2.0, (area.y0 + area.y1) as f32 / 2.0];
            let r = angle.to_radians();
            let (dx, dy) = (r.cos(), -r.sin());
            let half = (dx.abs() * area.w() as f32 + dy.abs() * area.h() as f32) / 2.0 * scale / 100.0;
            let e = [c[0] + dx * half, c[1] + dy * half];
            let s = match gradient.kind {
                GradientKind::Linear => [c[0] - dx * half, c[1] - dy * half],
                _ => c,
            };
            gradient_color(gradient, [x as f32 + 0.5, y as f32 + 0.5], s, e)
        }
        FillSpec::Pattern { kind, a, b, size } => {
            let s = size.max(2.0);
            let (u, v) = ((x as f32 / s).rem_euclid(1.0), (y as f32 / s).rem_euclid(1.0));
            let on = match kind {
                0 => (u < 0.5) != (v < 0.5),
                1 => (((x + y) as f32) / s).rem_euclid(1.0) < 0.5,
                2 => (u - 0.5).hypot(v - 0.5) < 0.3,
                _ => u < 1.5 / s || v < 1.5 / s,
            };
            (if on { b } else { a }).map(|v| v as f32 / 255.0)
        }
    }
}

impl Ctx<'_> {
    fn list(&self, layers: &[Layer], acc: &mut Band) {
        let mut i = 0;
        while i < layers.len() {
            let mut j = i + 1;
            while j < layers.len() && layers[j].clip {
                j += 1;
            }
            if layers[i].visible {
                self.unit(&layers[i], &layers[i + 1..j], acc);
            }
            i = j;
        }
    }

    fn unit(&self, l: &Layer, clipped: &[Layer], acc: &mut Band) {
        if l.opacity <= 0.0 {
            return;
        }
        match &l.kind {
            LayerKind::Adjustment(_) => self.adjust(l, acc),
            LayerKind::Group { children, .. } if l.blend == BlendMode::PassThrough && clipped.is_empty() => {
                let masked = l.mask.as_ref().filter(|m| m.enabled);
                if l.opacity >= 1.0 && masked.is_none() {
                    return self.list(children, acc);
                }
                let mut t = Band { r: acc.r, px: acc.px.clone() };
                self.list(children, &mut t);
                for y in acc.r.y0..acc.r.y1 {
                    let x0 = acc.r.x0;
                    for (k, (a, b)) in acc.row(y).iter_mut().zip(t.row(y).iter()).enumerate() {
                        let m = masked.map_or(1.0, |m| m.at(x0 + k as i32, y) as f32 / 255.0) * l.opacity;
                        for c in 0..4 {
                            a[c] += (b[c] - a[c]) * m;
                        }
                    }
                }
            }
            _ => {
                let st = self.styles.get(&l.id);
                if let Some(s) = st {
                    s.below.iter().for_each(|p| self.piece(p, l.opacity, acc));
                }
                if clipped.is_empty() && l.has_pixels() {
                    self.pixels(l, l.opacity * l.fill, l.blend, acc);
                } else {
                    let mut t = Band::new(acc.r);
                    self.source(l, &mut t);
                    for c in clipped.iter().filter(|c| c.visible) {
                        self.clip_onto(c, &mut t);
                    }
                    let k = l.opacity * l.fill;
                    for y in acc.r.y0..acc.r.y1 {
                        let x0 = acc.r.x0;
                        for (i, (b, s)) in acc.row(y).iter_mut().zip(t.row(y).iter()).enumerate() {
                            over(b, *s, k, l.blend, x0 + i as i32, y);
                        }
                    }
                }
                if let Some(s) = st {
                    s.above.iter().for_each(|p| self.piece(p, l.opacity, acc));
                }
            }
        }
    }

    /// Inhalt einer Ebene mit Maske, ohne ihre Deckkraft und ihren Mischmodus.
    fn source(&self, l: &Layer, t: &mut Band) {
        match &l.kind {
            LayerKind::Group { children, .. } => {
                self.list(children, t);
                if let Some(m) = l.mask.as_ref().filter(|m| m.enabled) {
                    for y in t.r.y0..t.r.y1 {
                        let x0 = t.r.x0;
                        for (i, p) in t.row(y).iter_mut().enumerate() {
                            let k = m.at(x0 + i as i32, y) as f32 / 255.0;
                            *p = p.map(|v| v * k);
                        }
                    }
                }
            }
            LayerKind::Fill(f) => {
                let mask = l.mask.as_ref().filter(|m| m.enabled);
                for y in t.r.y0..t.r.y1 {
                    let x0 = t.r.x0;
                    for (i, p) in t.row(y).iter_mut().enumerate() {
                        let x = x0 + i as i32;
                        let k = mask.map_or(1.0, |m| m.at(x, y) as f32 / 255.0);
                        if k > 0.0 {
                            let c = fill_color(f, x, y, self.doc);
                            let a = c[3] * k;
                            *p = [c[0] * a, c[1] * a, c[2] * a, a];
                        }
                    }
                }
            }
            LayerKind::Adjustment(_) => {}
            _ => self.pixels(l, 1.0, BlendMode::Normal, t),
        }
    }

    fn pixels(&self, l: &Layer, k: f32, mode: BlendMode, acc: &mut Band) {
        let r = l.rect().intersect(&acc.r);
        let mask = l.mask.as_ref().filter(|m| m.enabled);
        if r.is_empty() {
            return;
        }
        for y in r.y0..r.y1 {
            let bx = acc.r.x0;
            let s = l.pixels.idx((r.x0 - l.x) as u32, (y - l.y) as u32);
            let src = &l.pixels.data[s..s + r.w() as usize * 4];
            let row = &mut acc.row(y)[(r.x0 - bx) as usize..(r.x1 - bx) as usize];
            for (i, (b, p)) in row.iter_mut().zip(src.chunks_exact(4)).enumerate() {
                if p[3] == 0 {
                    continue;
                }
                let x = r.x0 + i as i32;
                let k = mask.map_or(k, |m| k * m.at(x, y) as f32 / 255.0);
                over(b, premul([p[0], p[1], p[2], p[3]]), k, mode, x, y);
            }
        }
    }

    fn piece(&self, p: &Piece, k: f32, acc: &mut Band) {
        let r = IRect::from_size(p.x, p.y, p.buf.w, p.buf.h).intersect(&acc.r);
        for y in r.y0..r.y1 {
            let bx = acc.r.x0;
            let row = acc.row(y);
            for x in r.x0..r.x1 {
                let s = p.buf.get(x - p.x, y - p.y);
                if s[3] != 0 {
                    over(&mut row[(x - bx) as usize], premul(s), k * p.opacity, p.blend, x, y);
                }
            }
        }
    }

    fn adjust(&self, l: &Layer, acc: &mut Band) {
        let Some(c) = self.adj.get(&l.id) else { return };
        let mask = l.mask.as_ref().filter(|m| m.enabled);
        let k0 = l.opacity * l.fill;
        for y in acc.r.y0..acc.r.y1 {
            let x0 = acc.r.x0;
            for (i, b) in acc.row(y).iter_mut().enumerate() {
                let a = b[3];
                if a <= 0.0 {
                    continue;
                }
                let k = mask.map_or(k0, |m| k0 * m.at(x0 + i as i32, y) as f32 / 255.0);
                if k <= 0.0 {
                    continue;
                }
                let cb = [b[0] / a, b[1] / a, b[2] / a];
                let mut n = c.apply(cb);
                if !matches!(l.blend, BlendMode::Normal | BlendMode::PassThrough) {
                    n = blend(l.blend, cb, n);
                }
                for q in 0..3 {
                    b[q] = (cb[q] + (n[q] - cb[q]) * k) * a;
                }
            }
        }
    }

    /// Schnittmaske: Farbe mischen, Deckkraft der Grundebene behalten.
    fn clip_onto(&self, l: &Layer, t: &mut Band) {
        if matches!(l.kind, LayerKind::Adjustment(_)) {
            return self.adjust(l, t);
        }
        let mut s = Band::new(t.r);
        let st = self.styles.get(&l.id);
        if let Some(st) = st {
            st.below.iter().for_each(|p| self.piece(p, 1.0, &mut s));
        }
        self.source(l, &mut s);
        if let Some(st) = st {
            st.above.iter().for_each(|p| self.piece(p, 1.0, &mut s));
        }
        let k = l.opacity * l.fill;
        let x0 = t.r.x0;
        for y in t.r.y0..t.r.y1 {
            for (i, (b, s)) in t.row(y).iter_mut().zip(s.row(y).iter()).enumerate() {
                let a = b[3];
                if a <= 0.0 || s[3] <= 0.0 {
                    continue;
                }
                let mut o = [b[0] / a, b[1] / a, b[2] / a, 1.0];
                over(&mut o, *s, k, l.blend, x0 + i as i32, y);
                for q in 0..3 {
                    b[q] = o[q] * a;
                }
            }
        }
    }
}

impl Compositor {
    fn styles(&self, doc: &Document) -> HashMap<LayerId, Arc<StyleRender>> {
        let rect = doc.rect();
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = HashMap::new();
        for l in doc.all_layers() {
            let Some(st) = l.style.as_ref().filter(|s| s.visible && s.any() && l.has_pixels()) else { continue };
            let same_mask = |a: &Option<LayerMask>| match (a, &l.mask) {
                (None, None) => true,
                (Some(a), Some(b)) => {
                    Arc::ptr_eq(&a.data, &b.data) && a.x == b.x && a.y == b.y && a.enabled == b.enabled && a.outside == b.outside
                }
                _ => false,
            };
            let hit = cache.get(&l.id).filter(|e| {
                Arc::ptr_eq(&e.pixels, &l.pixels) && e.x == l.x && e.y == l.y && e.doc == rect && same_mask(&e.mask) && e.style == *st
            });
            let render = match hit {
                Some(e) => e.render.clone(),
                None => {
                    let render = Arc::new(render_style(l, rect));
                    cache.insert(
                        l.id,
                        CacheEntry {
                            pixels: l.pixels.clone(),
                            x: l.x,
                            y: l.y,
                            mask: l.mask.clone(),
                            style: st.clone(),
                            doc: rect,
                            render: render.clone(),
                        },
                    );
                    render
                }
            };
            out.insert(l.id, render);
        }
        cache.retain(|k, _| out.contains_key(k));
        out
    }

    /// Rendert einen Ausschnitt des Dokuments.
    pub fn render(&self, doc: &Document, region: IRect) -> PixelBuf {
        self.render_layers(doc, &doc.layers, region)
    }

    pub fn render_layers(&self, doc: &Document, layers: &[Layer], region: IRect) -> PixelBuf {
        let styles = self.styles(doc);
        let mut adj = HashMap::new();
        for l in layers {
            l.walk(&mut |l| {
                if let LayerKind::Adjustment(a) = &l.kind {
                    adj.insert(l.id, a.compile());
                }
            });
        }
        let ctx = Ctx { doc: doc.rect(), styles: &styles, adj: &adj };
        let mut out = PixelBuf::new(region.w() as u32, region.h() as u32);
        if region.is_empty() {
            return out;
        }
        let stride = region.w() as usize * 4;
        out.data.par_chunks_mut(stride * BAND as usize).enumerate().for_each(|(i, chunk)| {
            let y0 = region.y0 + i as i32 * BAND;
            let r = IRect::new(region.x0, y0, region.x1, (y0 + BAND).min(region.y1));
            let mut acc = Band::new(r);
            ctx.list(layers, &mut acc);
            for (o, p) in chunk.chunks_exact_mut(4).zip(&acc.px) {
                if p[3] > 0.0 {
                    let k = 255.0 / p[3];
                    o[0] = (p[0] * k + 0.5).clamp(0.0, 255.0) as u8;
                    o[1] = (p[1] * k + 0.5).clamp(0.0, 255.0) as u8;
                    o[2] = (p[2] * k + 0.5).clamp(0.0, 255.0) as u8;
                    o[3] = (p[3] * 255.0 + 0.5).min(255.0) as u8;
                }
            }
        });
        out
    }

    pub fn flatten(&self, doc: &Document) -> PixelBuf {
        self.render(doc, doc.rect())
    }
}
