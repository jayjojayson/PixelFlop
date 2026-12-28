//! Farbkorrekturen. Dieselbe Beschreibung dient als Einstellungsebene und als direkte Korrektur.

use crate::blend::{lum, set_lum};
use crate::buffer::{Mask, PixelBuf};
use crate::color::ColorSetup;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LevelsChannel {
    pub in_black: f32,
    pub gamma: f32,
    pub in_white: f32,
    pub out_black: f32,
    pub out_white: f32,
}
impl Default for LevelsChannel {
    fn default() -> Self {
        Self { in_black: 0.0, gamma: 1.0, in_white: 255.0, out_black: 0.0, out_white: 255.0 }
    }
}
impl LevelsChannel {
    fn eval(&self, v: f32) -> f32 {
        let span = (self.in_white - self.in_black).max(1.0);
        let t = ((v * 255.0 - self.in_black) / span).clamp(0.0, 1.0).powf(1.0 / self.gamma.max(0.01));
        ((self.out_black + t * (self.out_white - self.out_black)) / 255.0).clamp(0.0, 1.0)
    }
}

/// Punkte einer Gradationskurve, 0 bis 255, nach x sortiert.
pub type CurvePoints = Vec<[f32; 2]>;

pub fn identity_curve() -> CurvePoints {
    vec![[0.0, 0.0], [255.0, 255.0]]
}

/// Monotone kubische Interpolation: läuft durch alle Punkte und schwingt nicht über.
pub fn curve_lut(points: &[[f32; 2]]) -> [f32; 256] {
    let mut p: Vec<[f32; 2]> = points.to_vec();
    p.sort_by(|a, b| a[0].total_cmp(&b[0]));
    p.dedup_by(|a, b| (a[0] - b[0]).abs() < 0.5);
    let mut out = [0f32; 256];
    if p.is_empty() {
        for (i, o) in out.iter_mut().enumerate() {
            *o = i as f32 / 255.0;
        }
        return out;
    }
    let n = p.len();
    let slope: Vec<f32> = p.windows(2).map(|w| (w[1][1] - w[0][1]) / (w[1][0] - w[0][0])).collect();
    let mut m = vec![0f32; n];
    if n > 1 {
        m[0] = slope[0];
        m[n - 1] = slope[n - 2];
        for i in 1..n - 1 {
            m[i] = if slope[i - 1] * slope[i] <= 0.0 { 0.0 } else { 2.0 * slope[i - 1] * slope[i] / (slope[i - 1] + slope[i]) };
        }
    }
    for (i, o) in out.iter_mut().enumerate() {
        let x = i as f32;
        let y = if x <= p[0][0] {
            p[0][1]
        } else if x >= p[n - 1][0] {
            p[n - 1][1]
        } else {
            let k = p.windows(2).position(|w| x < w[1][0]).unwrap_or(n - 2);
            let h = p[k + 1][0] - p[k][0];
            let t = (x - p[k][0]) / h;
            let (t2, t3) = (t * t, t * t * t);
            (2.0 * t3 - 3.0 * t2 + 1.0) * p[k][1]
                + (t3 - 2.0 * t2 + t) * h * m[k]
                + (-2.0 * t3 + 3.0 * t2) * p[k + 1][1]
                + (t3 - t2) * h * m[k + 1]
        };
        *o = (y / 255.0).clamp(0.0, 1.0);
    }
    out
}

/// Farbtabelle aus einer `.cube`-Datei.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lut3D {
    pub name: String,
    pub size: usize,
    pub data: Vec<[f32; 3]>,
}
impl Lut3D {
    pub fn parse_cube(name: &str, text: &str) -> Result<Lut3D, String> {
        let mut size = 0usize;
        let mut data = Vec::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(s) = line.strip_prefix("LUT_3D_SIZE") {
                size = s.trim().parse().map_err(|_| "LUT_3D_SIZE".to_string())?;
                if !(2..=129).contains(&size) {
                    return Err("LUT_3D_SIZE".into());
                }
                continue;
            }
            let v: Vec<f32> = line.split_whitespace().filter_map(|t| t.parse().ok()).collect();
            if v.len() == 3 && line.split_whitespace().count() == 3 {
                data.push([v[0], v[1], v[2]]);
            }
        }
        if size == 0 || data.len() != size * size * size {
            return Err("unvollständige 3D-Farbtabelle / incomplete 3D LUT".into());
        }
        Ok(Lut3D { name: name.into(), size, data })
    }
    fn eval(&self, c: [f32; 3]) -> [f32; 3] {
        let n = self.size;
        let g = c.map(|v| v.clamp(0.0, 1.0) * (n - 1) as f32);
        let i = g.map(|v| (v as usize).min(n - 2));
        let f = [g[0] - i[0] as f32, g[1] - i[1] as f32, g[2] - i[2] as f32];
        let mut o = [0f32; 3];
        for k in 0..8usize {
            let (a, b, d) = (k & 1, k >> 1 & 1, k >> 2 & 1);
            let w = (if a == 1 { f[0] } else { 1.0 - f[0] })
                * (if b == 1 { f[1] } else { 1.0 - f[1] })
                * (if d == 1 { f[2] } else { 1.0 - f[2] });
            let e = self.data[(i[0] + a) + (i[1] + b) * n + (i[2] + d) * n * n];
            for q in 0..3 {
                o[q] += e[q] * w;
            }
        }
        o.map(|v| v.clamp(0.0, 1.0))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GradientStop {
    pub pos: f32,
    pub color: [u8; 4],
}

pub fn gradient_at(stops: &[GradientStop], t: f32) -> [f32; 4] {
    let c = |s: &GradientStop| s.color.map(|v| v as f32 / 255.0);
    let Some(first) = stops.first() else { return [0.0; 4] };
    if t <= first.pos {
        return c(first);
    }
    for w in stops.windows(2) {
        if t <= w[1].pos {
            let k = (t - w[0].pos) / (w[1].pos - w[0].pos).max(1e-6);
            let (a, b) = (c(&w[0]), c(&w[1]));
            return [0, 1, 2, 3].map(|i| a[i] + (b[i] - a[i]) * k);
        }
    }
    c(stops.last().unwrap_or(first))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Adjustment {
    BrightnessContrast { brightness: f32, contrast: f32 },
    /// RGB gesamt, danach Rot, Grün, Blau.
    Levels([LevelsChannel; 4]),
    Curves([CurvePoints; 4]),
    Exposure { exposure: f32, offset: f32, gamma: f32 },
    Vibrance { vibrance: f32, saturation: f32 },
    /// Index 0 gilt für alle Farben, danach Rot, Gelb, Grün, Cyan, Blau, Magenta.
    HueSaturation { ranges: [[f32; 3]; 7], colorize: bool },
    /// Tiefen, Mitteltöne, Lichter; jeweils Cyan–Rot, Magenta–Grün, Gelb–Blau.
    ColorBalance { tones: [[f32; 3]; 3], preserve_luminosity: bool },
    BlackWhite { weights: [f32; 6], tint: Option<[u8; 3]> },
    PhotoFilter { color: [u8; 3], density: f32, preserve_luminosity: bool },
    /// Je Zielkanal Anteile von Rot, Grün, Blau und Konstante in Prozent.
    ChannelMixer { rows: [[f32; 4]; 3], monochrome: bool },
    /// Neun Farbbereiche mit Cyan, Magenta, Gelb, Schwarz in Prozent.
    SelectiveColor { ranges: [[f32; 4]; 9], absolute: bool },
    GradientMap { stops: Vec<GradientStop>, reverse: bool },
    ColorLookup(Option<Arc<Lut3D>>),
    Invert,
    Posterize { levels: f32 },
    Threshold { level: f32 },
    /// Diese vier brauchen ihre Stelle im Bild, siehe `near`.
    Clarity { amount: f32 },
    Dehaze { amount: f32 },
    ShadowsHighlights { shadows: f32, highlights: f32, radius: f32 },
    /// Korngröße in Pixeln.
    Grain { amount: f32, size: f32, roughness: f32, color: bool },
}

impl Adjustment {
    /// Alle Korrekturen mit neutralen Startwerten, in Menüreihenfolge.
    pub fn catalog() -> Vec<Adjustment> {
        use Adjustment::*;
        vec![
            BrightnessContrast { brightness: 0.0, contrast: 0.0 },
            Levels([LevelsChannel::default(); 4]),
            Curves([identity_curve(), identity_curve(), identity_curve(), identity_curve()]),
            Exposure { exposure: 0.0, offset: 0.0, gamma: 1.0 },
            Vibrance { vibrance: 0.0, saturation: 0.0 },
            HueSaturation { ranges: [[0.0; 3]; 7], colorize: false },
            ColorBalance { tones: [[0.0; 3]; 3], preserve_luminosity: true },
            BlackWhite { weights: [40.0, 60.0, 40.0, 60.0, 20.0, 80.0], tint: None },
            PhotoFilter { color: [236, 138, 0], density: 25.0, preserve_luminosity: true },
            ChannelMixer {
                rows: [[100.0, 0.0, 0.0, 0.0], [0.0, 100.0, 0.0, 0.0], [0.0, 0.0, 100.0, 0.0]],
                monochrome: false,
            },
            ColorLookup(None),
            Invert,
            Posterize { levels: 4.0 },
            Threshold { level: 128.0 },
            GradientMap {
                stops: vec![
                    GradientStop { pos: 0.0, color: [20, 21, 29, 255] },
                    GradientStop { pos: 0.5, color: [168, 85, 247, 255] },
                    GradientStop { pos: 1.0, color: [255, 214, 160, 255] },
                ],
                reverse: false,
            },
            SelectiveColor { ranges: [[0.0; 4]; 9], absolute: false },
            Clarity { amount: 0.0 },
            Dehaze { amount: 0.0 },
            ShadowsHighlights { shadows: 0.0, highlights: 0.0, radius: 30.0 },
            Grain { amount: 25.0, size: 1.5, roughness: 50.0, color: false },
        ]
    }

    /// Übersetzt enthaltene Farben, etwa beim Wechsel des Farbmodells.
    pub fn map_colors(&mut self, f: &dyn Fn([u8; 4]) -> [u8; 4]) {
        let rgb = |c: &mut [u8; 3]| {
            let n = f([c[0], c[1], c[2], 255]);
            *c = [n[0], n[1], n[2]];
        };
        match self {
            Adjustment::GradientMap { stops, .. } => stops.iter_mut().for_each(|s| s.color = f(s.color)),
            Adjustment::PhotoFilter { color, .. } => rgb(color),
            Adjustment::BlackWhite { tint: Some(c), .. } => rgb(c),
            _ => {}
        }
    }

    pub fn name(&self, de: bool) -> &'static str {
        use Adjustment::*;
        let (d, e) = match self {
            BrightnessContrast { .. } => ("Helligkeit/Kontrast", "Brightness/Contrast"),
            Levels(_) => ("Tonwertkorrektur", "Levels"),
            Curves(_) => ("Gradationskurven", "Curves"),
            Exposure { .. } => ("Belichtung", "Exposure"),
            Vibrance { .. } => ("Dynamik", "Vibrance"),
            HueSaturation { .. } => ("Farbton/Sättigung", "Hue/Saturation"),
            ColorBalance { .. } => ("Farbbalance", "Color Balance"),
            BlackWhite { .. } => ("Schwarzweiß", "Black & White"),
            PhotoFilter { .. } => ("Fotofilter", "Photo Filter"),
            ChannelMixer { .. } => ("Kanalmixer", "Channel Mixer"),
            SelectiveColor { .. } => ("Selektive Farbkorrektur", "Selective Color"),
            GradientMap { .. } => ("Verlaufsumsetzung", "Gradient Map"),
            ColorLookup(_) => ("Color Lookup", "Color Lookup"),
            Invert => ("Umkehren", "Invert"),
            Posterize { .. } => ("Tontrennung", "Posterize"),
            Threshold { .. } => ("Schwellenwert", "Threshold"),
            Clarity { .. } => ("Klarheit", "Clarity"),
            Dehaze { .. } => ("Dunst entfernen", "Dehaze"),
            ShadowsHighlights { .. } => ("Tiefen/Lichter", "Shadows/Highlights"),
            Grain { .. } => ("Körnung", "Grain"),
        };
        if de { d } else { e }
    }

    /// Bereitet Tabellen vor, damit die Berechnung je Pixel schnell ist.
    pub fn compile(&self) -> Compiled {
        self.compile_for(&ColorSetup::default())
    }
    /// Wie `compile`, Farben werden für das Farbmodell des Dokuments übersetzt.
    pub fn compile_for(&self, setup: &ColorSetup) -> Compiled {
        use Adjustment::*;
        if crate::near::is_local(self) {
            return Compiled::Local(crate::near::Local::new(self, setup));
        }
        if setup.is_lab() {
            // In Lab rechnen Korrekturen in einem sehr großen RGB-Raum, sonst hätten sie keinen Sinn.
            let mut a = self.clone();
            a.map_colors(&|c| crate::color::tint_to_wide(setup.tint(c)).px.map(|v| (v + 0.5) as u8));
            return Compiled::Lab(Box::new(a.compile()));
        }
        if setup.is_gray() {
            return Compiled::Gray(Box::new(self.compile_for(&ColorSetup { hdr: setup.hdr, ..Default::default() })));
        }
        let hdr = setup.hdr;
        let lut3 = |f: &dyn Fn(usize, f32) -> f32| {
            let mut t = Box::new([[0f32; 256]; 4]);
            for (c, row) in t.iter_mut().enumerate() {
                for (i, v) in row.iter_mut().enumerate() {
                    *v = f(c, i as f32 / 255.0).clamp(0.0, if hdr { f32::MAX } else { 1.0 });
                }
            }
            Compiled::Lut(t)
        };
        match self {
            BrightnessContrast { brightness, contrast } => {
                let b = brightness / 255.0;
                let k = contrast / 100.0;
                // Gamma statt Verschiebung: Schwarz und Weiß bleiben erhalten.
                let g = 2f32.powf(-b * 2.5);
                lut3(&|_, v| {
                    let v = v.powf(g);
                    if k >= 0.0 {
                        // Weiche S-Kurve, damit hohe Werte nicht hart abschneiden.
                        let s = 0.5 + 0.5 * (3.6 * (v - 0.5)).tanh() / 1.8f32.tanh();
                        v + (s - v) * k
                    } else {
                        0.5 + (v - 0.5) * (1.0 + k)
                    }
                })
            }
            Levels(ch) => lut3(&|c, v| ch[0].eval(ch.get(c + 1).map_or(v, |k| k.eval(v)))),
            Curves(ch) => {
                let l: Vec<[f32; 256]> = ch.iter().map(|p| curve_lut(p)).collect();
                lut3(&|c, v| sample_lut(&l[0], l.get(c + 1).map_or(v, |k| sample_lut(k, v))))
            }
            Exposure { .. } if hdr => Compiled::Direct(self.clone()),
            Exposure { exposure, offset, gamma } => {
                let e = 2f32.powf(*exposure);
                lut3(&|_, v| {
                    let l = (v.powf(2.2) * e + offset).max(0.0);
                    l.powf(1.0 / gamma.max(0.01)).powf(1.0 / 2.2)
                })
            }
            Invert => lut3(&|_, v| 1.0 - v),
            Posterize { levels } => {
                let n = levels.round().max(2.0);
                lut3(&|_, v| ((v * n).floor().min(n - 1.0)) / (n - 1.0))
            }
            GradientMap { stops, reverse } => {
                let (stops, black) = setup.split_stops(stops);
                let ramp = |stops: &[GradientStop]| (0..256)
                    .map(|i| {
                        let v = i as f32 / 255.0;
                        let c = gradient_at(stops, if *reverse { 1.0 - v } else { v });
                        [c[0], c[1], c[2]]
                    })
                    .collect::<Vec<_>>();
                Compiled::LumaMap(ramp(&stops), ramp(&black))
            }
            PhotoFilter { color, density, preserve_luminosity } => {
                let t = setup.tint([color[0], color[1], color[2], 255]).px;
                Compiled::Direct(PhotoFilter { color: [t[0] as u8, t[1] as u8, t[2] as u8], density: *density, preserve_luminosity: *preserve_luminosity })
            }
            other => Compiled::Direct(other.clone()),
        }
    }
}

pub enum Compiled {
    /// Rot, Grün, Blau und als viertes Schwarz (nur Gesamtkurve).
    Lut(Box<[[f32; 256]; 4]>),
    /// Verlauf über die Helligkeit, dazu der Schwarzanteil bei CMYK.
    LumaMap(Vec<[f32; 3]>, Vec<[f32; 3]>),
    Direct(Adjustment),
    /// Umweg über einen großen RGB-Raum.
    Lab(Box<Compiled>),
    /// Ergebnis ist immer grau.
    Gray(Box<Compiled>),
    /// Hängt von der Stelle im Bild ab.
    Local(crate::near::Local),
}

#[inline]
fn sample_lut(l: &[f32; 256], v: f32) -> f32 {
    let x = v.max(0.0) * 255.0;
    // Über Weiß (nur 32 Bit) läuft die Kurve mit ihrer letzten Steigung weiter.
    let i = (x as usize).min(254);
    l[i] + (l[i + 1] - l[i]) * (x - i as f32)
}

impl Compiled {
    #[inline]
    pub fn apply(&self, c: [f32; 3]) -> [f32; 3] {
        match self {
            Compiled::Lut(t) => [sample_lut(&t[0], c[0]), sample_lut(&t[1], c[1]), sample_lut(&t[2], c[2])],
            Compiled::LumaMap(t, _) => map_luma(t, lum(c)),
            Compiled::Direct(Adjustment::Exposure { exposure, offset, gamma }) => {
                let e = 2f32.powf(*exposure);
                c.map(|v| crate::color::encode_srgb((crate::color::decode_srgb(v) * e + offset).max(0.0).powf(1.0 / gamma.max(0.01))))
            }
            Compiled::Direct(a) => direct(a, c).map(|v| v.clamp(0.0, 1.0)),
            Compiled::Lab(i) => crate::color::wide_to_lab(i.apply(crate::color::lab_to_wide(c))),
            Compiled::Gray(i) => [lum(i.apply(c)); 3],
            Compiled::Local(_) => c,
        }
    }
    /// Dasselbe für CMYK: `c` sind die umgekehrten Buntfarben, `k` das umgekehrte Schwarz.
    #[inline]
    pub fn apply_ink(&self, c: [f32; 3], k: f32) -> ([f32; 3], f32) {
        match self {
            Compiled::Lut(t) => (self.apply(c), sample_lut(&t[3], k)),
            Compiled::LumaMap(t, b) => (map_luma(t, lum(c) * k), map_luma(b, lum(c) * k)[0]),
            Compiled::Lab(_) | Compiled::Gray(_) | Compiled::Local(_) => (self.apply(c), k),
            Compiled::Direct(a) => {
                let all = c.map(|v| v * k);
                match a {
                    Adjustment::Threshold { .. } => ([1.0; 3], direct(a, all)[0]),
                    Adjustment::BlackWhite { tint: None, .. } => ([1.0; 3], direct(a, all)[0].clamp(0.0, 1.0)),
                    Adjustment::BlackWhite { .. } => (self.apply(all), 1.0),
                    Adjustment::SelectiveColor { ranges, absolute } => {
                        let (mut o, mut kk) = (c, 1.0 - k);
                        for (i, r) in ranges.iter().enumerate().filter(|r| *r.1 != [0.0; 4]) {
                            let w = range_weight(i, all).clamp(0.0, 1.0);
                            for q in 0..3 {
                                let ink = 1.0 - o[q];
                                o[q] -= (r[q] / 100.0 * if *absolute { 1.0 } else { ink }).clamp(-ink, 1.0 - ink) * w;
                            }
                            kk += (r[3] / 100.0 * if *absolute { 1.0 } else { kk }).clamp(-kk, 1.0 - kk) * w;
                        }
                        (o, 1.0 - kk)
                    }
                    _ => (self.apply(c), k),
                }
            }
        }
    }
}
fn map_luma(t: &[[f32; 3]], l: f32) -> [f32; 3] {
    let x = l.clamp(0.0, 1.0) * 255.0;
    let i = (x as usize).min(254);
    let f = x - i as f32;
    [0, 1, 2].map(|k| t[i][k] + (t[i + 1][k] - t[i][k]) * f)
}
/// Wie stark eine Farbe zu einem der neun Bereiche der selektiven Farbkorrektur gehört.
fn range_weight(i: usize, c: [f32; 3]) -> f32 {
    let (mx, mn) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
    let md = c[0] + c[1] + c[2] - mx - mn;
    let on = |b: bool, v: f32| if b { v } else { 0.0 };
    match i {
        0 => on(c[0] == mx, mx - md),
        1 => on(c[2] == mn, md - mn),
        2 => on(c[1] == mx, mx - md),
        3 => on(c[0] == mn, md - mn),
        4 => on(c[2] == mx, mx - md),
        5 => on(c[1] == mn, md - mn),
        6 => on(mn > 0.5, mn * 2.0 - 1.0),
        7 => 1.0 - ((mx - 0.5).abs() + (mn - 0.5).abs()),
        _ => on(mx < 0.5, 1.0 - mx * 2.0),
    }
}

pub fn rgb_to_hsl(c: [f32; 3]) -> [f32; 3] {
    let (x, n) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
    let l = (x + n) / 2.0;
    let d = x - n;
    if d < 1e-6 {
        return [0.0, 0.0, l];
    }
    let s = if l > 0.5 { d / (2.0 - x - n) } else { d / (x + n) };
    let h = if x == c[0] {
        (c[1] - c[2]) / d + if c[1] < c[2] { 6.0 } else { 0.0 }
    } else if x == c[1] {
        (c[2] - c[0]) / d + 2.0
    } else {
        (c[0] - c[1]) / d + 4.0
    };
    [h * 60.0, s, l]
}
pub fn hsl_to_rgb(h: [f32; 3]) -> [f32; 3] {
    let (s, l) = (h[1].clamp(0.0, 1.0), h[2].clamp(0.0, 1.0));
    let a = s * l.min(1.0 - l);
    let f = |n: f32| {
        let k = (n + h[0].rem_euclid(360.0) / 30.0) % 12.0;
        l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    };
    [f(0.0), f(8.0), f(4.0)]
}
pub fn rgb_to_hsv(c: [f32; 3]) -> [f32; 3] {
    let x = c[0].max(c[1]).max(c[2]);
    let d = x - c[0].min(c[1]).min(c[2]);
    [rgb_to_hsl(c)[0], if x > 0.0 { d / x } else { 0.0 }, x]
}
pub fn hsv_to_rgb(h: [f32; 3]) -> [f32; 3] {
    let f = |n: f32| {
        let k = (n + h[0].rem_euclid(360.0) / 60.0) % 6.0;
        h[2] - h[2] * h[1] * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    [f(5.0), f(3.0), f(1.0)]
}

/// Nähe des Farbtons zu einem der sechs Bereiche (0 bis 1).
fn hue_weight(h: f32, center: f32) -> f32 {
    let d = ((h - center + 540.0).rem_euclid(360.0) - 180.0).abs();
    (1.0 - (d - 15.0) / 30.0).clamp(0.0, 1.0)
}

fn direct(a: &Adjustment, c: [f32; 3]) -> [f32; 3] {
    use Adjustment::*;
    match a {
        Vibrance { vibrance, saturation } => {
            let mx = c[0].max(c[1]).max(c[2]);
            let s = mx - c[0].min(c[1]).min(c[2]);
            let l = lum(c);
            // Hauttöne (Orange) werden bei positiver Dynamik geschont.
            let skin = if c[0] > c[1] && c[1] > c[2] { 0.6 } else { 1.0 };
            let v = vibrance / 100.0;
            let k = (1.0 + v * (1.0 - s) * if v > 0.0 { skin } else { 1.0 }) * (1.0 + saturation / 100.0);
            c.map(|v| l + (v - l) * k)
        }
        HueSaturation { ranges, colorize } => {
            let mut h = rgb_to_hsl(c);
            let light = |l: f32, d: f32| if d >= 0.0 { l + (1.0 - l) * d } else { l * (1.0 + d) };
            if *colorize {
                let r = ranges[0];
                return hsl_to_rgb([r[0].rem_euclid(360.0), ((r[1] + 100.0) / 200.0).clamp(0.0, 1.0), light(h[2], r[2] / 100.0)]);
            }
            let (mut dh, mut ds, mut dl) = (ranges[0][0], ranges[0][1], ranges[0][2]);
            if h[1] > 0.0 {
                for i in 0..6 {
                    let r = ranges[i + 1];
                    if r != [0.0; 3] {
                        let w = hue_weight(h[0], i as f32 * 60.0);
                        dh += r[0] * w;
                        ds += r[1] * w;
                        dl += r[2] * w * h[1];
                    }
                }
            }
            h[0] += dh;
            let ds = ds / 100.0;
            h[1] = if ds >= 0.0 { h[1] * (1.0 + ds * 2.0) } else { h[1] * (1.0 + ds) }.clamp(0.0, 1.0);
            h[2] = light(h[2], (dl / 100.0).clamp(-1.0, 1.0));
            hsl_to_rgb(h)
        }
        ColorBalance { tones, preserve_luminosity } => {
            let l = lum(c);
            let sh = ((0.333 - l) / 0.25 + 0.5).clamp(0.0, 1.0) * 0.7;
            let hi = ((l - 0.667) / 0.25 + 0.5).clamp(0.0, 1.0) * 0.7;
            let mid = (((l - 0.333) / 0.25 + 0.5).clamp(0.0, 1.0)) * (((0.667 - l) / 0.25 + 0.5).clamp(0.0, 1.0)) * 0.7;
            let mut o = c;
            for i in 0..3 {
                o[i] = (o[i] + (tones[0][i] * sh + tones[1][i] * mid + tones[2][i] * hi) / 100.0).clamp(0.0, 1.0);
            }
            if *preserve_luminosity { set_lum(o, l) } else { o }
        }
        BlackWhite { weights, tint } => {
            // Zerlegung in Grau + Sekundärfarbe + Primärfarbe.
            let mut idx = [0usize, 1, 2];
            idx.sort_by(|a, b| c[*b].total_cmp(&c[*a]));
            let (mx, md, mn) = (c[idx[0]], c[idx[1]], c[idx[2]]);
            let prim = [0usize, 2, 4][idx[0]];
            let sec = match (idx[0].min(idx[1]), idx[0].max(idx[1])) {
                (0, 1) => 1,
                (1, 2) => 3,
                _ => 5,
            };
            let g = (mn + (md - mn) * weights[sec] / 100.0 + (mx - md) * weights[prim] / 100.0).clamp(0.0, 1.0);
            match tint {
                Some(t) => {
                    let h = rgb_to_hsl(t.map(|v| v as f32 / 255.0));
                    hsl_to_rgb([h[0], h[1], g])
                }
                None => [g; 3],
            }
        }
        PhotoFilter { color, density, preserve_luminosity } => {
            let d = density / 100.0;
            let mut o = c;
            for i in 0..3 {
                o[i] = c[i] * (1.0 - d) + c[i] * color[i] as f32 / 255.0 * d;
            }
            if *preserve_luminosity { set_lum(o, lum(c)) } else { o }
        }
        ChannelMixer { rows, monochrome } => {
            let f = |r: &[f32; 4]| (r[0] * c[0] + r[1] * c[1] + r[2] * c[2] + r[3]) / 100.0;
            if *monochrome { [f(&rows[0]); 3] } else { [f(&rows[0]), f(&rows[1]), f(&rows[2])] }
        }
        SelectiveColor { ranges, absolute } => {
            let mut o = c;
            for (i, r) in ranges.iter().enumerate() {
                if *r == [0.0; 4] {
                    continue;
                }
                let wt = range_weight(i, c).clamp(0.0, 1.0);
                for k in 0..3 {
                    let ink = 1.0 - c[k];
                    let d = r[k] / 100.0;
                    let b = r[3] / 100.0;
                    let delta = if *absolute { d + b } else { (d + b) * ink };
                    o[k] -= delta.clamp(-ink, 1.0 - ink) * wt;
                }
            }
            o
        }
        ColorLookup(l) => l.as_ref().map_or(c, |l| l.eval(c)),
        Threshold { level } => [if lum(c) * 255.0 >= *level { 1.0 } else { 0.0 }; 3],
        _ => c,
    }
}

/// Wendet eine Korrektur direkt auf Pixel an.
pub fn apply_to_pixels(p: &PixelBuf, a: &Adjustment) -> PixelBuf {
    apply_compiled(p, &a.compile())
}
pub fn apply_compiled(p: &PixelBuf, c: &Compiled) -> PixelBuf {
    if let Compiled::Local(l) = c {
        return l.pixels(p);
    }
    let mut o = p.clone();
    o.planes().par_iter_mut().for_each(|(row, kr)| {
        for x in 0..row.len() {
            let q = row.px(x);
            if q[3] == 0.0 {
                continue;
            }
            let v = [q[0] / 255.0, q[1] / 255.0, q[2] / 255.0];
            let r = match kr {
                None => c.apply(v),
                Some(kr) => {
                    let (r, k) = c.apply_ink(v, kr.px(x)[0] / 255.0);
                    kr.put(x, [k * 255.0, k * 255.0, k * 255.0, q[3]]);
                    r
                }
            };
            row.put(x, [r[0] * 255.0, r[1] * 255.0, r[2] * 255.0, q[3]]);
        }
    });
    o
}

/// Histogramm: Rot, Grün, Blau, Luminanz.
pub fn histogram(p: &PixelBuf, sel: Option<&Mask>) -> [[u32; 256]; 4] {
    if p.lab {
        return histogram(&crate::color::lab_as_wide(p), sel);
    }
    let mut h = [[0u32; 256]; 4];
    let use_sel = sel.filter(|m| m.w == p.w && m.h == p.h);
    for (i, px) in p.data.chunks_exact(4).enumerate() {
        if px[3] == 0 || use_sel.is_some_and(|m| m.data[i] < 128) {
            continue;
        }
        for c in 0..3 {
            h[c][px[c] as usize] += 1;
        }
        h[3][crate::buffer::luma(px[0], px[1], px[2]) as usize] += 1;
    }
    h
}

fn clip_points(h: &[u32; 256], frac: f64) -> (f32, f32) {
    let total: u64 = h.iter().map(|v| *v as u64).sum();
    let lim = (total as f64 * frac) as u64;
    let find = |it: &mut dyn Iterator<Item = usize>| {
        let mut acc = 0u64;
        for i in it {
            acc += h[i] as u64;
            if acc > lim {
                return i as f32;
            }
        }
        0.0
    };
    let lo = find(&mut (0..256));
    let hi = find(&mut (0..256).rev());
    if hi > lo { (lo, hi) } else { (0.0, 255.0) }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Auto {
    Tone,
    Contrast,
    Color,
}

/// Auto-Farbton, Auto-Kontrast und Auto-Farbe als Tonwertkorrektur.
pub fn auto_levels(p: &PixelBuf, sel: Option<&Mask>, mode: Auto) -> Adjustment {
    let h = histogram(p, sel);
    let mut ch = [LevelsChannel::default(); 4];
    match mode {
        Auto::Contrast => {
            let (lo, hi) = clip_points(&h[3], 0.001);
            ch[0].in_black = lo;
            ch[0].in_white = hi;
        }
        Auto::Tone | Auto::Color => {
            for c in 0..3 {
                let (lo, hi) = clip_points(&h[c], 0.001);
                ch[c + 1].in_black = lo;
                ch[c + 1].in_white = hi;
                if mode == Auto::Color {
                    // Mitteltöne neutralisieren.
                    let n: u64 = h[c].iter().map(|v| *v as u64).sum::<u64>().max(1);
                    let mean = h[c].iter().enumerate().map(|(i, v)| i as f64 * *v as f64).sum::<f64>() / n as f64;
                    let t = ((mean as f32 - lo) / (hi - lo)).clamp(0.05, 0.95);
                    let all: f64 = (0..3)
                        .map(|k| h[k].iter().enumerate().map(|(i, v)| i as f64 * *v as f64).sum::<f64>() / n as f64)
                        .sum::<f64>()
                        / 3.0;
                    let goal = (all as f32 / 255.0).clamp(0.2, 0.8);
                    ch[c + 1].gamma = (t.ln() / goal.ln()).clamp(0.4, 2.5);
                }
            }
        }
    }
    Adjustment::Levels(ch)
}

/// Tonwertangleichung über die Luminanz.
pub fn equalize(p: &PixelBuf, sel: Option<&Mask>) -> Adjustment {
    let h = histogram(p, sel);
    let total: u64 = h[3].iter().map(|v| *v as u64).sum::<u64>().max(1);
    let mut acc = 0u64;
    let mut pts = vec![[0.0, 0.0]];
    for (i, v) in h[3].iter().enumerate() {
        acc += *v as u64;
        if i % 8 == 7 {
            pts.push([i as f32, acc as f32 / total as f32 * 255.0]);
        }
    }
    Adjustment::Curves([pts, identity_curve(), identity_curve(), identity_curve()])
}

/// Tiefen/Lichter: hellt dunkle Umgebungen auf und holt helle zurück.
pub fn shadows_highlights(p: &PixelBuf, shadows: f32, highlights: f32, radius: f32) -> PixelBuf {
    if p.lab {
        let mut o = crate::color::wide_as_lab(&shadows_highlights(&crate::color::lab_as_wide(p), shadows, highlights, radius));
        o.set_depth(p.depth());
        return o;
    }
    let m = Mask::from_luma(p).blur(radius);
    p.each(&|p| {
        let mut o = p.clone();
        o.rows(|y, r| {
            for x in 0..r.len() {
                let l = m.get(x as i32, y as i32) as f32 / 255.0;
                let s = shadows / 100.0 * (1.0 - l * 2.0).max(0.0);
                let h = highlights / 100.0 * (l * 2.0 - 1.0).max(0.0);
                let f = |v: f32| {
                    let v = (v / 255.0).powf(1.0 / (1.0 + s * 1.5));
                    (1.0 - (1.0 - v).powf(1.0 / (1.0 + h * 1.5))) * 255.0
                };
                let c = r.px(x);
                r.put(x, [f(c[0]), f(c[1]), f(c[2]), c[3]]);
            }
        });
        o
    })
}

/// Mischt `new` über `old`, begrenzt auf eine Auswahl in Ebenenkoordinaten.
pub fn mix_selected(old: &PixelBuf, new: &PixelBuf, sel: &Mask, off: (i32, i32)) -> PixelBuf {
    let mut o = new.plane_like(new.w, new.h);
    o.rows(|y, r| {
        for x in 0..r.len() {
            let (px, py) = (x as i32, y as i32);
            let s = sel.get(px + off.0, py + off.1);
            r.put(x, if s == 255 { new.px(px, py) } else { lerp_px(old.px(px, py), new.px(px, py), s as f32 / 255.0) });
        }
    });
    if let (Some(a), Some(b)) = (&old.k, &new.k) {
        o.k = Some(Box::new(mix_selected(a, b, sel, off)));
    }
    o
}

/// Übergang zwischen zwei Farben mit Gewichtung nach Deckkraft, Werte 0 bis 255.
#[inline]
pub fn lerp_px(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    if t <= 0.0 {
        return a;
    }
    if t >= 1.0 {
        return b;
    }
    let (wa, wb) = (a[3] * (1.0 - t), b[3] * t);
    let al = wa + wb;
    if al <= 0.0 {
        return [b[0], b[1], b[2], 0.0];
    }
    let f = |i: usize| (a[i] * wa + b[i] * wb) / al;
    [f(0), f(1), f(2), al]
}
