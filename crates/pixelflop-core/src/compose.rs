//! Rechnet den Ebenenbaum zu einem Bild zusammen.
//!
//! Gerechnet wird in Streifen, die unabhängig voneinander auf allen Prozessorkernen laufen.

use crate::adjust::{Compiled, gradient_at};
use crate::blend::{BlendMode, blend, blend_black};
use crate::buffer::{IRect, PixelBuf};
use crate::color::{ColorSetup, Proof, lab_to_wide, print_ink, to_screen, to_srgb, wide_to_lab};
use crate::document::*;
use crate::near::{self, Around, Sign};
use crate::shape::VectorMask;
use crate::style::{Piece, StyleRender, render_style};
use rayon::prelude::*;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

const BAND: i32 = 48;

/// Vormultiplizierter Bildpunkt: drei Farben, Deckkraft und Schwarz (nur bei CMYK von Belang).
type Px = [f32; 5];

struct CacheEntry {
    pixels: Arc<PixelBuf>,
    x: i32,
    y: i32,
    mask: Option<LayerMask>,
    vector: Option<VectorMask>,
    style: Box<LayerStyle>,
    doc: IRect,
    /// Kennzahl der Farbeinstellungen, siehe `ColorSetup::key`.
    color: u64,
    render: Arc<StyleRender>,
}

/// Alles, was zum Zusammenrechnen eines Ausschnitts nötig ist.
pub struct Scene<'a> {
    pub doc: &'a Document,
    pub layers: &'a [Layer],
    pub region: IRect,
    pub styles: &'a HashMap<LayerId, Arc<StyleRender>>,
    pub adj: &'a HashMap<LayerId, Compiled>,
    /// Übersetzte Pixel, die statt der eigenen gelten.
    pub inks: &'a HashMap<LayerId, Arc<PixelBuf>>,
}
/// Kann Ausschnitte für den Bildschirm schneller rechnen als der Prozessor.
pub trait Accelerator: Send + Sync {
    /// `None`, wenn es hier nicht geht oder sich nicht lohnt.
    fn render(&self, s: &Scene) -> Option<PixelBuf>;
}

/// Hält gerenderte Ebenenstile vor, bis sich Ebene oder Stil ändern.
#[derive(Default)]
pub struct Compositor {
    pub fast: Option<Arc<dyn Accelerator>>,
    cache: Mutex<HashMap<LayerId, CacheEntry>>,
    /// Für CMYK übersetzte Pixel von Text, Formen und Smartobjekten.
    inks: Mutex<HashMap<LayerId, (Arc<PixelBuf>, u64, Arc<PixelBuf>)>>,
    /// Umgebungskarten der Einstellungsebenen, die eine brauchen.
    maps: Mutex<Option<(Sign, Arc<HashMap<LayerId, Arc<Around>>>)>>,
}

/// Vormultiplizierte Farben eines Streifens.
struct Band {
    r: IRect,
    px: Vec<Px>,
}
impl Band {
    fn new(r: IRect) -> Self {
        Self { r, px: vec![[0.0; 5]; r.w() as usize * r.h() as usize] }
    }
    #[inline]
    fn row(&mut self, y: i32) -> &mut [Px] {
        let w = self.r.w() as usize;
        let o = (y - self.r.y0) as usize * w;
        &mut self.px[o..o + w]
    }
}

struct Ctx<'a> {
    doc: IRect,
    styles: &'a HashMap<LayerId, Arc<StyleRender>>,
    adj: &'a HashMap<LayerId, Compiled>,
    inks: &'a HashMap<LayerId, Arc<PixelBuf>>,
    setup: &'a ColorSetup,
    maps: &'a HashMap<LayerId, Arc<Around>>,
    /// Hält fest, was unter dieser Ebene liegt.
    tap: Option<(LayerId, &'a Mutex<HashMap<i32, Vec<Px>>>)>,
}

#[inline]
fn noise(x: i32, y: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 13;
    (h & 0xffff) as f32 / 65536.0
}

/// Mischmodus; Lab-Werte werden dafür in RGB übersetzt.
#[inline]
fn mix(mode: BlendMode, b: [f32; 3], s: [f32; 3], lab: bool) -> [f32; 3] {
    if lab { wide_to_lab(blend(mode, lab_to_wide(b), lab_to_wide(s))) } else { blend(mode, b, s) }
}

/// Mischt eine vormultiplizierte Quelle auf den vormultiplizierten Hintergrund.
#[inline]
fn over(b: &mut Px, s: Px, k: f32, mode: BlendMode, x: i32, y: i32, lab: bool) {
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
        for i in [0, 1, 2, 4] {
            b[i] = s[i] * k + b[i] * (1.0 - sa);
        }
    } else {
        let cb = [b[0] / ba, b[1] / ba, b[2] / ba];
        let cs = [s[0] / s[3], s[1] / s[3], s[2] / s[3]];
        let m = mix(mode, cb, cs, lab);
        for i in 0..3 {
            b[i] = cs[i] * sa * (1.0 - ba) + b[i] * (1.0 - sa) + sa * ba * m[i];
        }
        let sk = s[4] / s[3];
        b[4] = sk * sa * (1.0 - ba) + b[4] * (1.0 - sa) + sa * ba * blend_black(mode, b[4] / ba, sk);
    }
    b[3] = sa + ba * (1.0 - sa);
}

#[inline]
fn premul(p: [f32; 4], black: f32) -> Px {
    let a = p[3] / 255.0;
    let k = a / 255.0;
    [p[0] * k, p[1] * k, p[2] * k, a, black * k]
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
        FillSpec::Tile { image, scale } => image.at(x, y, (scale / 100.0).max(0.01)),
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
            LayerKind::Group { children, .. } if l.blend == BlendMode::PassThrough && clipped.is_empty() && l.board.is_none() => {
                let veil = l.veil();
                if l.opacity >= 1.0 && veil.is_none() {
                    return self.list(children, acc);
                }
                let mut t = Band { r: acc.r, px: acc.px.clone() };
                self.list(children, &mut t);
                for y in acc.r.y0..acc.r.y1 {
                    let x0 = acc.r.x0;
                    for (k, (a, b)) in acc.row(y).iter_mut().zip(t.row(y).iter()).enumerate() {
                        let m = veil.at(x0 + k as i32, y) * l.opacity;
                        for c in 0..5 {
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
                            over(b, *s, k, l.blend, x0 + i as i32, y, self.setup.is_lab());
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
                if let Some(b) = &l.board {
                    let r = b.rect.intersect(&t.r);
                    if r.is_empty() {
                        return;
                    }
                    if let Some(c) = b.color {
                        let c = self.setup.tint(c);
                        let p = premul(c.px, c.k);
                        for y in r.y0..r.y1 {
                            let x0 = t.r.x0;
                            t.row(y)[(r.x0 - x0) as usize..(r.x1 - x0) as usize].fill(p);
                        }
                    }
                }
                self.list(children, t);
                if let Some(b) = &l.board {
                    for y in t.r.y0..t.r.y1 {
                        let x0 = t.r.x0;
                        for (i, p) in t.row(y).iter_mut().enumerate() {
                            if !b.rect.contains(x0 + i as i32, y) {
                                *p = [0.0; 5];
                            }
                        }
                    }
                }
                let veil = l.veil();
                if !veil.is_none() {
                    for y in t.r.y0..t.r.y1 {
                        let x0 = t.r.x0;
                        for (i, p) in t.row(y).iter_mut().enumerate() {
                            let k = veil.at(x0 + i as i32, y);
                            *p = p.map(|v| v * k);
                        }
                    }
                }
            }
            LayerKind::Fill(f) => {
                let (f, black) = self.setup.split_fill(f);
                let veil = l.veil();
                for y in t.r.y0..t.r.y1 {
                    let x0 = t.r.x0;
                    for (i, p) in t.row(y).iter_mut().enumerate() {
                        let x = x0 + i as i32;
                        let k = veil.at(x, y);
                        if k > 0.0 {
                            let c = fill_color(&f, x, y, self.doc);
                            let a = c[3] * k;
                            let b = black.as_ref().map_or(1.0, |b| fill_color(b, x, y, self.doc)[0]);
                            *p = [c[0] * a, c[1] * a, c[2] * a, a, b * a];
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
        let src = self.inks.get(&l.id).unwrap_or(&l.pixels);
        let veil = Some(l.veil()).filter(|v| !v.is_none());
        if r.is_empty() {
            return;
        }
        for y in r.y0..r.y1 {
            let bx = acc.r.x0;
            let s = src.idx((r.x0 - l.x) as u32, (y - l.y) as u32);
            let row = &mut acc.row(y)[(r.x0 - bx) as usize..(r.x1 - bx) as usize];
            for (i, b) in row.iter_mut().enumerate() {
                let at = s + i * 4;
                // Fast durchsichtige 16-Bit-Werte stecken nur im unteren Byte.
                if src.data[at + 3] == 0 && src.lo.as_ref().is_none_or(|l| l[at + 3] == 0) {
                    continue;
                }
                let x = r.x0 + i as i32;
                let k = veil.map_or(k, |v| k * v.at(x, y));
                over(b, premul(src.at(at), src.k.as_ref().map_or(255.0, |k| k.at(at)[0])), k, mode, x, y, self.setup.is_lab());
            }
        }
    }

    fn piece(&self, p: &Piece, k: f32, acc: &mut Band) {
        let r = IRect::from_size(p.x, p.y, p.buf.w, p.buf.h).intersect(&acc.r);
        for y in r.y0..r.y1 {
            let bx = acc.r.x0;
            let row = acc.row(y);
            for x in r.x0..r.x1 {
                let s = p.buf.px(x - p.x, y - p.y);
                if s[3] > 0.0 {
                    over(&mut row[(x - bx) as usize], premul(s, p.buf.black(x - p.x, y - p.y)), k * p.opacity, p.blend, x, y, self.setup.is_lab());
                }
            }
        }
    }

    fn adjust(&self, l: &Layer, acc: &mut Band) {
        if let Some((_, out)) = self.tap.filter(|t| t.0 == l.id) {
            out.lock().unwrap_or_else(|e| e.into_inner()).insert(acc.r.y0, acc.px.clone());
        }
        let Some(c) = self.adj.get(&l.id) else { return };
        let near = if let Compiled::Local(c) = c { Some((c, self.maps.get(&l.id).map(|m| &**m))) } else { None };
        let veil = l.veil();
        let k0 = l.opacity * l.fill;
        for y in acc.r.y0..acc.r.y1 {
            let x0 = acc.r.x0;
            for (i, b) in acc.row(y).iter_mut().enumerate() {
                let a = b[3];
                if a <= 0.0 {
                    continue;
                }
                let k = k0 * veil.at(x0 + i as i32, y);
                if k <= 0.0 {
                    continue;
                }
                let cb = [b[0] / a, b[1] / a, b[2] / a];
                let normal = matches!(l.blend, BlendMode::Normal | BlendMode::PassThrough);
                let mut n = if let Some((c, map)) = near {
                    c.at(cb, b[4] / a, x0 + i as i32, y, map)
                } else if self.setup.is_cmyk() {
                    let kb = b[4] / a;
                    let (n, mut kn) = c.apply_ink(cb, kb);
                    if !normal {
                        kn = blend_black(l.blend, kb, kn);
                    }
                    b[4] = (kb + (kn - kb) * k) * a;
                    n
                } else {
                    c.apply(cb)
                };
                if !normal {
                    n = mix(l.blend, cb, n, self.setup.is_lab());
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
                let mut o = [b[0] / a, b[1] / a, b[2] / a, 1.0, b[4] / a];
                over(&mut o, *s, k, l.blend, x0 + i as i32, y, self.setup.is_lab());
                for q in [0, 1, 2, 4] {
                    b[q] = o[q] * a;
                }
            }
        }
    }
}

/// Druckt die Volltonfarben über das fertige Bild (sRGB).
fn spots(o: &mut PixelBuf, doc: &Document, region: IRect) {
    let inks: Vec<_> = doc.channels.iter().filter_map(|c| Some((&c.data, c.spot.as_ref()?))).collect();
    if inks.is_empty() {
        return;
    }
    o.rows(|y, r| {
        for x in 0..r.len() {
            let mut p = r.px(x);
            for (m, s) in &inks {
                let a = m.get(region.x0 + x as i32, region.y0 + y as i32) as f32 / 255.0;
                if a > 0.0 {
                    // Auf durchsichtigem Grund liegt die Farbe wie auf weißem Papier.
                    let k = p[3] / 255.0;
                    let c = print_ink([0, 1, 2].map(|i| 255.0 + (p[i] - 255.0) * k), s.color.map(f32::from), a, s.solidity);
                    p = [c[0], c[1], c[2], p[3].max(a * 255.0)];
                }
            }
            r.put(x, p);
        }
    });
}

impl Compositor {
    /// Mit Beschleuniger für die Anzeige.
    pub fn with(fast: Option<Arc<dyn Accelerator>>) -> Self {
        Self { fast, ..Default::default() }
    }
    // Beide Speicher sind nur zum Nachsehen und Eintragen gesperrt, nie beim Rechnen: Das Rechnen verteilt sich
    // auf alle Kerne, und wer dabei auf eine andere Seite desselben Dokuments trifft, wartete sonst auf sich selbst.
    fn styles(&self, doc: &Document) -> HashMap<LayerId, Arc<StyleRender>> {
        let (rect, color) = (doc.rect(), doc.color.key());
        let open = || self.cache.lock().unwrap_or_else(|e| e.into_inner());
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
            let same = |e: &&CacheEntry| {
                Arc::ptr_eq(&e.pixels, &l.pixels) && e.x == l.x && e.y == l.y && e.doc == rect && e.color == color && same_mask(&e.mask) && e.vector == l.vector && e.style == *st
            };
            let hit = open().get(&l.id).filter(same).map(|e| e.render.clone());
            let render = match hit {
                Some(r) => r,
                None => {
                    let mut render = render_style(l, rect);
                    if doc.color.translates() {
                        render.below.iter_mut().chain(&mut render.above).for_each(|p| p.buf = doc.color.import(&p.buf));
                    }
                    let render = Arc::new(render);
                    open().insert(
                        l.id,
                        CacheEntry {
                            pixels: l.pixels.clone(),
                            x: l.x,
                            y: l.y,
                            mask: l.mask.clone(),
                            vector: l.vector.clone(),
                            style: st.clone(),
                            doc: rect,
                            color,
                            render: render.clone(),
                        },
                    );
                    render
                }
            };
            out.insert(l.id, render);
        }
        open().retain(|k, _| out.contains_key(k));
        out
    }

    /// Pixel ohne Schwarzkanal für CMYK übersetzen und bis zur nächsten Änderung vorhalten.
    fn inks_for(&self, doc: &Document, layers: &[Layer]) -> HashMap<LayerId, Arc<PixelBuf>> {
        let mut out = HashMap::new();
        let open = || self.inks.lock().unwrap_or_else(|e| e.into_inner());
        if doc.color.translates() {
            let key = doc.color.key();
            let mut all = vec![];
            layers.iter().for_each(|l| l.walk(&mut |l| all.push(l)));
            for l in all.into_iter().filter(|l| l.has_pixels() && !(l.is_raster() && doc.color.is_gray()) && l.pixels.w > 0 && l.pixels.k.is_none() && !l.pixels.lab) {
                let hit = open().get(&l.id).filter(|c| Arc::ptr_eq(&c.0, &l.pixels) && c.1 == key).map(|c| c.2.clone());
                let p = hit.unwrap_or_else(|| {
                    let p = Arc::new(doc.color.import(&l.pixels));
                    open().insert(l.id, (l.pixels.clone(), key, p.clone()));
                    p
                });
                out.insert(l.id, p);
            }
        }
        open().retain(|k, _| out.contains_key(k));
        out
    }

    /// Karten für alle Einstellungsebenen, die auf ihre Umgebung schauen, von unten nach oben.
    fn maps_for(&self, doc: &Document, layers: &[Layer], styles: &HashMap<LayerId, Arc<StyleRender>>, adj: &HashMap<LayerId, Compiled>, inks: &HashMap<LayerId, Arc<PixelBuf>>) -> Arc<HashMap<LayerId, Arc<Around>>> {
        let list = near::needing(layers);
        if list.is_empty() {
            return Default::default();
        }
        let open = || self.maps.lock().unwrap_or_else(|e| e.into_inner());
        let sign = Sign::new(layers, doc.rect(), doc.color.key());
        if let Some(m) = open().as_ref().filter(|m| m.0.same(&sign)) {
            return m.1.clone();
        }
        let mut maps = HashMap::new();
        for l in list {
            let LayerKind::Adjustment(a) = &l.kind else { continue };
            let row = |y: i32| {
                let out = Mutex::default();
                let ctx = Ctx { doc: doc.rect(), styles, adj, inks, setup: &doc.color, maps: &maps, tap: Some((l.id, &out)) };
                let r = IRect::new(0, y, doc.width as i32, y + 1);
                ctx.list(layers, &mut Band::new(r));
                out.into_inner().unwrap_or_else(|e| e.into_inner()).remove(&y).unwrap_or_else(|| Band::new(r).px)
            };
            let map = Around::new(a, doc.rect(), &doc.color, &row);
            if let Some(m) = map {
                maps.insert(l.id, Arc::new(m));
            }
        }
        let maps = Arc::new(maps);
        *open() = Some((sign, maps.clone()));
        maps
    }

    /// Ausschnitt für den Bildschirm: 8 Bit sRGB, auf Wunsch mit simuliertem Druck.
    pub fn view(&self, doc: &Document, region: IRect, proof: &Proof) -> PixelBuf {
        let mut o = to_screen(self.preview(doc, region), &doc.color, proof);
        spots(&mut o, doc, region);
        o
    }

    /// Ganzes Bild zum Weitergeben, so wie es aussieht. Dokumente, deren Farben kein übliches Bildformat
    /// beschreiben kann (Duplex, Mehrkanal, Volltonfarben), kommen als sRGB heraus.
    pub fn output(&self, doc: &Document) -> (PixelBuf, ColorSetup) {
        let mut p = self.flatten(doc);
        if let Some(t) = &doc.color.table {
            t.snap(&mut p);
        }
        let special = matches!(doc.color.mode, crate::color::Mode::Duotone | crate::color::Mode::Multichannel) || doc.channels.iter().any(|c| c.spot.is_some());
        if !special {
            return (p, doc.color.clone());
        }
        let mut o = to_srgb(p, &doc.color);
        spots(&mut o, doc, doc.rect());
        (o, ColorSetup { hdr: doc.color.hdr, ..Default::default() })
    }

    /// Rendert einen Ausschnitt des Dokuments in dessen eigenen Farbwerten.
    pub fn render(&self, doc: &Document, region: IRect) -> PixelBuf {
        self.render_layers(doc, &doc.layers, region)
    }

    pub fn render_layers(&self, doc: &Document, layers: &[Layer], region: IRect) -> PixelBuf {
        self.compute(doc, layers, region, None)
    }
    /// Wie `render`, aber für die Anzeige: Die Grafikkarte darf helfen und um eine Tonstufe abweichen.
    pub fn preview(&self, doc: &Document, region: IRect) -> PixelBuf {
        self.compute(doc, &doc.layers, region, self.fast.as_deref())
    }

    fn compute(&self, doc: &Document, layers: &[Layer], region: IRect, fast: Option<&dyn Accelerator>) -> PixelBuf {
        let styles = self.styles(doc);
        let mut adj = HashMap::new();
        for l in layers {
            l.walk(&mut |l| {
                if let LayerKind::Adjustment(a) = &l.kind {
                    adj.insert(l.id, a.compile_for(&doc.color));
                }
            });
        }
        let inks = self.inks_for(doc, layers);
        if let Some(o) = fast.and_then(|f| f.render(&Scene { doc, layers, region, styles: &styles, adj: &adj, inks: &inks })) {
            return o;
        }
        let maps = self.maps_for(doc, layers, &styles, &adj, &inks);
        let ctx = Ctx { doc: doc.rect(), styles: &styles, adj: &adj, inks: &inks, setup: &doc.color, maps: &maps, tap: None };
        let mut out = doc.blank(region.w() as u32, region.h() as u32);
        if region.is_empty() {
            return out;
        }
        out.planes().par_chunks_mut(BAND as usize).enumerate().for_each(|(i, rows)| {
            let y0 = region.y0 + i as i32 * BAND;
            let r = IRect::new(region.x0, y0, region.x1, y0 + rows.len() as i32);
            let mut acc = Band::new(r);
            ctx.list(layers, &mut acc);
            for (y, (row, black)) in rows.iter_mut().enumerate() {
                for (x, p) in acc.row(y0 + y as i32).iter().enumerate() {
                    if p[3] > 0.0 {
                        let k = 255.0 / p[3];
                        let a = (p[3] * 255.0).min(255.0);
                        row.put(x, [p[0] * k, p[1] * k, p[2] * k, a]);
                        if let Some(b) = black {
                            b.put(x, [p[4] * k, p[4] * k, p[4] * k, a]);
                        }
                    }
                }
            }
        });
        out
    }

    pub fn flatten(&self, doc: &Document) -> PixelBuf {
        self.render(doc, doc.rect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::Mode;
    /// Mehrere Seiten zugleich mit einem gemeinsamen Speicher zu zeichnen darf nicht stehen bleiben.
    #[test]
    fn many_pages_at_once_never_block() {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut d = Document::new(300, 300, 72.0, None, "");
            d.color.mode = Mode::Cmyk;
            let pages: Vec<Layer> = (0..24u8).map(|i| Layer::raster("", PixelBuf::filled(300, 300, [i * 10, 90, 200, 255]), 0, 0)).collect();
            for _ in 0..40 {
                let c = Compositor::default();
                let all: Vec<PixelBuf> = pages.par_iter().map(|l| c.render_layers(&d, std::slice::from_ref(l), d.rect())).collect();
                assert!(all.iter().zip(&pages).all(|(a, l)| *a == Compositor::default().render_layers(&d, std::slice::from_ref(l), d.rect())));
            }
            let _ = tx.send(());
        });
        rx.recv_timeout(std::time::Duration::from_secs(120)).expect("die Seiten warten aufeinander");
    }
}
