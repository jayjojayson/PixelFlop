//! Pixelpuffer: RGBA mit 8 Bit je Kanal (nicht vormultipliziert) und Graustufenmasken.

use serde::{Deserialize, Serialize};

pub type Rgba = [u8; 4];

/// Rechteck in ganzen Pixeln. `x1`/`y1` liegen außerhalb.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IRect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl IRect {
    pub const EMPTY: IRect = IRect { x0: 0, y0: 0, x1: 0, y1: 0 };

    pub fn new(x0: i32, y0: i32, x1: i32, y1: i32) -> Self {
        Self { x0, y0, x1, y1 }
    }
    pub fn from_size(x: i32, y: i32, w: u32, h: u32) -> Self {
        Self::new(x, y, x + w as i32, y + h as i32)
    }
    pub fn w(&self) -> i32 {
        (self.x1 - self.x0).max(0)
    }
    pub fn h(&self) -> i32 {
        (self.y1 - self.y0).max(0)
    }
    pub fn is_empty(&self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }
    pub fn intersect(&self, o: &IRect) -> IRect {
        let r = IRect::new(self.x0.max(o.x0), self.y0.max(o.y0), self.x1.min(o.x1), self.y1.min(o.y1));
        if r.is_empty() { Self::EMPTY } else { r }
    }
    pub fn union(&self, o: &IRect) -> IRect {
        if self.is_empty() {
            return *o;
        }
        if o.is_empty() {
            return *self;
        }
        IRect::new(self.x0.min(o.x0), self.y0.min(o.y0), self.x1.max(o.x1), self.y1.max(o.y1))
    }
    pub fn expand(&self, m: i32) -> IRect {
        IRect::new(self.x0 - m, self.y0 - m, self.x1 + m, self.y1 + m)
    }
    pub fn translate(&self, dx: i32, dy: i32) -> IRect {
        IRect::new(self.x0 + dx, self.y0 + dy, self.x1 + dx, self.y1 + dy)
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x0 && x < self.x1 && y >= self.y0 && y < self.y1
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PixelBuf {
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
}

impl PixelBuf {
    pub fn new(w: u32, h: u32) -> Self {
        Self { w, h, data: vec![0; w as usize * h as usize * 4] }
    }
    pub fn filled(w: u32, h: u32, c: Rgba) -> Self {
        Self { w, h, data: c.repeat(w as usize * h as usize) }
    }
    pub fn from_raw(w: u32, h: u32, data: Vec<u8>) -> Option<Self> {
        (data.len() == w as usize * h as usize * 4).then_some(Self { w, h, data })
    }
    pub fn rect(&self) -> IRect {
        IRect::from_size(0, 0, self.w, self.h)
    }
    #[inline]
    pub fn idx(&self, x: u32, y: u32) -> usize {
        (y as usize * self.w as usize + x as usize) * 4
    }
    #[inline]
    pub fn get(&self, x: i32, y: i32) -> Rgba {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            return [0; 4];
        }
        let i = self.idx(x as u32, y as u32);
        [self.data[i], self.data[i + 1], self.data[i + 2], self.data[i + 3]]
    }
    /// Wie `get`, aber Koordinaten außerhalb werden auf den Rand gezogen.
    #[inline]
    pub fn get_clamped(&self, x: i32, y: i32) -> Rgba {
        self.get(x.clamp(0, self.w as i32 - 1), y.clamp(0, self.h as i32 - 1))
    }
    #[inline]
    pub fn set(&mut self, x: i32, y: i32, c: Rgba) {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            return;
        }
        let i = self.idx(x as u32, y as u32);
        self.data[i..i + 4].copy_from_slice(&c);
    }
    /// Ausschnitt; Bereiche außerhalb bleiben transparent.
    pub fn crop(&self, r: IRect) -> PixelBuf {
        let mut out = PixelBuf::new(r.w() as u32, r.h() as u32);
        out.blit(self, -r.x0, -r.y0);
        out
    }
    /// Kopiert `src` ohne Mischen an die Position (`x`,`y`).
    pub fn blit(&mut self, src: &PixelBuf, x: i32, y: i32) {
        let r = src.rect().translate(x, y).intersect(&self.rect());
        if r.is_empty() {
            return;
        }
        let n = r.w() as usize * 4;
        for py in r.y0..r.y1 {
            let d = self.idx(r.x0 as u32, py as u32);
            let s = src.idx((r.x0 - x) as u32, (py - y) as u32);
            self.data[d..d + n].copy_from_slice(&src.data[s..s + n]);
        }
    }
    /// Kleinstes Rechteck um alle nicht vollständig transparenten Pixel.
    pub fn content_bounds(&self) -> IRect {
        let mut r = IRect::new(i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        if self.w == 0 {
            return IRect::EMPTY;
        }
        for (y, row) in self.data.chunks_exact(self.w as usize * 4).enumerate() {
            let Some(a) = row.chunks_exact(4).position(|p| p[3] != 0) else { continue };
            let b = row.chunks_exact(4).rposition(|p| p[3] != 0).unwrap_or(a);
            r.x0 = r.x0.min(a as i32);
            r.x1 = r.x1.max(b as i32 + 1);
            r.y0 = r.y0.min(y as i32);
            r.y1 = r.y1.max(y as i32 + 1);
        }
        if r.x0 == i32::MAX { IRect::EMPTY } else { r }
    }
    /// Bilineare Probe mit korrekter Gewichtung der Deckkraft (Pixelmitte = +0.5).
    pub fn sample(&self, fx: f32, fy: f32, clamp: bool) -> [f32; 4] {
        let (gx, gy) = (fx - 0.5, fy - 0.5);
        let (x0, y0) = (gx.floor(), gy.floor());
        let (tx, ty) = (gx - x0, gy - y0);
        let (x0, y0) = (x0 as i32, y0 as i32);
        let mut acc = [0f32; 4];
        for (dx, dy, wt) in [
            (0, 0, (1.0 - tx) * (1.0 - ty)),
            (1, 0, tx * (1.0 - ty)),
            (0, 1, (1.0 - tx) * ty),
            (1, 1, tx * ty),
        ] {
            if wt <= 0.0 {
                continue;
            }
            let p = if clamp { self.get_clamped(x0 + dx, y0 + dy) } else { self.get(x0 + dx, y0 + dy) };
            let a = p[3] as f32 * wt;
            acc[0] += p[0] as f32 * a;
            acc[1] += p[1] as f32 * a;
            acc[2] += p[2] as f32 * a;
            acc[3] += a;
        }
        if acc[3] > 0.0 {
            [acc[0] / acc[3], acc[1] / acc[3], acc[2] / acc[3], acc[3]]
        } else {
            [0.0; 4]
        }
    }
    pub fn flip_h(&self) -> PixelBuf {
        let mut o = PixelBuf::new(self.w, self.h);
        for y in 0..self.h as i32 {
            for x in 0..self.w as i32 {
                o.set(self.w as i32 - 1 - x, y, self.get(x, y));
            }
        }
        o
    }
    pub fn flip_v(&self) -> PixelBuf {
        let mut o = PixelBuf::new(self.w, self.h);
        for y in 0..self.h as i32 {
            for x in 0..self.w as i32 {
                o.set(x, self.h as i32 - 1 - y, self.get(x, y));
            }
        }
        o
    }
    /// Dreht um 90° im Uhrzeigersinn.
    pub fn rot90(&self) -> PixelBuf {
        let mut o = PixelBuf::new(self.h, self.w);
        for y in 0..self.h as i32 {
            for x in 0..self.w as i32 {
                o.set(self.h as i32 - 1 - y, x, self.get(x, y));
            }
        }
        o
    }
}

/// Graustufenmaske, 0 = verdeckt, 255 = sichtbar.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mask {
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
}

impl Mask {
    pub fn new(w: u32, h: u32, v: u8) -> Self {
        Self { w, h, data: vec![v; w as usize * h as usize] }
    }
    pub fn rect(&self) -> IRect {
        IRect::from_size(0, 0, self.w, self.h)
    }
    #[inline]
    pub fn get(&self, x: i32, y: i32) -> u8 {
        self.get_or(x, y, 0)
    }
    #[inline]
    pub fn get_or(&self, x: i32, y: i32, outside: u8) -> u8 {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            outside
        } else {
            self.data[y as usize * self.w as usize + x as usize]
        }
    }
    #[inline]
    pub fn set(&mut self, x: i32, y: i32, v: u8) {
        if x >= 0 && y >= 0 && x < self.w as i32 && y < self.h as i32 {
            self.data[y as usize * self.w as usize + x as usize] = v;
        }
    }
    pub fn crop(&self, r: IRect, outside: u8) -> Mask {
        let mut o = Mask::new(r.w() as u32, r.h() as u32, outside);
        let c = r.intersect(&self.rect());
        for y in c.y0..c.y1 {
            for x in c.x0..c.x1 {
                o.set(x - r.x0, y - r.y0, self.get(x, y));
            }
        }
        o
    }
    pub fn bounds(&self) -> IRect {
        let mut r = IRect::new(i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        if self.w == 0 {
            return IRect::EMPTY;
        }
        for (y, row) in self.data.chunks_exact(self.w as usize).enumerate() {
            let Some(a) = row.iter().position(|p| *p != 0) else { continue };
            let b = row.iter().rposition(|p| *p != 0).unwrap_or(a);
            r.x0 = r.x0.min(a as i32);
            r.x1 = r.x1.max(b as i32 + 1);
            r.y0 = r.y0.min(y as i32);
            r.y1 = r.y1.max(y as i32 + 1);
        }
        if r.x0 == i32::MAX { IRect::EMPTY } else { r }
    }
    pub fn is_blank(&self) -> bool {
        self.data.iter().all(|v| *v == 0)
    }
    pub fn invert(&mut self) {
        self.data.iter_mut().for_each(|v| *v = 255 - *v);
    }
    /// Als Graustufenbild, um Masken mit denselben Routinen wie Pixel zu bearbeiten.
    pub fn to_pixels(&self) -> PixelBuf {
        PixelBuf { w: self.w, h: self.h, data: self.data.iter().flat_map(|v| [*v, *v, *v, 255]).collect() }
    }
    pub fn from_luma(p: &PixelBuf) -> Mask {
        Mask { w: p.w, h: p.h, data: p.data.chunks_exact(4).map(|c| luma(c[0], c[1], c[2])).collect() }
    }
    pub fn from_alpha(p: &PixelBuf) -> Mask {
        Mask { w: p.w, h: p.h, data: p.data.chunks_exact(4).map(|c| c[3]).collect() }
    }
    /// Weichzeichnen durch drei Kastenfilter; entspricht nahezu einem Gauß.
    pub fn blur(&self, sigma: f32) -> Mask {
        if sigma < 0.2 || self.data.is_empty() {
            return self.clone();
        }
        let mut a: Vec<f32> = self.data.iter().map(|v| *v as f32).collect();
        crate::filters::box_blur_planes(&mut a, self.w as usize, self.h as usize, 1, sigma);
        Mask { w: self.w, h: self.h, data: a.iter().map(|v| (v + 0.5).clamp(0.0, 255.0) as u8).collect() }
    }
}

#[inline]
pub fn luma(r: u8, g: u8, b: u8) -> u8 {
    ((r as u32 * 77 + g as u32 * 150 + b as u32 * 29 + 128) >> 8) as u8
}
