//! Bewegung mit Schlüsselbildern: Lage, Deckkraft, Stil und Inhalt von Ebenen über die Zeit, dazu Videoclips und Tonspuren.

use crate::blend::BlendMode;
use crate::buffer::{IRect, PixelBuf};
use crate::compose::Compositor;
use crate::document::{Document, Layer, LayerId, LayerKind, LayerStyle, SmartObject};
use crate::text::size_of;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    /// Ort, Drehung und Größe
    Place,
    Opacity,
    Style,
    /// Text, Form, Füllung, Einstellung oder Smartfilter
    Content,
}
impl Channel {
    pub const ALL: [Channel; 4] = [Channel::Place, Channel::Opacity, Channel::Style, Channel::Content];
}
/// Verlauf vom Schlüsselbild zum nächsten.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ease {
    Linear,
    #[default]
    Smooth,
    /// Fährt langsam an
    In,
    /// Bremst weich ab
    Out,
    /// Schießt etwas über das Ziel hinaus
    Back,
    /// Prallt am Ziel ab
    Bounce,
    /// Springt erst beim nächsten Schlüsselbild
    Hold,
}
impl Ease {
    pub const ALL: [Ease; 7] = [Ease::Linear, Ease::Smooth, Ease::In, Ease::Out, Ease::Back, Ease::Bounce, Ease::Hold];
    pub fn at(self, t: f32) -> f32 {
        let u = 1.0 - t;
        match self {
            Ease::Linear => t,
            Ease::Smooth => t * t * (3.0 - 2.0 * t),
            Ease::In => t * t,
            Ease::Out => 1.0 - u * u,
            Ease::Back => 1.0 - u * u * (2.7 * u - 1.7),
            Ease::Bounce => {
                let (n, d) = (7.5625, 2.75);
                let q = |t: f32, o: f32, a: f32| n * (t - o / d).powi(2) + a;
                if t < 1.0 / d {
                    n * t * t
                } else if t < 2.0 / d {
                    q(t, 1.5, 0.75)
                } else if t < 2.5 / d {
                    q(t, 2.25, 0.9375)
                } else {
                    q(t, 2.625, 0.984_375)
                }
            }
            Ease::Hold => 0.0,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Key {
    /// Nummer des Einzelbilds
    pub at: u32,
    #[serde(default)]
    pub ease: Ease,
    /// Volle Umdrehungen auf dem Weg zum nächsten Schlüsselbild
    #[serde(default, skip_serializing_if = "zero")]
    pub turns: i32,
    pub value: Value,
}
fn zero(v: &i32) -> bool {
    *v == 0
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub layer: LayerId,
    pub channel: Channel,
    pub keys: Vec<Key>,
}
/// Eine Tonspur. Zeiten in Sekunden.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sound {
    pub name: String,
    pub path: PathBuf,
    /// Beginn in der Zeitleiste
    pub at: f32,
    /// Ausgelassen am Anfang der Datei
    pub from: f32,
    pub len: f32,
    pub gain: f32,
    #[serde(default)]
    pub fade: [f32; 2],
    #[serde(default)]
    pub mute: bool,
}
/// Ausschnitt eines Videos, den ein Smartobjekt zeigt.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub path: PathBuf,
    /// Länge der Datei in Sekunden und ihre Bildrate
    pub secs: f32,
    pub fps: f32,
    /// Beginn und Dauer in Einzelbildern der Zeitleiste
    pub at: i32,
    pub len: u32,
    /// Ausgelassen am Anfang der Datei, in Sekunden
    pub from: f32,
    pub speed: f32,
    /// Lautstärke des mitgelieferten Tons
    pub gain: f32,
    #[serde(default)]
    pub sound: bool,
    /// Außerhalb des Ausschnitts zeigt die Ebene nichts.
    #[serde(default)]
    pub off: bool,
}
impl Clip {
    /// Stelle im Video zum Einzelbild `f` der Zeitleiste.
    pub fn time(&self, f: u32, fps: f32) -> Option<f64> {
        let i = f as i64 - self.at as i64;
        (0..self.len as i64).contains(&i).then(|| f64::from(self.from) + i as f64 / f64::from(fps.max(0.1)) * f64::from(self.speed))
    }
    /// So viele Einzelbilder reicht das Video ab `from` noch.
    pub fn rest(&self, fps: f32) -> u32 {
        (((self.secs - self.from) / self.speed.max(0.01) * fps + 0.001).floor() as u32).max(1)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Motion {
    pub fps: f32,
    /// Dauer in Einzelbildern
    pub length: u32,
    pub cur: u32,
    #[serde(default)]
    pub tracks: Vec<Track>,
    #[serde(default)]
    pub sounds: Vec<Sound>,
    #[serde(default)]
    pub loops: u32,
}
impl Default for Motion {
    fn default() -> Self {
        Self { fps: 25.0, length: 125, cur: 0, tracks: vec![], sounds: vec![], loops: 0 }
    }
}
impl Motion {
    pub fn track(&self, id: LayerId, c: Channel) -> Option<&Track> {
        self.tracks.iter().find(|t| t.layer == id && t.channel == c)
    }
    pub fn track_mut(&mut self, id: LayerId, c: Channel) -> Option<&mut Track> {
        self.tracks.iter_mut().find(|t| t.layer == id && t.channel == c)
    }
    pub fn secs(&self) -> f32 {
        self.length as f32 / self.fps.max(0.1)
    }
}
impl Track {
    fn set(&mut self, at: u32, value: Value) {
        match self.keys.binary_search_by_key(&at, |k| k.at) {
            Ok(i) => self.keys[i].value = value,
            Err(i) => {
                let ease = i.checked_sub(1).map_or(Ease::default(), |i| self.keys[i].ease);
                self.keys.insert(i, Key { at, ease, turns: 0, value });
            }
        }
    }
    pub fn at(&self, f: u32) -> Option<Value> {
        let i = self.keys.partition_point(|k| k.at <= f);
        let (Some(a), Some(b)) = (i.checked_sub(1).and_then(|i| self.keys.get(i)), self.keys.get(i)) else { return Some(self.keys.get(i.saturating_sub(1))?.value.clone()) };
        let k = a.ease.at((f - a.at) as f32 / (b.at - a.at).max(1) as f32);
        Some(if self.channel == Channel::Place { mix_place(&a.value, &b.value, k, a.turns) } else { mix(&a.value, &b.value, k) })
    }
}

/// Zwischenwert zweier beliebiger Beschreibungen. Was sich nicht mischen lässt, springt am Ende um.
fn mix(a: &Value, b: &Value, k: f32) -> Value {
    if k == 0.0 || a == b {
        return a.clone();
    }
    if k == 1.0 {
        return b.clone();
    }
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            let (p, q) = (x.as_f64().unwrap_or(0.0), y.as_f64().unwrap_or(0.0));
            let v = p + (q - p) * f64::from(k);
            if x.is_f64() || y.is_f64() {
                json!(v)
            } else {
                // Farben und andere ganze Zahlen bleiben ganz und in ihrem Bereich.
                json!(v.clamp(p.min(q), p.max(q)).round() as i64)
            }
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => Value::Array(x.iter().zip(y).map(|(a, b)| mix(a, b, k)).collect()),
        (Value::Object(x), Value::Object(y)) if x.len() == y.len() && x.keys().all(|k| y.contains_key(k)) => Value::Object(x.iter().map(|(n, a)| (n.clone(), mix(a, &y[n], k))).collect()),
        // Wächst ein Text weiter, erscheint er Buchstabe für Buchstabe.
        (Value::String(x), Value::String(y)) if x.starts_with(y.as_str()) || y.starts_with(x.as_str()) => {
            let (p, q) = (x.chars().count() as f32, y.chars().count() as f32);
            let n = (p + (q - p) * k.clamp(0.0, 1.0)).round() as usize;
            Value::String(if q > p { y } else { x }.chars().take(n).collect())
        }
        _ => if k < 1.0 { a.clone() } else { b.clone() },
    }
}

/// Größe der Fläche, auf die sich die Abbildung bezieht: bei Smartobjekten ein Einheitsquadrat.
fn affine_of(v: &Value) -> Option<([f32; 6], [f32; 2])> {
    let list = |n: &str| -> Option<Vec<f32>> { v.get(n)?.as_array()?.iter().map(|v| v.as_f64().map(|v| v as f32)).collect() };
    if let (Some(m), Some(c)) = (list("m"), list("c")) {
        return Some((m.try_into().ok()?, c.try_into().ok()?));
    }
    let q: [[f32; 2]; 4] = serde_json::from_value(v.get("q")?.clone()).ok()?;
    let far = (0..2).map(|i| (q[0][i] + q[2][i] - q[1][i] - q[3][i]).abs()).fold(0.0, f32::max);
    let size = (0..2).map(|i| (q[2][i] - q[0][i]).abs()).fold(1.0, f32::max);
    (far < size * 0.002).then(|| ([q[1][0] - q[0][0], q[1][1] - q[0][1], q[3][0] - q[0][0], q[3][1] - q[0][1], q[0][0], q[0][1]], [0.5, 0.5]))
}
fn mix_place(a: &Value, b: &Value, k: f32, turns: i32) -> Value {
    if k == 0.0 && turns == 0 {
        return a.clone();
    }
    let (Some((m, c)), Some((n, e))) = (affine_of(a), affine_of(b)) else { return mix(a, b, k) };
    let mid = |x: f32, y: f32| x + (y - x) * k;
    let take = |m: [f32; 6]| {
        let sx = m[0].hypot(m[1]).max(1e-6);
        let (cs, sn) = (m[0] / sx, m[1] / sx);
        (sn.atan2(cs), [sx, cs * m[2] + sn * m[3], cs * m[3] - sn * m[2]])
    };
    let ((ra, sa), (rb, sb)) = (take(m), take(n));
    // Der kürzere Weg, dazu die gewünschten Umdrehungen
    let turn = (rb - ra + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
    let r = ra + (turn + turns as f32 * std::f32::consts::TAU) * k;
    let s: [f32; 3] = std::array::from_fn(|i| mid(sa[i], sb[i]));
    let (sn, cs) = r.sin_cos();
    let l = [cs * s[0], sn * s[0], cs * s[1] - sn * s[2], sn * s[1] + cs * s[2]];
    // Gedreht wird um die Mitte.
    let p = [mid(c[0], e[0]), mid(c[1], e[1])];
    let at = |m: [f32; 6], c: [f32; 2]| [m[0] * c[0] + m[2] * c[1] + m[4], m[1] * c[0] + m[3] * c[1] + m[5]];
    let (ca, cb) = (at(m, c), at(n, e));
    let o = [mid(ca[0], cb[0]) - l[0] * p[0] - l[2] * p[1], mid(ca[1], cb[1]) - l[1] * p[0] - l[3] * p[1]];
    if a.get("q").is_some() {
        let q = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]].map(|c: [f32; 2]| [l[0] * c[0] + l[2] * c[1] + o[0], l[1] * c[0] + l[3] * c[1] + o[1]]);
        return json!({ "q": q });
    }
    json!({ "m": [l[0], l[1], l[2], l[3], o[0], o[1]], "c": p })
}

/// Bezugspunkt einer Gruppe: die unterste Ebene darin.
fn leaf(l: &Layer) -> Option<[f32; 2]> {
    match &l.kind {
        LayerKind::Group { children, .. } => l.board.map(|b| [b.rect.x0 as f32, b.rect.y0 as f32]).or_else(|| children.iter().find_map(leaf)),
        LayerKind::Text(t) => Some([t.matrix[4], t.matrix[5]]),
        LayerKind::Shape(s) => Some([s.matrix[4], s.matrix[5]]),
        LayerKind::Smart(s) => Some(s.quad[0]),
        _ => Some([l.x as f32, l.y as f32]),
    }
}
fn without(v: impl Serialize, names: &[&str]) -> Value {
    let mut v = serde_json::to_value(v).unwrap_or_default();
    if let Some(o) = v.as_object_mut() {
        names.iter().for_each(|n| _ = o.remove(*n));
    }
    v
}
fn merged<T: Serialize + for<'a> Deserialize<'a>>(old: &T, new: &Value) -> Option<T> {
    let mut v = serde_json::to_value(old).ok()?;
    let o = v.as_object_mut()?;
    new.as_object()?.iter().for_each(|(k, n)| _ = o.insert(k.clone(), n.clone()));
    serde_json::from_value(v).ok()
}
/// Felder eines Textes, die nicht zu seinem Inhalt gehören.
const TEXT: [&str; 3] = ["matrix", "chain", "auto"];

/// Welche Spuren für diese Ebene Sinn ergeben.
pub fn channels(l: &Layer) -> Vec<Channel> {
    Channel::ALL
        .into_iter()
        .filter(|c| match c {
            Channel::Place => leaf(l).is_some() && !matches!(l.kind, LayerKind::Adjustment(_) | LayerKind::Fill(_)),
            Channel::Opacity => true,
            Channel::Style => !matches!(l.kind, LayerKind::Adjustment(_)),
            Channel::Content => match &l.kind {
                LayerKind::Smart(s) => !s.filters.is_empty() || s.warp.is_some(),
                k => !matches!(k, LayerKind::Raster | LayerKind::Group { .. }),
            },
        })
        .collect()
}
fn read(l: &Layer, c: Channel) -> Value {
    match c {
        Channel::Place => match &l.kind {
            LayerKind::Text(t) => {
                let (w, h) = size_of(t);
                let x = if t.box_width.is_some() || t.flow.is_some() { 0.5 } else { [0.5, 0.0, -0.5][match t.align {
                    crate::text::Align::Center => 1,
                    crate::text::Align::Right => 2,
                    _ => 0,
                }] };
                json!({ "m": t.matrix, "c": [w * x, h * 0.5 - t.size * 0.8] })
            }
            LayerKind::Shape(s) => json!({ "m": s.matrix, "c": [s.w / 2.0, s.h / 2.0] }),
            LayerKind::Smart(s) => json!({ "q": s.quad }),
            _ => json!({ "p": leaf(l).unwrap_or_default() }),
        },
        Channel::Opacity => json!({ "opacity": if l.visible { l.opacity } else { 0.0 }, "fill": l.fill, "blend": l.blend }),
        Channel::Style => serde_json::to_value(&l.style).unwrap_or_default(),
        Channel::Content => match &l.kind {
            LayerKind::Text(t) => without(t, &TEXT),
            LayerKind::Shape(s) => without(s, &["matrix"]),
            LayerKind::Adjustment(a) => serde_json::to_value(a).unwrap_or_default(),
            LayerKind::Fill(a) => serde_json::to_value(a).unwrap_or_default(),
            LayerKind::Smart(s) => json!({ "filters": s.filters, "warp": s.warp }),
            _ => Value::Null,
        },
    }
}
fn write(l: &mut Layer, c: Channel, v: &Value) {
    match c {
        Channel::Place => {
            let list = |n: &str| -> Option<Vec<f32>> { serde_json::from_value(v.get(n)?.clone()).ok() };
            // Masken und Vektormasken ziehen um ganze Pixel mit.
            let from = leaf(l);
            match &mut l.kind {
                LayerKind::Text(crate::text::TextSpec { matrix, .. }) | LayerKind::Shape(crate::shape::ShapeSpec { matrix, .. }) => {
                    let Some(m) = list("m").and_then(|m| <[f32; 6]>::try_from(m).ok()) else { return };
                    if *matrix == m {
                        return;
                    }
                    *matrix = m;
                }
                LayerKind::Smart(s) => {
                    let Some(q) = v.get("q").and_then(|q| serde_json::from_value(q.clone()).ok()) else { return };
                    if s.quad == q {
                        return;
                    }
                    s.quad = q;
                }
                _ => {
                    let (Some(p), Some(a)) = (list("p").filter(|p| p.len() == 2), from) else { return };
                    let d = [0, 1].map(|i| (p[i] - a[i]).round() as i32);
                    if d != [0, 0] {
                        l.translate(d[0], d[1]);
                    }
                    return;
                }
            }
            if let (Some(a), Some(b)) = (from, leaf(l)) {
                let d = [0, 1].map(|i| (b[i].round() - a[i].round()) as i32);
                if let Some(m) = l.mask.as_mut().filter(|m| m.linked) {
                    (m.x, m.y) = (m.x + d[0], m.y + d[1]);
                }
                if let Some(m) = l.vector.as_mut().filter(|m| m.linked && d != [0, 0]) {
                    m.shift(d[0], d[1]);
                }
            }
            l.rerender();
        }
        Channel::Opacity => {
            let n = |k: &str| v.get(k).and_then(Value::as_f64).map(|v| v as f32);
            if let Some(o) = n("opacity") {
                l.opacity = o.clamp(0.0, 1.0);
                l.visible |= o > 0.0;
            }
            l.fill = n("fill").map_or(l.fill, |f| f.clamp(0.0, 1.0));
            if let Some(b) = v.get("blend").and_then(|b| serde_json::from_value::<BlendMode>(b.clone()).ok()) {
                l.blend = b;
            }
        }
        Channel::Style => {
            if let Ok(s) = serde_json::from_value::<Option<Box<LayerStyle>>>(v.clone()) {
                l.style = s;
            }
        }
        Channel::Content => {
            if read(l, c) == *v {
                return;
            }
            match &mut l.kind {
                LayerKind::Text(t) => {
                    if let Some(n) = merged(t, v) {
                        *t = n;
                    }
                }
                LayerKind::Shape(s) => {
                    if let Some(n) = merged(s, v) {
                        *s = n;
                    }
                }
                LayerKind::Adjustment(a) => {
                    if let Ok(n) = serde_json::from_value(v.clone()) {
                        *a = n;
                    }
                }
                LayerKind::Fill(a) => {
                    if let Ok(n) = serde_json::from_value(v.clone()) {
                        *a = n;
                    }
                }
                LayerKind::Smart(s) => {
                    if let Some(f) = v.get("filters").and_then(|f| serde_json::from_value(f.clone()).ok()) {
                        s.filters = f;
                    }
                    if let Some(w) = v.get("warp").and_then(|f| serde_json::from_value(f.clone()).ok()) {
                        s.warp = w;
                    }
                }
                _ => {}
            }
            l.rerender();
        }
    }
}

/// Liefert das Bild eines Videos zu einer Zeit in Sekunden, in sRGB.
pub type Reader = dyn Fn(&Path, f64) -> Option<Arc<PixelBuf>> + Send + Sync;
static READER: OnceLock<Box<Reader>> = OnceLock::new();
/// Meldet an, wer Videos lesen kann. Der Rechenkern selbst kennt nur seine eigenen Dateien.
pub fn set_reader(r: Box<Reader>) {
    let _ = READER.set(r);
}

fn tint(p: &mut PixelBuf, base: &PixelBuf, c: [u8; 3], strength: f32) {
    p.data.par_chunks_exact_mut(4).zip(base.data.par_chunks_exact(4)).for_each(|(p, b)| {
        let diff = (0..4).map(|i| p[i].abs_diff(b[i])).max().unwrap_or(0);
        if diff < 6 || p[3] == 0 {
            p.fill(0);
            return;
        }
        (0..3).for_each(|i| p[i] = ((u32::from(p[i]) + u32::from(c[i]) * 2) / 3) as u8);
        p[3] = (f32::from(p[3]) * strength * (f32::from(diff) / 60.0).min(1.0)) as u8;
    });
}

impl Document {
    pub fn start_motion(&mut self, fps: f32, secs: f32) {
        if self.motion.is_none() {
            self.motion = Some(Motion { fps, length: ((secs * fps).round() as u32).max(1), ..Default::default() });
            self.timeline = None;
        }
    }
    /// Stellt alle Ebenen auf das Einzelbild `f`.
    pub fn show_time(&mut self, f: u32) -> bool {
        let Some(mut m) = self.motion.take() else { return false };
        let f = f.min(m.length.saturating_sub(1));
        m.cur = f;
        // Gruppen zuerst, damit Ebenen darin ihre eigene Bahn behalten.
        let groups: Vec<bool> = m.tracks.iter().map(|t| self.layer(t.layer).is_some_and(Layer::is_group)).collect();
        for pass in [true, false] {
            for (t, _) in m.tracks.iter().zip(&groups).filter(|g| *g.1 == pass) {
                if let (Some(v), Some(l)) = (t.at(f), self.layer_mut(t.layer)) {
                    write(l, t.channel, &v);
                }
            }
        }
        self.clips_at(f, m.fps);
        self.motion = Some(m);
        true
    }
    fn clips_at(&mut self, f: u32, fps: f32) {
        let mut want: Vec<(LayerId, Option<(PathBuf, f64)>)> = vec![];
        for l in self.all_layers() {
            if let LayerKind::Smart(SmartObject { clip: Some(c), .. }) = &l.kind {
                want.push((l.id, c.time(f, fps).map(|t| (c.path.clone(), t.min(f64::from(c.secs))))));
            }
        }
        for (id, w) in want {
            let new = w.as_ref().and_then(|(p, t)| READER.get().and_then(|r| r(p, *t))).map(|p| if self.color.translates() || self.color.profile.is_some() || self.depth != 8 { Arc::new(self.take(&p, &crate::color::srgb())) } else { p });
            let Some(LayerKind::Smart(s)) = self.layer_mut(id).map(|l| &mut l.kind) else { continue };
            let Some(c) = &mut s.clip else { continue };
            let off = w.is_none();
            let same = c.off == off && new.as_ref().is_none_or(|n| Arc::ptr_eq(n, &s.source));
            c.off = off;
            if let Some(n) = new {
                s.set_source(n, true);
            }
            if !same {
                if let Some(l) = self.layer_mut(id) {
                    l.rerender();
                }
            }
        }
    }
    /// Legt zu einer Eigenschaft eine Spur an, mit dem jetzigen Zustand als erstem Schlüsselbild, oder löst sie auf.
    pub fn toggle_track(&mut self, id: LayerId, c: Channel) -> bool {
        let Some(v) = self.layer(id).map(|l| read(l, c)) else { return false };
        let Some(m) = &mut self.motion else { return false };
        if m.track(id, c).is_some() {
            m.tracks.retain(|t| (t.layer, t.channel) != (id, c));
        } else {
            m.tracks.push(Track { layer: id, channel: c, keys: vec![Key { at: m.cur, ease: Ease::default(), turns: 0, value: v }] });
        }
        true
    }
    /// Setzt an der jetzigen Stelle ein Schlüsselbild.
    pub fn set_key(&mut self, id: LayerId, c: Channel) -> bool {
        let Some(v) = self.layer(id).map(|l| read(l, c)) else { return false };
        let Some(m) = &mut self.motion else { return false };
        let at = m.cur;
        match m.track_mut(id, c) {
            Some(t) => t.set(at, v),
            None => return self.toggle_track(id, c),
        }
        true
    }
    pub fn drop_key(&mut self, id: LayerId, c: Channel, at: u32) -> bool {
        let Some(m) = &mut self.motion else { return false };
        let Some(t) = m.track_mut(id, c) else { return false };
        let n = t.keys.len();
        t.keys.retain(|k| k.at != at);
        let gone = t.keys.len() < n;
        m.tracks.retain(|t| !t.keys.is_empty());
        let f = m.cur;
        gone && self.show_time(f)
    }
    pub fn move_key(&mut self, id: LayerId, c: Channel, from: u32, to: u32) -> bool {
        let Some(m) = &mut self.motion else { return false };
        let to = to.min(m.length.saturating_sub(1));
        let Some(t) = m.track_mut(id, c) else { return false };
        let Some(i) = t.keys.iter().position(|k| k.at == from).filter(|_| from != to) else { return false };
        let mut k = t.keys.remove(i);
        k.at = to;
        t.keys.retain(|o| o.at != to);
        let i = t.keys.partition_point(|o| o.at < to);
        t.keys.insert(i, k);
        let f = m.cur;
        self.show_time(f)
    }
    /// Teilt einen Videoclip oder kürzt ihn am aktuellen Einzelbild.
    pub fn cut_clip(&mut self, id: LayerId) -> Option<LayerId> {
        let (fps, cur) = self.motion.as_ref().map(|m| (m.fps, m.cur))?;
        let l = self.layer(id)?;
        let LayerKind::Smart(SmartObject { clip: Some(c), .. }) = &l.kind else { return None };
        let n = cur as i64 - c.at as i64;
        if n <= 0 || n >= c.len as i64 {
            return None;
        }
        let mut b = l.duplicate();
        if let LayerKind::Smart(SmartObject { clip: Some(c), .. }) = &mut b.kind {
            (c.from, c.at, c.len) = (c.from + n as f32 / fps * c.speed, cur as i32, c.len - n as u32);
        }
        let new = b.id;
        if let Some(LayerKind::Smart(SmartObject { clip: Some(c), .. })) = self.layer_mut(id).map(|l| &mut l.kind) {
            c.len = n as u32;
        }
        self.select_layer(id);
        self.insert_above_active(b);
        let tracks: Vec<Track> = self.motion.iter().flat_map(|m| &m.tracks).filter(|t| t.layer == id).map(|t| Track { layer: new, ..t.clone() }).collect();
        if let Some(m) = &mut self.motion {
            m.tracks.extend(tracks);
        }
        self.show_time(cur);
        Some(new)
    }
    /// Nach jeder Änderung: Eigenschaften mit Spur bekommen an der jetzigen Stelle ein Schlüsselbild.
    pub fn sync_motion(&mut self, old: &Document) {
        let Some(mut m) = self.motion.take() else { return };
        m.tracks.retain(|t| self.layer(t.layer).is_some());
        let still = old.motion.as_ref().is_some_and(|o| o.cur == m.cur && o.tracks.iter().filter(|t| self.layer(t.layer).is_some()).eq(m.tracks.iter()));
        if still {
            let at = m.cur;
            for t in &mut m.tracks {
                let (Some(l), Some(o)) = (self.layer(t.layer), old.layer(t.layer)) else { continue };
                let v = read(l, t.channel);
                if v == read(o, t.channel) {
                    continue;
                }
                // Wächst der Puffer beim Malen, verschiebt sich nur die Ecke; das gilt für die ganze Bahn.
                if t.channel == Channel::Place && l.is_raster() && o.is_raster() && !Arc::ptr_eq(&l.pixels, &o.pixels) {
                    for k in &mut t.keys {
                        if let Some(p) = k.value.get_mut("p").and_then(Value::as_array_mut) {
                            for (p, d) in p.iter_mut().zip([l.x - o.x, l.y - o.y]) {
                                *p = json!(p.as_f64().unwrap_or(0.0) + f64::from(d));
                            }
                        }
                    }
                    continue;
                }
                t.set(at, v);
            }
        }
        self.motion = Some(m);
    }
    pub fn moves(&self) -> bool {
        self.motion.is_some()
    }
    /// Rechnet die Einzelbilder eines Bereichs der Reihe nach aus, in sRGB mit 8 Bit. `to` bricht mit `false` ab.
    pub fn render_motion(&self, comp: &Compositor, frames: std::ops::Range<u32>, to: &mut dyn FnMut(u32, PixelBuf) -> bool) {
        let mut d = self.clone();
        let step = rayon::current_num_threads().clamp(1, 6) as u32;
        let mut f = frames.start;
        while f < frames.end {
            // Videos liest immer nur einer, das Zusammensetzen läuft nebeneinander.
            let docs: Vec<(u32, Document)> = (f..(f + step).min(frames.end))
                .map(|f| {
                    d.show_time(f);
                    (f, d.clone())
                })
                .collect();
            f += step;
            let v: Vec<(u32, PixelBuf)> = docs.par_iter().map(|(f, d)| (*f, d.plain(comp))).collect();
            for (f, p) in v {
                if !to(f, p) {
                    return;
                }
            }
        }
    }
    /// Zwiebelhaut: Was in den Nachbarbildern anders ist, durchscheinend und gefärbt. Davor rötlich, danach bläulich.
    pub fn onion(&self, comp: &Compositor, before: u32, after: u32, strength: f32) -> PixelBuf {
        let base = self.plain(comp);
        let (cur, count) = match (&self.motion, &self.timeline) {
            (Some(m), _) => (m.cur as i64, m.length as i64),
            (_, Some(t)) => (t.cur as i64, t.frames.len() as i64),
            _ => return PixelBuf::new(base.w, base.h),
        };
        let mut near: Vec<(i64, [u8; 3], f32)> = vec![];
        for (n, sign, c) in [(before as i64, -1, [230, 60, 60]), (after as i64, 1, [50, 110, 240])] {
            for i in (1..=n).rev() {
                let f = cur + sign * i;
                if (0..count).contains(&f) {
                    near.push((f, c, strength * (1.0 - (i - 1) as f32 / n as f32 * 0.7)));
                }
            }
        }
        let mut d = self.clone();
        let mut out = PixelBuf::new(base.w, base.h);
        for (f, c, s) in near {
            if d.motion.is_some() { d.show_time(f as u32) } else { d.show_frame(f as usize) };
            let mut p = d.plain(comp);
            tint(&mut p, &base, c, s);
            out.data.par_chunks_exact_mut(4).zip(p.data.par_chunks_exact(4)).for_each(|(o, p)| {
                let (a, b) = (f32::from(p[3]) / 255.0, f32::from(o[3]) / 255.0);
                let t = a + b * (1.0 - a);
                if t > 0.0 {
                    (0..3).for_each(|i| o[i] = ((f32::from(p[i]) * a + f32::from(o[i]) * b * (1.0 - a)) / t) as u8);
                    o[3] = (t * 255.0) as u8;
                }
            });
        }
        out
    }
    /// Neue Ebene mit einem Videoclip, eingepasst in Bild oder Seite.
    pub fn clip_layer(&self, name: &str, first: Arc<PixelBuf>, c: Clip) -> Layer {
        let r = self.active_page().unwrap_or(self.rect());
        let k = (r.w() as f32 / first.w.max(1) as f32).min(r.h() as f32 / first.h.max(1) as f32);
        let (w, h) = (first.w as f32 * k, first.h as f32 * k);
        let (x, y) = (r.x0 as f32 + (r.w() as f32 - w) / 2.0, r.y0 as f32 + (r.h() as f32 - h) / 2.0);
        let mut s = SmartObject::new(first, [[x, y], [x + w, y], [x + w, y + h], [x, y + h]]);
        s.clip = Some(Box::new(c));
        let mut l = Layer::new(name, LayerKind::Smart(s));
        l.rerender();
        l
    }
    /// Alles, was klingt: Tonspuren und der Ton der Videoclips.
    pub fn audio(&self) -> Vec<(Sound, f32)> {
        let Some(m) = &self.motion else { return vec![] };
        let mut v: Vec<(Sound, f32)> = m.sounds.iter().filter(|s| !s.mute && s.gain > 0.0).map(|s| (s.clone(), 1.0)).collect();
        for l in self.all_layers().into_iter().filter(|l| l.visible) {
            if let LayerKind::Smart(SmartObject { clip: Some(c), .. }) = &l.kind {
                if c.sound && c.gain > 0.0 {
                    v.push((Sound { name: l.name.clone(), path: c.path.clone(), at: c.at as f32 / m.fps, from: c.from, len: c.len as f32 / m.fps, gain: c.gain, fade: [0.0; 2], mute: false }, c.speed));
                }
            }
        }
        v
    }
}
/// Rechteck, das ein leerer Clip bekommt.
pub(crate) fn nothing() -> (PixelBuf, i32, i32) {
    let r = IRect::EMPTY;
    (PixelBuf::new(0, 0), r.x0, r.y0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{FillSpec, StrokePos};
    use crate::shape::{ShapeKind, ShapeSpec};
    use crate::text::TextSpec;

    fn doc() -> (Document, LayerId) {
        let mut d = Document::new(200, 100, 72.0, Some([255; 4]), "");
        let id = d.insert_above_active(Layer::shape("F", ShapeSpec { kind: ShapeKind::Rect { radius: 0.0 }, w: 20.0, h: 20.0, matrix: [1.0, 0.0, 0.0, 1.0, 10.0, 10.0], fill: Some(FillSpec::Solid([255, 0, 0, 255])), stroke: None, stroke_width: 0.0, stroke_pos: StrokePos::Center, dash: 0.0 }));
        d.start_motion(10.0, 2.0);
        (d, id)
    }
    fn change(d: &mut Document, f: impl FnOnce(&mut Document)) {
        let old = d.clone();
        f(d);
        d.sync_motion(&old);
    }
    fn matrix(d: &Document, id: LayerId) -> [f32; 6] {
        match &d.layer(id).unwrap().kind {
            LayerKind::Shape(s) => s.matrix,
            LayerKind::Text(s) => s.matrix,
            _ => panic!(),
        }
    }
    #[test]
    fn edits_become_keys_and_play_back() {
        let (mut d, id) = doc();
        change(&mut d, |d| _ = d.toggle_track(id, Channel::Place));
        change(&mut d, |d| _ = d.show_time(10));
        change(&mut d, |d| d.layer_mut(id).unwrap().translate(100, 0));
        let t = d.motion.as_ref().unwrap().track(id, Channel::Place).unwrap().clone();
        assert_eq!(t.keys.iter().map(|k| k.at).collect::<Vec<_>>(), [0, 10]);
        d.motion.as_mut().unwrap().tracks[0].keys[0].ease = Ease::Linear;
        d.show_time(5);
        assert_eq!(matrix(&d, id)[4], 60.0);
        d.show_time(19);
        assert_eq!(matrix(&d, id)[4], 110.0);
        // Ohne Spur gilt eine Änderung für die ganze Zeit.
        change(&mut d, |d| d.layer_mut(id).unwrap().opacity = 0.5);
        d.show_time(0);
        assert_eq!(d.layer(id).unwrap().opacity, 0.5);
        change(&mut d, |d| _ = d.drop_key(id, Channel::Place, 0));
        assert_eq!(matrix(&d, id)[4], 110.0);
        assert_eq!(d.motion.as_ref().unwrap().tracks[0].keys.len(), 1);
        change(&mut d, |d| d.layers.retain(|l| l.id != id));
        assert!(d.motion.unwrap().tracks.is_empty());
    }
    #[test]
    fn turning_keeps_the_middle_in_place() {
        let a = json!({ "m": [1.0, 0.0, 0.0, 1.0, 10.0, 10.0], "c": [10.0, 10.0] });
        let b = json!({ "m": [0.0, 1.0, -1.0, 0.0, 30.0, 10.0], "c": [10.0, 10.0] });
        for (turns, k) in [(0, 0.3), (1, 0.6), (-2, 0.25)] {
            let (m, c) = affine_of(&mix_place(&a, &b, k, turns)).unwrap();
            let p = [m[0] * c[0] + m[2] * c[1] + m[4], m[1] * c[0] + m[3] * c[1] + m[5]];
            assert!((p[0] - 20.0).abs() < 1e-3 && (p[1] - 20.0).abs() < 1e-3, "{p:?}");
            assert!((m[0].hypot(m[1]) - 1.0).abs() < 1e-3);
        }
        let q = json!({ "q": [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]] });
        let r = json!({ "q": [[20.0, 0.0], [40.0, 0.0], [40.0, 20.0], [20.0, 20.0]] });
        assert_eq!(mix_place(&q, &r, 0.5, 0)["q"][2], json!([25.0, 15.0]));
    }
    #[test]
    fn text_types_itself_and_colors_fade() {
        let mut d = Document::new(300, 100, 72.0, Some([255; 4]), "");
        let id = d.insert_above_active(Layer::text("T", TextSpec { text: String::new(), size: 20.0, color: [0, 0, 0, 255], ..Default::default() }));
        d.start_motion(10.0, 1.1);
        d.toggle_track(id, Channel::Content);
        change(&mut d, |d| _ = d.show_time(10));
        change(&mut d, |d| {
            let l = d.layer_mut(id).unwrap();
            if let LayerKind::Text(t) = &mut l.kind {
                (t.text, t.color) = ("Hallo Welt".into(), [200, 0, 0, 255]);
            }
            l.rerender();
        });
        d.motion.as_mut().unwrap().tracks[0].keys[0].ease = Ease::Linear;
        d.show_time(5);
        let LayerKind::Text(t) = &d.layer(id).unwrap().kind else { panic!() };
        assert_eq!((t.text.as_str(), t.color), ("Hallo", [100, 0, 0, 255]));
        // Alles steckt in der Projektdatei.
        let b = crate::io::project::encode(&d).unwrap();
        assert_eq!(crate::io::project::decode(&b).unwrap().motion, d.motion);
    }
    #[test]
    fn neighbours_shine_through() {
        let (mut d, id) = doc();
        d.toggle_track(id, Channel::Place);
        change(&mut d, |d| _ = d.show_time(10));
        change(&mut d, |d| d.layer_mut(id).unwrap().translate(100, 0));
        d.show_time(5);
        let o = d.onion(&Compositor::default(), 2, 2, 0.6);
        assert_eq!(o.get(150, 80)[3], 0);
        let mut n = 0;
        d.render_motion(&Compositor::default(), 0..20, &mut |i, p| {
            n += 1;
            assert_eq!(p.w, 200);
            i < 12
        });
        assert_eq!(n, 13);
        assert!((0..200).any(|x| o.get(x, 20)[3] > 40));
    }
    #[test]
    fn eases_start_and_end_right() {
        for e in Ease::ALL.into_iter().filter(|e| *e != Ease::Hold) {
            assert!(e.at(0.0).abs() < 1e-4 && (e.at(1.0) - 1.0).abs() < 1e-3, "{e:?}");
        }
    }
}
