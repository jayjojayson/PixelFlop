//! Farbmodelle, ICC-Profile und Umrechnungen.
//!
//! Dokumente rechnen in ihren eigenen Zahlen. Erst für Anzeige, Umwandlung und Export werden Farben über die
//! Profile übersetzt. Malfarben, Text und Formen sind in sRGB angegeben; CMYK-Dokumente merken sich dazu
//! eigene Druckfarben, wenn sie über CMYK-Regler gewählt wurden.

use crate::adjust::GradientStop;
use crate::buffer::{PixelBuf, Rgba, Tint};
use crate::document::FillSpec;
use moxcms::{ColorProfile, DataColorSpace, Layout, RenderingIntent, Transform16BitExecutor, TransformOptions};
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
}
impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Mode::Rgb => "RGB",
            Mode::Cmyk => "CMYK",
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

/// Ein geprüftes ICC-Profil für RGB oder CMYK.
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

fn builtin(name: &str, cms: ColorProfile) -> Arc<Profile> {
    let icc = cms.encode().unwrap_or_default();
    let mut h = std::hash::DefaultHasher::new();
    icc.hash(&mut h);
    // Aus den eigenen Bytes gelesen, damit ein gespeichertes und wieder geöffnetes Profil dasselbe bleibt.
    let cms = ColorProfile::new_from_slice(&icc).unwrap_or(cms);
    Arc::new(Profile { name: name.into(), mode: Mode::Rgb, icc, id: h.finish(), cms })
}

static SRGB: LazyLock<Arc<Profile>> = LazyLock::new(|| builtin("sRGB", ColorProfile::new_srgb()));
static OTHERS: LazyLock<Vec<Arc<Profile>>> = LazyLock::new(|| {
    vec![
        builtin("A98 RGB (großer Farbraum)", ColorProfile::new_adobe_rgb()),
        builtin("Display P3", ColorProfile::new_display_p3()),
        builtin("ProPhoto RGB", ColorProfile::new_pro_photo_rgb()),
        builtin("Rec. 2020", ColorProfile::new_bt2020()),
    ]
});
static COATED: LazyLock<Arc<Profile>> =
    LazyLock::new(|| Profile::parse(include_bytes!("../assets/PixelFlop-Coated.icc")).expect("mitgeliefertes Profil ist gültig"));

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
    }
}
pub fn builtins() -> Vec<Arc<Profile>> {
    let mut v = vec![srgb()];
    v.extend(OTHERS.iter().cloned());
    v.push(coated());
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
        ..Default::default()
    };
    a.cms.create_transform_16bit(lay(a.mode), &b.cms, lay(b.mode), o).ok()
}

/// Umrechnung zwischen zwei Profilen. `None` als Rechenweg heißt: gleiche Zahlen.
pub struct Convert {
    ex: Option<Arc<Transform16BitExecutor>>,
    from: Mode,
    to: Mode,
}

type Key = (u64, u64, Intent);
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
    let ex = if a.id == b.id { None } else { transform(a, b, i) };
    let x = Arc::new(Convert { ex, from: a.mode, to: b.mode });
    c.insert(key, x.clone());
    x
}

impl Convert {
    pub fn is_identity(&self) -> bool {
        self.ex.is_none()
    }
    /// Rechnet eine Zeile um: je Pixel Farbe, Deckkraft und Schwarz, 0 bis 255.
    fn line(&self, px: &mut [[f32; 5]], src: &mut Vec<u16>, dst: &mut Vec<u16>) {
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
        if self.ex.is_none() || b.w == 0 {
            return b.clone();
        }
        let mut o = b.plane_like(b.w, b.h);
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
}
impl ColorSetup {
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
        if !self.is_cmyk() {
            return c.into();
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
        if !self.is_cmyk() {
            return (f.clone(), None);
        }
        let part = |black: bool| {
            let mut n = f.clone();
            n.map_colors(&|c| {
                let t = self.tint(c);
                if black { t.black() } else { t.px }.map(|v| (v + 0.5) as u8)
            });
            n
        };
        (part(false), Some(part(true)))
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
        if !self.is_cmyk() || b.k.is_some() {
            return b.clone();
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
}

fn lab(c: [f32; 3]) -> [f32; 3] {
    let l = c.map(|v| {
        let v = v / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    });
    let x = [
        (0.4124 * l[0] + 0.3576 * l[1] + 0.1805 * l[2]) / 0.9505,
        0.2126 * l[0] + 0.7152 * l[1] + 0.0722 * l[2],
        (0.0193 * l[0] + 0.1192 * l[1] + 0.9505 * l[2]) / 1.089,
    ]
    .map(|v| if v > 0.008856 { v.cbrt() } else { 7.787 * v + 16.0 / 116.0 });
    [116.0 * x[1] - 16.0, 500.0 * (x[0] - x[1]), 200.0 * (x[1] - x[2])]
}

/// Übersetzt Dokumentwerte in 8-Bit-sRGB für den Bildschirm.
pub fn to_screen(b: PixelBuf, setup: &ColorSetup, proof: &Proof) -> PixelBuf {
    let p = setup.profile();
    let direct = |b: PixelBuf| {
        let c = convert(&p, &SRGB, Intent::Perceptual);
        let mut o = if c.is_identity() { b } else { c.buf(&b) };
        o.k = None;
        o.set_deep(false);
        o
    };
    let Some(t) = &proof.target else { return direct(b) };
    let there = convert(&p, t, proof.intent).buf(&b);
    let mut o = convert(t, &SRGB, Intent::Perceptual).buf(&there);
    o.k = None;
    o.set_deep(false);
    if proof.gamut {
        // Hin und zurück farbmetrisch: Was dabei sichtbar abweicht, liegt außerhalb.
        let rel = convert(t, &SRGB, Intent::Relative).buf(&convert(&p, t, Intent::Relative).buf(&b));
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
