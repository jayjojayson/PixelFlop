//! Pinselwerkzeuge. Ein Strich sammelt Deckung und rechnet daraus immer vom Ausgangsbild neu.
//! So überlagern sich Tupfer desselben Strichs nicht über die eingestellte Deckkraft hinaus.

use crate::adjust::{lerp_px, rgb_to_hsl, hsl_to_rgb};
use crate::buffer::{IRect, Mask, PixelBuf, Tint, lumaf};
use crate::filters::rnd;
use crate::kernel;
use crate::swap::Buf;
use crate::tile::{Tile, sample};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, LazyLock};

type Px = [f32; 4];

/// Zweite Spitze: Farbe kommt nur an, wo beide Spitzen treffen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Dual {
    pub size: f32,
    pub hardness: f32,
    pub spacing: f32,
    pub scatter: f32,
    pub tip: Option<Tile>,
}
impl Default for Dual {
    fn default() -> Self {
        Self { size: 12.0, hardness: 0.6, spacing: 0.6, scatter: 1.5, tip: None }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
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
    /// Eigene Spitze statt der runden.
    pub tip: Option<Tile>,
    pub angle_jitter: f32,
    /// Der Winkel folgt der Malrichtung.
    pub follow: bool,
    /// Struktur, die wie Papier unter dem Strich liegt.
    pub grain: Option<Tile>,
    pub grain_scale: f32,
    pub grain_depth: f32,
    pub dual: Option<Dual>,
    /// Farbeinstellungen je Tupfer: Wechsel zur Hintergrundfarbe, Sättigung, Helligkeit. Der Farbton steckt in `color_jitter`.
    pub back_jitter: f32,
    pub sat_jitter: f32,
    pub val_jitter: f32,
    /// Verschiebt die Sättigung insgesamt, -1 bis 1.
    pub purity: f32,
    /// Farbe sammelt sich am Rand wie bei Wasserfarben.
    pub wet: bool,
    /// Farbeinstellungen gelten je Strich statt je Tupfer.
    pub per_stroke: bool,
    /// Wie stark ein geneigter Stift die Spitze flacher, größer und zarter macht, 0 bis 1.
    pub tilt: f32,
    /// Die Spitze dreht sich mit dem Stift.
    pub barrel: bool,
    /// Stabilisierung: So weit in Pixeln läuft der Pinsel dem Zeiger wie an einer Schnur nach.
    pub rope: f32,
    /// Am Ende des Strichs holt der Pinsel den Rest bis zum Zeiger auf.
    pub catch_up: bool,
}
/// Lage des Stifts neben dem Druck.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pen {
    /// Neigung nach rechts und nach unten, je -1 bis 1.
    pub tilt: [f32; 2],
    /// Drehung um die eigene Achse im Bogenmaß.
    pub turn: f32,
}
impl Brush {
    fn recolors(&self) -> bool {
        self.color_jitter > 0.0 || self.back_jitter > 0.0 || self.sat_jitter > 0.0 || self.val_jitter > 0.0 || self.purity != 0.0
    }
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
            tip: None,
            angle_jitter: 0.0,
            follow: false,
            grain: None,
            grain_scale: 1.0,
            grain_depth: 0.7,
            dual: None,
            back_jitter: 0.0,
            sat_jitter: 0.0,
            val_jitter: 0.0,
            purity: 0.0,
            wet: false,
            per_stroke: false,
            tilt: 0.0,
            barrel: false,
            rope: 0.0,
            catch_up: true,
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
        ("Konfetti", "Confetti", Brush { size: 14.0, hardness: 1.0, scatter: 5.0, size_jitter: 0.6, spacing: 1.1, color_jitter: 1.0, ..b.clone() }),
        ("Aquarell", "Watercolor", Brush { size: 60.0, hardness: 0.6, flow: 0.6, opacity: 0.75, wet: true, grain: grain(2), grain_depth: 0.35, ..b.clone() }),
        ("Ölkreide", "Oil Pastel", Brush { size: 40.0, hardness: 0.8, flow: 0.9, grain: grain(1), grain_depth: 0.8, val_jitter: 0.15, ..b.clone() }),
        ("Schwamm", "Sponge", Brush { size: 90.0, hardness: 0.6, dual: Some(Dual { size: 16.0, spacing: 0.5, scatter: 5.0, ..Default::default() }), ..b.clone() }),
        ("Laub", "Foliage", Brush { size: 34.0, tip: Some(leaf()), spacing: 0.6, scatter: 2.0, size_jitter: 0.5, angle_jitter: 1.0, back_jitter: 1.0, val_jitter: 0.3, ..b.clone() }),
        ("Borsten", "Bristles", Brush { size: 50.0, tip: Some(bristles()), spacing: 0.03, follow: true, flow: 0.5, ..b }),
    ]
}
fn grain(i: usize) -> Option<Tile> {
    crate::tile::grains(true).into_iter().nth(i)
}
fn drawn(name: &str, n: u32, f: impl Fn(f32, f32) -> f32) -> Tile {
    let mut m = Mask::new(n, n, 0);
    for y in 0..n as i32 {
        for x in 0..n as i32 {
            let p = |v: i32| (v as f32 + 0.5) / n as f32 * 2.0 - 1.0;
            m.set(x, y, (f(p(x), p(y)).clamp(0.0, 1.0) * 255.0) as u8);
        }
    }
    Tile { name: name.into(), map: Arc::new(m) }
}
fn leaf() -> Tile {
    static T: LazyLock<Tile> = LazyLock::new(draw_leaf);
    T.clone()
}
fn bristles() -> Tile {
    static T: LazyLock<Tile> = LazyLock::new(draw_bristles);
    T.clone()
}
fn draw_leaf() -> Tile {
    drawn("Blatt", 64, |x, y| {
        let w = 0.55 * (1.0 - x * x).max(0.0) * (1.0 - 0.35 * x);
        if y.abs() < 0.035 && x < 0.8 { 0.45 } else { (w - y.abs()) * 24.0 }
    })
}
fn draw_bristles() -> Tile {
    drawn("Borsten", 64, |x, y| {
        let row = ((y + 1.0) * 32.0) as i32;
        let r = (1.0 - (x * 5.0).powi(2) - y * y).max(0.0);
        if rnd(row, 0, 9) > 0.45 { r.sqrt() * rnd(row, 1, 9) } else { 0.0 }
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
    /// Kachelt ein Bild; `ox`,`oy` ist die Lage der ersten Kachel in Pufferkoordinaten.
    Pattern { tile: Arc<PixelBuf>, ox: i32, oy: i32 },
    /// Mischt Farbe auf der Leinwand. `wet`: Aufnahme vom Bild, `load`: Farbvorrat, `mix`: Verhältnis Bild zu Vorrat.
    Mixer { wet: f32, load: f32, mix: f32 },
    /// Löscht, was der Farbe unter der Pinselmitte ähnelt.
    BackgroundEraser { tolerance: f32, sample: Sampling, contiguous: bool, protect: Option<[f32; 3]> },
    /// Verformt das Bild unter dem Pinsel.
    Liquify(Liquify),
    /// Malt einen früheren Zustand mit vielen kleinen Strichen neu.
    ArtHistory { source: Arc<PixelBuf>, set: Art },
}
/// Einstellungen des Kunstprotokollpinsels.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Art {
    pub style: ArtStyle,
    /// Umkreis der Striche in Pixeln
    pub area: f32,
    /// Bis zu diesem Farbabstand (0 bis 1) bleibt das Bild, wie es ist.
    pub tolerance: f32,
}
impl Default for Art {
    fn default() -> Self {
        Self { style: ArtStyle::Medium, area: 50.0, tolerance: 0.0 }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArtStyle {
    Short,
    #[default]
    Medium,
    Long,
    Dab,
    Curl,
    LongCurl,
}
/// Was der Verflüssigen-Pinsel tut.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Liquify {
    Push,
    TwirlCw,
    TwirlCcw,
    Pucker,
    Bloat,
}
/// Symmetrie beim Malen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Symmetry {
    #[default]
    Off,
    /// Senkrechte Achse: links und rechts.
    Vertical,
    Horizontal,
    Both,
    /// Gedreht um die Mitte, so viele Teile.
    Radial(u8),
    /// Wie `Radial`, dazu jedes Teil gespiegelt.
    Mandala(u8),
}
/// Drehung und Spiegelung um einen Punkt.
#[derive(Clone, Copy, Debug)]
pub struct Mirror {
    c: [f32; 2],
    angle: f32,
    flip: bool,
    /// Danach um diese Strecke versetzt.
    shift: [f32; 2],
}
impl Mirror {
    /// Die acht Nachbarn einer Kachel: Striche über den Rand kommen gegenüber wieder herein.
    pub fn around(w: f32, h: f32) -> Vec<Mirror> {
        (0..9).filter(|i| *i != 4).map(|i| Mirror { c: [0.0; 2], angle: 0.0, flip: false, shift: [(i % 3 - 1) as f32 * w, (i / 3 - 1) as f32 * h] }).collect()
    }
    fn at(&self, p: [f32; 2]) -> [f32; 2] {
        let (x, y) = (p[0] - self.c[0], if self.flip { self.c[1] - p[1] } else { p[1] - self.c[1] });
        let (s, k) = self.angle.sin_cos();
        [self.c[0] + x * k - y * s + self.shift[0], self.c[1] + x * s + y * k + self.shift[1]]
    }
}
impl Symmetry {
    /// Alle zusätzlichen Abbilder eines Tupfers, `c` ist der Mittelpunkt.
    pub fn mirrors(self, c: [f32; 2]) -> Vec<Mirror> {
        use std::f32::consts::{PI, TAU};
        let m = |angle: f32, flip: bool| Mirror { c, angle, flip, shift: [0.0; 2] };
        match self {
            Symmetry::Off => vec![],
            Symmetry::Horizontal => vec![m(0.0, true)],
            Symmetry::Vertical => vec![m(PI, true)],
            Symmetry::Both => vec![m(0.0, true), m(PI, true), m(PI, false)],
            Symmetry::Radial(n) | Symmetry::Mandala(n) => {
                let n = n.clamp(2, 32) as i32;
                let turns = (0..n).map(|i| TAU * i as f32 / n as f32);
                let mut v: Vec<Mirror> = turns.clone().skip(1).map(|a| m(a, false)).collect();
                if matches!(self, Symmetry::Mandala(_)) {
                    // Erste Achse steht senkrecht.
                    v.extend(turns.map(|a| m(a + PI, true)));
                }
                v
            }
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Sampling {
    /// Bei jedem Tupfer neu.
    Continuous,
    /// Nur beim Ansetzen.
    Once,
    /// Immer die Hintergrundfarbe.
    Back,
}

pub struct Stroke {
    pub kind: PaintKind,
    pub brush: Brush,
    pub color: Tint,
    /// Hintergrundfarbe für Farbeinstellungen und Hintergrund-Radiergummi.
    pub back: Tint,
    pub lock_alpha: bool,
    /// Auswahl in Pufferkoordinaten.
    pub selection: Option<Mask>,
    base: Arc<PixelBuf>,
    /// Im Schwarzkanal wird mit dem Schwarzanteil der Farbe gemalt.
    cover: Buf<f32>,
    last: Option<([f32; 2], f32)>,
    lag: Option<[f32; 2]>,
    rest: f32,
    count: i32,
    smudge: Vec<[f32; 5]>,
    tip: Vec<Arc<Mask>>,
    dual_tip: Vec<Arc<Mask>>,
    /// Deckung der zweiten Spitze.
    cover2: Buf<f32>,
    rest2: f32,
    dir: f32,
    /// Restliche Farbe im Mischpinsel.
    paint_left: f32,
    /// Festgehaltene Farbe des Hintergrund-Radiergummis.
    held: Option<[f32; 3]>,
    /// Verschiebung je Pixel beim Verflüssigen: Dort liegt die Quelle.
    field: Buf<[f32; 2]>,
    prev: Option<[f32; 2]>,
    /// Weitere Abbilder jedes Tupfers. Gilt nur für Werkzeuge, die Deckung sammeln.
    pub mirrors: Vec<Mirror>,
    /// Zuletzt geänderte Bereiche, je Abbild einer. Zusammen wären sie oft fast das ganze Bild.
    pub parts: Vec<IRect>,
    /// Gesamter berührter Bereich.
    pub touched: IRect,
    /// Abdrücke, die noch in die Deckung müssen.
    pending: Vec<Print>,
    /// Zufall dieses Strichs, aus dem Ansatzpunkt.
    seed: i32,
    /// Aktuelle Lage des Stifts.
    pub pen: Pen,
    /// Wo der Pinsel an der Schnur gerade hängt, und das Ziel.
    pull: Option<([f32; 2], [f32; 2], f32)>,
}
/// Ein Abdruck, der Deckung hinterlässt.
struct Print {
    area: IRect,
    form: Form,
    flow: f32,
    texture: f32,
}
impl Print {
    #[inline]
    fn at(&self, x: i32, y: i32) -> f32 {
        rough(self.form.at(x, y), self.texture, x, y)
    }
}
/// Raut einen Abdruck auf.
#[inline]
fn rough(a: f32, texture: f32, x: i32, y: i32) -> f32 {
    if texture <= 0.0 {
        return a;
    }
    let g = rnd(x / 2, y / 2, 77) * 0.6 + rnd(x, y, 78) * 0.4;
    a * (1.0 - texture * g * 1.3).clamp(0.0, 1.0)
}
/// So viele Pixel lohnen mehrere Kerne.
const MANY: usize = 1 << 15;
/// Ab so vielen berechneten Punkten hilft die Grafikkarte.
const HEAVY: usize = 3 << 20;

impl Stroke {
    pub fn new(kind: PaintKind, brush: Brush, color: impl Into<Tint>, base: Arc<PixelBuf>) -> Self {
        let n = if matches!(kind, PaintKind::Blur | PaintKind::Sharpen | PaintKind::Smudge | PaintKind::Mixer { .. } | PaintKind::Liquify(_) | PaintKind::ArtHistory { .. }) { 0 } else { base.w as usize * base.h as usize };
        let field = if matches!(kind, PaintKind::Liquify(_)) { Buf::zeroed(base.w as usize * base.h as usize) } else { Buf::default() };
        let color = color.into();
        Self {
            tip: brush.tip.as_ref().map_or(vec![], Tile::levels),
            dual_tip: brush.dual.as_ref().and_then(|d| d.tip.as_ref()).map_or(vec![], Tile::levels),
            cover2: Buf::zeroed(if brush.dual.is_some() { n } else { 0 }),
            rest2: 0.0,
            dir: 0.0,
            paint_left: 1.0,
            held: None,
            kind,
            brush,
            color,
            back: color,
            lock_alpha: false,
            selection: None,
            base,
            cover: Buf::zeroed(n),
            pending: vec![],
            seed: 0,
            pen: Pen::default(),
            pull: None,
            last: None,
            lag: None,
            rest: 0.0,
            count: 0,
            smudge: vec![],
            field,
            prev: None,
            mirrors: vec![],
            parts: vec![],
            touched: IRect::EMPTY,
        }
    }

    /// Führt den Strich zu `p` (Pufferkoordinaten) und gibt den geänderten Bereich zurück.
    pub fn to(&mut self, buf: &mut PixelBuf, p: [f32; 2], pressure: f32) -> IRect {
        if self.count == 0 {
            self.seed = (p[0] * 8.0) as i32 ^ ((p[1] * 8.0) as i32).rotate_left(12);
        }
        let p = match self.pull {
            Some((at, ..)) if self.brush.rope > 0.0 => {
                let d = (p[0] - at[0]).hypot(p[1] - at[1]);
                if d <= self.brush.rope {
                    self.pull = Some((at, p, pressure));
                    self.parts.clear();
                    return IRect::EMPTY;
                }
                let k = 1.0 - self.brush.rope / d;
                let new = [at[0] + (p[0] - at[0]) * k, at[1] + (p[1] - at[1]) * k];
                self.pull = Some((new, p, pressure));
                new
            }
            _ => {
                self.pull = Some((p, p, pressure));
                p
            }
        };
        self.advance(buf, p, pressure)
    }
    /// Wo der Pinsel an der Schnur hängt.
    pub fn hook(&self) -> Option<[f32; 2]> {
        self.pull.map(|p| p.0).filter(|_| self.brush.rope > 0.0)
    }
    /// Holt am Ende den Rest der Schnur auf, wenn der Pinsel das so möchte.
    pub fn catch_up(&mut self, buf: &mut PixelBuf) -> IRect {
        match self.pull.take() {
            Some((at, to, pressure)) if self.brush.rope > 0.0 && self.brush.catch_up && at != to => {
                self.lag = None;
                self.advance(buf, to, pressure)
            }
            _ => IRect::EMPTY,
        }
    }
    fn advance(&mut self, buf: &mut PixelBuf, p: [f32; 2], pressure: f32) -> IRect {
        let p = match (self.lag, self.brush.smoothing > 0.0) {
            (Some(l), true) => {
                let k = 1.0 - self.brush.smoothing.clamp(0.0, 0.95);
                [l[0] + (p[0] - l[0]) * k, l[1] + (p[1] - l[1]) * k]
            }
            _ => p,
        };
        self.lag = Some(p);
        self.parts = vec![IRect::EMPTY; self.mirrors.len() + 1];
        let mut dirty = IRect::EMPTY;
        // Drehen, Zusammenziehen und Aufblasen wirken weiter, solange der Pinsel stillsteht.
        if matches!(self.kind, PaintKind::Liquify(k) if k != Liquify::Push) && self.last.is_some_and(|l| l.0 == p) {
            dirty = self.dab(buf, p, pressure).intersect(&buf.rect());
            self.touched = self.touched.union(&dirty);
            return dirty;
        }
        match self.last {
            None => {
                dirty = self.dab(buf, p, pressure);
                dirty = dirty.union(&self.dual_dab(p));
            }
            Some((a, pa)) => {
                let d = (p[0] - a[0]).hypot(p[1] - a[1]);
                if d > 0.5 {
                    self.dir = (p[1] - a[1]).atan2(p[0] - a[0]);
                }
                if let Some(u) = &self.brush.dual {
                    let step = (u.size * u.spacing).max(0.5);
                    let mut at = step - self.rest2;
                    while at <= d {
                        let t = at / d;
                        dirty = dirty.union(&self.dual_dab([a[0] + (p[0] - a[0]) * t, a[1] + (p[1] - a[1]) * t]));
                        at += step;
                    }
                    self.rest2 = d - (at - step);
                }
                let step = (self.brush.size * self.brush.spacing).max(if matches!(self.kind, PaintKind::Smudge | PaintKind::Mixer { .. }) { 1.0 } else { 0.5 });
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
        self.flush();
        let dirty = dirty.intersect(&buf.rect());
        self.touched = self.touched.union(&dirty);
        if self.mirrors.is_empty() {
            self.parts = vec![dirty];
        }
        if !self.cover.is_empty() {
            for r in &self.parts {
                self.resolve(buf, r.intersect(&buf.rect()));
            }
        }
        dirty
    }

    /// Tupfer der zweiten Spitze. Sie malt nicht selbst, sondern begrenzt die erste.
    fn dual_dab(&mut self, p: [f32; 2]) -> IRect {
        let mut r = self.dual_dabs(p);
        self.parts[0] = self.parts[0].union(&r);
        for (i, m) in self.mirrors.clone().into_iter().enumerate() {
            let q = self.dual_dabs(m.at(p));
            self.parts[i + 1] = self.parts[i + 1].union(&q);
            r = r.union(&q);
        }
        r
    }
    fn dual_dabs(&mut self, p: [f32; 2]) -> IRect {
        // Je weiter gestreut wird, desto mehr Tupfer braucht es für dieselbe Dichte.
        let more = self.brush.dual.as_ref().map_or(0.0, |u| (u.scatter * u.size).min(self.brush.size / 2.0) / u.size.max(1.0));
        (0..1 + more.min(12.0) as i32).fold(IRect::EMPTY, |r, _| r.union(&self.dual_one(p)))
    }
    fn dual_one(&mut self, p: [f32; 2]) -> IRect {
        let Some(u) = &self.brush.dual else { return IRect::EMPTY };
        if self.cover2.is_empty() {
            return IRect::EMPTY;
        }
        // Streut in der Breite der Hauptspitze, damit sie auf ganzer Fläche wirkt.
        self.count += 1;
        let n = self.count;
        let a = rnd(n, 11, 12) * std::f32::consts::TAU;
        let d = rnd(n, 12, 13).sqrt() * (u.scatter * u.size).min(self.brush.size / 2.0);
        let c = [p[0] + a.cos() * d, p[1] + a.sin() * d];
        let r = (u.size / 2.0).max(0.5);
        let e = if self.dual_tip.is_empty() { r } else { r * 1.42 };
        let area = IRect::new((c[0] - e - 1.0).floor() as i32, (c[1] - e - 1.0).floor() as i32, (c[0] + e + 2.0) as i32, (c[1] + e + 2.0) as i32).intersect(&self.base.rect());
        let turn = if self.dual_tip.is_empty() { 0.0 } else { rnd(n, 13, 14) * std::f32::consts::TAU };
        let f = Form::new(c, r, turn, 1.0, u.hardness.clamp(0.0, 1.0), false, &self.dual_tip);
        let w = self.base.w as usize;
        for y in area.y0..area.y1 {
            for x in area.x0..area.x1 {
                let e = &mut self.cover2[y as usize * w + x as usize];
                *e += (1.0 - *e) * f.at(x, y);
            }
        }
        area
    }

    /// Struktur an einer Stelle, 0 bis 1.
    fn grain_at(&self, x: i32, y: i32) -> f32 {
        let Some(g) = &self.brush.grain else { return 1.0 };
        let s = self.brush.grain_scale.clamp(0.05, 20.0);
        let (u, v) = ((x as f32 / s).rem_euclid(g.map.w as f32), (y as f32 / s).rem_euclid(g.map.h as f32));
        let v = g.map.data[v as usize % g.map.h as usize * g.map.w as usize + u as usize % g.map.w as usize] as f32 / 255.0;
        1.0 - self.brush.grain_depth.clamp(0.0, 1.0) * (1.0 - v)
    }

    fn dab(&mut self, buf: &mut PixelBuf, p: [f32; 2], pressure: f32) -> IRect {
        self.count += 1;
        let mut r = self.one_dab(buf, p, pressure, None);
        self.parts[0] = self.parts[0].union(&r);
        if !self.cover.is_empty() {
            for (i, m) in self.mirrors.clone().into_iter().enumerate() {
                let q = self.one_dab(buf, p, pressure, Some(m));
                self.parts[i + 1] = self.parts[i + 1].union(&q);
                r = r.union(&q);
            }
        }
        r
    }
    fn one_dab(&mut self, buf: &mut PixelBuf, p: [f32; 2], pressure: f32, mirror: Option<Mirror>) -> IRect {
        if self.brush.per_stroke && self.brush.recolors() && matches!(self.kind, PaintKind::Brush | PaintKind::Pencil) {
            // Einmal je Strich gewürfelt, danach ist es ein gewöhnlicher Pinsel.
            self.color = self.varied(self.seed);
            let b = &mut self.brush;
            (b.color_jitter, b.back_jitter, b.sat_jitter, b.val_jitter, b.purity) = (0.0, 0.0, 0.0, 0.0, 0.0);
        }
        let b = &self.brush;
        let n = self.count;
        // 0 steht senkrecht, 1 liegt flach.
        let lean = (self.pen.tilt[0].hypot(self.pen.tilt[1]).min(1.0) * b.tilt).clamp(0.0, 1.0);
        let mut size = b.size * (1.0 + lean);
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
        if let Some(m) = mirror {
            c = m.at(c);
        }
        // Eigene Spitzen reichen gedreht bis in die Ecken.
        let e = if self.tip.is_empty() { r } else { r * 1.42 };
        let area = IRect::new((c[0] - e - 1.0).floor() as i32, (c[1] - e - 1.0).floor() as i32, (c[0] + e + 2.0) as i32, (c[1] + e + 2.0) as i32)
            .intersect(&buf.rect());
        if area.is_empty() {
            return area;
        }
        // Ein geneigter Stift legt die lange Seite der Spitze in seine Richtung.
        let side = if lean > 0.02 { -self.pen.tilt[1].atan2(self.pen.tilt[0]) } else { b.angle.to_radians() };
        let turn = side + if b.barrel { self.pen.turn } else { 0.0 } + if b.follow { -self.dir } else { 0.0 } + (rnd(n, 7, 8) - 0.5) * std::f32::consts::TAU * b.angle_jitter;
        // `turn` zählt gegen den Bildsinn, deshalb umgekehrte Vorzeichen.
        let turn = mirror.map_or(turn, |m| if m.flip { -turn - m.angle } else { turn - m.angle });
        let pencil = matches!(self.kind, PaintKind::Pencil);
        // Nasse Kanten brauchen einen weichen Übergang, in dem sich die Farbe sammeln kann.
        let hard = if pencil { 1.0 } else { b.hardness.clamp(0.0, if b.wet { 0.8 } else { 1.0 }) };
        let flow = b.flow * if b.pressure_opacity { pressure } else { 1.0 } * (1.0 - 0.5 * lean);
        let texture = b.texture;
        let form = Form::new(c, r, turn, (b.roundness * (1.0 - 0.7 * lean)).clamp(0.05, 1.0), hard, pencil, &self.tip);
        let print = Print { area, form, flow, texture };
        let shape = |x: i32, y: i32| print.at(x, y);
        match self.kind {
            PaintKind::Blur | PaintKind::Sharpen => self.focus_dab(buf, area, &shape, flow),
            PaintKind::Smudge => self.smudge_dab(buf, c, r, &shape, flow),
            PaintKind::Liquify(k) => return self.liquify_dab(buf, area, c, r, &shape, flow, k),
            PaintKind::ArtHistory { ref source, set } => {
                let source = source.clone();
                return self.art_dab(buf, &source, set, c, r, flow, hard);
            }
            PaintKind::Mixer { wet, load, mix } => self.mixer_dab(buf, c, &shape, flow, [wet, load, mix]),
            PaintKind::BackgroundEraser { tolerance, sample, contiguous, protect } => self.background_dab(area, c, &shape, flow, tolerance, sample, contiguous, protect),
            _ => {
                let w = buf.w as usize;
                if self.brush.recolors() && matches!(self.kind, PaintKind::Brush | PaintKind::Pencil) {
                    // Farbvariation wirkt je Tupfer; die Deckung davor wird festgeschrieben.
                    let own = self.varied(n);
                    let (c, ink) = (own.px, own.k);
                    let black = [ink, ink, ink, 255.0];
                    let mut base = std::mem::take(&mut self.base);
                    let me = &*self;
                    Arc::make_mut(&mut base).planes_in(area.y0 as usize..area.y1 as usize).into_par_iter().with_min_len(16).for_each(|(yy, (mut row, mut dark))| {
                        let y = yy as i32;
                        for x in area.x0..area.x1 {
                            let s = me.selection.as_ref().map_or(1.0, |m| m.get(x, y) as f32 / 255.0);
                            let two = me.cover2.get(yy * w + x as usize).copied().unwrap_or(1.0);
                            let a = shape(x, y) * flow * me.brush.opacity * s * me.grain_at(x, y) * two;
                            if a > 0.0 {
                                let x = x as usize;
                                row.put(x, paint_over(row.px(x), [c[0], c[1], c[2], 255.0], a, me.lock_alpha));
                                if let Some(k) = &mut dark {
                                    k.put(x, paint_over(k.px(x), black, a, me.lock_alpha));
                                }
                            }
                        }
                    });
                    self.base = base;
                } else {
                    self.pending.push(print);
                }
            }
        }
        area
    }

    /// Malfarbe nach den Farbeinstellungen, `n` wählt den Zufall.
    fn varied(&self, n: i32) -> Tint {
        let b = &self.brush;
        let t = rnd(n, 6, 7) * b.back_jitter;
        let mut own = self.color;
        own.px = [0, 1, 2, 3].map(|i| own.px[i] + (self.back.px[i] - own.px[i]) * t);
        own.k += (self.back.k - own.k) * t;
        let ink = own.k;
        if self.base.lab {
            own = crate::color::tint_to_wide(own);
        }
        let mut h = rgb_to_hsl([own.px[0], own.px[1], own.px[2]].map(|v| v / 255.0));
        h[0] += (rnd(n, 5, 6) - 0.5) * 360.0 * b.color_jitter;
        if b.color_jitter > 0.0 {
            (h[1], h[2]) = (h[1].max(0.4), h[2].clamp(0.25, 0.8));
        }
        h[1] = (h[1] + (rnd(n, 8, 9) - 0.5) * 2.0 * b.sat_jitter + b.purity * if b.purity > 0.0 { 1.0 - h[1] } else { h[1] }).clamp(0.0, 1.0);
        h[2] = (h[2] + (rnd(n, 9, 10) - 0.5) * b.val_jitter).clamp(0.0, 1.0);
        let mut c = hsl_to_rgb(h).map(|v| v * 255.0);
        if self.base.lab {
            c = crate::color::wide_to_lab(c.map(|v| v / 255.0)).map(|v| v * 255.0);
        }
        Tint { px: [c[0], c[1], c[2], own.px[3]], k: ink }
    }

    /// Trägt gesammelte Abdrücke in die Deckung ein, bei viel Arbeit auf der Grafikkarte oder allen Kernen.
    fn flush(&mut self) {
        let list = std::mem::take(&mut self.pending);
        let area = list.iter().fold(IRect::EMPTY, |r, p| r.union(&p.area));
        if area.is_empty() {
            return;
        }
        let size = |r: &IRect| r.w() as usize * r.h() as usize;
        let work: usize = list.iter().map(|p| size(&p.area)).sum();
        let (w, x0, wide) = (self.base.w as usize, area.x0 as usize, area.w() as usize);
        let plain = |p: &Print| p.texture <= 0.0 && !p.form.pencil && p.form.tip.is_none();
        // Weit verstreute Abdrücke würden auf der Karte vor allem Leere rechnen.
        if work > HEAVY && size(&area) * list.len() < work * 3 && list.iter().all(plain) {
            if let Some(e) = kernel::engine() {
                let dabs: Vec<kernel::Dab> = list.iter().map(|p| kernel::Dab { c: p.form.c, r: p.form.r, turn: [p.form.sn, p.form.cs], round: p.form.round, hard: p.form.hard, flow: p.flow }).collect();
                let rows = || (area.y0 as usize..area.y1 as usize).map(|y| y * w + x0);
                let mut part: Vec<f32> = rows().flat_map(|i| &self.cover[i..i + wide]).copied().collect();
                if e.dabs(&mut part, area, &dabs).is_some() {
                    rows().zip(part.chunks_exact(wide)).for_each(|(i, p)| self.cover[i..i + wide].copy_from_slice(p));
                    return;
                }
            }
        }
        let line = |(y, row): (usize, &mut [f32])| {
            let y = y as i32 + area.y0;
            for p in list.iter().filter(|p| (p.area.y0..p.area.y1).contains(&y)) {
                for x in p.area.x0..p.area.x1 {
                    let a = p.at(x, y) * p.flow;
                    if a > 0.0 {
                        let e = &mut row[x as usize];
                        *e += (1.0 - *e) * a;
                    }
                }
            }
        };
        let part = &mut self.cover[area.y0 as usize * w..area.y1 as usize * w];
        if work > MANY {
            part.par_chunks_exact_mut(w).enumerate().with_min_len(8).for_each(line);
        } else {
            part.chunks_exact_mut(w).enumerate().for_each(line);
        }
    }

    /// Rechnet den Bereich aus Ausgangsbild und Deckung neu.
    fn resolve(&self, buf: &mut PixelBuf, r: IRect) {
        let w = buf.w as usize;
        let line = |(yy, (mut row, mut dark)): (usize, (crate::buffer::Row, Option<crate::buffer::Row>))| {
            let y = yy as i32;
            for x in r.x0..r.x1 {
                let i = yy * w + x as usize;
                let mut a = self.cover[i].min(1.0);
                if self.brush.wet {
                    // In der Mitte dünn, zum Rand hin kräftig, ganz außen läuft es aus.
                    a = if a < 0.45 { a * 2.0 } else { 0.9 - 0.45 * ((a - 0.45) / 0.45).min(1.0) };
                }
                a *= self.brush.opacity;
                if let Some(c) = self.cover2.get(i) {
                    a *= c.min(1.0);
                }
                if self.brush.grain.is_some() && a > 0.0 {
                    a *= self.grain_at(x, y);
                }
                if let Some(s) = &self.selection {
                    a *= s.get(x, y) as f32 / 255.0;
                }
                let b = self.base.px(x, y);
                row.put(x as usize, if a <= 0.0 { b } else { self.mix(b, x, y, a) });
                if let (Some(k), Some(kb)) = (&mut dark, &self.base.k) {
                    let p = kb.px(x, y);
                    k.put(x as usize, if a <= 0.0 { p } else { self.mix_black(p, b, x, y, a) });
                }
            }
        };
        if r.is_empty() {
            return;
        }
        let rows = buf.planes_in(r.y0 as usize..r.y1 as usize);
        if r.w() as usize * r.h() as usize > MANY {
            rows.into_par_iter().with_min_len(8).for_each(line);
        } else {
            rows.into_iter().for_each(line);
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
            PaintKind::Eraser | PaintKind::BackgroundEraser { .. } => if self.lock_alpha { p } else { [p[0], p[1], p[2], p[3] * (1.0 - a)] },
            PaintKind::Pattern { tile, ox, oy } => {
                let q = tiled(tile, x - ox, y - oy);
                let v = tile.black(q.0, q.1);
                paint_over(p, [v, v, v, tile.px(q.0, q.1)[3]], a, self.lock_alpha)
            }
            PaintKind::Clone { source, dx, dy } | PaintKind::Heal { source, dx, dy } => paint_over(p, black(source, x + dx, y + dy), a, self.lock_alpha),
            PaintKind::Dodge(t) => grey(v + (1.0 - v) * v.max(0.08) * Self::tone_weight(*t, all) * a * 0.6),
            PaintKind::Burn(t) => grey(v * (1.0 - Self::tone_weight(*t, all) * a * 0.48)),
            PaintKind::History(h) => lerp_px(p, black(h, x, y), a),
            PaintKind::SpotHeal | PaintKind::Sponge { .. } | PaintKind::ColorReplace => p,
            _ => paint_over(p, self.color.black(), a, self.lock_alpha),
        }
    }

    fn mix(&self, b: Px, x: i32, y: i32, a: f32) -> Px {
        // Werkzeuge, die mit Helligkeit und Sättigung rechnen, brauchen in Lab den Umweg über RGB.
        let toned = matches!(self.kind, PaintKind::Dodge(_) | PaintKind::Burn(_) | PaintKind::Sponge { .. } | PaintKind::ColorReplace);
        if self.base.lab && toned {
            let n = |p: Px| [p[0] / 255.0, p[1] / 255.0, p[2] / 255.0];
            let w = crate::color::lab_to_wide(n(b)).map(|v| v * 255.0);
            let c = crate::color::tint_to_wide(self.color);
            let o = crate::color::wide_to_lab(n(self.mix_plain([w[0], w[1], w[2], b[3]], c, x, y, a))).map(|v| v * 255.0);
            return [o[0], o[1], o[2], b[3]];
        }
        self.mix_plain(b, self.color, x, y, a)
    }
    fn mix_plain(&self, b: Px, color: Tint, x: i32, y: i32, a: f32) -> Px {
        let rgb = |f: &dyn Fn(f32) -> f32| {
            let top = if self.base.fl.is_some() { f32::MAX } else { 1.0 };
            let c = [b[0], b[1], b[2]].map(|v| f(v / 255.0).clamp(0.0, top) * 255.0);
            [c[0], c[1], c[2], b[3]]
        };
        match &self.kind {
            PaintKind::Pattern { tile, ox, oy } => {
                let q = tiled(tile, x - ox, y - oy);
                paint_over(b, tile.px(q.0, q.1), a, self.lock_alpha)
            }
            PaintKind::Eraser | PaintKind::BackgroundEraser { .. } => {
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
                let c = [color.px[0], color.px[1], color.px[2]].map(|v| v / 255.0);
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

    /// Verschiebt das Feld unter dem Pinsel und zeichnet den Bereich vom Ausgangsbild neu.
    /// So bleibt das Bild auch nach vielen Tupfern scharf.
    #[allow(clippy::too_many_arguments)]
    fn liquify_dab(&mut self, buf: &mut PixelBuf, area: IRect, c: [f32; 2], r: f32, shape: &dyn Fn(i32, i32) -> f32, flow: f32, how: Liquify) -> IRect {
        let from = self.prev.replace(c).unwrap_or(c);
        let push = [c[0] - from[0], c[1] - from[1]];
        if how == Liquify::Push && push == [0.0; 2] {
            return IRect::EMPTY;
        }
        let w = buf.w as usize;
        let (mx, my) = (buf.w as i32 - 1, buf.h as i32 - 1);
        let force = (self.brush.opacity * flow).clamp(0.0, 1.0);
        let old = |x: f32, y: f32| -> [f32; 2] {
            let (gx, gy) = (x - 0.5, y - 0.5);
            let (x0, y0) = (gx.floor(), gy.floor());
            let (tx, ty) = (gx - x0, gy - y0);
            let g = |dx: i32, dy: i32| self.field[(y0 as i32 + dy).clamp(0, my) as usize * w + (x0 as i32 + dx).clamp(0, mx) as usize];
            let (a, b, c, d) = (g(0, 0), g(1, 0), g(0, 1), g(1, 1));
            [0, 1].map(|i| (a[i] * (1.0 - tx) + b[i] * tx) * (1.0 - ty) + (c[i] * (1.0 - tx) + d[i] * tx) * ty)
        };
        let mut new = Vec::with_capacity((area.w() * area.h()) as usize);
        for y in area.y0..area.y1 {
            for x in area.x0..area.x1 {
                let s = self.selection.as_ref().map_or(1.0, |m| m.get(x, y) as f32 / 255.0);
                let a = shape(x, y) * force * s;
                if a <= 0.0 {
                    new.push(None);
                    continue;
                }
                let p = [x as f32 + 0.5, y as f32 + 0.5];
                let (u, v) = (p[0] - c[0], p[1] - c[1]);
                // Weicher Abfall zum Rand, sonst reißt das Bild an der Pinselkante.
                let t = (1.0 - (u.hypot(v) / r).min(1.0).powi(2)).powi(2);
                let q = match how {
                    Liquify::Push => [p[0] - push[0] * a * t, p[1] - push[1] * a * t],
                    Liquify::TwirlCw | Liquify::TwirlCcw => {
                        let (sn, cs) = (a * t * if how == Liquify::TwirlCw { -0.12 } else { 0.12 }).sin_cos();
                        [c[0] + u * cs - v * sn, c[1] + u * sn + v * cs]
                    }
                    Liquify::Pucker | Liquify::Bloat => {
                        let k = 1.0 + a * t * if how == Liquify::Pucker { 0.08 } else { -0.08 };
                        [c[0] + u * k, c[1] + v * k]
                    }
                };
                let f = old(q[0], q[1]);
                new.push(Some([f[0] + q[0] - p[0], f[1] + q[1] - p[1]]));
            }
        }
        let mut i = 0;
        for y in area.y0..area.y1 {
            for x in area.x0..area.x1 {
                if let Some(f) = new[i] {
                    self.field[y as usize * w + x as usize] = f;
                    let q = [x as f32 + 0.5 + f[0], y as f32 + 0.5 + f[1]];
                    let mut c = self.base.sample(q[0], q[1], true);
                    if self.lock_alpha {
                        c[3] = self.base.px(x, y)[3];
                    }
                    buf.put(x, y, c);
                    if let (Some(k), Some(b)) = (&mut buf.k, &self.base.k) {
                        let mut v = b.sample(q[0], q[1], true);
                        v[3] = c[3];
                        k.put(x, y, v);
                    }
                }
                i += 1;
            }
        }
        area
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

    /// Mischpinsel: Jede Stelle der Borsten trägt aufgenommene Farbe, dazu kommt der Vorrat.
    fn mixer_dab(&mut self, buf: &mut PixelBuf, c: [f32; 2], shape: &dyn Fn(i32, i32) -> f32, flow: f32, [wet, load, mix]: [f32; 3]) {
        let n = (self.brush.size.ceil() as i32 + 3).max(3);
        let (x0, y0) = (c[0].floor() as i32 - n / 2, c[1].floor() as i32 - n / 2);
        let get = |b: &PixelBuf, x: i32, y: i32| {
            let (x, y) = (x.clamp(0, b.w as i32 - 1), y.clamp(0, b.h as i32 - 1));
            let p = b.px(x, y);
            let a = p[3] / 255.0;
            [p[0] * a, p[1] * a, p[2] * a, p[3], b.black(x, y) * a]
        };
        let ink = [self.color.px[0], self.color.px[1], self.color.px[2], 255.0, self.color.k];
        if self.smudge.len() != (n * n) as usize {
            self.smudge = vec![ink; (n * n) as usize];
        }
        // Der Vorrat geht mit der gemalten Strecke zur Neige.
        let reach = 2.0 + load.clamp(0.0, 1.0).powi(2) * 400.0;
        self.paint_left = if load >= 1.0 { 1.0 } else { (self.paint_left - self.brush.spacing.max(0.02) / reach).max(0.0) };
        let left = self.paint_left;
        for i in 0..n * n {
            let (x, y) = (x0 + i % n, y0 + i / n);
            if !buf.rect().contains(x, y) {
                continue;
            }
            let a = shape(x, y);
            if a <= 0.0 {
                continue;
            }
            let s = self.selection.as_ref().map_or(1.0, |m| m.get(x, y) as f32 / 255.0);
            let cur = get(buf, x, y);
            let m = &mut self.smudge[i as usize];
            // Aufgenommen wird, was vor dem Strich da war; leere Stellen geben keine Farbe ab.
            let under = get(&self.base, x, y);
            let up = wet * 0.18 * under[3] / 255.0;
            for k in 0..5 {
                m[k] += (under[k] - m[k]) * up;
            }
            let share = if wet <= 0.0 { 0.0 } else { mix };
            let o: [f32; 5] = std::array::from_fn(|k| ink[k] + (m[k] - ink[k]) * share);
            // Ist der Vorrat leer, wirkt nur noch, was vom Bild stammt.
            let k = a * s * flow * self.brush.opacity * (left + (1.0 - left) * wet * share * cur[3] / 255.0) * (0.35 + 0.65 * (1.0 - wet * 0.5));
            if k <= 0.0 {
                continue;
            }
            let mut o: [f32; 5] = std::array::from_fn(|i| cur[i] + (o[i] - cur[i]) * k);
            if self.lock_alpha {
                let f = if o[3] > 0.0 { cur[3] / o[3] } else { 0.0 };
                o = o.map(|v| v * f);
            }
            let f = if o[3] > 0.0 { 255.0 / o[3] } else { 0.0 };
            buf.put(x, y, [o[0] * f, o[1] * f, o[2] * f, o[3].min(255.0)]);
            if let Some(b) = &mut buf.k {
                let v = o[4] * f;
                b.put(x, y, [v, v, v, o[3].min(255.0)]);
            }
        }
    }

    /// Setzt um `c` herum Striche in den Farben der Quelle. Wohin sie laufen, geben deren Kanten vor.
    #[allow(clippy::too_many_arguments)]
    fn art_dab(&mut self, buf: &mut PixelBuf, source: &PixelBuf, set: Art, c: [f32; 2], r: f32, flow: f32, hard: f32) -> IRect {
        let n = self.count;
        let (len, curl, many) = match set.style {
            ArtStyle::Short => (2.5, 0.05, 3),
            ArtStyle::Medium => (5.0, 0.08, 3),
            ArtStyle::Long => (10.0, 0.06, 2),
            ArtStyle::Dab => (0.0, 0.0, 4),
            ArtStyle::Curl => (6.0, 0.32, 2),
            ArtStyle::LongCurl => (12.0, 0.24, 2),
        };
        let mut done = IRect::EMPTY;
        for i in 0..many {
            let s = 40 + i as u32 * 7;
            let (a, d) = (rnd(n, i, s) * std::f32::consts::TAU, rnd(n, i, s + 1).sqrt() * set.area / 2.0);
            let mut p = [c[0] + a.cos() * d, c[1] + a.sin() * d];
            let (x, y) = (p[0].floor() as i32, p[1].floor() as i32);
            if !source.rect().contains(x, y) {
                continue;
            }
            let (ink, black) = (source.px(x, y), source.black(x, y));
            let now = buf.px(x, y);
            let far = (0..3).map(|k| (ink[k] - now[k]).powi(2)).sum::<f32>().sqrt() / 441.7;
            if ink[3] <= 0.0 || now[3] > 0.0 && far < set.tolerance {
                continue;
            }
            // Striche folgen den Kanten; in glatten Flächen laufen sie frei.
            let l = |dx: i32, dy: i32| lumaf(source.px_clamped(x + dx * 3, y + dy * 3));
            let (gx, gy) = (l(1, 0) - l(-1, 0), l(0, 1) - l(0, -1));
            let free = rnd(n, i, s + 2) * std::f32::consts::TAU;
            let mut turn = if gx.hypot(gy) > 6.0 { gx.atan2(-gy) + (rnd(n, i, s + 3) - 0.5) * 0.6 } else { free };
            let bend = (rnd(n, i, s + 4) - 0.5) * 2.0 * curl;
            let steps = (len * 2.0) as i32 + 1;
            let mut path = vec![p];
            for _ in 1..steps {
                turn += bend;
                p = [p[0] + turn.cos() * r * 0.5, p[1] + turn.sin() * r * 0.5];
                path.push(p);
            }
            let e = r + 1.5;
            let b = path.iter().fold(IRect::EMPTY, |b, p| b.union(&IRect::new((p[0] - e).floor() as i32, (p[1] - e).floor() as i32, (p[0] + e).ceil() as i32, (p[1] + e).ceil() as i32))).intersect(&buf.rect());
            if b.is_empty() {
                continue;
            }
            // Ein Strich deckt überall gleich, deshalb zählt je Stelle nur der stärkste Tupfer.
            let w = b.w() as usize;
            let mut cover = vec![0f32; w * b.h() as usize];
            for (k, p) in path.iter().enumerate() {
                let t = k as f32 / steps as f32;
                let form = Form::new(*p, (r * (1.0 - 0.45 * t)).max(0.5), 0.0, 1.0, hard, false, &self.tip);
                let q = IRect::new((p[0] - e).floor() as i32, (p[1] - e).floor() as i32, (p[0] + e).ceil() as i32, (p[1] + e).ceil() as i32).intersect(&b);
                for y in q.y0..q.y1 {
                    for x in q.x0..q.x1 {
                        let v = &mut cover[(y - b.y0) as usize * w + (x - b.x0) as usize];
                        *v = v.max(form.at(x, y));
                    }
                }
            }
            let ink = [ink[0], ink[1], ink[2], 255.0];
            for y in b.y0..b.y1 {
                for x in b.x0..b.x1 {
                    let s = self.selection.as_ref().map_or(1.0, |m| m.get(x, y) as f32 / 255.0);
                    let a = cover[(y - b.y0) as usize * w + (x - b.x0) as usize] * flow * self.brush.opacity * s * self.grain_at(x, y);
                    if a > 0.0 {
                        buf.put(x, y, paint_over(buf.px(x, y), ink, a, self.lock_alpha));
                        if let Some(k) = &mut buf.k {
                            k.put(x, y, paint_over(k.px(x, y), [black, black, black, 255.0], a, self.lock_alpha));
                        }
                    }
                }
            }
            done = done.union(&b);
        }
        done
    }

    #[allow(clippy::too_many_arguments)]
    fn background_dab(&mut self, area: IRect, c: [f32; 2], shape: &dyn Fn(i32, i32) -> f32, flow: f32, tol: f32, sample: Sampling, contiguous: bool, protect: Option<[f32; 3]>) {
        let (cx, cy) = (c[0].floor() as i32, c[1].floor() as i32);
        let rgb = |p: Px| [p[0], p[1], p[2]];
        let there = self.base.rect().contains(cx, cy) && self.base.px(cx, cy)[3] > 0.0;
        let own = match sample {
            Sampling::Back => Some(rgb(self.back.px)),
            Sampling::Once => self.held.or_else(|| there.then(|| rgb(self.base.px(cx, cy)))),
            Sampling::Continuous => there.then(|| rgb(self.base.px(cx, cy))),
        };
        let Some(own) = own else { return };
        self.held = Some(own);
        let far = |a: [f32; 3], b: [f32; 3]| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt() / 441.7;
        let (w, h) = (area.w(), area.h());
        // Wie sehr eine Stelle zum Hintergrund gehört; jenseits der Toleranz läuft es weich aus.
        let like: Vec<f32> = (0..w * h)
            .map(|i| {
                let p = rgb(self.base.px(area.x0 + i % w, area.y0 + i / w));
                let k = 1.0 - ((far(p, own) - tol) / (tol * 0.5 + 0.02)).clamp(0.0, 1.0);
                k * protect.map_or(1.0, |f| ((far(p, f) - 0.02) / 0.08).clamp(0.0, 1.0))
            })
            .collect();
        let mut on = vec![!contiguous; (w * h) as usize];
        if contiguous {
            let mut todo = vec![((cx - area.x0).clamp(0, w - 1), (cy - area.y0).clamp(0, h - 1))];
            while let Some((x, y)) = todo.pop() {
                if x < 0 || y < 0 || x >= w || y >= h || on[(y * w + x) as usize] {
                    continue;
                }
                on[(y * w + x) as usize] = true;
                if like[(y * w + x) as usize] > 0.0 {
                    todo.extend([(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)]);
                }
            }
        }
        let bw = self.base.w as usize;
        for i in 0..(w * h) as usize {
            if on[i] && like[i] > 0.0 {
                let (x, y) = (area.x0 + i as i32 % w, area.y0 + i as i32 / w);
                let e = &mut self.cover[y as usize * bw + x as usize];
                *e = e.max(shape(x, y) * flow * like[i]);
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

fn tiled(t: &PixelBuf, x: i32, y: i32) -> (i32, i32) {
    (x.rem_euclid(t.w.max(1) as i32), y.rem_euclid(t.h.max(1) as i32))
}

/// Abdruck einer Spitze: rund mit Härte oder ein eigenes Graubild.
struct Form {
    c: [f32; 2],
    r: f32,
    sn: f32,
    cs: f32,
    round: f32,
    hard: f32,
    pencil: bool,
    tip: Option<(Arc<Mask>, f32)>,
}
impl Form {
    fn new(c: [f32; 2], r: f32, turn: f32, round: f32, hard: f32, pencil: bool, levels: &[Arc<Mask>]) -> Self {
        let (sn, cs) = turn.sin_cos();
        // Kleinste Stufe, die noch mindestens so groß ist wie der Abdruck.
        let tip = levels.iter().rev().find(|l| l.w.max(l.h) as f32 >= r * 2.0).or(levels.first()).map(|l| (l.clone(), l.w.max(l.h) as f32 / (r * 2.0)));
        Self { c, r, sn, cs, round, hard, pencil, tip }
    }
    #[inline]
    fn at(&self, x: i32, y: i32) -> f32 {
        let (u, v) = (x as f32 + 0.5 - self.c[0], y as f32 + 0.5 - self.c[1]);
        let (u, v) = (u * self.cs - v * self.sn, (u * self.sn + v * self.cs) / self.round);
        if let Some((m, k)) = &self.tip {
            let a = sample(m, u * k + m.w as f32 / 2.0, v * k + m.h as f32 / 2.0);
            return if self.pencil { if a >= 0.5 { 1.0 } else { 0.0 } } else { a };
        }
        let (r, d) = (self.r, u.hypot(v));
        if self.pencil {
            return if d <= r { 1.0 } else { 0.0 };
        }
        let edge = (r - d + 0.5).clamp(0.0, 1.0);
        let core = r * self.hard;
        let soft = if d <= core || r - core < 0.5 {
            1.0
        } else {
            let t = ((r - d) / (r - core)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        edge * soft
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
