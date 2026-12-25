//! Pixelpuffer mit 8 oder 16 Bit je Kanal (nicht vormultipliziert) und Graustufenmasken.

use crate::swap::Buf;
use rayon::prelude::*;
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

/// Bild mit vier Kanälen je Pixel.
///
/// `data` enthält immer die oberen acht Bit. Bei 16 Bit liegen die unteren daneben in `lo`; ein Wert ist
/// dann `hi * 256 + lo`. So arbeitet alles, was nur grob schauen muss, unverändert mit `data`.
///
/// In CMYK-Dokumenten stehen Cyan, Magenta und Gelb umgekehrt in den ersten drei Kanälen (255 = keine Farbe).
/// Schwarz liegt als eigenes graues Bild gleicher Größe und Deckkraft in `k`, ebenfalls umgekehrt.
///
/// Bei 32 Bit stehen die genauen Werte in `fl`. Dort ist 255 Weiß, hellere Werte sind erlaubt; `data` und `lo`
/// enthalten dann die auf Weiß begrenzte Fassung, damit alles Übrige unverändert weiterarbeitet.
///
/// Mit `lab` stehen Helligkeit, a und b in den ersten drei Kanälen: L·2,55, a+128 und b+128.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PixelBuf {
    pub w: u32,
    pub h: u32,
    pub data: Buf<u8>,
    pub lo: Option<Buf<u8>>,
    pub fl: Option<Buf<f32>>,
    pub lab: bool,
    pub k: Option<Box<PixelBuf>>,
}

/// Eine Bildzeile zum Schreiben. Werte laufen von 0 bis 255, bei 16 Bit mit Nachkommastellen.
pub struct Row<'a> {
    pub hi: &'a mut [u8],
    pub lo: Option<&'a mut [u8]>,
    pub fl: Option<&'a mut [f32]>,
}
impl Row<'_> {
    pub fn len(&self) -> usize {
        self.hi.len() / 4
    }
    pub fn is_empty(&self) -> bool {
        self.hi.is_empty()
    }
    #[inline]
    pub fn px(&self, x: usize) -> [f32; 4] {
        let i = x * 4;
        if let Some(f) = &self.fl {
            return [f[i], f[i + 1], f[i + 2], f[i + 3]];
        }
        match &self.lo {
            None => [self.hi[i] as f32, self.hi[i + 1] as f32, self.hi[i + 2] as f32, self.hi[i + 3] as f32],
            Some(l) => [0, 1, 2, 3].map(|c| join(self.hi[i + c], l[i + c])),
        }
    }
    #[inline]
    pub fn put(&mut self, x: usize, c: [f32; 4]) {
        let i = x * 4;
        if let Some(f) = &mut self.fl {
            f[i..i + 4].copy_from_slice(&sane(c));
        }
        match &mut self.lo {
            None => (0..4).for_each(|j| self.hi[i + j] = (c[j] + 0.5) as u8),
            Some(l) => (0..4).for_each(|j| (self.hi[i + j], l[i + j]) = split(c[j])),
        }
    }
}
/// Hält Gleitkommawerte brauchbar: keine unendlichen oder negativen Werte, Deckkraft höchstens 255.
#[inline]
fn sane(c: [f32; 4]) -> [f32; 4] {
    let f = |v: f32| if v.is_finite() { v.clamp(0.0, 1e7) } else { 0.0 };
    [f(c[0]), f(c[1]), f(c[2]), f(c[3]).min(255.0)]
}
#[inline]
fn join(hi: u8, lo: u8) -> f32 {
    ((hi as u32) << 8 | lo as u32) as f32 / 257.0
}
#[inline]
fn split(v: f32) -> (u8, u8) {
    let n = (v * 257.0 + 0.5) as u16;
    ((n >> 8) as u8, n as u8)
}

impl PixelBuf {
    pub fn new(w: u32, h: u32) -> Self {
        Self { w, h, data: Buf::zeroed(w as usize * h as usize * 4), lo: None, fl: None, lab: false, k: None }
    }
    /// 8-Bit-Bild aus fertigen Bytes; die Länge muss stimmen.
    pub fn of(w: u32, h: u32, data: Vec<u8>) -> Self {
        debug_assert_eq!(data.len(), w as usize * h as usize * 4);
        Self { w, h, data: data.into(), lo: None, fl: None, lab: false, k: None }
    }
    pub fn filled(w: u32, h: u32, c: Rgba) -> Self {
        Self::of(w, h, c.repeat(w as usize * h as usize))
    }
    pub fn from_raw(w: u32, h: u32, data: Vec<u8>) -> Option<Self> {
        (data.len() == w as usize * h as usize * 4).then(|| Self::of(w, h, data))
    }
    /// Aus 16-Bit-Werten, vier je Pixel.
    pub fn from_u16(w: u32, h: u32, v: &[u16]) -> Option<Self> {
        if v.len() != w as usize * h as usize * 4 {
            return None;
        }
        let mut o = Self::of(w, h, v.iter().map(|v| (v >> 8) as u8).collect());
        o.lo = Some(v.iter().map(|v| *v as u8).collect());
        Some(o)
    }
    /// Aus Gleitkommawerten, vier je Pixel; 255 ist Weiß.
    pub fn from_f32(w: u32, h: u32, v: &[f32]) -> Option<Self> {
        if v.len() != w as usize * h as usize * 4 {
            return None;
        }
        let mut o = Self::new(w, h);
        o.set_depth(32);
        let n = w as usize * 4;
        o.rows(|y, r| (0..r.len()).for_each(|x| r.put(x, v[y * n + x * 4..][..4].try_into().unwrap_or_default())));
        Some(o)
    }
    /// Alle Werte als 16 Bit.
    pub fn to_u16(&self) -> Vec<u16> {
        match &self.lo {
            Some(l) => self.data.iter().zip(l).map(|(h, l)| (*h as u16) << 8 | *l as u16).collect(),
            None => self.data.iter().map(|v| *v as u16 * 257).collect(),
        }
    }
    /// Leeres Bild anderer Größe mit derselben Farbtiefe und denselben Kanälen.
    pub fn like(&self, w: u32, h: u32) -> Self {
        let mut o = Self::plane_like(self, w, h);
        o.k = self.k.as_ref().map(|k| Box::new(k.like(w, h)));
        o
    }
    /// Wie `like`, aber ohne den Schwarzkanal.
    pub fn plane_like(&self, w: u32, h: u32) -> Self {
        let mut o = Self::new(w, h);
        o.lo = self.lo.is_some().then(|| Buf::zeroed(o.data.len()));
        o.fl = self.fl.is_some().then(|| Buf::zeroed(o.data.len()));
        o.lab = self.lab;
        o
    }
    /// Mehr als 8 Bit je Kanal?
    pub fn deep(&self) -> bool {
        self.lo.is_some()
    }
    pub fn depth(&self) -> u8 {
        if self.fl.is_some() { 32 } else if self.lo.is_some() { 16 } else { 8 }
    }
    /// Stellt die Farbtiefe um: 8, 16 oder 32 Bit je Kanal. Zu helle Werte werden dabei auf Weiß begrenzt.
    pub fn set_depth(&mut self, depth: u8) {
        self.set_deep(depth > 8);
        if depth == 32 && self.fl.is_none() {
            let mut f = Buf::<f32>::zeroed(self.data.len());
            f.par_chunks_mut(4).enumerate().with_min_len(4096).for_each(|(i, p)| p.copy_from_slice(&self.at(i * 4)));
            self.fl = Some(f);
        } else if depth != 32 {
            self.fl = None;
        }
        if let Some(k) = &mut self.k {
            k.set_depth(depth);
        }
    }
    /// Hellster Farbwert; über 255 nur bei 32 Bit möglich.
    pub fn peak(&self) -> f32 {
        self.fl.as_ref().map_or(255.0, |f| f.par_chunks(4096).map(|c| c.iter().copied().fold(0.0, f32::max)).reduce(|| 0.0, f32::max))
    }
    /// Sind überall alle drei Farbkanäle gleich?
    pub fn is_grey(&self) -> bool {
        let f = |d: &[u8]| d.par_chunks(1 << 16).all(|c| c.chunks_exact(4).all(|p| p[0] == p[1] && p[1] == p[2]));
        f(&self.data) && self.lo.as_deref().is_none_or(f)
    }
    /// Stellt die Farbtiefe um: 8 oder 16 Bit je Kanal.
    pub fn set_deep(&mut self, deep: bool) {
        if deep && self.lo.is_none() {
            self.lo = Some(self.data.clone());
        } else if let (false, Some(l)) = (deep, &self.lo) {
            self.data.par_iter_mut().with_min_len(65536).zip(l.par_iter()).for_each(|(h, l)| *h = (join(*h, *l) + 0.5) as u8);
            self.lo = None;
        }
        if !deep {
            self.fl = None;
        }
        if let Some(k) = &mut self.k {
            k.set_deep(deep);
        }
    }
    /// Speicherbedarf in Bytes.
    pub fn bytes(&self) -> usize {
        self.data.len() + self.lo.as_ref().map_or(0, |l| l.len()) + self.fl.as_ref().map_or(0, |f| f.len() * 4) + self.k.as_ref().map_or(0, |k| k.bytes())
    }
    /// Führt eine Berechnung auf den Farben und, falls vorhanden, genauso auf Schwarz aus.
    pub fn each(&self, f: &dyn Fn(&PixelBuf) -> PixelBuf) -> PixelBuf {
        let mut o = f(self);
        o.k = self.k.as_ref().map(|k| Box::new(f(k)));
        o
    }
    /// Alle Zeilen parallel bearbeiten.
    pub fn rows(&mut self, f: impl Fn(usize, &mut Row) + Sync) {
        let n = self.w as usize * 4;
        if n == 0 {
            return;
        }
        match (&mut self.lo, &mut self.fl) {
            (Some(l), Some(fl)) => self.data.par_chunks_mut(n).zip(l.par_chunks_mut(n)).zip(fl.par_chunks_mut(n)).enumerate().for_each(|(y, ((hi, lo), fl))| f(y, &mut Row { hi, lo: Some(lo), fl: Some(fl) })),
            (Some(l), None) => self.data.par_chunks_mut(n).zip(l.par_chunks_mut(n)).enumerate().for_each(|(y, (hi, lo))| f(y, &mut Row { hi, lo: Some(lo), fl: None })),
            (None, _) => self.data.par_chunks_mut(n).enumerate().for_each(|(y, hi)| f(y, &mut Row { hi, lo: None, fl: None })),
        }
    }
    /// Alle Zeilen zum Schreiben, jeweils mit der passenden Zeile des Schwarzkanals.
    pub fn planes(&mut self) -> Vec<(Row<'_>, Option<Row<'_>>)> {
        self.planes_in(0..self.h as usize).into_iter().map(|r| r.1).collect()
    }
    /// Wie `planes`, aber nur die Zeilen eines Bereichs, jeweils mit ihrer Nummer.
    pub fn planes_in(&mut self, r: std::ops::Range<usize>) -> Vec<(usize, (Row<'_>, Option<Row<'_>>))> {
        fn rows<'a>(d: &'a mut [u8], l: &'a mut Option<Buf<u8>>, f: &'a mut Option<Buf<f32>>, n: usize, r: &std::ops::Range<usize>) -> Vec<Row<'a>> {
            let at = r.start * n..r.end * n;
            let mut l = l.as_mut().map(|l| l[at.clone()].chunks_mut(n));
            let mut f = f.as_mut().map(|f| f[at.clone()].chunks_mut(n));
            d[at].chunks_mut(n).map(|hi| Row { hi, lo: l.as_mut().and_then(Iterator::next), fl: f.as_mut().and_then(Iterator::next) }).collect()
        }
        if self.w == 0 {
            return vec![];
        }
        let n = self.w as usize * 4;
        let main = rows(&mut self.data, &mut self.lo, &mut self.fl, n, &r);
        let mut dark = self.k.as_mut().map(|k| rows(&mut k.data, &mut k.lo, &mut k.fl, n, &r).into_iter());
        r.zip(main).map(|(y, a)| (y, (a, dark.as_mut().and_then(Iterator::next)))).collect()
    }
    pub fn rect(&self) -> IRect {
        IRect::from_size(0, 0, self.w, self.h)
    }
    #[inline]
    pub fn idx(&self, x: u32, y: u32) -> usize {
        (y as usize * self.w as usize + x as usize) * 4
    }
    #[inline]
    fn inside(&self, x: i32, y: i32) -> bool {
        x >= 0 && y >= 0 && x < self.w as i32 && y < self.h as i32
    }
    #[inline]
    pub fn get(&self, x: i32, y: i32) -> Rgba {
        if !self.inside(x, y) {
            return [0; 4];
        }
        let i = self.idx(x as u32, y as u32);
        [self.data[i], self.data[i + 1], self.data[i + 2], self.data[i + 3]]
    }
    /// Genauer Wert, 0 bis 255 mit Nachkommastellen.
    #[inline]
    pub fn px(&self, x: i32, y: i32) -> [f32; 4] {
        if !self.inside(x, y) {
            return [0.0; 4];
        }
        self.at(self.idx(x as u32, y as u32))
    }
    /// Wie `px`, aber über die Stelle in `data`.
    #[inline]
    pub fn at(&self, i: usize) -> [f32; 4] {
        if let Some(f) = &self.fl {
            return [f[i], f[i + 1], f[i + 2], f[i + 3]];
        }
        let d = &self.data[i..i + 4];
        match &self.lo {
            None => [d[0] as f32, d[1] as f32, d[2] as f32, d[3] as f32],
            Some(l) => {
                let l = &l[i..i + 4];
                [join(d[0], l[0]), join(d[1], l[1]), join(d[2], l[2]), join(d[3], l[3])]
            }
        }
    }
    /// Wie `px`, aber Koordinaten außerhalb werden auf den Rand gezogen.
    #[inline]
    pub fn px_clamped(&self, x: i32, y: i32) -> [f32; 4] {
        self.px(x.clamp(0, self.w as i32 - 1), y.clamp(0, self.h as i32 - 1))
    }
    #[inline]
    pub fn put(&mut self, x: i32, y: i32, c: [f32; 4]) {
        if self.inside(x, y) {
            let i = self.idx(x as u32, y as u32);
            if let Some(f) = &mut self.fl {
                f[i..i + 4].copy_from_slice(&sane(c));
            }
            match &mut self.lo {
                None => (0..4).for_each(|j| self.data[i + j] = (c[j] + 0.5) as u8),
                Some(l) => (0..4).for_each(|j| (self.data[i + j], l[i + j]) = split(c[j])),
            }
        }
    }
    /// Schwarzwert einer Stelle, umgekehrt; ohne Schwarzkanal „keine Farbe“.
    #[inline]
    pub fn black(&self, x: i32, y: i32) -> f32 {
        self.k.as_ref().map_or(255.0, |k| k.px(x, y)[0])
    }
    #[inline]
    pub fn get_clamped(&self, x: i32, y: i32) -> Rgba {
        self.get(x.clamp(0, self.w as i32 - 1), y.clamp(0, self.h as i32 - 1))
    }
    #[inline]
    pub fn set(&mut self, x: i32, y: i32, c: Rgba) {
        if self.inside(x, y) {
            let i = self.idx(x as u32, y as u32);
            self.data[i..i + 4].copy_from_slice(&c);
            if let Some(l) = &mut self.lo {
                l[i..i + 4].copy_from_slice(&c);
            }
            if let Some(f) = &mut self.fl {
                f[i..i + 4].copy_from_slice(&c.map(f32::from));
            }
        }
    }
    /// Ausschnitt; Bereiche außerhalb bleiben transparent.
    pub fn crop(&self, r: IRect) -> PixelBuf {
        let mut out = self.like(r.w() as u32, r.h() as u32);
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
            if let Some(l) = &mut self.lo {
                l[d..d + n].copy_from_slice(&src.lo.as_ref().unwrap_or(&src.data)[s..s + n]);
            }
            if let Some(f) = &mut self.fl {
                match &src.fl {
                    Some(q) => f[d..d + n].copy_from_slice(&q[s..s + n]),
                    None => (0..n).step_by(4).for_each(|i| f[d + i..d + i + 4].copy_from_slice(&src.at(s + i))),
                }
            }
        }
        if let (Some(k), Some(s)) = (&mut self.k, &src.k) {
            k.blit(s, x, y);
        }
    }
    /// Ändert die Deckkraft jedes Pixels, bei CMYK auch im Schwarzkanal.
    pub fn map_alpha(&mut self, f: &(dyn Fn(i32, i32, f32) -> f32 + Sync)) {
        self.rows(|y, r| {
            for x in 0..r.len() {
                let mut p = r.px(x);
                if p[3] > 0.0 {
                    p[3] = f(x as i32, y as i32, p[3]);
                    r.put(x, p);
                }
            }
        });
        if let Some(k) = &mut self.k {
            k.map_alpha(f);
        }
    }
    /// Kleinstes Rechteck um alle nicht vollständig transparenten Pixel.
    pub fn content_bounds(&self) -> IRect {
        if self.w == 0 {
            return IRect::EMPTY;
        }
        let none = IRect::new(i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        let grow = |a: IRect, b: IRect| IRect::new(a.x0.min(b.x0), a.y0.min(b.y0), a.x1.max(b.x1), a.y1.max(b.y1));
        let least = ((1 << 18) / self.w as usize).max(1);
        let line = |(y, row): (usize, &[u8])| {
            let Some(a) = row.chunks_exact(4).position(|p| p[3] != 0) else { return none };
            let b = row.chunks_exact(4).rposition(|p| p[3] != 0).unwrap_or(a);
            IRect::new(a as i32, y as i32, b as i32 + 1, y as i32 + 1)
        };
        let r = self.data.par_chunks_exact(self.w as usize * 4).enumerate().with_min_len(least).map(line).reduce(|| none, grow);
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
            let p = if clamp { self.px_clamped(x0 + dx, y0 + dy) } else { self.px(x0 + dx, y0 + dy) };
            let a = p[3] * wt;
            acc[0] += p[0] * a;
            acc[1] += p[1] * a;
            acc[2] += p[2] * a;
            acc[3] += a;
        }
        if acc[3] > 0.0 {
            [acc[0] / acc[3], acc[1] / acc[3], acc[2] / acc[3], acc[3]]
        } else {
            [0.0; 4]
        }
    }
    /// Ordnet Pixel um: `f` nennt zu jeder Zielstelle die Quelle.
    fn remap(&self, w: u32, h: u32, f: impl Fn(u32, u32) -> (u32, u32) + Sync + Copy) -> PixelBuf {
        let mut o = self.like(w, h);
        o.rows(|y, r| {
            for x in 0..w as usize {
                let (sx, sy) = f(x as u32, y as u32);
                let s = self.idx(sx, sy);
                r.hi[x * 4..x * 4 + 4].copy_from_slice(&self.data[s..s + 4]);
                if let (Some(d), Some(l)) = (&mut r.lo, &self.lo) {
                    d[x * 4..x * 4 + 4].copy_from_slice(&l[s..s + 4]);
                }
                if let (Some(d), Some(l)) = (&mut r.fl, &self.fl) {
                    d[x * 4..x * 4 + 4].copy_from_slice(&l[s..s + 4]);
                }
            }
        });
        o.k = self.k.as_ref().map(|k| Box::new(k.remap(w, h, f)));
        o
    }
    pub fn flip_h(&self) -> PixelBuf {
        self.remap(self.w, self.h, |x, y| (self.w - 1 - x, y))
    }
    pub fn flip_v(&self) -> PixelBuf {
        self.remap(self.w, self.h, |x, y| (x, self.h - 1 - y))
    }
    /// Dreht um 90° im Uhrzeigersinn.
    pub fn rot90(&self) -> PixelBuf {
        self.remap(self.h, self.w, |x, y| (y, self.h - 1 - x))
    }
}

/// Graustufenmaske, 0 = verdeckt, 255 = sichtbar.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mask {
    pub w: u32,
    pub h: u32,
    pub data: Buf<u8>,
}

impl Mask {
    pub fn new(w: u32, h: u32, v: u8) -> Self {
        let n = w as usize * h as usize;
        Self { w, h, data: if v == 0 { Buf::zeroed(n) } else { vec![v; n].into() } }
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
        PixelBuf::of(self.w, self.h, self.data.iter().flat_map(|v| [*v, *v, *v, 255]).collect())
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

/// Wie `luma`, für genaue Werte.
#[inline]
pub fn lumaf(p: [f32; 4]) -> f32 {
    (p[0] * 77.0 + p[1] * 150.0 + p[2] * 29.0) / 256.0
}

/// Farbe zum Malen und Füllen in den Werten des Dokuments, 0 bis 255. `k` ist Schwarz, umgekehrt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tint {
    pub px: [f32; 4],
    pub k: f32,
}
impl Tint {
    /// Dieselbe Farbe, wie sie im Schwarzkanal steht.
    pub fn black(self) -> [f32; 4] {
        [self.k, self.k, self.k, self.px[3]]
    }
}
impl From<Rgba> for Tint {
    fn from(c: Rgba) -> Self {
        Self { px: c.map(f32::from), k: 255.0 }
    }
}
