//! Indizierte Farben mit Farbtabelle, Bitmap mit reinem Schwarz und Weiß, Überfüllung für den Druck.

use crate::buffer::{PixelBuf, lumaf};
use crate::color::{self, ColorSetup, Mode};
use crate::compose::Compositor;
use crate::document::{Document, Layer};
use crate::transform::{Resample, resample};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub type Rgb = [u8; 3];

/// Die einzigen Farben, die ein Bild enthalten darf.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Table {
    pub colors: Vec<Rgb>,
    /// Nur Schwarz und Weiß.
    #[serde(default)]
    pub bitmap: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    /// Aus den Farben des Bildes berechnet.
    Adaptive,
    /// Gleichmäßig über alle Farben verteilt.
    Uniform,
    /// Die 216 Farben früher Bildschirme.
    Web,
    Grays,
    /// Vorgegebene Farben.
    Custom,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Dither {
    None,
    Diffusion,
    Pattern,
    Noise,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Dot {
    Round,
    Diamond,
    Line,
    Square,
    Cross,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Screen {
    Threshold,
    Pattern,
    Diffusion,
    /// Druckraster: Linien je Zoll, Winkel in Grad, Form der Punkte.
    Halftone { lpi: f32, angle: f32, dot: Dot },
}

#[rustfmt::skip]
const BAYER: [u8; 64] = [
     0, 32,  8, 40,  2, 34, 10, 42,
    48, 16, 56, 24, 50, 18, 58, 26,
    12, 44,  4, 36, 14, 46,  6, 38,
    60, 28, 52, 20, 62, 30, 54, 22,
     3, 35, 11, 43,  1, 33,  9, 41,
    51, 19, 59, 27, 49, 17, 57, 25,
    15, 47,  7, 39, 13, 45,  5, 37,
    63, 31, 55, 23, 61, 29, 53, 21,
];
fn bayer(x: usize, y: usize) -> f32 {
    (BAYER[(y % 8) * 8 + x % 8] as f32 + 0.5) / 64.0
}
/// Abstand zweier Farben, gewichtet nach der Empfindlichkeit des Auges.
fn far(a: [f32; 3], b: [f32; 3]) -> f32 {
    let r = (a[0] + b[0]) / 510.0;
    let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    (2.0 + r) * d[0] * d[0] + 4.0 * d[1] * d[1] + (3.0 - r) * d[2] * d[2]
}

/// Sucht die nächste Farbe und merkt sich die Antworten.
struct Finder<'a> {
    colors: &'a [Rgb],
    seen: HashMap<Rgb, u8>,
}
impl Finder<'_> {
    fn at(&mut self, c: Rgb) -> u8 {
        let colors = self.colors;
        *self.seen.entry(c).or_insert_with(|| {
            let v = c.map(f32::from);
            let best = colors.iter().enumerate().map(|(i, k)| (i, far(v, k.map(f32::from)))).min_by(|a, b| a.1.total_cmp(&b.1));
            best.map_or(0, |b| b.0 as u8)
        })
    }
}

impl Table {
    pub fn bitmap() -> Table {
        Table { colors: vec![[0; 3], [255; 3]], bitmap: true }
    }
    fn finder(&self) -> Finder<'_> {
        Finder { colors: &self.colors, seen: HashMap::new() }
    }
    /// Zieht jede Farbe auf die nächste der Tabelle. Halb durchsichtiges wird ganz oder gar nicht sichtbar.
    pub fn snap(&self, p: &mut PixelBuf) {
        if self.colors.is_empty() || p.w == 0 {
            return;
        }
        p.set_depth(8);
        let w = p.w as usize * 4;
        p.data.par_chunks_mut(w * 16).for_each(|rows| {
            let mut f = self.finder();
            for c in rows.chunks_exact_mut(4) {
                if c[3] < 128 {
                    c[3] = 0;
                    continue;
                }
                let k = self.colors[f.at([c[0], c[1], c[2]]) as usize];
                c.copy_from_slice(&[k[0], k[1], k[2], 255]);
            }
        });
    }
    /// Enthält das Bild ausschließlich Farben der Tabelle?
    pub fn fits(&self, p: &PixelBuf) -> bool {
        let set: std::collections::HashSet<Rgb> = self.colors.iter().copied().collect();
        p.depth() == 8 && p.data.par_chunks(1 << 14).all(|c| c.chunks_exact(4).all(|c| c[3] == 0 || c[3] == 255 && set.contains(&[c[0], c[1], c[2]])))
    }
    /// Nummer jedes Pixels; durchsichtige Stellen bekommen `clear`.
    pub fn index(&self, p: &PixelBuf, clear: u8) -> Vec<u8> {
        let mut out = vec![0; p.w as usize * p.h as usize];
        let w = (p.w as usize).max(1) * 16;
        out.par_chunks_mut(w).zip(p.data.par_chunks(w * 4)).for_each(|(o, c)| {
            let mut f = self.finder();
            for (o, c) in o.iter_mut().zip(c.chunks_exact(4)) {
                *o = if c[3] < 128 { clear } else { f.at([c[0], c[1], c[2]]) };
            }
        });
        out
    }

    /// Stellt eine Tabelle mit höchstens `count` Farben zusammen.
    pub fn make(source: Source, count: usize, p: &PixelBuf, custom: &[Rgb]) -> Table {
        let n = count.clamp(2, 256);
        let step = |i: usize, k: usize| (i * 255 / (k - 1).max(1)) as u8;
        let colors = match source {
            Source::Adaptive => adaptive(p, n),
            Source::Grays => (0..n).map(|i| [step(i, n); 3]).collect(),
            Source::Web => (0..216).map(|i| [step(i / 36, 6), step(i / 6 % 6, 6), step(i % 6, 6)]).collect(),
            Source::Uniform => {
                // Grün sieht man am genauesten, es bekommt zuerst eine Stufe mehr.
                let mut k = [1usize; 3];
                loop {
                    let next = [1, 0, 2].into_iter().filter(|i| k[*i] <= *k.iter().min().unwrap_or(&1)).find(|i| k.iter().product::<usize>() / k[*i] * (k[*i] + 1) <= n);
                    match next {
                        Some(i) => k[i] += 1,
                        None => break,
                    }
                }
                let mid = |i: usize, k: usize| if k == 1 { 128 } else { step(i, k) };
                (0..k[0]).flat_map(|r| (0..k[1]).flat_map(move |g| (0..k[2]).map(move |b| [mid(r, k[0]), mid(g, k[1]), mid(b, k[2])]))).collect()
            }
            Source::Custom => {
                let mut v: Vec<Rgb> = vec![];
                custom.iter().for_each(|c| if !v.contains(c) && v.len() < 256 { v.push(*c) });
                if v.is_empty() { vec![[0; 3], [255; 3]] } else { v }
            }
        };
        Table { colors, bitmap: false }
    }
    /// Verteilt die Farben der Tabelle auf das Bild; `amount` von 0 bis 1 dämpft die Streuung.
    pub fn dither(&self, p: &PixelBuf, how: Dither, amount: f32) -> PixelBuf {
        let mut o = p.clone();
        o.set_depth(8);
        // Mittlerer Abstand der Tabellenfarben, damit Muster und Rauschen dazu passen.
        let spread = 255.0 / (self.colors.len() as f32).cbrt().max(1.5) * amount;
        match how {
            Dither::None => {}
            Dither::Pattern | Dither::Noise => o.rows(|y, r| {
                for x in 0..r.len() {
                    let c = r.px(x);
                    let t = if how == Dither::Pattern { bayer(x, y) } else { crate::filters::rnd(x as i32, y as i32, 11) } - 0.5;
                    r.put(x, [c[0] + t * spread, c[1] + t * spread, c[2] + t * spread, c[3]].map(|v| v.clamp(0.0, 255.0)));
                }
            }),
            Dither::Diffusion => {
                let mut f = self.finder();
                let colors = &self.colors;
                diffuse(&mut o, amount, &mut |c| colors[f.at(c.map(|v| (v + 0.5).clamp(0.0, 255.0) as u8)) as usize].map(f32::from));
            }
        }
        self.snap(&mut o);
        o
    }
}

/// Reicht den Fehler jedes Pixels an seine Nachbarn weiter, abwechselnd von links und von rechts.
fn diffuse(p: &mut PixelBuf, amount: f32, pick: &mut dyn FnMut([f32; 3]) -> [f32; 3]) {
    let (w, h) = (p.w as usize, p.h as usize);
    let mut rows = [vec![[0f32; 3]; w + 2], vec![[0f32; 3]; w + 2]];
    for y in 0..h {
        let ltr = y % 2 == 0;
        for i in 0..w {
            let x = if ltr { i } else { w - 1 - i };
            let at = (y * w + x) * 4;
            if p.data[at + 3] < 128 {
                continue;
            }
            let e = rows[0][x + 1];
            let c = [0, 1, 2].map(|k| p.data[at + k] as f32 + e[k]);
            let n = pick(c);
            let d = [0, 1, 2].map(|k| (c[k] - n[k]).clamp(-255.0, 255.0) * amount / 16.0);
            let (fw, bk) = if ltr { (x + 2, x) } else { (x, x + 2) };
            for k in 0..3 {
                rows[0][fw][k] += d[k] * 7.0;
                rows[1][bk][k] += d[k] * 3.0;
                rows[1][x + 1][k] += d[k] * 5.0;
                rows[1][fw][k] += d[k];
                p.data[at + k] = n[k] as u8;
            }
        }
        rows.swap(0, 1);
        rows[1].fill([0.0; 3]);
    }
}

/// Farben, die das Bild am besten wiedergeben: erst teilen, dann mitteln.
fn adaptive(p: &PixelBuf, n: usize) -> Vec<Rgb> {
    let mut hist: HashMap<Rgb, (u32, [u32; 3])> = HashMap::new();
    let mut exact: HashMap<Rgb, u32> = HashMap::new();
    for c in p.data.chunks_exact(4).filter(|c| c[3] >= 128) {
        let e = hist.entry([c[0] >> 3, c[1] >> 2, c[2] >> 3]).or_default();
        e.0 += 1;
        (0..3).for_each(|k| e.1[k] = e.1[k].saturating_add(c[k] as u32));
        if exact.len() <= n {
            *exact.entry([c[0], c[1], c[2]]).or_default() += 1;
        }
    }
    if exact.len() <= n {
        // Passt alles hinein, bleibt jede Farbe genau erhalten.
        let mut v: Vec<Rgb> = exact.into_keys().collect();
        v.sort_unstable();
        return if v.is_empty() { vec![[0; 3], [255; 3]] } else { v };
    }
    let mut all: Vec<([f32; 3], f32)> = hist.into_values().map(|(c, s)| (s.map(|v| v as f32 / c as f32), c as f32)).collect();
    all.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    // Wertet Streuung mal Häufigkeit: Die unruhigste Schachtel wird geteilt.
    let score = |b: &[([f32; 3], f32)]| {
        let s: f32 = b.iter().map(|c| c.1).sum();
        let m = [0, 1, 2].map(|k| b.iter().map(|c| c.0[k] * c.1).sum::<f32>() / s);
        let v = [0, 1, 2].map(|k| b.iter().map(|c| (c.0[k] - m[k]).powi(2) * c.1).sum::<f32>() * [2.5, 4.0, 2.0][k]);
        let k = (0..3).max_by(|a, b| v[*a].total_cmp(&v[*b])).unwrap_or(0);
        (v[k], k, m)
    };
    let mut boxes = vec![(score(&all), all.clone())];
    while boxes.len() < n {
        let Some(i) = (0..boxes.len()).filter(|i| boxes[*i].1.len() > 1).max_by(|a, b| boxes[*a].0.0.total_cmp(&boxes[*b].0.0)) else { break };
        let ((_, k, m), mut b) = boxes.swap_remove(i);
        b.sort_by(|x, y| x.0[k].total_cmp(&y.0[k]));
        let at = b.partition_point(|c| c.0[k] <= m[k]).clamp(1, b.len() - 1);
        let r = b.split_off(at);
        boxes.push((score(&b), b));
        boxes.push((score(&r), r));
    }
    let mut c: Vec<[f32; 3]> = boxes.iter().map(|b| b.0.2).collect();
    for _ in 0..6 {
        let near: Vec<usize> = all.par_iter().map(|v| (0..c.len()).min_by(|a, b| far(v.0, c[*a]).total_cmp(&far(v.0, c[*b]))).unwrap_or(0)).collect();
        let mut sum = vec![([0f32; 3], 0f32); c.len()];
        for (v, i) in all.iter().zip(near) {
            (0..3).for_each(|k| sum[i].0[k] += v.0[k] * v.1);
            sum[i].1 += v.1;
        }
        for (c, s) in c.iter_mut().zip(sum) {
            if s.1 > 0.0 {
                *c = s.0.map(|v| v / s.1);
            }
        }
    }
    let mut v: Vec<Rgb> = c.into_iter().map(|c| c.map(|v| (v + 0.5) as u8)).collect();
    v.sort_by_key(|c| c[0] as u32 * 3 + c[1] as u32 * 6 + c[2] as u32);
    v.dedup();
    v
}

impl ColorSetup {
    pub fn is_bitmap(&self) -> bool {
        self.table.as_ref().is_some_and(|t| t.bitmap)
    }
}

impl Document {
    fn one_layer(&mut self, p: PixelBuf, table: Table, mode: Mode, name: &str) {
        self.depth = 8;
        self.color = ColorSetup { mode, table: Some(table), ..Default::default() };
        self.layers = vec![Layer::raster(name, p, 0, 0)];
        self.select_layer(self.layers[0].id);
        self.settle();
    }
    /// Das ganze Bild in sRGB mit 8 Bit, Grundlage beider Umwandlungen.
    pub fn plain(&self, comp: &Compositor) -> PixelBuf {
        let (p, setup) = comp.output(self);
        let mut p = setup.out(&p, &color::srgb(), color::Intent::Perceptual);
        p.k = None;
        p.set_depth(8);
        p
    }
    /// Wandelt in indizierte Farben um. Alle Ebenen werden dabei zu einer.
    pub fn to_indexed(&mut self, comp: &Compositor, table: Table, how: Dither, amount: f32, name: &str) {
        let p = table.dither(&self.plain(comp), how, amount);
        self.one_layer(p, table, Mode::Rgb, name);
    }
    /// Wandelt in reines Schwarz und Weiß um, auf Wunsch mit anderer Auflösung.
    pub fn to_bitmap(&mut self, comp: &Compositor, dpi: f32, how: Screen, name: &str) {
        let mut p = self.plain(comp);
        crate::ops::on_matte(&mut p, [255u8; 4].into());
        let k = dpi / self.dpi.max(1.0);
        let size = [p.w, p.h].map(|v| ((v as f32 * k).round() as u32).max(1));
        if size != [p.w, p.h] && crate::document::size_ok(size[0], size[1]) {
            p = resample(&p, size[0], size[1], Resample::Bilinear);
            self.move_extras(&crate::transform::affine([k, 0.0, 0.0, k, 0.0, 0.0]));
            (self.width, self.height, self.dpi) = (size[0], size[1], dpi);
            self.selection = None;
            self.channels.clear();
        }
        p.rows(|_, r| {
            for x in 0..r.len() {
                let l = lumaf(r.px(x));
                r.put(x, [l, l, l, 255.0]);
            }
        });
        match how {
            Screen::Threshold => {}
            Screen::Diffusion => diffuse(&mut p, 1.0, &mut |c| if c[0] >= 127.5 { [255.0; 3] } else { [0.0; 3] }),
            Screen::Pattern => p.rows(|y, r| {
                for x in 0..r.len() {
                    let v = if r.px(x)[0] / 255.0 > bayer(x, y) { 255.0 } else { 0.0 };
                    r.put(x, [v, v, v, 255.0]);
                }
            }),
            Screen::Halftone { lpi, angle, dot } => {
                let cell = (dpi / lpi.max(1.0)).max(2.0);
                let (s, c) = angle.to_radians().sin_cos();
                p.rows(|y, r| {
                    for x in 0..r.len() {
                        let (fx, fy) = ((x as f32 + 0.5) / cell, (y as f32 + 0.5) / cell);
                        let (u, v) = ((fx * c + fy * s).rem_euclid(1.0) - 0.5, (fy * c - fx * s).rem_euclid(1.0) - 0.5);
                        let v = if r.px(x)[0] / 255.0 > dot_at(dot, u, v) { 255.0 } else { 0.0 };
                        r.put(x, [v, v, v, 255.0]);
                    }
                });
            }
        }
        self.one_layer(p, Table::bitmap(), Mode::Gray, name);
    }
    /// Tauscht die Farbtabelle aus. Farben gleicher Nummer ersetzen einander.
    pub fn recolor(&mut self, new: Vec<Rgb>) -> bool {
        let Some(t) = self.color.table.clone().filter(|t| !t.bitmap && !new.is_empty()) else { return false };
        for l in &mut self.layers {
            l.walk_mut(&mut |l| {
                if l.is_raster() && l.pixels.w > 0 {
                    let i = t.index(&l.pixels, 0);
                    let p = std::sync::Arc::make_mut(&mut l.pixels);
                    for (c, i) in p.data.chunks_exact_mut(4).zip(i) {
                        let k = new.get(i as usize).copied().unwrap_or(new[0]);
                        c[..3].copy_from_slice(&k);
                    }
                }
            });
        }
        self.color.table = Some(Table { colors: new, bitmap: false });
        true
    }
    /// Zurück zu gewöhnlichen Farben; das Bild ändert sich nicht.
    pub fn free_colors(&mut self) {
        self.color.table = None;
    }

    /// Überfüllung: Hellere Druckfarben reichen um `px` unter die dunkleren, damit beim Druck keine Blitzer entstehen.
    pub fn trap(&mut self, comp: &Compositor, px: u32, name: &str) -> bool {
        if !self.color.is_cmyk() || px == 0 {
            return false;
        }
        let p = comp.flatten(self);
        let n = trapped(&p, px.min(20) as i32);
        self.layers = vec![Layer::raster(name, n, 0, 0)];
        self.select_layer(self.layers[0].id);
        true
    }
}

/// Schwelle innerhalb einer Rasterzelle, `u` und `v` von −0,5 bis 0,5.
fn dot_at(d: Dot, u: f32, v: f32) -> f32 {
    use std::f32::consts::TAU;
    match d {
        Dot::Round => 0.5 - ((u * TAU).cos() + (v * TAU).cos()) / 4.0 * 0.98,
        Dot::Diamond => u.abs() + v.abs(),
        Dot::Line => v.abs() * 2.0,
        Dot::Square => u.abs().max(v.abs()) * 2.0,
        Dot::Cross => u.abs().min(v.abs()) * 4.0,
    }
    .clamp(0.004, 0.996)
}

fn trapped(p: &PixelBuf, r: i32) -> PixelBuf {
    // Farbauftrag je Pixel: Cyan, Magenta, Gelb, Schwarz, dazu die Dichte.
    let ink = |x: i32, y: i32| {
        let c = p.px_clamped(x, y);
        let k = p.k.as_ref().map_or(255.0, |k| k.px_clamped(x, y)[0]);
        let v = [255.0 - c[0], 255.0 - c[1], 255.0 - c[2], 255.0 - k];
        (v, v[0] * 0.61 + v[1] * 0.76 + v[2] * 0.16 + v[3] * 1.7)
    };
    let mut o = p.clone();
    let deep = 8.0;
    o.rows(|y, row| {
        for x in 0..row.len() {
            let (xi, yi) = (x as i32, y as i32);
            let (own, dense) = ink(xi, yi);
            let mut v = own;
            for dy in -r..=r {
                for dx in -r..=r {
                    if dx * dx + dy * dy > r * r || (dx, dy) == (0, 0) {
                        continue;
                    }
                    let (q, d) = ink(xi + dx, yi + dy);
                    // Etwa gleich dunkle Farben überlappen beide ein wenig, sonst wächst nur die hellere.
                    if d < dense * 1.08 + deep {
                        (0..3).for_each(|i| v[i] = v[i].max(q[i]));
                    }
                }
            }
            if v != own {
                row.put(x, [255.0 - v[0], 255.0 - v[1], 255.0 - v[2], row.px(x)[3]]);
            }
        }
    });
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp() -> PixelBuf {
        let mut p = PixelBuf::new(96, 32);
        for y in 0..32 {
            for x in 0..96 {
                let v = (x * 255 / 95) as u8;
                p.set(x, y, [v, 255 - v, 128, 255]);
            }
        }
        p
    }
    #[test]
    fn tables_hold_exact_colors_and_dither_keeps_the_mean() {
        let p = ramp();
        let t = Table::make(Source::Adaptive, 96, &p, &[]);
        assert_eq!(t.colors.len(), 96);
        assert_eq!(t.dither(&p, Dither::None, 1.0).data, p.data);
        let t = Table::make(Source::Adaptive, 8, &p, &[]);
        assert_eq!(t.colors.len(), 8);
        assert_eq!(Table::make(Source::Web, 9, &p, &[]).colors.len(), 216);
        for n in [2, 8, 27, 64, 100, 256] {
            let c = Table::make(Source::Uniform, n, &p, &[]).colors.len();
            assert!(c <= n && c * 2 >= n, "{n}: {c}");
        }
        let bw = Table::bitmap();
        for how in [Dither::Diffusion, Dither::Pattern, Dither::Noise] {
            let g = PixelBuf::filled(64, 64, [90, 90, 90, 255]);
            let q = bw.dither(&g, how, 1.0);
            assert!(bw.fits(&q));
            if how == Dither::Diffusion {
                let m = q.data.chunks_exact(4).map(|c| c[0] as f32).sum::<f32>() / 4096.0;
                assert!((m - 90.0).abs() < 4.0, "{m}");
            }
        }
    }
    #[test]
    fn indexed_documents_only_know_their_colors() {
        let c = Compositor::default();
        let mut d = Document::from_layers(96, 32, 72.0, vec![Layer::raster("a", ramp(), 0, 0)]);
        d.to_indexed(&c, Table::make(Source::Adaptive, 5, &ramp(), &[]), Dither::Diffusion, 1.0, "Bild");
        let t = d.color.table.clone().unwrap();
        assert!(t.fits(&d.layers[0].pixels));
        // Neu Gemaltes rastet auf die Tabelle ein.
        std::sync::Arc::make_mut(&mut d.layers[0].pixels).set(3, 3, [1, 2, 3, 255]);
        d.settle();
        assert!(t.fits(&d.layers[0].pixels));
        let mut new = t.colors.clone();
        new[0] = [9, 9, 9];
        assert!(d.recolor(new));
        assert!(d.layers[0].pixels.data.chunks_exact(4).any(|c| c[..3] == [9, 9, 9]));
    }
    #[test]
    fn halftone_follows_the_tone() {
        let c = Compositor::default();
        for dot in [Dot::Round, Dot::Diamond, Dot::Line, Dot::Square, Dot::Cross] {
            let mut last = -1.0;
            for v in [40u8, 128, 215] {
                let mut d = Document::from_layers(100, 100, 300.0, vec![Layer::raster("a", PixelBuf::filled(100, 100, [v, v, v, 255]), 0, 0)]);
                d.to_bitmap(&c, 600.0, Screen::Halftone { lpi: 60.0, angle: 45.0, dot }, "Bild");
                assert_eq!((d.width, d.dpi), (200, 600.0));
                let m = d.layers[0].pixels.data.chunks_exact(4).filter(|c| c[0] == 255).count() as f32 / 40000.0;
                assert!(m > last + 0.05, "{dot:?} {v}: {m}");
                last = m;
            }
        }
    }
    #[test]
    fn trapping_spreads_the_lighter_ink() {
        let c = Compositor::default();
        let mut d = Document::from_layers(40, 10, 300.0, vec![Layer::raster("a", PixelBuf::new(40, 10), 0, 0)]);
        d.convert_profile(color::default_for(Mode::Cmyk), color::Intent::Relative);
        let p = std::sync::Arc::make_mut(&mut d.layers[0].pixels);
        for y in 0..10 {
            for x in 0..40 {
                // Links reines Gelb, rechts reines Schwarz.
                let l = x < 20;
                p.put(x, y, [255.0, 255.0, if l { 0.0 } else { 255.0 }, 255.0]);
                p.k.as_mut().unwrap().put(x, y, if l { [255.0; 4] } else { [0.0, 0.0, 0.0, 255.0] });
            }
        }
        assert!(d.trap(&c, 2, "Bild"));
        let p = &d.layers[0].pixels;
        assert_eq!((p.px(20, 5)[2], p.px(21, 5)[2], p.px(23, 5)[2]), (0.0, 0.0, 255.0));
        assert_eq!(p.black(18, 5), 255.0);
    }
}
