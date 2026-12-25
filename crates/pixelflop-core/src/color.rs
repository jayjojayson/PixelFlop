//! Farbmodelle, ICC-Profile und Umrechnungen.
//!
//! Dokumente rechnen in ihren eigenen Zahlen. Erst für Anzeige, Umwandlung und Export werden Farben über die
//! Profile übersetzt. Malfarben, Text und Formen sind in sRGB angegeben; CMYK-Dokumente merken sich dazu
//! eigene Druckfarben, wenn sie über CMYK-Regler gewählt wurden.

use crate::adjust::GradientStop;
use crate::buffer::{PixelBuf, Rgba, Tint};
use crate::document::FillSpec;
use crate::tile::Texture;
use moxcms::{ColorProfile, DataColorSpace, Layout, ProfileText, RenderingIntent, Transform16BitExecutor, TransformOptions};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, LazyLock, Mutex};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Mode {
    #[default]
    Rgb,
    Cmyk,
    Lab,
    Gray,
    /// Graustufen, gedruckt mit einer bis vier frei gewählten Farben.
    Duotone,
    /// Nur noch einzelne Farbkanäle, keine Ebenen.
    Multichannel,
}
impl Mode {
    pub const ALL: [Mode; 6] = [Mode::Gray, Mode::Duotone, Mode::Rgb, Mode::Cmyk, Mode::Lab, Mode::Multichannel];
    /// Modi, die intern mit einem einzigen Grauwert je Pixel rechnen.
    pub fn is_gray(self) -> bool {
        matches!(self, Mode::Gray | Mode::Duotone | Mode::Multichannel)
    }
    pub fn title(self, de: bool) -> &'static str {
        match (self, de) {
            (Mode::Gray, true) => "Graustufen",
            (Mode::Gray, false) => "Grayscale",
            (Mode::Duotone, true) => "Duplex",
            (Mode::Duotone, false) => "Duotone",
            (Mode::Multichannel, true) => "Mehrkanal",
            (Mode::Multichannel, false) => "Multichannel",
            _ => self.name(),
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Mode::Rgb => "RGB",
            Mode::Cmyk => "CMYK",
            Mode::Lab => "Lab",
            Mode::Gray => "Gray",
            Mode::Duotone => "Duotone",
            Mode::Multichannel => "Multichannel",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Intent {
    #[default]
    Perceptual,
    Relative,
    Saturation,
    Absolute,
}
impl Intent {
    pub const ALL: [Intent; 4] = [Intent::Perceptual, Intent::Relative, Intent::Saturation, Intent::Absolute];
    pub fn name(self, de: bool) -> &'static str {
        match (self, de) {
            (Intent::Perceptual, true) => "Perzeptiv",
            (Intent::Perceptual, false) => "Perceptual",
            (Intent::Relative, true) => "Relativ farbmetrisch",
            (Intent::Relative, false) => "Relative colorimetric",
            (Intent::Saturation, true) => "Sättigung",
            (Intent::Saturation, false) => "Saturation",
            (Intent::Absolute, true) => "Absolut farbmetrisch",
            (Intent::Absolute, false) => "Absolute colorimetric",
        }
    }
}

/// Ein geprüftes ICC-Profil für RGB oder CMYK. Lab und Graustufen haben je ein fest eingebautes.
pub struct Profile {
    pub name: String,
    pub mode: Mode,
    pub icc: Vec<u8>,
    id: u64,
    cms: ColorProfile,
}
impl PartialEq for Profile {
    fn eq(&self, o: &Self) -> bool {
        self.id == o.id
    }
}
impl std::fmt::Debug for Profile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Profile({})", self.name)
    }
}

impl Profile {
    /// Name und Farbmodell, ohne das Profil ganz zu prüfen.
    pub fn peek(icc: &[u8]) -> Option<(String, Mode)> {
        let mode = match (icc.get(36..40)?, icc.get(16..20)?) {
            (b"acsp", b"RGB ") => Mode::Rgb,
            (b"acsp", b"CMYK") => Mode::Cmyk,
            _ => return None,
        };
        // Geräteverknüpfungen und benannte Farben beschreiben keinen Farbraum für Bilder.
        (!matches!(icc.get(12..16)?, b"link" | b"abst" | b"nmcl")).then(|| (description(icc).unwrap_or_else(|| mode.name().into()), mode))
    }
    /// Liest ein Profil; `None` bei Schäden oder Farbräumen, mit denen PixelFlop nicht arbeitet.
    pub fn parse(icc: &[u8]) -> Option<Arc<Profile>> {
        let cms = ColorProfile::new_from_slice(icc).ok()?;
        let mode = match cms.color_space {
            DataColorSpace::Rgb => Mode::Rgb,
            DataColorSpace::Cmyk => Mode::Cmyk,
            _ => return None,
        };
        let mut h = std::hash::DefaultHasher::new();
        icc.hash(&mut h);
        let p = Profile { name: description(icc).unwrap_or_else(|| mode.name().into()), mode, icc: icc.to_vec(), id: h.finish(), cms };
        // Nur annehmen, was sich in beide Richtungen umrechnen lässt.
        let ok = |a: &Profile, b: &Profile| transform(a, b, Intent::Perceptual).is_some();
        (ok(&p, &SRGB) && ok(&SRGB, &p)).then(|| Arc::new(p))
    }
    pub fn id(&self) -> u64 {
        self.id
    }
    pub fn is_srgb(&self) -> bool {
        self.id == SRGB.id
    }
}

fn builtin(name: &str, mut cms: ColorProfile) -> Arc<Profile> {
    if let Some(ProfileText::Localizable(t)) = &mut cms.description {
        t.iter_mut().for_each(|t| t.value = name.into());
    }
    let icc = cms.encode().unwrap_or_default();
    let mut h = std::hash::DefaultHasher::new();
    icc.hash(&mut h);
    // Aus den eigenen Bytes gelesen, damit ein gespeichertes und wieder geöffnetes Profil dasselbe bleibt.
    let cms = ColorProfile::new_from_slice(&icc).unwrap_or(cms);
    Arc::new(Profile { name: name.into(), mode: Mode::Rgb, icc, id: h.finish(), cms })
}

static SRGB: LazyLock<Arc<Profile>> = LazyLock::new(|| builtin("sRGB", ColorProfile::new_srgb()));
/// sRGB ohne Tonkurve, für Dateien mit linearen Werten.
static LINEAR: LazyLock<Arc<Profile>> = LazyLock::new(|| {
    let mut p = ColorProfile::new_srgb();
    let g = Some(moxcms::ToneReprCurve::Lut(vec![]));
    (p.red_trc, p.green_trc, p.blue_trc) = (g.clone(), g.clone(), g);
    p.cicp = None;
    builtin("sRGB (linear)", p)
});
pub fn linear_srgb() -> Arc<Profile> {
    LINEAR.clone()
}
/// ICC-Daten für lineare Graustufen; ohne sie halten andere Programme die Werte für sRGB-Tonwerte.
pub fn linear_gray_icc() -> &'static [u8] {
    static ICC: LazyLock<Vec<u8>> = LazyLock::new(|| ColorProfile::new_gray_with_gamma(1.0).encode().unwrap_or_default());
    &ICC
}
/// Profil für Werte, die aus einer linearen Datei stammen und jetzt die Tonkurve von sRGB tragen.
/// `None`, wenn das schlicht sRGB ist.
pub fn from_linear(icc: &[u8]) -> Option<Arc<Profile>> {
    let p = Profile::parse(icc).filter(|p| p.mode == Mode::Rgb)?;
    let (a, b) = (&p.cms, &SRGB.cms);
    let near = [(a.red_colorant, b.red_colorant), (a.green_colorant, b.green_colorant), (a.blue_colorant, b.blue_colorant)]
        .iter()
        .all(|(a, b)| (a.x - b.x).abs().max((a.y - b.y).abs()).max((a.z - b.z).abs()) < 0.002);
    // Tabellenprofile haben keine Grundfarben, an denen sich die Kurve tauschen ließe.
    if near || a.red_trc.is_none() || a.red_colorant.x == 0.0 {
        return None;
    }
    let mut c = ColorProfile::new_srgb();
    (c.red_colorant, c.green_colorant, c.blue_colorant) = (a.red_colorant, a.green_colorant, a.blue_colorant);
    c.cicp = None;
    Some(builtin(&p.name, c))
}
static OTHERS: LazyLock<Vec<Arc<Profile>>> = LazyLock::new(|| {
    vec![
        builtin("A98 RGB (großer Farbraum)", a98()),
        builtin("Display P3", ColorProfile::new_display_p3()),
        builtin("ProPhoto RGB", ColorProfile::new_pro_photo_rgb()),
        builtin("Rec. 2020", ColorProfile::new_bt2020()),
    ]
});
static COATED: LazyLock<Arc<Profile>> =
    LazyLock::new(|| Profile::parse(include_bytes!("../assets/PixelFlop-Coated.icc")).expect("mitgeliefertes Profil ist gültig"));

/// Farbraum mit den Grundfarben von 1998 und Gamma 2,2, üblich in Fotografie und Druckvorstufe.
fn a98() -> ColorProfile {
    let mut p = ColorProfile::new_srgb();
    let xyz = |x, y, z| moxcms::Xyzd { x, y, z };
    p.red_colorant = xyz(0.60974, 0.31111, 0.01947);
    p.green_colorant = xyz(0.20528, 0.62567, 0.06087);
    p.blue_colorant = xyz(0.14919, 0.06322, 0.74457);
    let g = Some(moxcms::curve_from_gamma(563.0 / 256.0));
    (p.red_trc, p.green_trc, p.blue_trc) = (g.clone(), g.clone(), g);
    p.cicp = None;
    p
}

/// Arbeitsraum hinter Lab: sehr groß, Weiß bei D50, reines Gamma 461/256.
static WIDE: LazyLock<Arc<Profile>> = LazyLock::new(|| {
    let mut p = ColorProfile::new_pro_photo_rgb();
    let g = Some(moxcms::curve_from_gamma(WIDE_GAMMA));
    (p.red_trc, p.green_trc, p.blue_trc) = (g.clone(), g.clone(), g);
    builtin("Wide", p)
});
const WIDE_GAMMA: f32 = 461.0 / 256.0;
const D50: [f32; 3] = [0.9642, 1.0, 0.8249];
/// Matrix des Arbeitsraums nach XYZ und zurück.
static WIDE_XYZ: LazyLock<([[f32; 3]; 3], [[f32; 3]; 3])> = LazyLock::new(|| {
    let (r, g, b) = (WIDE.cms.red_colorant, WIDE.cms.green_colorant, WIDE.cms.blue_colorant);
    let mut m = [[r.x, g.x, b.x], [r.y, g.y, b.y], [r.z, g.z, b.z]];
    // Weiß soll genau auf L = 100, a = b = 0 fallen.
    for (row, w) in m.iter_mut().zip(D50) {
        let k = w as f64 / row.iter().sum::<f64>();
        row.iter_mut().for_each(|v| *v *= k);
    }
    let c = |a: usize, b: usize, c: usize, d: usize| m[a][b] * m[c][d] - m[a][d] * m[c][b];
    let det = m[0][0] * c(1, 1, 2, 2) - m[0][1] * c(1, 0, 2, 2) + m[0][2] * c(1, 0, 2, 1);
    let i = [
        [c(1, 1, 2, 2), -c(0, 1, 2, 2), c(0, 1, 1, 2)],
        [-c(1, 0, 2, 2), c(0, 0, 2, 2), -c(0, 0, 1, 2)],
        [c(1, 0, 2, 1), -c(0, 0, 2, 1), c(0, 0, 1, 1)],
    ];
    (m.map(|r| r.map(|v| v as f32)), i.map(|r| r.map(|v| (v / det) as f32)))
});
#[inline]
fn mat(m: &[[f32; 3]; 3], v: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|i| m[i][0] * v[0] + m[i][1] * v[1] + m[i][2] * v[2])
}
/// Beide Matrizen des Arbeitsraums hinter Lab, zeilenweise, für die Grafikkarte.
pub fn wide_matrices() -> Vec<f32> {
    let (a, b) = &*WIDE_XYZ;
    a.iter().chain(b).flatten().copied().collect()
}
/// Lab in Kanalwerten (0 bis 1) nach RGB im Arbeitsraum (0 bis 1).
#[inline]
pub fn lab_to_wide(c: [f32; 3]) -> [f32; 3] {
    let y = (c[0] * 100.0 + 16.0) / 116.0;
    let f = [y + (c[1] * 255.0 - 128.0) / 500.0, y, y - (c[2] * 255.0 - 128.0) / 200.0];
    let x = [0, 1, 2].map(|i| D50[i] * if f[i] > 6.0 / 29.0 { f[i] * f[i] * f[i] } else { (f[i] - 4.0 / 29.0) * 0.128_418_55 });
    mat(&WIDE_XYZ.1, x).map(|v| v.clamp(0.0, 1.0).powf(1.0 / WIDE_GAMMA))
}
/// Umkehrung von `lab_to_wide`.
#[inline]
pub fn wide_to_lab(c: [f32; 3]) -> [f32; 3] {
    let x = mat(&WIDE_XYZ.0, c.map(|v| v.max(0.0).powf(WIDE_GAMMA)));
    let f = [0, 1, 2].map(|i| {
        let t = x[i] / D50[i];
        if t > 0.008_856_452 { t.cbrt() } else { t * 7.787_037 + 4.0 / 29.0 }
    });
    [(116.0 * f[1] - 16.0) / 100.0, (500.0 * (f[0] - f[1]) + 128.0) / 255.0, (200.0 * (f[1] - f[2]) + 128.0) / 255.0].map(|v| v.clamp(0.0, 1.0))
}
/// Ganze Bilder zwischen Lab und dem Arbeitsraum umrechnen, damit RGB-Filter auch in Lab stimmen.
pub fn lab_as_wide(b: &PixelBuf) -> PixelBuf {
    swap_lab(b, false, &lab_to_wide)
}
pub fn wide_as_lab(b: &PixelBuf) -> PixelBuf {
    swap_lab(b, true, &wide_to_lab)
}
fn swap_lab(b: &PixelBuf, lab: bool, f: &(dyn Fn([f32; 3]) -> [f32; 3] + Sync)) -> PixelBuf {
    let mut o = b.clone();
    if !lab && !b.deep() {
        // Der Zwischenschritt braucht mehr Stufen als 8 Bit.
        o.set_depth(16);
    }
    o.lab = lab;
    o.rows(|_, r| {
        for x in 0..r.len() {
            let p = r.px(x);
            let c = f([p[0] / 255.0, p[1] / 255.0, p[2] / 255.0]).map(|v| v * 255.0);
            r.put(x, [c[0], c[1], c[2], p[3]]);
        }
    });
    o
}
/// Eine Farbe aus Lab-Werten in den Arbeitsraum, 0 bis 255.
pub fn tint_to_wide(t: Tint) -> Tint {
    let c = lab_to_wide([t.px[0] / 255.0, t.px[1] / 255.0, t.px[2] / 255.0]).map(|v| v * 255.0);
    Tint { px: [c[0], c[1], c[2], t.px[3]], k: 255.0 }
}

fn special(name: &str, mode: Mode, of: &Profile) -> Arc<Profile> {
    Arc::new(Profile { name: name.into(), mode, icc: vec![], id: of.id ^ (0x9E37_79B9 + mode as u64), cms: of.cms.clone() })
}
static LAB: LazyLock<Arc<Profile>> = LazyLock::new(|| special("Lab (D50)", Mode::Lab, &WIDE));
static GRAY: LazyLock<Arc<Profile>> = LazyLock::new(|| special("Graustufen (sRGB-Tonwerte)", Mode::Gray, &SRGB));

pub fn srgb() -> Arc<Profile> {
    SRGB.clone()
}
/// Mitgeliefertes CMYK-Profil: gerechnete Näherung an Offsetdruck auf gestrichenem Papier.
pub fn coated() -> Arc<Profile> {
    COATED.clone()
}
pub fn default_for(m: Mode) -> Arc<Profile> {
    match m {
        Mode::Rgb => srgb(),
        Mode::Cmyk => coated(),
        Mode::Lab => LAB.clone(),
        Mode::Gray | Mode::Duotone | Mode::Multichannel => GRAY.clone(),
    }
}

/// Tonkurve von sRGB, auch für Werte über Weiß.
#[inline]
pub fn encode_srgb(v: f32) -> f32 {
    if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}
#[inline]
pub fn decode_srgb(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}
pub fn builtins() -> Vec<Arc<Profile>> {
    let mut v = vec![srgb()];
    v.extend(OTHERS.iter().cloned());
    v.push(coated());
    v.push(LAB.clone());
    v.push(GRAY.clone());
    v
}

/// Name aus dem `desc`-Eintrag, ältere und neuere Fassung.
fn description(d: &[u8]) -> Option<String> {
    let u32_at = |i: usize| Some(u32::from_be_bytes(d.get(i..i.checked_add(4)?)?.try_into().ok()?) as usize);
    for i in 0..u32_at(128)?.min(200) {
        let e = 132 + i * 12;
        if d.get(e..e + 4)? != b"desc" {
            continue;
        }
        let o = u32_at(e + 4)?;
        let s = match d.get(o..o.checked_add(4)?)? {
            b"desc" => {
                let n = u32_at(o + 8)?;
                String::from_utf8_lossy(d.get(o + 12..o.checked_add(12)?.checked_add(n)?)?).into_owned()
            }
            b"mluc" => {
                let (n, p) = (u32_at(o + 20)?, u32_at(o + 24)?);
                let a = o.checked_add(p)?;
                let u: Vec<u16> = d.get(a..a.checked_add(n)?)?.chunks_exact(2).map(|b| u16::from_be_bytes([b[0], b[1]])).collect();
                String::from_utf16_lossy(&u)
            }
            _ => return None,
        };
        let s = s.trim_matches(|c: char| c == '\0' || c.is_whitespace()).to_string();
        return (!s.is_empty()).then_some(s);
    }
    None
}

fn transform(a: &Profile, b: &Profile, i: Intent) -> Option<Arc<Transform16BitExecutor>> {
    let lay = |m: Mode| if m == Mode::Cmyk { Layout::Rgba } else { Layout::Rgb };
    let o = TransformOptions {
        rendering_intent: match i {
            Intent::Perceptual => RenderingIntent::Perceptual,
            Intent::Relative => RenderingIntent::RelativeColorimetric,
            Intent::Saturation => RenderingIntent::Saturation,
            Intent::Absolute => RenderingIntent::AbsoluteColorimetric,
        },
        allow_use_cicp_transfer: false,
        // Mit Festkommazahlen verfälscht die Bibliothek sehr große Farbräume.
        prefer_fixed_point: false,
        ..Default::default()
    };
    a.cms.create_transform_16bit(lay(a.mode), &b.cms, lay(b.mode), o).ok()
}

/// Umrechnung zwischen zwei Profilen. `None` als Rechenweg heißt: gleiche Zahlen.
pub struct Convert {
    ex: Option<Arc<Transform16BitExecutor>>,
    same: bool,
    from: Mode,
    to: Mode,
}

type Key = (u64, u64, Intent);
/// Muster in Buntfarben und, bei CMYK, sein Schwarzanteil.
type Split = (Arc<Texture>, Option<Arc<Texture>>);

static CACHE: LazyLock<Mutex<HashMap<Key, Arc<Convert>>>> = LazyLock::new(Default::default);

/// Liefert die Umrechnung und hält sie vor. Scheitert sie, bleiben die Zahlen gleich.
pub fn convert(a: &Profile, b: &Profile, i: Intent) -> Arc<Convert> {
    let key = (a.id, b.id, i);
    let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(x) = c.get(&key) {
        return x.clone();
    }
    if c.len() > 24 {
        c.clear();
    }
    // Hinter Lab und Graustufen stehen eigene Rechenwege; dazwischen übersetzen die Profile wie sonst.
    let base = |p: &Profile| match p.mode {
        Mode::Lab => WIDE.id,
        Mode::Cmyk | Mode::Rgb => p.id,
        _ => SRGB.id,
    };
    let ex = if a.id == b.id || base(a) == base(b) { None } else { transform(a, b, i) };
    let x = Arc::new(Convert { ex, same: a.id == b.id, from: a.mode, to: b.mode });
    c.insert(key, x.clone());
    x
}

impl Convert {
    pub fn is_identity(&self) -> bool {
        self.same || self.ex.is_none() && self.from == self.to
    }
    /// Rechnet eine Zeile um: je Pixel Farbe, Deckkraft und Schwarz, 0 bis 255.
    fn line(&self, px: &mut [[f32; 5]], src: &mut Vec<u16>, dst: &mut Vec<u16>) {
        if self.is_identity() {
            return;
        }
        if self.from == Mode::Lab {
            for p in px.iter_mut() {
                let c = lab_to_wide([p[0] / 255.0, p[1] / 255.0, p[2] / 255.0]);
                (0..3).for_each(|i| p[i] = c[i] * 255.0);
            }
        }
        // Werte über Weiß (nur 32 Bit) laufen verkleinert durch das Profil und werden danach wieder angehoben.
        let hot: Vec<(usize, f32)> = if self.from != Mode::Cmyk && self.to != Mode::Cmyk && self.to != Mode::Lab {
            px.iter().enumerate().filter_map(|(i, p)| Some((i, p[0].max(p[1]).max(p[2]))).filter(|m| m.1 > 255.0)).collect()
        } else {
            vec![]
        };
        let scale = |p: &mut [f32; 5], k: f32| (0..3).for_each(|i| p[i] = encode_srgb(decode_srgb(p[i] / 255.0) * k) * 255.0);
        let peak = |m: f32| decode_srgb(m / 255.0);
        hot.iter().for_each(|(i, m)| scale(&mut px[*i], 1.0 / peak(*m)));
        self.through(px, src, dst);
        match self.to {
            Mode::Lab => px.iter_mut().for_each(|p| {
                let c = wide_to_lab([p[0] / 255.0, p[1] / 255.0, p[2] / 255.0]);
                (0..3).for_each(|i| p[i] = c[i] * 255.0);
            }),
            // Grau aus der Leuchtdichte, nicht aus dem Mittel der Tonwerte.
            m if m.is_gray() => px.iter_mut().for_each(|p| {
                if p[0] != p[1] || p[1] != p[2] {
                    let l = [p[0], p[1], p[2]].map(|v| decode_srgb(v / 255.0));
                    let g = encode_srgb(0.2126 * l[0] + 0.7152 * l[1] + 0.0722 * l[2]) * 255.0;
                    (p[0], p[1], p[2]) = (g, g, g);
                }
            }),
            _ => {}
        }
        hot.iter().for_each(|(i, m)| scale(&mut px[*i], peak(*m)));
    }
    /// Der Schritt durch die ICC-Profile.
    fn through(&self, px: &mut [[f32; 5]], src: &mut Vec<u16>, dst: &mut Vec<u16>) {
        let Some(ex) = &self.ex else { return };
        let e = |v: f32| (v * 257.0 + 0.5) as u16;
        src.clear();
        for p in px.iter() {
            src.extend([e(p[0]), e(p[1]), e(p[2])]);
            if self.from == Mode::Cmyk {
                src.push(e(p[4]));
                let n = src.len() - 4;
                src[n..].iter_mut().for_each(|v| *v = 65535 - *v);
            }
        }
        let n = if self.to == Mode::Cmyk { 4 } else { 3 };
        dst.clear();
        dst.resize(px.len() * n, 0);
        if ex.transform(src, dst).is_err() {
            return;
        }
        for (p, d) in px.iter_mut().zip(dst.chunks_exact(n)) {
            if n == 4 {
                let v = [d[0], d[1], d[2], d[3]].map(|v| (65535 - v) as f32 / 257.0);
                *p = [v[0], v[1], v[2], p[3], v[3]];
            } else {
                *p = [d[0] as f32 / 257.0, d[1] as f32 / 257.0, d[2] as f32 / 257.0, p[3], 255.0];
            }
        }
    }
    pub fn one(&self, t: Tint) -> Tint {
        let mut p = [[t.px[0], t.px[1], t.px[2], t.px[3], t.k]];
        self.line(&mut p, &mut vec![], &mut vec![]);
        let [r, g, b, a, k] = p[0];
        Tint { px: [r, g, b, a], k }
    }
    /// Rechnet ein ganzes Bild um; die Farbtiefe bleibt.
    pub fn buf(&self, b: &PixelBuf) -> PixelBuf {
        if self.is_identity() || b.w == 0 {
            return b.clone();
        }
        let mut o = b.plane_like(b.w, b.h);
        o.lab = self.to == Mode::Lab;
        if self.to == Mode::Cmyk {
            o.k = Some(Box::new(o.clone()));
        }
        let w = b.w as usize;
        o.planes().par_iter_mut().enumerate().for_each_init(
            || (vec![], vec![], vec![]),
            |(px, src, dst), (y, (row, kr))| {
                px.clear();
                px.extend((0..w).map(|x| {
                    let i = (y * w + x) * 4;
                    let c = b.at(i);
                    [c[0], c[1], c[2], c[3], b.k.as_ref().map_or(255.0, |k| k.at(i)[0])]
                }));
                self.line(px, src, dst);
                for (x, p) in px.iter().enumerate() {
                    if p[3] > 0.0 {
                        row.put(x, [p[0], p[1], p[2], p[3]]);
                        if let Some(k) = kr {
                            k.put(x, [p[4], p[4], p[4], p[3]]);
                        }
                    }
                }
            },
        );
        o
    }
}

/// Wie ein Dokument Farben versteht: Modell, Profil und eigene Druckfarben.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ColorSetup {
    pub mode: Mode,
    /// Ohne Eintrag gilt das Standardprofil des Modells.
    #[serde(skip)]
    pub profile: Option<Arc<Profile>>,
    /// Über CMYK-Regler gewählte Farben: sRGB-Farbe und ihre genauen Druckanteile (0 bis 100 %).
    pub inks: Vec<([u8; 3], [f32; 4])>,
    /// Druckfarben im Duplexmodus.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub duo: Vec<DuoInk>,
    /// Bitmap und indizierte Farben: Nur diese Farben sind erlaubt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<crate::palette::Table>,
    /// 32 Bit: Werte über Weiß bleiben erhalten.
    #[serde(skip)]
    pub hdr: bool,
}

/// Eine Druckfarbe im Duplexmodus. Die Kurve ordnet jedem Tonwert (0 bis 255) die gedruckte Farbmenge zu.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DuoInk {
    pub name: String,
    pub color: [u8; 3],
    pub curve: crate::adjust::CurvePoints,
}
impl DuoInk {
    pub fn new(name: &str, color: [u8; 3]) -> Self {
        Self { name: name.into(), color, curve: crate::adjust::identity_curve() }
    }
}
/// Deckt eine Farbe mit Druckfarbe ab: `a` ist die Menge, `solidity` die Deckkraft der Farbe selbst.
#[inline]
pub fn print_ink(under: [f32; 3], ink: [f32; 3], a: f32, solidity: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| {
        let full = under[i] * ink[i] / 255.0;
        under[i] + (full + (ink[i] - full) * solidity - under[i]) * a
    })
}

impl ColorSetup {
    pub fn is_lab(&self) -> bool {
        self.mode == Mode::Lab
    }
    pub fn is_gray(&self) -> bool {
        self.mode.is_gray()
    }
    /// Müssen Farben aus Text, Formen und Stilen übersetzt werden?
    pub fn translates(&self) -> bool {
        self.mode != Mode::Rgb
    }
    /// Bildschirmfarbe (0 bis 255) zu jedem Grauwert im Duplexmodus.
    pub fn duo_table(&self) -> Vec<[f32; 3]> {
        let inks: Vec<_> = self.duo.iter().map(|i| (i.color.map(f32::from), crate::adjust::curve_lut(&i.curve))).collect();
        (0..256)
            .map(|g| inks.iter().fold([255.0; 3], |c, (ink, curve)| print_ink(c, *ink, curve[255 - g].clamp(0.0, 1.0), 0.0)))
            .collect()
    }
    /// Rechnet Dokumentwerte in ein anderes Profil um; bei Duplex mit den Druckfarben.
    pub fn out(&self, b: &PixelBuf, to: &Profile, intent: Intent) -> PixelBuf {
        if self.mode != Mode::Duotone || self.duo.is_empty() {
            return convert(&self.profile(), to, intent).buf(b);
        }
        let t = self.duo_table();
        let mut o = b.clone();
        o.rows(|_, r| {
            for x in 0..r.len() {
                let p = r.px(x);
                let v = p[0].clamp(0.0, 255.0);
                let i = (v as usize).min(254);
                let f = v - i as f32;
                let c = [0, 1, 2].map(|k| t[i][k] + (t[i + 1][k] - t[i][k]) * f);
                r.put(x, [c[0], c[1], c[2], p[3]]);
            }
        });
        convert(&SRGB, to, intent).buf(&o)
    }
    pub fn profile(&self) -> Arc<Profile> {
        self.profile.clone().unwrap_or_else(|| default_for(self.mode))
    }
    pub fn is_cmyk(&self) -> bool {
        self.mode == Mode::Cmyk
    }
    /// Kennzahl, die sich ändert, sobald Farben anders übersetzt werden.
    pub fn key(&self) -> u64 {
        let mut h = std::hash::DefaultHasher::new();
        (self.mode, self.profile().id).hash(&mut h);
        for (c, i) in &self.inks {
            (c, i.map(f32::to_bits)).hash(&mut h);
        }
        self.hdr.hash(&mut h);
        h.finish()
    }
    fn fixed(&self, c: [u8; 3]) -> Option<[f32; 4]> {
        if let Some(i) = self.inks.iter().rev().find(|i| i.0 == c) {
            return Some(i.1.map(|v| 255.0 - v * 2.55));
        }
        match c {
            // Reines Schwarz druckt nur mit Schwarz, sonst franst feiner Text farbig aus.
            [0, 0, 0] => Some([255.0, 255.0, 255.0, 0.0]),
            [255, 255, 255] => Some([255.0; 4]),
            _ => None,
        }
    }
    /// Übersetzt eine gewählte Farbe in die Werte des Dokuments.
    pub fn tint(&self, c: Rgba) -> Tint {
        if !self.translates() {
            return c.into();
        }
        if !self.is_cmyk() {
            return convert(&SRGB, &self.profile(), Intent::Perceptual).one(c.into());
        }
        match self.fixed([c[0], c[1], c[2]]) {
            Some(i) => Tint { px: [i[0], i[1], i[2], c[3] as f32], k: i[3] },
            None => convert(&SRGB, &self.profile(), Intent::Perceptual).one(c.into()),
        }
    }
    /// Verlaufsfarben in Dokumentwerten, getrennt nach Buntfarben und Schwarz.
    pub fn split_stops(&self, s: &[GradientStop]) -> (Vec<GradientStop>, Vec<GradientStop>) {
        let part = |black: bool| {
            let f = |s: &GradientStop| {
                let t = self.tint(s.color);
                GradientStop { pos: s.pos, color: if black { t.black() } else { t.px }.map(|v| (v + 0.5) as u8) }
            };
            s.iter().map(f).collect()
        };
        (part(false), part(true))
    }
    /// Füllung in Dokumentwerten; der zweite Teil gehört in den Schwarzkanal und fehlt bei RGB.
    pub fn split_fill(&self, f: &FillSpec) -> (FillSpec, Option<FillSpec>) {
        if !self.translates() {
            return (f.clone(), None);
        }
        if let FillSpec::Tile { image, scale } = f {
            let (a, b) = self.split_texture(image);
            let full = |image| FillSpec::Tile { image, scale: *scale };
            return (full(a), b.map(full));
        }
        let part = |black: bool| {
            let mut n = f.clone();
            n.map_colors(&|c| {
                let t = self.tint(c);
                if black { t.black() } else { t.px }.map(|v| (v + 0.5) as u8)
            });
            n
        };
        (part(false), self.is_cmyk().then(|| part(true)))
    }
    /// Muster in Dokumentwerten. Das Umrechnen dauert, deshalb bleiben die letzten im Speicher.
    fn split_texture(&self, t: &Arc<Texture>) -> Split {
        static SEEN: Mutex<Vec<(Arc<Texture>, u64, Split)>> = Mutex::new(Vec::new());
        let key = self.key();
        let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = seen.iter().find(|s| Arc::ptr_eq(&s.0, t) && s.1 == key) {
            return s.2.clone();
        }
        let part = |black: bool| {
            let mut o = (**t).clone();
            let mut last = ([0; 4], [0; 4]);
            for (i, p) in o.data.chunks_exact_mut(4).enumerate() {
                let c = [p[0], p[1], p[2], p[3]];
                if i == 0 || c != last.0 {
                    let t = self.tint(c);
                    last = (c, if black { t.black() } else { t.px }.map(|v| (v + 0.5) as u8));
                }
                p.copy_from_slice(&last.1);
            }
            Arc::new(o)
        };
        let s = (part(false), self.is_cmyk().then(|| part(true)));
        if seen.len() > 7 {
            seen.remove(0);
        }
        seen.push((t.clone(), key, s.clone()));
        s
    }
    /// Druckanteile einer Farbe in Prozent, für die CMYK-Regler.
    pub fn cmyk_of(&self, c: [u8; 3]) -> [f32; 4] {
        let s = if self.is_cmyk() { self.clone() } else { ColorSetup { mode: Mode::Cmyk, ..Default::default() } };
        let t = s.tint([c[0], c[1], c[2], 255]);
        [t.px[0], t.px[1], t.px[2], t.k].map(|v| (255.0 - v) / 2.55)
    }
    /// Zeigt, wie Druckanteile am Bildschirm aussehen.
    pub fn rgb_of(&self, ink: [f32; 4]) -> [u8; 3] {
        let p = if self.is_cmyk() { self.profile() } else { coated() };
        let v = ink.map(|v| 255.0 - v.clamp(0.0, 100.0) * 2.55);
        let t = convert(&p, &SRGB, Intent::Perceptual).one(Tint { px: [v[0], v[1], v[2], 255.0], k: v[3] });
        [t.px[0], t.px[1], t.px[2]].map(|v| (v + 0.5) as u8)
    }
    /// Merkt sich genaue Druckanteile und liefert die Farbe, unter der sie geführt werden.
    pub fn remember(&mut self, ink: [f32; 4]) -> [u8; 3] {
        let mut c = self.rgb_of(ink);
        // Andere Anteile können gleich aussehen; dann bekommt die neue Mischung einen kaum anderen Ton.
        for i in 0..24 {
            match self.fixed(c) {
                Some(v) if (0..4).any(|k| (v[k] - (255.0 - ink[k] * 2.55)).abs() > 0.2) => {
                    let j = i % 3;
                    c[j] = if c[j] >= 128 { c[j] - 1 } else { c[j] + 1 };
                }
                _ => break,
            }
        }
        self.inks.retain(|i| i.0 != c);
        self.inks.push((c, ink));
        c
    }
    /// Bild aus sRGB-Farben in die Zahlen des Dokuments; für Text, Formen, Stile und Eingefügtes.
    ///
    /// Bilder mit wenigen Farben gelten als Grafik: Dort bleiben gewählte Druckfarben und reines Schwarz genau.
    pub fn import(&self, b: &PixelBuf) -> PixelBuf {
        if !self.translates() || b.k.is_some() || b.lab {
            return b.clone();
        }
        if !self.is_cmyk() {
            return convert(&SRGB, &self.profile(), Intent::Perceptual).buf(b);
        }
        let mut o = convert(&SRGB, &self.profile(), Intent::Perceptual).buf(b);
        if o.k.is_none() {
            let mut k = o.plane_like(b.w, b.h);
            k.rows(|y, r| (0..r.len()).for_each(|x| r.put(x, [255.0, 255.0, 255.0, b.px(x as i32, y as i32)[3]])));
            o.k = Some(Box::new(k));
        }
        let few = few_colors(b);
        let fixed: Vec<([u8; 3], [f32; 4])> = few.iter().filter_map(|c| Some((*c, self.fixed(*c)?))).collect();
        if !fixed.is_empty() {
            let w = b.w as usize;
            o.planes().par_iter_mut().enumerate().for_each(|(y, (row, kr))| {
                for x in 0..w {
                    let i = (y * w + x) * 4;
                    if let Some((_, v)) = fixed.iter().find(|f| f.0[..] == b.data[i..i + 3]) {
                        let a = b.at(i)[3];
                        row.put(x, [v[0], v[1], v[2], a]);
                        if let Some(k) = kr {
                            k.put(x, [v[3], v[3], v[3], a]);
                        }
                    }
                }
            });
        }
        o
    }
}

/// Bis zu acht verschiedene Farben; bei mehr eine leere Liste.
fn few_colors(b: &PixelBuf) -> Vec<[u8; 3]> {
    let mut v: Vec<[u8; 3]> = vec![];
    for p in b.data.chunks_exact(4).filter(|p| p[3] > 0) {
        let c = [p[0], p[1], p[2]];
        if v.last() == Some(&c) || v.contains(&c) {
            continue;
        }
        if v.len() == 8 {
            return vec![];
        }
        v.push(c);
    }
    v
}

/// Ansicht am Bildschirm, wahlweise mit simuliertem Druck.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Proof {
    /// Zu simulierendes Ausgabeprofil.
    pub target: Option<Arc<Profile>>,
    pub intent: Intent,
    /// Farben markieren, die das Ausgabeprofil nicht trifft.
    pub gamut: bool,
    /// Helligkeit der Anzeige bei 32 Bit, in Blendenstufen.
    pub exposure: f32,
    pub vision: Vision,
    /// Farbprofil des Monitors; ohne Angabe sRGB.
    pub screen: Option<Arc<Profile>>,
}

/// Farbsehen, das die Ansicht nachstellt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Vision {
    #[default]
    Normal,
    /// Rotblind.
    Protan,
    /// Grünblind.
    Deutan,
    /// Blaublind.
    Tritan,
    /// Farbenblind.
    Mono,
}
impl Vision {
    pub const ALL: [Vision; 4] = [Vision::Protan, Vision::Deutan, Vision::Tritan, Vision::Mono];
    pub fn name(self, de: bool) -> &'static str {
        let (d, e) = match self {
            Vision::Normal => ("Normales Farbsehen", "Normal Color Vision"),
            Vision::Protan => ("Rotblind (Protanopie)", "Red-Blind (Protanopia)"),
            Vision::Deutan => ("Grünblind (Deuteranopie)", "Green-Blind (Deuteranopia)"),
            Vision::Tritan => ("Blaublind (Tritanopie)", "Blue-Blind (Tritanopia)"),
            Vision::Mono => ("Farbenblind (Achromatopsie)", "Color-Blind (Achromatopsia)"),
        };
        if de { d } else { e }
    }
    /// Matrix auf lineare sRGB-Werte, nach dem Modell von Machado, Oliveira und Fernandes (2009).
    fn matrix(self) -> Option<[[f32; 3]; 3]> {
        Some(match self {
            Vision::Normal => return None,
            Vision::Protan => [[0.152286, 1.052583, -0.204868], [0.114503, 0.786281, 0.099216], [-0.003882, -0.048116, 1.051998]],
            Vision::Deutan => [[0.367322, 0.860646, -0.227968], [0.280085, 0.672501, 0.047413], [-0.011820, 0.042940, 0.968881]],
            Vision::Tritan => [[1.255528, -0.076749, -0.178779], [-0.078411, 0.930809, 0.147602], [0.004733, 0.691367, 0.303900]],
            Vision::Mono => [[0.2126, 0.7152, 0.0722]; 3],
        })
    }
    /// Stellt ein 8-Bit-Bild in sRGB so dar, wie es mit diesem Farbsehen wirkt.
    pub fn show(self, b: &mut PixelBuf) {
        let Some(m) = self.matrix() else { return };
        let lin: Vec<f32> = (0..256).map(|v| decode_srgb(v as f32 / 255.0)).collect();
        b.data.par_chunks_mut(4).for_each(|c| {
            let l = [lin[c[0] as usize], lin[c[1] as usize], lin[c[2] as usize]];
            for (o, r) in c.iter_mut().zip(m) {
                *o = (encode_srgb((r[0] * l[0] + r[1] * l[1] + r[2] * l[2]).clamp(0.0, 1.0)) * 255.0).round() as u8;
            }
        });
    }
}

/// Lab-Werte einer sRGB-Farbe, um Abweichungen zu messen.
fn lab(c: [f32; 3]) -> [f32; 3] {
    let l = c.map(|v| decode_srgb(v / 255.0));
    let x = [
        (0.4124 * l[0] + 0.3576 * l[1] + 0.1805 * l[2]) / 0.9505,
        0.2126 * l[0] + 0.7152 * l[1] + 0.0722 * l[2],
        (0.0193 * l[0] + 0.1192 * l[1] + 0.9505 * l[2]) / 1.089,
    ]
    .map(|v| if v > 0.008856 { v.cbrt() } else { 7.787 * v + 16.0 / 116.0 });
    [116.0 * x[1] - 16.0, 500.0 * (x[0] - x[1]), 200.0 * (x[1] - x[2])]
}

/// Übersetzt Dokumentwerte in sRGB, die Farbtiefe bleibt.
pub fn to_srgb(b: PixelBuf, setup: &ColorSetup) -> PixelBuf {
    if !setup.translates() && setup.profile().is_srgb() {
        return b;
    }
    let mut o = setup.out(&b, &SRGB, Intent::Perceptual);
    o.k = None;
    o
}

/// Übersetzt Dokumentwerte in 8-Bit-sRGB für den Bildschirm.
pub fn to_screen(b: PixelBuf, setup: &ColorSetup, proof: &Proof) -> PixelBuf {
    let Some(s) = proof.screen.as_ref().filter(|s| s.mode == Mode::Rgb) else {
        let mut o = proofed(b, setup, proof);
        proof.vision.show(&mut o);
        return o;
    };
    // Ohne Zwischenschritt über sRGB, damit ein Monitor mit großem Farbraum ihn auch zeigt.
    let plain = !proof.gamut && proof.vision == Vision::Normal && setup.table.is_none() && (b.fl.is_none() || proof.exposure == 0.0);
    let mut o = if plain {
        match &proof.target {
            Some(t) => convert(t, s, Intent::Perceptual).buf(&setup.out(&b, t, proof.intent)),
            None => setup.out(&b, s, Intent::Perceptual),
        }
    } else {
        let mut o = proofed(b, setup, proof);
        proof.vision.show(&mut o);
        convert(&SRGB, s, Intent::Perceptual).buf(&o)
    };
    o.k = None;
    o.set_depth(8);
    o
}
fn proofed(b: PixelBuf, setup: &ColorSetup, proof: &Proof) -> PixelBuf {
    let direct = |mut b: PixelBuf| {
        if let Some(t) = &setup.table {
            t.snap(&mut b);
        }
        let mut o = to_srgb(b, setup);
        if o.fl.is_some() && proof.exposure != 0.0 {
            let k = 2f32.powf(proof.exposure);
            o.rows(|_, r| {
                for x in 0..r.len() {
                    let p = r.px(x);
                    let f = |v: f32| encode_srgb(decode_srgb(v / 255.0) * k) * 255.0;
                    r.put(x, [f(p[0]), f(p[1]), f(p[2]), p[3]]);
                }
            });
        }
        o.set_depth(8);
        o
    };
    let Some(t) = &proof.target else { return direct(b) };
    let there = setup.out(&b, t, proof.intent);
    let mut o = convert(t, &SRGB, Intent::Perceptual).buf(&there);
    o.k = None;
    o.set_depth(8);
    if proof.gamut {
        // Hin und zurück farbmetrisch: Was dabei sichtbar abweicht, liegt außerhalb.
        let rel = convert(t, &SRGB, Intent::Relative).buf(&setup.out(&b, t, Intent::Relative));
        let src = direct(b);
        o.rows(|y, r| {
            for x in 0..r.len() {
                let (s, d) = (src.px(x as i32, y as i32), rel.px(x as i32, y as i32));
                let (u, v) = (lab([s[0], s[1], s[2]]), lab([d[0], d[1], d[2]]));
                if s[3] > 0.0 && (0..3).map(|i| (u[i] - v[i]).powi(2)).sum::<f32>() > 100.0 {
                    r.put(x, [150.0, 150.0, 150.0, s[3]]);
                }
            }
        });
    }
    o
}
