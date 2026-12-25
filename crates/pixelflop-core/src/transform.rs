//! Skalieren, Drehen, Verzerren und Größenänderungen.

use crate::buffer::{IRect, Mask, PixelBuf};
use crate::document::*;
use rayon::prelude::*;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Resample {
    Nearest,
    Bilinear,
    Bicubic,
    Lanczos,
}

fn kernel(m: Resample, x: f32) -> f32 {
    let x = x.abs();
    match m {
        Resample::Nearest => if x <= 0.5 { 1.0 } else { 0.0 },
        Resample::Bilinear => (1.0 - x).max(0.0),
        Resample::Bicubic => {
            if x < 1.0 {
                1.5 * x * x * x - 2.5 * x * x + 1.0
            } else if x < 2.0 {
                -0.5 * x * x * x + 2.5 * x * x - 4.0 * x + 2.0
            } else {
                0.0
            }
        }
        Resample::Lanczos => {
            if x < 1e-5 {
                1.0
            } else if x < 3.0 {
                let p = std::f32::consts::PI * x;
                3.0 * p.sin() * (p / 3.0).sin() / (p * p)
            } else {
                0.0
            }
        }
    }
}

/// Skaliert mit einem Filterkern; Farben werden nach Deckkraft gewichtet.
pub fn resample(b: &PixelBuf, w: u32, h: u32, m: Resample) -> PixelBuf {
    b.each(&|b| resample_plane(b, w, h, m))
}
fn resample_plane(b: &PixelBuf, w: u32, h: u32, m: Resample) -> PixelBuf {
    if (w, h) == (b.w, b.h) || b.w == 0 || b.h == 0 || w == 0 || h == 0 {
        return if (w, h) == (b.w, b.h) { b.clone() } else { b.plane_like(w, h) };
    }
    if m == Resample::Nearest {
        let mut o = b.plane_like(w, h);
        o.rows(|y, row| {
            let sy = ((y as f32 + 0.5) * b.h as f32 / h as f32) as i32;
            for x in 0..row.len() {
                row.put(x, b.px_clamped(((x as f32 + 0.5) * b.w as f32 / w as f32) as i32, sy));
            }
        });
        return o;
    }
    let support = match m {
        Resample::Bilinear => 1.0,
        Resample::Bicubic => 2.0,
        _ => 3.0,
    };
    let weights = |src: u32, dst: u32| -> Vec<(usize, Vec<f32>)> {
        let s = src as f32 / dst as f32;
        let f = s.max(1.0);
        (0..dst)
            .map(|i| {
                let c = (i as f32 + 0.5) * s - 0.5;
                let a = (c - support * f).ceil() as i32;
                let e = (c + support * f).floor() as i32;
                let lo = a.max(0);
                let mut v = vec![0f32; (e.min(src as i32 - 1) - lo + 1).max(1) as usize];
                let n = v.len() as i32;
                for j in a..=e {
                    v[(j - lo).clamp(0, n - 1) as usize] += kernel(m, (j as f32 - c) / f);
                }
                let t: f32 = v.iter().sum();
                v.iter_mut().for_each(|x| *x /= t);
                (lo as usize, v)
            })
            .collect()
    };
    let (wx, wy) = (weights(b.w, w), weights(b.h, h));
    let mut mid = vec![0f32; w as usize * b.h as usize * 4];
    mid.par_chunks_mut(w as usize * 4).enumerate().for_each(|(y, o)| {
        let s = y * b.w as usize;
        for (o, (lo, v)) in o.chunks_exact_mut(4).zip(&wx) {
            for (k, wt) in v.iter().enumerate() {
                let p = b.at((s + lo + k) * 4);
                let a = p[3] * wt;
                o[0] += p[0] * a;
                o[1] += p[1] * a;
                o[2] += p[2] * a;
                o[3] += a;
            }
        }
    });
    let mut out = b.plane_like(w, h);
    let stride = w as usize * 4;
    let min = if b.deep() { 0.002 } else { 0.25 };
    out.rows(|y, o| {
        let (lo, v) = &wy[y];
        let mut acc = vec![0f32; stride];
        for (k, wt) in v.iter().enumerate() {
            let s = &mid[(lo + k) * stride..(lo + k + 1) * stride];
            acc.iter_mut().zip(s).for_each(|(a, s)| *a += s * wt);
        }
        for (x, a) in acc.chunks_exact(4).enumerate() {
            if a[3] > min {
                o.put(x, [a[0] / a[3], a[1] / a[3], a[2] / a[3], a[3]].map(|v| v.clamp(0.0, 255.0)));
            }
        }
    });
    out
}

pub fn resample_mask(m: &Mask, w: u32, h: u32, r: Resample) -> Mask {
    Mask::from_luma(&resample(&m.to_pixels(), w, h, r))
}

/// 3×3-Abbildung, zeilenweise.
pub type Homography = [f32; 9];

pub fn affine(m: [f32; 6]) -> Homography {
    [m[0], m[2], m[4], m[1], m[3], m[5], 0.0, 0.0, 1.0]
}
pub fn map(h: &Homography, p: [f32; 2]) -> [f32; 2] {
    let w = h[6] * p[0] + h[7] * p[1] + h[8];
    let w = if w.abs() < 1e-9 { 1e-9 } else { w };
    [(h[0] * p[0] + h[1] * p[1] + h[2]) / w, (h[3] * p[0] + h[4] * p[1] + h[5]) / w]
}
pub fn invert(h: &Homography) -> Option<Homography> {
    let m = h.map(|v| v as f64);
    let c = [
        m[4] * m[8] - m[5] * m[7],
        m[2] * m[7] - m[1] * m[8],
        m[1] * m[5] - m[2] * m[4],
        m[5] * m[6] - m[3] * m[8],
        m[0] * m[8] - m[2] * m[6],
        m[2] * m[3] - m[0] * m[5],
        m[3] * m[7] - m[4] * m[6],
        m[1] * m[6] - m[0] * m[7],
        m[0] * m[4] - m[1] * m[3],
    ];
    let d = m[0] * c[0] + m[1] * c[3] + m[2] * c[6];
    (d.abs() > 1e-12).then(|| c.map(|v| (v / d) as f32))
}
pub fn mul(a: &Homography, b: &Homography) -> Homography {
    let mut o = [0f32; 9];
    for r in 0..3 {
        for c in 0..3 {
            o[r * 3 + c] = (0..3).map(|k| a[r * 3 + k] * b[k * 3 + c]).sum();
        }
    }
    o
}
/// Abbildung eines Rechtecks der Größe `w`×`h` auf vier Ecken.
pub fn rect_to_quad(w: f32, h: f32, q: &[[f32; 2]; 4]) -> Homography {
    let (dx1, dx2, sx) = (q[1][0] - q[2][0], q[3][0] - q[2][0], q[0][0] - q[1][0] + q[2][0] - q[3][0]);
    let (dy1, dy2, sy) = (q[1][1] - q[2][1], q[3][1] - q[2][1], q[0][1] - q[1][1] + q[2][1] - q[3][1]);
    let d = dx1 * dy2 - dx2 * dy1;
    let (g, i) = if sx.abs() + sy.abs() < 1e-3 || d.abs() < 1e-9 { (0.0, 0.0) } else { ((sx * dy2 - dx2 * sy) / d, (dx1 * sy - sx * dy1) / d) };
    let u = [
        q[1][0] - q[0][0] + g * q[1][0],
        q[3][0] - q[0][0] + i * q[3][0],
        q[0][0],
        q[1][1] - q[0][1] + g * q[1][1],
        q[3][1] - q[0][1] + i * q[3][1],
        q[0][1],
        g,
        i,
        1.0,
    ];
    [u[0] / w, u[1] / h, u[2], u[3] / w, u[4] / h, u[5], u[6] / w, u[7] / h, 1.0]
}

pub fn rect_quad(r: IRect) -> [[f32; 2]; 4] {
    let (a, b, c, d) = (r.x0 as f32, r.y0 as f32, r.x1 as f32, r.y1 as f32);
    [[a, b], [c, b], [c, d], [a, d]]
}

/// Zeichnet ein Bild auf vier Ecken in Dokumentkoordinaten.
pub fn warp_quad(src: &PixelBuf, quad: &[[f32; 2]; 4]) -> (PixelBuf, i32, i32) {
    let empty = (PixelBuf::default(), quad[0][0] as i32, quad[0][1] as i32);
    if src.w == 0 || src.h == 0 || quad.iter().flatten().any(|v| !v.is_finite()) {
        return empty;
    }
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in quad {
        x0 = x0.min(p[0]);
        y0 = y0.min(p[1]);
        x1 = x1.max(p[0]);
        y1 = y1.max(p[1]);
    }
    let r = IRect::new((x0 + 0.001).floor() as i32, (y0 + 0.001).floor() as i32, (x1 - 0.001).ceil() as i32, (y1 - 0.001).ceil() as i32);
    if r.is_empty() || !size_ok(r.w() as u32, r.h() as u32) {
        return empty;
    }
    // Nur verschoben: Pixel unverändert übernehmen.
    let same = rect_quad(IRect::from_size(r.x0, r.y0, src.w, src.h)).iter().zip(quad).all(|(a, b)| (a[0] - b[0]).abs() < 0.001 && (a[1] - b[1]).abs() < 0.001);
    if same {
        return (src.clone(), r.x0, r.y0);
    }
    // Beim Verkleinern zuerst passend herunterrechnen, sonst entsteht Flimmern.
    let len = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
    let tw = len(quad[0], quad[1]).max(len(quad[3], quad[2])).round().max(1.0) as u32;
    let th = len(quad[0], quad[3]).max(len(quad[1], quad[2])).round().max(1.0) as u32;
    let axis = (quad[0][1] - quad[1][1]).abs() < 0.001 && (quad[0][0] - quad[3][0]).abs() < 0.001 && quad[1][0] > quad[0][0] && quad[3][1] > quad[0][1];
    let whole = |v: f32| (v - v.round()).abs() < 0.01;
    if axis && len(quad[1], quad[2]) > 0.0 && quad.iter().flatten().all(|v| whole(*v)) && (quad[2][0] - quad[1][0]).abs() < 0.001 && (quad[2][1] - quad[3][1]).abs() < 0.001 {
        return (resample(src, tw, th, Resample::Bicubic), r.x0, r.y0);
    }
    let small;
    let src = if tw < src.w || th < src.h {
        small = resample(src, tw.min(src.w), th.min(src.h), Resample::Bicubic);
        &small
    } else {
        src
    };
    let Some(inv) = invert(&rect_to_quad(src.w as f32, src.h as f32, quad)) else { return empty };
    let out = src.each(&|src| {
        let mut out = src.plane_like(r.w() as u32, r.h() as u32);
        out.rows(|y, row| for x in 0..row.len() {
            let s = map(&inv, [x as f32 + r.x0 as f32 + 0.5, y as f32 + r.y0 as f32 + 0.5]);
            if s[0] > -1.0 && s[1] > -1.0 && s[0] < src.w as f32 + 1.0 && s[1] < src.h as f32 + 1.0 {
                row.put(x, src.sample(s[0], s[1], false));
            }
        });
        out
    });
    (out, r.x0, r.y0)
}

pub fn render_smart(s: &SmartObject) -> (PixelBuf, i32, i32) {
    let (mut b, mut x, mut y) = match &s.warp {
        Some(w) if !w.is_flat() => w.render(&s.source, &rect_to_quad(s.source.w as f32, s.source.h as f32, &s.quad)),
        _ => warp_quad(&s.source, &s.quad),
    };
    for f in s.filters.iter().filter(|f| f.enabled) {
        let m = crate::filters::margin(&f.id, &f.params);
        if m > 0 && size_ok(b.w + 2 * m as u32, b.h + 2 * m as u32) {
            b = b.crop(b.rect().expand(m));
            x -= m;
            y -= m;
        }
        b = crate::filters::apply(&f.id, &b, &f.params, f.fg, f.bg);
    }
    (b, x, y)
}

/// Wendet eine Abbildung auf eine Ebene samt Maske und Kindern an.
pub fn transform_layer(l: &mut Layer, h: &Homography) {
    let is_affine = h[6].abs() < 1e-7 && h[7].abs() < 1e-7;
    if let Some(m) = l.mask.as_mut().filter(|m| m.linked) {
        let q = rect_quad(IRect::from_size(m.x, m.y, m.data.w, m.data.h)).map(|p| map(h, p));
        // Deckkraft trägt den Maskenwert, damit Ränder sauber auslaufen.
        let inv = m.outside == 255;
        let src = PixelBuf::of(m.data.w, m.data.h, m.data.data.iter().flat_map(|v| [255, 255, 255, if inv { 255 - *v } else { *v }]).collect());
        let (b, x, y) = warp_quad(&src, &q);
        let mut n = Mask::from_alpha(&b);
        if inv {
            n.invert();
        }
        m.data = Arc::new(n);
        m.x = x;
        m.y = y;
    }
    if let Some(v) = l.vector.as_mut().filter(|v| v.linked) {
        v.map(&|p| map(h, p));
    }
    if let Some(b) = &mut l.board {
        b.rect = bounds_of(&rect_quad(b.rect).map(|p| map(h, p)));
    }
    if !is_affine && matches!(l.kind, LayerKind::Text(_) | LayerKind::Shape(_)) {
        l.rasterize();
    }
    let compose = |m: &mut [f32; 6]| {
        let r = mul(h, &affine(*m));
        *m = [r[0], r[3], r[1], r[4], r[2], r[5]].map(|v| v / r[8]);
    };
    match &mut l.kind {
        LayerKind::Raster => {
            // Nur den sichtbaren Teil rechnen.
            let b = l.pixels.content_bounds();
            if b.is_empty() {
                return;
            }
            let src = l.pixels.crop(b);
            let q = rect_quad(b.translate(l.x, l.y)).map(|p| map(h, p));
            let (buf, x, y) = warp_quad(&src, &q);
            l.pixels = Arc::new(buf);
            l.x = x;
            l.y = y;
        }
        LayerKind::Smart(s) => s.quad = s.quad.map(|p| map(h, p)),
        LayerKind::Text(t) => compose(&mut t.matrix),
        LayerKind::Shape(s) => compose(&mut s.matrix),
        LayerKind::Group { children, .. } => children.iter_mut().for_each(|c| transform_layer(c, h)),
        _ => {}
    }
    l.rerender();
}

/// Kleinstes ganzzahliges Rechteck um alle Punkte.
pub fn bounds_of(q: &[[f32; 2]]) -> IRect {
    let f = |i: usize, g: fn(f32, f32) -> f32| q.iter().map(|p| p[i]).reduce(g).unwrap_or(0.0);
    IRect::new((f(0, f32::min) + 0.01).floor() as i32, (f(1, f32::min) + 0.01).floor() as i32, (f(0, f32::max) - 0.01).ceil() as i32, (f(1, f32::max) - 0.01).ceil() as i32)
}

impl Document {
    /// Notizen, Zählpunkte, Slices und gespeicherte Pfade wandern mit dem Bild.
    pub(crate) fn move_extras(&mut self, h: &Homography) {
        let f = |p: [f32; 2]| map(h, p);
        self.notes.iter_mut().for_each(|n| n.at = f(n.at));
        self.tallies.iter_mut().flat_map(|t| &mut t.points).for_each(|p| *p = f(*p));
        self.samplers.iter_mut().for_each(|p| *p = f(*p));
        self.slices.iter_mut().for_each(|s| s.rect = bounds_of(&rect_quad(s.rect).map(f)));
        self.paths.iter_mut().for_each(|p| crate::shape::map_subs(&mut p.subs, &f));
    }

    /// Perspektivisch freistellen: Das Viereck wird zum ganzen Bild der Größe `w`×`h`.
    pub fn crop_quad(&mut self, quad: &[[f32; 2]; 4], w: u32, h: u32) -> bool {
        let to = rect_to_quad(w as f32, h as f32, quad);
        let Some(inv) = invert(&to) else { return false };
        if !size_ok(w, h) {
            return false;
        }
        let pick = |src: &PixelBuf, x0: i32, y0: i32| {
            src.each(&|s| {
                let mut o = s.plane_like(w, h);
                o.rows(|y, r| {
                    for x in 0..r.len() {
                        let p = map(&to, [x as f32 + 0.5, y as f32 + 0.5]);
                        let (sx, sy) = (p[0] - x0 as f32, p[1] - y0 as f32);
                        if sx > -1.0 && sy > -1.0 && sx < s.w as f32 + 1.0 && sy < s.h as f32 + 1.0 {
                            r.put(x, s.sample(sx, sy, false));
                        }
                    }
                });
                o
            })
        };
        let mask = |m: &Mask, x0: i32, y0: i32, outside: u8| {
            let inv = outside == 255;
            let src = PixelBuf::of(m.w, m.h, m.data.iter().flat_map(|v| [255, 255, 255, if inv { 255 - *v } else { *v }]).collect());
            let mut n = Mask::from_alpha(&pick(&src, x0, y0));
            if inv {
                n.invert();
            }
            n
        };
        for l in &mut self.layers {
            l.walk_mut(&mut |l| {
                if let Some(m) = &mut l.mask {
                    m.data = Arc::new(mask(&m.data, m.x, m.y, m.outside));
                    (m.x, m.y) = (0, 0);
                }
                if let Some(v) = &mut l.vector {
                    v.map(&|p| map(&inv, p));
                }
                if let Some(b) = &mut l.board {
                    b.rect = bounds_of(&rect_quad(b.rect).map(|p| map(&inv, p)));
                }
                if l.has_pixels() {
                    l.rasterize();
                    if l.pixels.w > 0 {
                        l.pixels = Arc::new(pick(&l.pixels, l.x, l.y));
                        (l.x, l.y) = (0, 0);
                        l.trim();
                    }
                }
            });
        }
        self.channels.iter_mut().for_each(|c| c.data = Arc::new(mask(&c.data, 0, 0, 0)));
        self.selection = None;
        self.guides_h.clear();
        self.guides_v.clear();
        self.move_extras(&inv);
        (self.width, self.height) = (w, h);
        true
    }

    fn each_layer(&mut self, f: &mut dyn FnMut(&mut Layer)) {
        self.layers.iter_mut().for_each(f);
    }
    fn shift_guides(&mut self, dx: f32, dy: f32) {
        self.guides_v.iter_mut().for_each(|g| *g += dx);
        self.guides_h.iter_mut().for_each(|g| *g += dy);
    }

    /// Bildgröße: rechnet alle Ebenen neu.
    pub fn resize(&mut self, w: u32, h: u32, m: Resample) {
        let (sx, sy) = (w as f32 / self.width as f32, h as f32 / self.height as f32);
        let hm = affine([sx, 0.0, 0.0, sy, 0.0, 0.0]);
        let scale = (sx * sy).sqrt();
        self.each_layer(&mut |l| {
            l.walk_mut(&mut |l| {
                if let Some(mk) = &mut l.mask {
                    let r = IRect::from_size(mk.x, mk.y, mk.data.w, mk.data.h);
                    let n = scaled(r, sx, sy);
                    mk.data = Arc::new(resample_mask(&mk.data, n.w() as u32, n.h() as u32, m));
                    mk.x = n.x0;
                    mk.y = n.y0;
                }
                if let Some(v) = &mut l.vector {
                    v.map(&|p| [p[0] * sx, p[1] * sy]);
                }
                if let Some(b) = &mut l.board {
                    b.rect = scaled(b.rect, sx, sy);
                }
                if let Some(s) = &mut l.style {
                    for v in [
                        &mut s.drop_shadow.distance,
                        &mut s.drop_shadow.size,
                        &mut s.inner_shadow.distance,
                        &mut s.inner_shadow.size,
                        &mut s.outer_glow.size,
                        &mut s.inner_glow.size,
                        &mut s.bevel.size,
                        &mut s.satin.distance,
                        &mut s.satin.size,
                        &mut s.stroke.size,
                    ] {
                        *v *= scale;
                    }
                }
                if l.is_raster() {
                    if l.pixels.w > 0 {
                        let n = scaled(l.rect(), sx, sy);
                        l.pixels = Arc::new(resample(&l.pixels, n.w() as u32, n.h() as u32, m));
                        l.x = n.x0;
                        l.y = n.y0;
                    }
                } else if !l.is_group() {
                    if let LayerKind::Shape(s) = &mut l.kind {
                        s.stroke_width *= scale;
                    }
                    let keep = (l.mask.take(), l.vector.take());
                    transform_layer(l, &hm);
                    (l.mask, l.vector) = keep;
                }
            });
        });
        let sel = |s: &Arc<Mask>| Arc::new(resample_mask(s, w, h, Resample::Bilinear));
        self.selection = self.selection.as_ref().map(sel);
        self.channels.iter_mut().for_each(|c| c.data = sel(&c.data));
        self.guides_v.iter_mut().for_each(|g| *g *= sx);
        self.guides_h.iter_mut().for_each(|g| *g *= sy);
        self.move_extras(&hm);
        self.width = w;
        self.height = h;
    }

    /// Setzt den sichtbaren Bereich neu; Pixel außerhalb bleiben auf den Ebenen erhalten.
    pub fn set_canvas(&mut self, r: IRect, delete_outside: bool) {
        self.each_layer(&mut |l| l.walk_mut(&mut |l| {
            // Kinder werden einzeln verschoben, damit nichts doppelt wandert.
            if !l.is_group() {
                l.translate(-r.x0, -r.y0);
                if let Some(m) = l.mask.as_mut().filter(|m| !m.linked) {
                    m.x -= r.x0;
                    m.y -= r.y0;
                }
                if let Some(v) = l.vector.as_mut().filter(|v| !v.linked) {
                    v.shift(-r.x0, -r.y0);
                }
                if delete_outside && l.is_raster() {
                    let keep = l.rect().intersect(&IRect::new(0, 0, r.w(), r.h()));
                    if keep != l.rect() {
                        l.pixels = Arc::new(l.pixels.crop(keep.translate(-l.x, -l.y)));
                        l.x = keep.x0;
                        l.y = keep.y0;
                    }
                }
            } else {
                if let Some(m) = &mut l.mask {
                    m.x -= r.x0;
                    m.y -= r.y0;
                }
                if let Some(v) = &mut l.vector {
                    v.shift(-r.x0, -r.y0);
                }
                if let Some(b) = &mut l.board {
                    b.rect = b.rect.translate(-r.x0, -r.y0);
                }
            }
        }));
        let cut = |s: &Arc<Mask>| Arc::new(s.crop(r, 0));
        self.selection = self.selection.as_ref().map(cut).filter(|s| !s.is_blank());
        self.channels.iter_mut().for_each(|c| c.data = cut(&c.data));
        self.shift_guides(-r.x0 as f32, -r.y0 as f32);
        self.move_extras(&affine([1.0, 0.0, 0.0, 1.0, -r.x0 as f32, -r.y0 as f32]));
        self.width = r.w() as u32;
        self.height = r.h() as u32;
    }

    /// Dreht das ganze Dokument in Vierteldrehungen im Uhrzeigersinn.
    pub fn rotate_quarter(&mut self, turns: u32) {
        for _ in 0..turns % 4 {
            let h = self.height as f32;
            let m = affine([0.0, 1.0, -1.0, 0.0, h, 0.0]);
            let hh = self.height as i32;
            self.exact(&m, &|b| b.rot90(), &|r| IRect::new(hh - r.y1, r.x0, hh - r.y0, r.x1));
            std::mem::swap(&mut self.width, &mut self.height);
            let v = std::mem::take(&mut self.guides_v);
            self.guides_v = std::mem::take(&mut self.guides_h).iter().map(|g| h - g).collect();
            self.guides_h = v;
        }
    }
    pub fn flip(&mut self, horizontal: bool) {
        let (w, h) = (self.width as i32, self.height as i32);
        if horizontal {
            self.exact(&affine([-1.0, 0.0, 0.0, 1.0, w as f32, 0.0]), &|b| b.flip_h(), &|r| IRect::new(w - r.x1, r.y0, w - r.x0, r.y1));
            self.guides_v.iter_mut().for_each(|g| *g = w as f32 - *g);
        } else {
            self.exact(&affine([1.0, 0.0, 0.0, -1.0, 0.0, h as f32]), &|b| b.flip_v(), &|r| IRect::new(r.x0, h - r.y1, r.x1, h - r.y0));
            self.guides_h.iter_mut().for_each(|g| *g = h as f32 - *g);
        }
    }
    /// Verlustfreie Drehungen und Spiegelungen: Rasterpixel werden umsortiert, nicht neu berechnet.
    fn exact(&mut self, m: &Homography, px: &dyn Fn(&PixelBuf) -> PixelBuf, rc: &dyn Fn(IRect) -> IRect) {
        let mask = |k: &Mask| Mask::from_luma(&px(&k.to_pixels()));
        self.each_layer(&mut |l| {
            l.walk_mut(&mut |l| {
                if let Some(k) = &mut l.mask {
                    let r = rc(IRect::from_size(k.x, k.y, k.data.w, k.data.h));
                    k.data = Arc::new(mask(&k.data));
                    (k.x, k.y) = (r.x0, r.y0);
                }
                if let Some(v) = &mut l.vector {
                    v.map(&|p| map(m, p));
                }
                if let Some(b) = &mut l.board {
                    b.rect = rc(b.rect);
                }
                if l.is_raster() {
                    let r = rc(l.rect());
                    l.pixels = Arc::new(px(&l.pixels));
                    (l.x, l.y) = (r.x0, r.y0);
                } else if !l.is_group() {
                    let k = (l.mask.take(), l.vector.take());
                    transform_layer(l, m);
                    (l.mask, l.vector) = k;
                }
            });
        });
        self.selection = self.selection.as_ref().map(|s| Arc::new(mask(s)));
        self.channels.iter_mut().for_each(|c| c.data = Arc::new(mask(&c.data)));
        self.move_extras(m);
    }

    /// Dreht um einen beliebigen Winkel und vergrößert die Arbeitsfläche passend.
    pub fn rotate_any(&mut self, deg: f32) {
        let (s, c) = deg.to_radians().sin_cos();
        let (w, h) = (self.width as f32, self.height as f32);
        let (nw, nh) = ((w * c.abs() + h * s.abs()).round(), (w * s.abs() + h * c.abs()).round());
        if !size_ok(nw as u32, nh as u32) {
            return;
        }
        let m = affine([c, s, -s, c, nw / 2.0 - w / 2.0 * c + h / 2.0 * s, nh / 2.0 - w / 2.0 * s - h / 2.0 * c]);
        self.each_layer(&mut |l| transform_layer(l, &m));
        self.selection = None;
        self.channels.clear();
        self.guides_h.clear();
        self.guides_v.clear();
        self.move_extras(&m);
        self.width = nw as u32;
        self.height = nh as u32;
    }
}

fn scaled(r: IRect, sx: f32, sy: f32) -> IRect {
    let x0 = (r.x0 as f32 * sx).round() as i32;
    let y0 = (r.y0 as f32 * sy).round() as i32;
    IRect::new(x0, y0, ((r.x1 as f32 * sx).round() as i32).max(x0 + 1), ((r.y1 as f32 * sy).round() as i32).max(y0 + 1))
}
