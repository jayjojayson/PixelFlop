//! Einstellungsebenen, die ihre Umgebung brauchen: Klarheit, Dunst, Tiefen und Lichter, dazu Körnung.
//!
//! Die Umgebung steckt in einer kleinen, weichgezeichneten Karte des ganzen Bilds unter der Ebene. Damit rechnet jeder
//! Ausschnitt für sich und passt trotzdem nahtlos zu seinen Nachbarn.

use crate::adjust::Adjustment;
use crate::blend::lum;
use crate::buffer::{IRect, Mask, PixelBuf};
use crate::color::{ColorSetup, lab_to_wide, wide_to_lab};
use crate::document::{Document, Layer, LayerKind};
use crate::filters::box_blur_planes;
use rayon::prelude::*;
use std::sync::{Arc, Weak};

/// Längere Seite der Karte.
const SIDE: i32 = 3000;

/// Weiche Helligkeit und weicher dunkelster Kanal je Zelle.
pub struct Around {
    r: IRect,
    step: i32,
    w: usize,
    h: usize,
    v: Vec<[f32; 2]>,
    /// Helligkeit des Dunstes.
    air: f32,
}
/// Farbe an einer Stelle: drei Farben, Deckkraft und Schwarz, vormultipliziert.
pub type Px = [f32; 5];

/// Vorbereitete Korrektur.
#[derive(Clone)]
pub struct Local {
    a: Adjustment,
    lab: bool,
    cmyk: bool,
    grey: bool,
    top: f32,
}

/// So weit wirkt die Umgebung, in Pixeln. `None` für Korrekturen, die nur auf den eigenen Bildpunkt schauen.
fn radius(a: &Adjustment, w: i32, h: i32) -> Option<f32> {
    let side = w.max(h) as f32;
    match a {
        Adjustment::Clarity { .. } => Some((side * 0.02).clamp(4.0, 80.0)),
        Adjustment::Dehaze { .. } => Some((side * 0.015).max(2.0)),
        Adjustment::ShadowsHighlights { radius, .. } => Some(radius.clamp(1.0, 500.0)),
        _ => None,
    }
}
/// Braucht die Korrektur ihre Stelle im Bild?
pub fn is_local(a: &Adjustment) -> bool {
    matches!(a, Adjustment::Clarity { .. } | Adjustment::Dehaze { .. } | Adjustment::ShadowsHighlights { .. } | Adjustment::Grain { .. })
}
fn idle(a: &Adjustment) -> bool {
    match a {
        Adjustment::Clarity { amount } | Adjustment::Dehaze { amount } | Adjustment::Grain { amount, .. } => *amount == 0.0,
        Adjustment::ShadowsHighlights { shadows, highlights, .. } => *shadows == 0.0 && *highlights == 0.0,
        _ => false,
    }
}
/// Ebenen, für die eine Karte nötig ist, in der Reihenfolge ihrer Berechnung.
pub fn needing(layers: &[Layer]) -> Vec<&Layer> {
    let mut v = vec![];
    for l in layers.iter().filter(|l| l.visible && l.opacity > 0.0) {
        match &l.kind {
            LayerKind::Adjustment(a) if !idle(a) && radius(a, 1, 1).is_some() => v.push(l),
            LayerKind::Group { children, .. } => v.extend(needing(children)),
            _ => {}
        }
    }
    v
}
/// Wie weit eine Änderung über ihre eigene Stelle hinaus sichtbar wird.
pub fn reach(d: &Document) -> i32 {
    needing(&d.layers).iter().filter_map(|l| if let LayerKind::Adjustment(a) = &l.kind { radius(a, d.width as i32, d.height as i32) } else { None }).map(|r| (r * 3.0).ceil() as i32 + 8).sum()
}

fn rgb(c: [f32; 3], k: f32, lab: bool) -> [f32; 3] {
    if lab { lab_to_wide(c) } else { c.map(|v| v * k) }
}

impl Around {
    /// `row` liefert eine ganze Zeile von `r`.
    pub fn new(a: &Adjustment, r: IRect, setup: &ColorSetup, row: &(dyn Fn(i32) -> Vec<Px> + Sync)) -> Option<Around> {
        let sigma = radius(a, r.w(), r.h())?;
        if r.is_empty() {
            return None;
        }
        let step = ((sigma / 3.0) as i32).min(8).max((r.w().max(r.h()) + SIDE - 1) / SIDE).max(1);
        let (w, h) = (((r.w() + step - 1) / step) as usize, ((r.h() + step - 1) / step) as usize);
        let (lab, cmyk) = (setup.is_lab(), setup.is_cmyk());
        let mut v = vec![0f32; w * h * 3];
        v.par_chunks_mut(w * 3).enumerate().for_each(|(j, o)| {
            let px = row((r.y0 + j as i32 * step + step / 2).min(r.y1 - 1));
            for (cell, o) in px.chunks(step as usize).zip(o.chunks_exact_mut(3)) {
                for p in cell.iter().filter(|p| p[3] > 0.0) {
                    let c = rgb([p[0] / p[3], p[1] / p[3], p[2] / p[3]], if cmyk { p[4] / p[3] } else { 1.0 }, lab);
                    o[0] += lum(c) * p[3];
                    o[1] += c[0].min(c[1]).min(c[2]) * p[3];
                    o[2] += p[3];
                }
                o.iter_mut().for_each(|v| *v /= cell.len() as f32);
            }
        });
        box_blur_planes(&mut v, w, h, 3, sigma / step as f32);
        let v: Vec<[f32; 2]> = v.chunks_exact(3).map(|c| if c[2] > 1e-5 { [c[0] / c[2], c[1] / c[2]] } else { [0.5, 0.0] }).collect();
        let mut air = 1.0;
        if matches!(a, Adjustment::Dehaze { .. }) {
            let mut hist = [0usize; 256];
            v.iter().for_each(|c| hist[(c[1] * 255.0).clamp(0.0, 255.0) as usize] += 1);
            let mut n = 0;
            let top = (0..256).rev().find(|i| {
                n += hist[*i];
                n * 200 > v.len()
            });
            air = (top.unwrap_or(255) as f32).max(120.0) / 255.0;
        }
        Some(Around { r, step, w, h, v, air })
    }
    #[inline]
    fn at(&self, x: i32, y: i32) -> [f32; 2] {
        let s = self.step as f32;
        let (fx, fy) = (((x - self.r.x0) as f32 + 0.5) / s - 0.5, ((y - self.r.y0) as f32 + 0.5) / s - 0.5);
        let (fx, fy) = (fx.clamp(0.0, (self.w - 1) as f32), fy.clamp(0.0, (self.h - 1) as f32));
        let (i, j) = (fx as usize, fy as usize);
        let (u, v) = (fx - i as f32, fy - j as f32);
        let (i1, j1) = ((i + 1).min(self.w - 1), (j + 1).min(self.h - 1));
        let g = |i: usize, j: usize| self.v[j * self.w + i];
        let (a, b, c, d) = (g(i, j), g(i1, j), g(i, j1), g(i1, j1));
        [0, 1].map(|k| (a[k] * (1.0 - u) + b[k] * u) * (1.0 - v) + (c[k] * (1.0 - u) + d[k] * u) * v)
    }
}

#[inline]
fn hash(x: i32, y: i32, s: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77) ^ s.wrapping_mul(0x27D4_EB2F);
    h ^= h >> 15;
    h = h.wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 13;
    h = h.wrapping_mul(0x1656_67B1);
    h ^= h >> 16;
    (h & 0xffff) as f32 / 65535.0
}
/// Rauschen um 0 mit Körnern von `size` Pixeln.
fn speck(x: i32, y: i32, size: f32, s: u32) -> f32 {
    // Zwei Würfe ergeben eine Glocke statt gleich vieler heller und dunkler Punkte.
    let n = |x, y| hash(x, y, s) + hash(x, y, s + 101) - 1.0;
    if size <= 1.0 {
        return n(x, y);
    }
    let (fx, fy) = (x as f32 / size, y as f32 / size);
    let (i, j) = (fx.floor(), fy.floor());
    let ease = |t: f32| t * t * (3.0 - 2.0 * t);
    let (u, v, i, j) = (ease(fx - i), ease(fy - j), i as i32, j as i32);
    let r = (n(i, j) * (1.0 - u) + n(i + 1, j) * u) * (1.0 - v) + (n(i, j + 1) * (1.0 - u) + n(i + 1, j + 1) * u) * v;
    r * 1.4
}

impl Local {
    pub fn new(a: &Adjustment, setup: &ColorSetup) -> Local {
        Local { a: a.clone(), lab: setup.is_lab(), cmyk: setup.is_cmyk(), grey: setup.is_gray(), top: if setup.hdr { f32::MAX } else { 1.0 } }
    }
    /// Farbe an der Stelle `x`, `y`; `k` ist der Schwarzanteil bei CMYK (1 heißt keiner).
    #[inline]
    pub fn at(&self, c: [f32; 3], k: f32, x: i32, y: i32, map: Option<&Around>) -> [f32; 3] {
        if idle(&self.a) {
            return c;
        }
        let k = if self.cmyk { k } else { 1.0 };
        let p = if self.lab { lab_to_wide(c) } else { c };
        let l = lum(p) * k;
        let o = match (&self.a, map) {
            (Adjustment::Clarity { amount }, Some(m)) => {
                let mid = 1.0 - ((l - 0.5) * 2.0).powi(2);
                let d = (l - m.at(x, y)[0]) * amount / 100.0 * mid.max(0.0);
                p.map(|v| v + d)
            }
            (Adjustment::Dehaze { amount }, _) if *amount < 0.0 => p.map(|v| v + (0.88 - v) * -amount / 100.0 * 0.6),
            (Adjustment::Dehaze { amount }, Some(m)) => {
                let t = (1.0 - amount / 100.0 * 0.85 * m.at(x, y)[1] / m.air).max(0.2);
                p.map(|v| (v - m.air) / t + m.air)
            }
            (Adjustment::ShadowsHighlights { shadows, highlights, .. }, Some(m)) => {
                let around = m.at(x, y)[0].clamp(0.0, 1.0);
                let s = 1.0 / (1.0 + shadows / 100.0 * (1.0 - around * 2.0).max(0.0) * 1.5);
                let h = 1.0 / (1.0 + highlights / 100.0 * (around * 2.0 - 1.0).max(0.0) * 1.5);
                p.map(|v| if v >= 1.0 { v } else { 1.0 - (1.0 - v.max(0.0).powf(s)).powf(h) })
            }
            (Adjustment::Grain { amount, size, roughness, color }, _) => {
                let (size, r) = (size.clamp(1.0, 50.0), (roughness / 100.0).clamp(0.0, 1.0));
                // In Schwarz und Weiß ist Filmkorn kaum zu sehen.
                let k = amount / 100.0 * 0.45 * (0.3 + 0.7 * (4.0 * l * (1.0 - l)).clamp(0.0, 1.0));
                let n = |s: u32| (speck(x, y, size, s) * (1.0 - r * 0.5) + speck(x, y, size * 3.0, s + 7) * r * 0.5) * k;
                if *color && !self.grey { [p[0] + n(11), p[1] + n(12), p[2] + n(13)] } else { p.map(|v| v + n(11)) }
            }
            _ => return c,
        };
        let o = o.map(|v| v.clamp(0.0, self.top));
        if self.lab { wide_to_lab(o) } else { o }
    }
    /// Rechnet ganze Pixel mit ihrer eigenen Umgebung.
    pub fn pixels(&self, p: &PixelBuf) -> PixelBuf {
        let row = |y: i32| -> Vec<Px> {
            (0..p.w as i32)
                .map(|x| {
                    let c = p.px(x, y);
                    let a = c[3] / 255.0;
                    [c[0] / 255.0 * a, c[1] / 255.0 * a, c[2] / 255.0 * a, a, if self.cmyk { p.black(x, y) / 255.0 * a } else { a }]
                })
                .collect()
        };
        let mut setup = ColorSetup::default();
        setup.mode = if self.lab { crate::color::Mode::Lab } else if self.cmyk { crate::color::Mode::Cmyk } else { setup.mode };
        let map = Around::new(&self.a, p.rect(), &setup, &row);
        let mut o = p.clone();
        o.rows(|y, r| {
            for x in 0..r.len() {
                let q = r.px(x);
                if q[3] > 0.0 {
                    let (x0, y0) = (x as i32, y as i32);
                    let k = if self.cmyk { p.black(x0, y0) / 255.0 } else { 1.0 };
                    let n = self.at([q[0] / 255.0, q[1] / 255.0, q[2] / 255.0], k, x0, y0, map.as_ref());
                    r.put(x, [n[0] * 255.0, n[1] * 255.0, n[2] * 255.0, q[3]]);
                }
            }
        });
        o
    }
}

/// Woran sich erkennen lässt, ob unter den Ebenen noch alles gleich ist. Die Pixel hält der Merker nicht fest,
/// sonst müsste jeder Pinselstrich sie erst kopieren.
pub struct Sign {
    layers: Vec<Layer>,
    pixels: Vec<Weak<PixelBuf>>,
    masks: Vec<Weak<Mask>>,
    r: IRect,
    color: u64,
}
impl Sign {
    pub fn new(layers: &[Layer], r: IRect, color: u64) -> Sign {
        let mut s = Sign { layers: layers.to_vec(), pixels: vec![], masks: vec![], r, color };
        let (none, blank) = (Arc::new(PixelBuf::new(0, 0)), Arc::new(Mask::new(0, 0, 0)));
        fn strip(v: &mut [Layer], s: (&mut Vec<Weak<PixelBuf>>, &mut Vec<Weak<Mask>>), none: &Arc<PixelBuf>, blank: &Arc<Mask>) {
            let (pixels, masks) = s;
            for l in v {
                pixels.push(Arc::downgrade(&l.pixels));
                l.pixels = none.clone();
                for m in l.mask.iter_mut().chain(l.vector.iter_mut().filter_map(|v| v.cover.as_mut())) {
                    masks.push(Arc::downgrade(&m.data));
                    m.data = blank.clone();
                }
                if let LayerKind::Group { children, .. } = &mut l.kind {
                    strip(children, (&mut *pixels, &mut *masks), none, blank);
                }
            }
        }
        strip(&mut s.layers, (&mut s.pixels, &mut s.masks), &none, &blank);
        s
    }
    pub fn same(&self, o: &Sign) -> bool {
        self.r == o.r
            && self.color == o.color
            && self.pixels.len() == o.pixels.len()
            && self.masks.len() == o.masks.len()
            && self.pixels.iter().zip(&o.pixels).all(|(a, b)| a.ptr_eq(b))
            && self.masks.iter().zip(&o.masks).all(|(a, b)| a.ptr_eq(b))
            && self.layers == o.layers
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compose::Compositor;

    fn hills(w: u32, h: u32) -> PixelBuf {
        let mut p = PixelBuf::new(w, h);
        p.rows(|y, r| {
            for x in 0..r.len() {
                let v = 128.0 + 90.0 * (x as f32 / 37.0).sin() + 25.0 * ((x + y) as f32 / 3.0).sin();
                r.put(x, [v.clamp(0.0, 255.0), (v * 0.8).clamp(0.0, 255.0), (v * 0.6 + 40.0).clamp(0.0, 255.0), 255.0]);
            }
        });
        p
    }
    fn all() -> Vec<Adjustment> {
        vec![
            Adjustment::Clarity { amount: 80.0 },
            Adjustment::Dehaze { amount: 70.0 },
            Adjustment::Dehaze { amount: -50.0 },
            Adjustment::ShadowsHighlights { shadows: 70.0, highlights: 60.0, radius: 20.0 },
            Adjustment::Grain { amount: 50.0, size: 2.0, roughness: 50.0, color: true },
        ]
    }
    fn stack(a: Adjustment, w: u32, h: u32) -> Document {
        let mut d = Document::from_layers(w, h, 72.0, vec![Layer::raster("a", hills(w, h), 0, 0)]);
        d.insert_above_active(Layer::new("v", LayerKind::Adjustment(a)));
        d
    }

    #[test]
    fn every_part_fits_the_whole() {
        for a in all() {
            let d = stack(a.clone(), 700, 300);
            let whole = Compositor::default().flatten(&d);
            assert!(whole != hills(700, 300), "{a:?}");
            // Direkt gerechnet kommt dasselbe heraus.
            let own = Local::new(&a, &d.color).pixels(&hills(700, 300));
            assert!(whole.data.iter().zip(&own.data).all(|(a, b)| a.abs_diff(*b) <= 1), "{a:?}");
            let r = IRect::new(333, 101, 470, 222);
            assert!(Compositor::default().render(&d, r) == whole.crop(r), "{a:?}");
        }
    }
    #[test]
    fn the_map_follows_changes_below() {
        let mut d = stack(Adjustment::ShadowsHighlights { shadows: 100.0, highlights: 0.0, radius: 30.0 }, 200, 100);
        let c = Compositor::default();
        let before = c.flatten(&d);
        assert!(c.flatten(&d) == before);
        Arc::make_mut(&mut d.layers[0].pixels).rows(|_, r| (0..r.len() / 2).for_each(|x| r.put(x, [10.0, 10.0, 10.0, 255.0])));
        assert!(c.flatten(&d) == Compositor::default().flatten(&d) && c.flatten(&d) != before);
        assert!(reach(&d) > 90);
        d.layers[1].visible = false;
        assert_eq!(reach(&d), 0);
    }
    #[test]
    fn it_works_in_groups_masks_and_other_color_modes() {
        for mode in [crate::color::Mode::Cmyk, crate::color::Mode::Lab, crate::color::Mode::Gray] {
            for a in all() {
                let mut d = stack(a.clone(), 120, 80);
                let plain = {
                    let mut p = d.clone();
                    p.layers.pop();
                    p.color.mode = mode;
                    Compositor::default().view(&p, p.rect(), &Default::default())
                };
                d.color.mode = mode;
                let o = Compositor::default().view(&d, d.rect(), &Default::default());
                let mean = |p: &PixelBuf| p.data.iter().map(|v| *v as f64).sum::<f64>() / p.data.len() as f64;
                assert!(o != plain && (mean(&o) - mean(&plain)).abs() < 50.0, "{mode:?} {a:?}");
            }
        }
        let mut d = stack(Adjustment::Clarity { amount: 100.0 }, 120, 80);
        // In einer durchlässigen Gruppe schaut sie weiter auf das ganze Bild darunter.
        let whole = Compositor::default().flatten(&d);
        d.group_selected("G").unwrap();
        assert!(Compositor::default().flatten(&d) == whole);
    }
}
