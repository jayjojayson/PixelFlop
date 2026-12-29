//! Mischmodi. Farben liegen als Werte zwischen 0 und 1 vor.

use serde::{Deserialize, Serialize};

macro_rules! modes {
    ($($v:ident, $de:literal, $en:literal, $psd:literal, $group:literal;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
        pub enum BlendMode { #[default] $($v),* }
        impl BlendMode {
            pub const ALL: &'static [BlendMode] = &[$(BlendMode::$v),*];
            pub fn name_de(self) -> &'static str { match self { $(BlendMode::$v => $de),* } }
            pub fn name_en(self) -> &'static str { match self { $(BlendMode::$v => $en),* } }
            /// Kennung aus der öffentlichen PSD-Spezifikation.
            pub fn psd_key(self) -> &'static [u8; 4] { match self { $(BlendMode::$v => $psd),* } }
            /// Gruppe im Menü; zwischen Gruppen steht eine Trennlinie.
            pub fn menu_group(self) -> u8 { match self { $(BlendMode::$v => $group),* } }
        }
    };
}

modes! {
    Normal, "Normal", "Normal", b"norm", 0;
    Dissolve, "Sprenkeln", "Dissolve", b"diss", 0;
    Darken, "Abdunkeln", "Darken", b"dark", 1;
    Multiply, "Multiplizieren", "Multiply", b"mul ", 1;
    ColorBurn, "Farbig nachbelichten", "Color Burn", b"idiv", 1;
    LinearBurn, "Linear nachbelichten", "Linear Burn", b"lbrn", 1;
    DarkerColor, "Dunklere Farbe", "Darker Color", b"dkCl", 1;
    Lighten, "Aufhellen", "Lighten", b"lite", 2;
    Screen, "Negativ multiplizieren", "Screen", b"scrn", 2;
    ColorDodge, "Farbig abwedeln", "Color Dodge", b"div ", 2;
    LinearDodge, "Linear abwedeln (Addieren)", "Linear Dodge (Add)", b"lddg", 2;
    LighterColor, "Hellere Farbe", "Lighter Color", b"lgCl", 2;
    Overlay, "Ineinanderkopieren", "Overlay", b"over", 3;
    SoftLight, "Weiches Licht", "Soft Light", b"sLit", 3;
    HardLight, "Hartes Licht", "Hard Light", b"hLit", 3;
    VividLight, "Strahlendes Licht", "Vivid Light", b"vLit", 3;
    LinearLight, "Lineares Licht", "Linear Light", b"lLit", 3;
    PinLight, "Lichtpunkt", "Pin Light", b"pLit", 3;
    HardMix, "Hart mischen", "Hard Mix", b"hMix", 3;
    Difference, "Differenz", "Difference", b"diff", 4;
    Exclusion, "Ausschluss", "Exclusion", b"smud", 4;
    Subtract, "Subtrahieren", "Subtract", b"fsub", 4;
    Divide, "Dividieren", "Divide", b"fdiv", 4;
    Hue, "Farbton", "Hue", b"hue ", 5;
    Saturation, "Sättigung", "Saturation", b"sat ", 5;
    Color, "Farbe", "Color", b"colr", 5;
    Luminosity, "Luminanz", "Luminosity", b"lum ", 5;
    PassThrough, "Hindurchwirken", "Pass Through", b"pass", 6;
}

impl BlendMode {
    pub fn from_psd(k: &[u8]) -> BlendMode {
        Self::ALL.iter().copied().find(|m| m.psd_key() == k).unwrap_or_default()
    }
    /// Namen aus dem Canvas-Entwurf (eigenes Format, Version 1).
    pub fn from_canvas(name: &str) -> BlendMode {
        use BlendMode::*;
        match name {
            "multiply" => Multiply,
            "screen" => Screen,
            "overlay" => Overlay,
            "darken" => Darken,
            "lighten" => Lighten,
            "color-dodge" => ColorDodge,
            "color-burn" => ColorBurn,
            "hard-light" => HardLight,
            "soft-light" => SoftLight,
            "difference" => Difference,
            "exclusion" => Exclusion,
            "hue" => Hue,
            "saturation" => Saturation,
            "color" => Color,
            "luminosity" => Luminosity,
            "lighter" => LinearDodge,
            _ => Normal,
        }
    }
}

#[inline]
pub fn lum(c: [f32; 3]) -> f32 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}
fn clip_color(c: [f32; 3]) -> [f32; 3] {
    let l = lum(c);
    let n = c[0].min(c[1]).min(c[2]);
    let x = c[0].max(c[1]).max(c[2]);
    let mut o = c;
    if n < 0.0 {
        o = o.map(|v| l + (v - l) * l / (l - n));
    }
    if x > 1.0 {
        o = o.map(|v| l + (v - l) * (1.0 - l) / (x - l));
    }
    o
}
pub fn set_lum(c: [f32; 3], l: f32) -> [f32; 3] {
    let d = l - lum(c);
    clip_color(c.map(|v| v + d))
}
fn sat(c: [f32; 3]) -> f32 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}
fn set_sat(c: [f32; 3], s: f32) -> [f32; 3] {
    let n = c[0].min(c[1]).min(c[2]);
    let x = c[0].max(c[1]).max(c[2]);
    if x > n { c.map(|v| (v - n) * s / (x - n)) } else { [0.0; 3] }
}

fn burn(b: f32, s: f32) -> f32 {
    if b >= 1.0 { 1.0 } else if s <= 0.0 { 0.0 } else { 1.0 - ((1.0 - b) / s).min(1.0) }
}
fn dodge(b: f32, s: f32) -> f32 {
    if b <= 0.0 { 0.0 } else if s >= 1.0 { 1.0 } else { (b / (1.0 - s)).min(1.0) }
}
fn hard_light(b: f32, s: f32) -> f32 {
    if s <= 0.5 { 2.0 * b * s } else { 1.0 - 2.0 * (1.0 - b) * (1.0 - s) }
}
fn vivid(b: f32, s: f32) -> f32 {
    if s <= 0.5 { burn(b, 2.0 * s) } else { dodge(b, 2.0 * s - 1.0) }
}

/// Ergebnis des Mischmodus für Hintergrund `b` und Quelle `s`, ohne Deckkraft.
#[inline]
pub fn blend(mode: BlendMode, b: [f32; 3], s: [f32; 3]) -> [f32; 3] {
    use BlendMode::*;
    let per = |f: fn(f32, f32) -> f32| [f(b[0], s[0]), f(b[1], s[1]), f(b[2], s[2])];
    match mode {
        Normal | Dissolve | PassThrough => s,
        Darken => per(f32::min),
        Multiply => per(|b, s| b * s),
        ColorBurn => per(burn),
        LinearBurn => per(|b, s| (b + s - 1.0).max(0.0)),
        DarkerColor => if lum(s) < lum(b) { s } else { b },
        Lighten => per(f32::max),
        Screen => per(|b, s| b + s - b * s),
        ColorDodge => per(dodge),
        LinearDodge => per(|b, s| (b + s).min(1.0)),
        LighterColor => if lum(s) > lum(b) { s } else { b },
        Overlay => per(|b, s| hard_light(s, b)),
        SoftLight => per(|b, s| {
            if s <= 0.5 {
                b - (1.0 - 2.0 * s) * b * (1.0 - b)
            } else {
                let d = if b <= 0.25 { ((16.0 * b - 12.0) * b + 4.0) * b } else { b.sqrt() };
                b + (2.0 * s - 1.0) * (d - b)
            }
        }),
        HardLight => per(hard_light),
        VividLight => per(vivid),
        LinearLight => per(|b, s| (b + 2.0 * s - 1.0).clamp(0.0, 1.0)),
        PinLight => per(|b, s| if s <= 0.5 { b.min(2.0 * s) } else { b.max(2.0 * s - 1.0) }),
        HardMix => per(|b, s| if b + s >= 1.0 { 1.0 } else { 0.0 }),
        Difference => per(|b, s| (b - s).abs()),
        Exclusion => per(|b, s| b + s - 2.0 * b * s),
        Subtract => per(|b, s| (b - s).max(0.0)),
        Divide => per(|b, s| if s <= 0.0 { 1.0 } else { (b / s).min(1.0) }),
        Hue => set_lum(set_sat(s, sat(b)), lum(b)),
        Saturation => set_lum(set_sat(b, sat(s)), lum(b)),
        Color => set_lum(s, lum(b)),
        Luminosity => set_lum(b, lum(s)),
    }
}

/// Mischmodus für den Schwarzkanal in CMYK. Farbton, Sättigung und Farbe lassen Schwarz stehen.
#[inline]
pub fn blend_black(mode: BlendMode, b: f32, s: f32) -> f32 {
    match mode {
        BlendMode::Hue | BlendMode::Saturation | BlendMode::Color => b,
        BlendMode::Luminosity => s,
        _ => blend(mode, [b; 3], [s; 3])[0],
    }
}
