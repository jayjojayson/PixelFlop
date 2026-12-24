//! Pinselwerkzeuge. Ein Strich sammelt Deckung und rechnet daraus immer vom Ausgangsbild neu.
//! So überlagern sich Tupfer desselben Strichs nicht über die eingestellte Deckkraft hinaus.

use crate::adjust::{lerp_px, rgb_to_hsl, hsl_to_rgb};
use crate::buffer::{IRect, Mask, PixelBuf, Tint, lumaf};
use crate::filters::rnd;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

type Px = [f32; 4];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Brush {
    pub size: f32,
    pub hardness: f32,
    pub opacity: f32,
    pub flow: f32,
    /// Abstand der Tupfer als Anteil der Größe.
    pub spacing: f32,
    pub roundness: f32,
    pub angle: f32,
    pub size_jitter: f32,
    pub scatter: f32,
    pub color_jitter: f32,
    pub texture: f32,
    pub smoothing: f32,
    pub pressure_size: bool,
    pub pressure_opacity: bool,
}
impl Default for Brush {
    fn default() -> Self {
        Self {
            size: 24.0,
            hardness: 0.8,
            opacity: 1.0,
            flow: 1.0,
            spacing: 0.1,
            roundness: 1.0,
            angle: 0.0,
            size_jitter: 0.0,
            scatter: 0.0,
            color_jitter: 0.0,
            texture: 0.0,
            smoothing: 0.0,
            pressure_size: true,
            pressure_opacity: false,
        }
    }
}

/// Fertige Pinsel für die Auswahlliste.
pub fn presets() -> Vec<(&'static str, &'static str, Brush)> {
    let b = Brush::default();
    vec![
        ("Rund, hart", "Hard Round", Brush { hardness: 1.0, ..b.clone() }),
        ("Rund, weich", "Soft Round", Brush { hardness: 0.0, size: 60.0, ..b.clone() }),
        ("Airbrush", "Airbrush", Brush { hardness: 0.0, size: 120.0, flow: 0.08, ..b.clone() }),
        ("Tusche", "Ink", Brush { hardness: 0.95, size: 10.0, smoothing: 0.6, spacing: 0.05, ..b.clone() }),
        ("Kalligrafie", "Calligraphy", Brush { hardness: 0.95, roundness: 0.2, angle: 45.0, spacing: 0.04, ..b.clone() }),
        ("Kreide", "Chalk", Brush { hardness: 0.7, texture: 0.8, size: 36.0, flow: 0.8, ..b.clone() }),
        ("Kohle", "Charcoal", Brush { hardness: 0.4, texture: 1.0, roundness: 0.5, size: 44.0, flow: 0.45, size_jitter: 0.2, ..b.clone() }),
        ("Spritzer", "Spatter", Brush { size: 9.0, scatter: 4.0, size_jitter: 0.8, spacing: 0.7, ..b.clone() }),
        ("Konfetti", "Confetti", Brush { size: 14.0, hardness: 1.0, scatter: 5.0, size_jitter: 0.6, spacing: 1.1, color_jitter: 1.0, ..b }),
    ]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Shadows,
    Midtones,
    Highlights,
}

#[derive(Clone, Debug)]
pub enum PaintKind {
    Brush,
    Pencil,
    Eraser,
    /// Quelle ist ein Bild in Pufferkoordinaten, versetzt um `dx`,`dy`.
    Clone { source: Arc<PixelBuf>, dx: i32, dy: i32 },
    Heal { source: Arc<PixelBuf>, dx: i32, dy: i32 },
    SpotHeal,
    Dodge(Tone),
    Burn(Tone),
    Sponge { saturate: bool },
    Blur,
    Sharpen,
    Smudge,
    /// Malt einen früheren Zustand zurück (Pufferkoordinaten).
    History(Arc<PixelBuf>),
    ColorReplace,
}

pub struct Stroke {
    pub kind: PaintKind,
    pub brush: Brush,
    pub color: Tint,
    pub lock_alpha: bool,
    /// Auswahl in Pufferkoordinaten.
    pub selection: Option<Mask>,
    base: Arc<PixelBuf>,
    /// Im Schwarzkanal wird mit dem Schwarzanteil der Farbe gemalt.
    cover: Vec<f32>,
    last: Option<([f32; 2], f32)>,
    lag: Option<[f32; 2]>,
    rest: f32,
    count: i32,
    smudge: Vec<[f32; 5]>,
    /// Gesamter berührter Bereich.
    pub touched: IRect,
}

impl Stroke {
    pub fn new(kind: PaintKind, brush: Brush, color: impl Into<Tint>, base: Arc<PixelBuf>) -> Self {
        let n = if matches!(kind, PaintKind::Blur | PaintKind::Sharpen | PaintKind::Smudge) { 0 } else { base.w as usize * base.h as usize };
        Self {
            kind,
            brush,
            color: color.into(),
            lock_alpha: false,
            selection: None,
            base,
            cover: vec![0.0; n],
            last: None,
            lag: None,
            rest: 0.0,
            count: 0,
            smudge: vec![],
            touched: IRect::EMPTY,
        }
    }

    /// Führt den Strich zu `p` (Pufferkoordinaten) und gibt den geänderten Bereich zurück.
    pub fn to(&mut self, buf: &mut PixelBuf, p: [f32; 2], pressure: f32) -> IRect {
        let p = match (self.lag, self.brush.smoothing > 0.0) {
            (Some(l), true) => {
                let k = 1.0 - self.brush.smoothing.clamp(0.0, 0.95);
                [l[0] + (p[0] - l[0]) * k, l[1] + (p[1] - l[1]) * k]
            }
            _ => p,
        };
        self.lag = Some(p);
        let mut dirty = IRect::EMPTY;
        match self.last {
            None => dirty = self.dab(buf, p, pressure),
            Some((a, pa)) => {
                let d = (p[0] - a[0]).hypot(p[1] - a[1]);
                let step = (self.brush.size * self.brush.spacing).max(if matches!(self.kind, PaintKind::Smudge) { 1.0 } else { 0.5 });
                let mut at = step - self.rest;
                while at <= d {
                    let t = at / d;
                    let q = [a[0] + (p[0] - a[0]) * t, a[1] + (p[1] - a[1]) * t];
                    dirty = dirty.union(&self.dab(buf, q, pa + (pressure - pa) * t));
                    at += step;
                }
                self.rest = d - (at - step);
            }
        }
        self.last = Some((p, pressure));
        let dirty = dirty.intersect(&buf.rect());
        self.touched = self.touched.union(&dirty);
        if !self.cover.is_empty() {
            self.resolve(buf, dirty);
        }
        dirty
    }

    fn dab(&mut self, buf: &mut PixelBuf, p: [f32; 2], pressure: f32) -> IRect {
        let b = &self.brush;
        self.count += 1;
        let n = self.count;
        let mut size = b.size;
        if b.pressure_size {
            size *= pressure.clamp(0.02, 1.0);
        }
        size *= 1.0 - b.size_jitter * rnd(n, 0, 1);
        let r = (size / 2.0).max(0.5);
        let mut c = p;
        if b.scatter > 0.0 {
            let a = rnd(n, 1, 2) * std::f32::consts::TAU;
            let d = rnd(n, 2, 3) * b.scatter * b.size / 2.0;
            c = [c[0] + a.cos() * d, c[1] + a.sin() * d];
        }
        let area = IRect::new((c[0] - r - 1.0).floor() as i32, (c[1] - r - 1.0).floor() as i32, (c[0] + r + 2.0) as i32, (c[1] + r + 2.0) as i32)
            .intersect(&buf.rect());
        if area.is_empty() {
            return area;
        }
        let (sn, cs) = b.angle.to_radians().sin_cos();
        let round = b.roundness.clamp(0.05, 1.0);
        let pencil = matches!(self.kind, PaintKind::Pencil);
        let hard = if pencil { 1.0 } else { b.hardness.clamp(0.0, 1.0) };
        let flow = b.flow * if b.pressure_opacity { pressure } else { 1.0 };
        let texture = b.texture;
        let shape = move |x: i32, y: i32| -> f32 {
            let (u, v) = (x as f32 + 0.5 - c[0], y as f32 + 0.5 - c[1]);
            let (u, v) = (u * cs - v * sn, (u * sn + v * cs) / round);
            let d = u.hypot(v);
            let mut a = if pencil {
                if d <= r { 1.0 } else { 0.0 }
            } else {
                let edge = (r - d + 0.5).clamp(0.0, 1.0);
                let core = r * hard;
                let soft = if d <= core || r - core < 0.5 { 1.0 } else { let t = ((r - d) / (r - core)).clamp(0.0, 1.0); t * t * (3.0 - 2.0 * t) };
                edge * soft
            };
            if texture > 0.0 {
                let g = rnd(x / 2, y / 2, 77) * 0.6 + rnd(x, y, 78) * 0.4;
                a *= (1.0 - texture * g * 1.3).clamp(0.0, 1.0);
            }
            a
        };
        match self.kind {
            PaintKind::Blur | PaintKind::Sharpen => self.focus_dab(buf, area, &shape, flow),
            PaintKind::Smudge => self.smudge_dab(buf, c, r, &shape, flow),
            _ => {
                let w = buf.w as usize;
                if self.brush.color_jitter > 0.0 {
                    // Farbvariation wirkt je Tupfer; die Deckung davor wird festgeschrieben.
                    let mut h = rgb_to_hsl([self.color.px[0], self.color.px[1], self.color.px[2]].map(|v| v / 255.0));
                    h[0] += (rnd(n, 5, 6) - 0.5) * 360.0 * self.brush.color_jitter;
                    let c = hsl_to_rgb([h[0], h[1].max(0.4), h[2].clamp(0.25, 0.8)]).map(|v| v * 255.0);
                    let black = [self.color.k, self.color.k, self.color.k, 255.0];
                    let base = Arc::make_mut(&mut self.base);
                    for y in area.y0..area.y1 {
                        for x in area.x0..area.x1 {
                            let s = self.selection.as_ref().map_or(1.0, |m| m.get(x, y) as f32 / 255.0);
                            let a = shape(x, y) * flow * self.brush.opacity * s;
                            if a > 0.0 {
                                let v = paint_over(base.px(x, y), [c[0], c[1], c[2], 255.0], a, self.lock_alpha);
                                base.put(x, y, v);
                                if let Some(k) = &mut base.k {
                                    k.put(x, y, paint_over(k.px(x, y), black, a, self.lock_alpha));
                                }
                            }
                        }
                    }
                } else {
                    for y in area.y0..area.y1 {
                        for x in area.x0..area.x1 {
                            let a = shape(x, y) * flow;
                            if a > 0.0 {
                                let e = &mut self.cover[y as usize * w + x as usize];
                                *e += (1.0 - *e) * a;
                            }
                        }
                    }
                }
            }
        }
        area
    }

    /// Rechnet den Bereich aus Ausgangsbild und Deckung neu.
    fn resolve(&self, buf: &mut PixelBuf, r: IRect) {
        let w = buf.w as usize;
        for y in r.y0..r.y1 {
            for x in r.x0..r.x1 {
                let mut a = self.cover[y as usize * w + x as usize].min(1.0) * self.brush.opacity;
                if let Some(s) = &self.selection {
                    a *= s.get(x, y) as f32 / 255.0;
                }
                let b = self.base.px(x, y);
                buf.put(x, y, if a <= 0.0 { b } else { self.mix(b, x, y, a) });
                if let (Some(k), Some(kb)) = (&mut buf.k, &self.base.k) {
                    let p = kb.px(x, y);
                    k.put(x, y, if a <= 0.0 { p } else { self.mix_black(p, b, x, y, a) });
                }
            }
        }
    }

    fn tone_weight(t: Tone, b: [f32; 4]) -> f32 {
        let l = lumaf(b) / 255.0;
        match t {
            Tone::Shadows => (1.0 - l).powi(2),
            Tone::Midtones => 1.0 - (2.0 * l - 1.0).powi(2),
            Tone::Highlights => l * l,
        }
    }
    /// Schwarzkanal: `p` ist der bisherige Schwarzwert, `b` die Buntfarbe derselben Stelle.
    fn mix_black(&self, p: Px, b: Px, x: i32, y: i32, a: f32) -> Px {
        let black = |s: &PixelBuf, x: i32, y: i32| {
            let v = s.black(x, y);
            [v, v, v, s.px(x, y)[3]]
        };
        let v = p[0] / 255.0;
        let grey = |v: f32| [v * 255.0, v * 255.0, v * 255.0, p[3]];
        let all = [b[0] * v, b[1] * v, b[2] * v, 255.0];
        match &self.kind {
            PaintKind::Eraser => if self.lock_alpha { p } else { [p[0], p[1], p[2], p[3] * (1.0 - a)] },
            PaintKind::Clone { source, dx, dy } | PaintKind::Heal { source, dx, dy } => paint_over(p, black(source, x + dx, y + dy), a, self.lock_alpha),
            PaintKind::Dodge(t) => grey(v + (1.0 - v) * v.max(0.08) * Self::tone_weight(*t, all) * a * 0.6),
            PaintKind::Burn(t) => grey(v * (1.0 - Self::tone_weight(*t, all) * a * 0.48)),
            PaintKind::History(h) => lerp_px(p, black(h, x, y), a),
            PaintKind::SpotHeal | PaintKind::Sponge { .. } | PaintKind::ColorReplace => p,
            _ => paint_over(p, self.color.black(), a, self.lock_alpha),
        }
    }

    fn mix(&self, b: Px, x: i32, y: i32, a: f32) -> Px {
        let rgb = |f: &dyn Fn(f32) -> f32| {
            let c = [b[0], b[1], b[2]].map(|v| f(v / 255.0).clamp(0.0, 1.0) * 255.0);
            [c[0], c[1], c[2], b[3]]
        };
        match &self.kind {
            PaintKind::Eraser => {
                if self.lock_alpha { b } else { [b[0], b[1], b[2], b[3] * (1.0 - a)] }
            }
            PaintKind::Clone { source, dx, dy } | PaintKind::Heal { source, dx, dy } => {
                paint_over(b, source.px(x + dx, y + dy), a, self.lock_alpha)
            }
            PaintKind::SpotHeal => paint_over(b, [20.0, 21.0, 29.0, 255.0], a * 0.5, true),
            PaintKind::Dodge(t) => {
                let k = Self::tone_weight(*t, b) * a * 0.6;
                rgb(&|v| v + (1.0 - v) * v.max(0.08) * k)
            }
            PaintKind::Burn(t) => {
                let k = Self::tone_weight(*t, b) * a * 0.6;
                rgb(&|v| v * (1.0 - k * 0.8))
            }
            PaintKind::Sponge { saturate } => {
                let l = lumaf(b) / 255.0;
                let k = if *saturate { 1.0 + a * 0.8 } else { 1.0 - a };
                rgb(&|v| l + (v - l) * k)
            }
            PaintKind::History(h) => lerp_px(b, h.px(x, y), a),
            PaintKind::ColorReplace => {
                let c = [self.color.px[0], self.color.px[1], self.color.px[2]].map(|v| v / 255.0);
                let bb = [b[0], b[1], b[2]].map(|v| v / 255.0);
                let n = crate::blend::blend(crate::blend::BlendMode::Color, bb, c).map(|v| v * 255.0);
                lerp_px(b, [n[0], n[1], n[2], b[3]], a)
            }
            _ => paint_over(b, self.color.px, a, self.lock_alpha),
        }
    }

    fn focus_dab(&mut self, buf: &mut PixelBuf, area: IRect, shape: &dyn Fn(i32, i32) -> f32, flow: f32) {
        let sharpen = matches!(self.kind, PaintKind::Sharpen);
        let src = buf.crop(area.expand(2));
        let soft = src.each(&|p| crate::filters::gaussian(p, 1.1));
        for y in area.y0..area.y1 {
            for x in area.x0..area.x1 {
                let s = self.selection.as_ref().map_or(1.0, |m| m.get(x, y) as f32 / 255.0);
                let a = shape(x, y) * flow * self.brush.opacity * s;
                if a <= 0.0 {
                    continue;
                }
                let (lx, ly) = (x - area.x0 + 2, y - area.y0 + 2);
                let f = |b: Px, g: Px| {
                    let n = if sharpen { [0, 1, 2, 3].map(|i| if i == 3 { b[3] } else { (b[i] + (b[i] - g[i]) * 0.5).clamp(0.0, 255.0) }) } else { g };
                    lerp_px(b, n, a)
                };
                buf.put(x, y, f(src.px(lx, ly), soft.px(lx, ly)));
                if let (Some(k), Some(b), Some(g)) = (&mut buf.k, &src.k, &soft.k) {
                    k.put(x, y, f(b.px(lx, ly), g.px(lx, ly)));
                }
            }
        }
    }

    fn smudge_dab(&mut self, buf: &mut PixelBuf, c: [f32; 2], r: f32, shape: &dyn Fn(i32, i32) -> f32, flow: f32) {
        let n = (self.brush.size.ceil() as i32 + 3).max(3);
        let (x0, y0) = (c[0].floor() as i32 - n / 2, c[1].floor() as i32 - n / 2);
        let pre = |b: &PixelBuf, x: i32, y: i32| {
            let (x, y) = (x.clamp(0, b.w as i32 - 1), y.clamp(0, b.h as i32 - 1));
            let p = b.px(x, y);
            let a = p[3] / 255.0;
            [p[0] * a, p[1] * a, p[2] * a, p[3], b.black(x, y) * a]
        };
        if self.smudge.len() != (n * n) as usize {
            self.smudge = (0..n * n).map(|i| pre(buf, x0 + i % n, y0 + i / n)).collect();
            return;
        }
        let _ = r;
        let keep = (0.55 + 0.44 * self.brush.opacity * flow).min(0.99);
        for i in 0..n * n {
            let (x, y) = (x0 + i % n, y0 + i / n);
            if !buf.rect().contains(x, y) {
                continue;
            }
            let cur = pre(buf, x, y);
            let m = &mut self.smudge[i as usize];
            for k in 0..5 {
                m[k] = cur[k] + (m[k] - cur[k]) * keep;
            }
            let s = self.selection.as_ref().map_or(1.0, |m| m.get(x, y) as f32 / 255.0);
            let a = shape(x, y) * s;
            if a > 0.0 {
                let mut o = [0f32; 5];
                for k in 0..5 {
                    o[k] = cur[k] + (m[k] - cur[k]) * a;
                }
                if self.lock_alpha {
                    let f = if o[3] > 0.0 { cur[3] / o[3] } else { 0.0 };
                    o = o.map(|v| v * f);
                }
                let f = if o[3] > 0.0 { 255.0 / o[3] } else { 0.0 };
                buf.put(x, y, [o[0] * f, o[1] * f, o[2] * f, o[3]].map(|v| v.clamp(0.0, 255.0)));
                if let Some(k) = &mut buf.k {
                    let v = o[4] * f;
                    k.put(x, y, [v, v, v, o[3]].map(|v| v.clamp(0.0, 255.0)));
                }
            }
        }
    }

    /// Schließt den Strich ab; Reparaturwerkzeuge rechnen hier ihr Ergebnis.
    pub fn finish(&mut self, buf: &mut PixelBuf) -> IRect {
        let r = self.touched;
        if r.is_empty() || !matches!(self.kind, PaintKind::Heal { .. } | PaintKind::SpotHeal) {
            return IRect::EMPTY;
        }
        let w = buf.w as usize;
        let mut m = Mask::new(buf.w, buf.h, 0);
        for y in r.y0..r.y1 {
            for x in r.x0..r.x1 {
                let s = self.selection.as_ref().map_or(1.0, |m| m.get(x, y) as f32 / 255.0);
                m.set(x, y, (self.cover[y as usize * w + x as usize].min(1.0) * self.brush.opacity * s * 255.0) as u8);
            }
        }
        *buf = match &self.kind {
            PaintKind::Heal { source, dx, dy } => heal(&self.base, source, &m, (*dx, *dy)),
            _ => content_aware(&self.base, &m),
        };
        r
    }
}

/// Malt eine Farbe mit Deckung `a` über einen Pixel, Werte 0 bis 255.
#[inline]
pub fn paint_over(b: Px, c: Px, a: f32, lock_alpha: bool) -> Px {
    let sa = a * c[3] / 255.0;
    if sa <= 0.0 {
        return b;
    }
    let ba = b[3] / 255.0;
    if lock_alpha {
        if b[3] == 0.0 {
            return b;
        }
        let f = |i: usize| b[i] + (c[i] - b[i]) * sa;
        return [f(0), f(1), f(2), b[3]];
    }
    let oa = sa + ba * (1.0 - sa);
    let f = |i: usize| (c[i] * sa + b[i] * ba * (1.0 - sa)) / oa;
    [f(0), f(1), f(2), oa * 255.0]
}
/// Setzt ein Bild deckend gemischt auf ein anderes. `f` nennt je Stelle von `src` die Stärke 0 bis 1.
pub fn stamp(dst: &mut PixelBuf, src: &PixelBuf, off: (i32, i32), lock_alpha: bool, f: &dyn Fn(i32, i32) -> f32) {
    for y in 0..src.h as i32 {
        for x in 0..src.w as i32 {
            let c = src.px(x, y);
            if c[3] > 0.0 {
                let (dx, dy) = (x + off.0, y + off.1);
                dst.put(dx, dy, paint_over(dst.px(dx, dy), c, f(x, y), lock_alpha));
            }
        }
    }
    if let Some(k) = &mut dst.k {
        match &src.k {
            Some(s) => stamp(k, s, off, lock_alpha, f),
            // Ohne Schwarzanteil in der Quelle: dort kein Schwarz.
            None => {
                let mut s = src.clone();
                s.rows(|_, r| (0..r.len()).for_each(|x| r.put(x, [255.0, 255.0, 255.0, r.px(x)[3]])));
                stamp(k, &s, off, lock_alpha, f);
            }
        }
    }
}

/// Überträgt Struktur aus der Quelle und passt Farbe und Helligkeit an den Rand der Zielstelle an.
pub fn heal(base: &PixelBuf, source: &PixelBuf, m: &Mask, off: (i32, i32)) -> PixelBuf {
    let mut o = heal_plane(base, source, m, off);
    if let Some(k) = &base.k {
        o.k = Some(Box::new(match &source.k {
            Some(s) => heal_plane(k, s, m, off),
            None => heal_plane(k, source, m, off),
        }));
    }
    o
}
fn heal_plane(base: &PixelBuf, source: &PixelBuf, m: &Mask, off: (i32, i32)) -> PixelBuf {
    let r = m.bounds().expand(2).intersect(&base.rect());
    let mut out = base.clone();
    if r.is_empty() {
        return out;
    }
    let (w, h) = (r.w() as usize, r.h() as usize);
    let at = |i: usize| ((i % w) as i32 + r.x0, (i / w) as i32 + r.y0);
    let mut diff = vec![[0f32; 3]; w * h];
    let mut known = vec![false; w * h];
    for i in 0..w * h {
        let (x, y) = at(i);
        let (b, s) = (base.px(x, y), source.px(x + off.0, y + off.1));
        if m.get(x, y) == 0 && b[3] > 0.0 && s[3] > 0.0 {
            known[i] = true;
            diff[i] = [0, 1, 2].map(|k| b[k] - s[k]);
        }
    }
    fill_smooth(&mut diff, &known, w, h);
    for (i, diff) in diff.iter().enumerate() {
        let (x, y) = at(i);
        let a = m.get(x, y);
        let s = source.px(x + off.0, y + off.1);
        if a == 0 || s[3] == 0.0 {
            continue;
        }
        let c = [0usize, 1, 2].map(|k| (s[k] + diff[k]).clamp(0.0, 255.0));
        let b = base.px(x, y);
        // Volle Deckung schon im weichen Rand, damit vom Makel nichts durchscheint.
        out.put(x, y, lerp_px(b, [c[0], c[1], c[2], b[3].max(s[3])], (a as f32 / 128.0).min(1.0)));
    }
    out
}

/// Füllt unbekannte Stellen glatt aus dem Rand: grob nach fein, danach Laplace-Schritte.
fn fill_smooth(d: &mut [[f32; 3]], known: &[bool], w: usize, h: usize) {
    if w == 0 || h == 0 || known.iter().all(|k| !k) {
        return;
    }
    if w > 2 || h > 2 {
        let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
        let mut c = vec![[0f32; 3]; cw * ch];
        let mut n = vec![0f32; cw * ch];
        for y in 0..h {
            for x in 0..w {
                if known[y * w + x] {
                    let j = y / 2 * cw + x / 2;
                    (0..3).for_each(|k| c[j][k] += d[y * w + x][k]);
                    n[j] += 1.0;
                }
            }
        }
        let ck: Vec<bool> = n.iter().map(|v| *v > 0.0).collect();
        c.iter_mut().zip(&n).for_each(|(c, n)| if *n > 0.0 { *c = c.map(|v| v / n) });
        if ck.iter().any(|k| !k) {
            fill_smooth(&mut c, &ck, cw, ch);
        }
        for y in 0..h {
            for x in 0..w {
                if !known[y * w + x] {
                    d[y * w + x] = c[y / 2 * cw + x / 2];
                }
            }
        }
    }
    for _ in 0..24 {
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                if known[i] {
                    continue;
                }
                let (mut s, mut n) = ([0f32; 3], 0f32);
                let mut add = |j: usize| {
                    (0..3).for_each(|k| s[k] += d[j][k]);
                    n += 1.0;
                };
                if x > 0 {
                    add(i - 1);
                }
                if x + 1 < w {
                    add(i + 1);
                }
                if y > 0 {
                    add(i - w);
                }
                if y + 1 < h {
                    add(i + w);
                }
                d[i] = s.map(|v| v / n.max(1.0));
            }
        }
    }
}

/// Inhaltsbasierte Reparatur: sucht in der Umgebung die Stelle, deren Rand am besten passt.
pub fn content_aware(base: &PixelBuf, m: &Mask) -> PixelBuf {
    let b = m.bounds();
    if b.is_empty() {
        return base.clone();
    }
    let ring_area = b.expand(5).intersect(&base.rect());
    let mut ring = vec![];
    for y in ring_area.y0..ring_area.y1 {
        for x in ring_area.x0..ring_area.x1 {
            if m.get(x, y) == 0 && base.get(x, y)[3] > 0 {
                ring.push((x, y));
            }
        }
    }
    let step = (ring.len() / 500).max(1);
    let ring: Vec<_> = ring.into_iter().step_by(step).collect();
    let mut inner = vec![];
    let s = ((b.w().max(b.h())) / 12).max(1);
    for y in (b.y0..b.y1).step_by(s as usize) {
        for x in (b.x0..b.x1).step_by(s as usize) {
            if m.get(x, y) > 0 {
                inner.push((x, y));
            }
        }
    }
    let size = b.w().max(b.h()) as f32;
    let mut best = (f32::MAX, None);
    for i in 0..480 {
        let d = size * (1.05 + (i / 24) as f32 * 0.22) + 4.0;
        let a = (i % 24) as f32 / 24.0 * std::f32::consts::TAU + (i / 24) as f32 * 0.13;
        let (dx, dy) = ((a.cos() * d) as i32, (a.sin() * d) as i32);
        let ok = |(x, y): &(i32, i32)| {
            let (sx, sy) = (x + dx, y + dy);
            base.rect().contains(sx, sy) && m.get(sx, sy) == 0 && base.get(sx, sy)[3] > 0
        };
        if !inner.iter().all(ok) {
            continue;
        }
        let (mut e, mut n) = (0f32, 0f32);
        for (x, y) in &ring {
            if !ok(&(*x, *y)) {
                continue;
            }
            let (p, q) = (base.get(*x, *y), base.get(x + dx, y + dy));
            e += (0..3).map(|k| (p[k] as f32 - q[k] as f32).powi(2)).sum::<f32>();
            n += 1.0;
        }
        if n < ring.len() as f32 * 0.5 {
            continue;
        }
        // Nähere Quellen leicht bevorzugen.
        let e = e / n * (1.0 + d / size * 0.02);
        if e < best.0 {
            best = (e, Some((dx, dy)));
        }
    }
    match best.1 {
        Some(off) => heal(base, base, m, off),
        None => {
            // Keine passende Quelle: glatt aus dem Rand füllen.
            let flat = PixelBuf::filled(base.w, base.h, [128, 128, 128, 255]);
            heal(base, &flat, m, (0, 0))
        }
    }
}

/// Entfernt rote Augen in einem Kreis.
pub fn red_eye(buf: &mut PixelBuf, c: [f32; 2], r: f32, darken: f32) {
    let a = IRect::new((c[0] - r) as i32, (c[1] - r) as i32, (c[0] + r) as i32 + 1, (c[1] + r) as i32 + 1).intersect(&buf.rect());
    for y in a.y0..a.y1 {
        for x in a.x0..a.x1 {
            let d = (x as f32 - c[0]).hypot(y as f32 - c[1]) / r;
            let p = buf.px(x, y);
            let gb = (p[1] + p[2]) / 2.0;
            let red = p[0] / (gb + 1.0);
            if d < 1.0 && red > 1.5 && p[0] > 60.0 {
                let k = ((red - 1.5) * 2.0).min(1.0) * ((1.0 - d) * 4.0).min(1.0);
                let v = gb * (1.0 - darken * 0.6);
                buf.put(x, y, lerp_px(p, [v, v, v, p[3]], k));
            }
        }
    }
}
