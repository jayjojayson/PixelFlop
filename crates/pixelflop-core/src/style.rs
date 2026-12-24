//! Ebenenstile: erzeugt aus der Form einer Ebene Bilder, die unter oder über ihr liegen.

use crate::blend::BlendMode;
use crate::buffer::{IRect, Mask, PixelBuf};
use crate::compose::fill_color;
use crate::document::*;
use crate::selection::distance_to;

pub struct Piece {
    pub buf: PixelBuf,
    pub x: i32,
    pub y: i32,
    pub blend: BlendMode,
    pub opacity: f32,
}

#[derive(Default)]
pub struct StyleRender {
    pub below: Vec<Piece>,
    pub above: Vec<Piece>,
}

fn u8f(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

/// Verschiebt eine Maske um Bruchteile von Pixeln gerundet.
fn offset(m: &Mask, dx: i32, dy: i32) -> Mask {
    m.crop(IRect::from_size(-dx, -dy, m.w, m.h), 0)
}

/// Weitet eine weichgezeichnete Maske auf, Überfüllung in Prozent.
fn spread(m: &mut Mask, pct: f32) {
    let k = 1.0 / (1.0 - (pct / 100.0).clamp(0.0, 0.98));
    if k > 1.0 {
        m.data.iter_mut().for_each(|v| *v = (*v as f32 * k).min(255.0) as u8);
    }
}

fn colorize(m: &Mask, c: [u8; 3]) -> PixelBuf {
    PixelBuf { w: m.w, h: m.h, data: m.data.iter().flat_map(|a| [c[0], c[1], c[2], *a]).collect() }
}

fn combine(a: &Mask, b: &Mask, f: impl Fn(u32, u32) -> u32) -> Mask {
    Mask { w: a.w, h: a.h, data: a.data.iter().zip(&b.data).map(|(x, y)| f(*x as u32, *y as u32).min(255) as u8).collect() }
}

/// Lichtwinkel in Grad, gegen den Uhrzeigersinn; der Schatten fällt entgegengesetzt.
fn shadow_offset(angle: f32, dist: f32) -> (i32, i32) {
    let a = angle.to_radians();
    ((-a.cos() * dist).round() as i32, (a.sin() * dist).round() as i32)
}

pub fn render_style(l: &Layer, doc: IRect) -> StyleRender {
    let mut out = StyleRender::default();
    let Some(st) = l.style.as_ref().filter(|s| s.visible && s.any()) else { return out };
    if !l.has_pixels() || l.pixels.w == 0 {
        return out;
    }
    let m = st.margin();
    let r = l.rect().expand(m).intersect(&doc.expand(m * 2));
    if r.is_empty() {
        return out;
    }
    let mut shape = Mask::new(r.w() as u32, r.h() as u32, 0);
    for y in 0..r.h() {
        for x in 0..r.w() {
            let a = l.pixels.get(x + r.x0 - l.x, y + r.y0 - l.y)[3] as u32;
            if a > 0 {
                let k = match &l.mask {
                    Some(m) if m.enabled => m.at(x + r.x0, y + r.y0) as u32,
                    _ => 255,
                };
                shape.set(x, y, (a * k / 255) as u8);
            }
        }
    }
    let inv = |m: &Mask| {
        let mut m = m.clone();
        m.invert();
        m
    };
    let inside = |m: &Mask| combine(m, &shape, |a, s| a * s / 255);
    let outside = |m: &Mask| combine(m, &shape, |a, s| a * (255 - s) / 255);
    let mut push = |above: bool, buf: PixelBuf, blend: BlendMode, opacity: f32| {
        let p = Piece { buf, x: r.x0, y: r.y0, blend, opacity };
        if above { out.above.push(p) } else { out.below.push(p) }
    };

    let s = &st.drop_shadow;
    if s.on {
        let (dx, dy) = shadow_offset(s.angle, s.distance);
        let mut m = offset(&shape, dx, dy).blur(s.size / 2.0);
        spread(&mut m, s.spread);
        push(false, colorize(&outside(&m), s.color), s.blend, s.opacity);
    }
    let g = &st.outer_glow;
    if g.on {
        let mut m = shape.blur(g.size / 2.0);
        m.data.iter_mut().for_each(|v| *v = (*v as f32 * 1.6).min(255.0) as u8);
        spread(&mut m, g.spread);
        push(false, colorize(&outside(&m), g.color), g.blend, g.opacity);
    }
    let content = l.pixels.content_bounds().translate(l.x, l.y);
    for o in [&st.pattern, &st.gradient, &st.color] {
        if o.on {
            let mut b = PixelBuf::new(shape.w, shape.h);
            for y in 0..r.h() {
                for x in 0..r.w() {
                    let a = shape.get(x, y);
                    if a > 0 {
                        let c = fill_color(&o.fill, x + r.x0, y + r.y0, content);
                        b.set(x, y, [u8f(c[0]), u8f(c[1]), u8f(c[2]), u8f(c[3] * a as f32 / 255.0)]);
                    }
                }
            }
            push(true, b, o.blend, o.opacity);
        }
    }
    let s = &st.satin;
    if s.on {
        let (dx, dy) = shadow_offset(s.angle, s.distance);
        let a = offset(&shape, dx, dy).blur(s.size / 2.0);
        let b = offset(&shape, -dx, -dy).blur(s.size / 2.0);
        let mut m = combine(&a, &b, |a, b| a.abs_diff(b));
        if s.invert {
            m.invert();
        }
        push(true, colorize(&inside(&m), s.color), s.blend, s.opacity);
    }
    let g = &st.inner_glow;
    if g.on {
        let mut m = inv(&shape).blur(g.size / 2.0);
        m.data.iter_mut().for_each(|v| *v = (*v as f32 * 1.6).min(255.0) as u8);
        spread(&mut m, g.spread);
        push(true, colorize(&inside(&m), g.color), g.blend, g.opacity);
    }
    let s = &st.inner_shadow;
    if s.on {
        let (dx, dy) = shadow_offset(s.angle, s.distance);
        let mut m = inv(&offset(&shape, dx, dy)).blur(s.size / 2.0);
        spread(&mut m, s.spread);
        push(true, colorize(&inside(&m), s.color), s.blend, s.opacity);
    }
    let b = &st.bevel;
    if b.on {
        let (hi, lo) = bevel(&shape, b);
        push(true, colorize(&inside(&hi), b.highlight), BlendMode::Screen, b.highlight_opacity);
        push(true, colorize(&inside(&lo), b.shadow), BlendMode::Multiply, b.shadow_opacity);
    }
    let s = &st.stroke;
    if s.on && s.size > 0.0 {
        push(true, colorize(&stroke_mask(&shape, s.size, s.pos), s.color), s.blend, s.opacity);
    }
    out
}

/// Kontur um eine Form.
pub fn stroke_mask(shape: &Mask, size: f32, pos: StrokePos) -> Mask {
    let (w, h) = (shape.w as usize, shape.h as usize);
    let (outer, inner) = match pos {
        StrokePos::Outside => (size, 0.0),
        StrokePos::Inside => (0.0, size),
        StrokePos::Center => (size / 2.0, size / 2.0),
    };
    let to_in = distance_to(w, h, |i| shape.data[i] >= 128);
    let to_out = distance_to(w, h, |i| shape.data[i] < 128);
    let data = (0..w * h)
        .map(|i| {
            let a = shape.data[i] as f32 / 255.0;
            // Abstand ab der Kante: innen negativ, außen positiv.
            let d = if shape.data[i] >= 128 { 0.5 - to_out[i] } else { to_in[i] - 0.5 };
            let full = (outer - d + 0.5).clamp(0.0, 1.0);
            let full = if outer == 0.0 { a } else { full };
            let hole = if inner == 0.0 { a } else { (-inner - d + 0.5).clamp(0.0, 1.0) };
            u8f(full * (1.0 - hole))
        })
        .collect();
    Mask { w: shape.w, h: shape.h, data }
}

fn bevel(shape: &Mask, b: &Bevel) -> (Mask, Mask) {
    let (w, h) = (shape.w as usize, shape.h as usize);
    let d = distance_to(w, h, |i| shape.data[i] < 128);
    let size = b.size.max(1.0);
    let mut height: Vec<f32> = d.iter().map(|v| v.min(size)).collect();
    crate::filters::box_blur_planes(&mut height, w, h, 1, (size * 0.18 + b.soften).max(0.6));
    let (az, al) = (b.angle.to_radians(), b.altitude.to_radians());
    let light = [az.cos() * al.cos(), -az.sin() * al.cos(), al.sin()];
    let k = b.depth / 100.0 * if b.down { -1.0 } else { 1.0 };
    let mut hi = Mask::new(shape.w, shape.h, 0);
    let mut lo = hi.clone();
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if shape.data[i] == 0 {
                continue;
            }
            let gx = height[y * w + (x + 1).min(w - 1)] - height[y * w + x.saturating_sub(1)];
            let gy = height[(y + 1).min(h - 1) * w + x] - height[y.saturating_sub(1) * w + x];
            let n = [-gx * 0.5 * k, -gy * 0.5 * k, 1.0];
            let len = (n[0] * n[0] + n[1] * n[1] + 1.0).sqrt();
            let v = (n[0] * light[0] + n[1] * light[1] + n[2] * light[2]) / len - light[2];
            if v > 0.0 {
                hi.data[i] = u8f(v * 1.6);
            } else {
                lo.data[i] = u8f(-v * 1.6);
            }
        }
    }
    (hi, lo)
}
