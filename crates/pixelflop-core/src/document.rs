//! Dokument und Ebenenbaum.

use crate::adjust::{Adjustment, GradientStop};
use crate::blend::BlendMode;
use crate::buffer::{IRect, Mask, PixelBuf, Rgba};
use crate::color::{self, ColorSetup, Intent, Mode, Profile};
use crate::shape::{ShapeSpec, SubPath, VectorMask};
use crate::text::TextSpec;
use crate::tile::Texture;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

pub type LayerId = u64;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);
pub fn new_id() -> LayerId {
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayerMask {
    pub x: i32,
    pub y: i32,
    /// Wert außerhalb des gespeicherten Bereichs.
    pub outside: u8,
    pub enabled: bool,
    pub linked: bool,
    #[serde(skip)]
    pub data: Arc<Mask>,
}
impl LayerMask {
    pub fn new(data: Mask) -> Self {
        Self { x: 0, y: 0, outside: 0, enabled: true, linked: true, data: Arc::new(data) }
    }
    #[inline]
    pub fn at(&self, x: i32, y: i32) -> u8 {
        self.data.get_or(x - self.x, y - self.y, self.outside)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum GradientKind {
    Linear,
    Radial,
    Angle,
    Reflected,
    Diamond,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GradientSpec {
    pub kind: GradientKind,
    pub stops: Vec<GradientStop>,
    pub reverse: bool,
    pub dither: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum FillSpec {
    Solid(Rgba),
    /// Verlauf mit Winkel in Grad und Maßstab in Prozent.
    Gradient { gradient: GradientSpec, angle: f32, scale: f32 },
    /// Muster: 0 Schachbrett, 1 Linien, 2 Punkte, 3 Raster.
    Pattern { kind: u8, a: Rgba, b: Rgba, size: f32 },
    /// Kachelbares Bild mit Maßstab in Prozent.
    Tile { image: Arc<Texture>, scale: f32 },
}
impl FillSpec {
    pub fn map_colors(&mut self, f: &dyn Fn(Rgba) -> Rgba) {
        match self {
            FillSpec::Solid(c) => *c = f(*c),
            FillSpec::Gradient { gradient, .. } => gradient.stops.iter_mut().for_each(|s| s.color = f(s.color)),
            FillSpec::Pattern { a, b, .. } => (*a, *b) = (f(*a), f(*b)),
            FillSpec::Tile { image, .. } => {
                let mut last = ([0; 4], f([0; 4]));
                for p in Arc::make_mut(image).data.chunks_exact_mut(4) {
                    let c = [p[0], p[1], p[2], p[3]];
                    if c != last.0 {
                        last = (c, f(c));
                    }
                    p.copy_from_slice(&last.1);
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SmartFilter {
    pub id: String,
    pub params: Vec<f32>,
    pub fg: Rgba,
    pub bg: Rgba,
    pub enabled: bool,
}

/// Smartobjekt: Das Original bleibt erhalten, Transformation und Filter werden jeweils neu berechnet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SmartObject {
    #[serde(skip)]
    pub source: Arc<PixelBuf>,
    /// Ecken in Dokumentkoordinaten: oben links, oben rechts, unten rechts, unten links.
    pub quad: [[f32; 2]; 4],
    /// Verkrümmung innerhalb des Vierecks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warp: Option<Box<crate::warp::Warp>>,
    pub filters: Vec<SmartFilter>,
    /// Der Inhalt mit allen Ebenen. Fehlt er, ist `source` selbst der Inhalt.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::smart::shell")]
    pub inner: Option<Arc<Document>>,
    /// Datei, der das Bild folgt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<crate::smart::FileLink>,
    /// Verrechnet die Ebenen des Inhalts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stack: Option<crate::smart::StackMode>,
    /// Zeigt einen Ausschnitt eines Videos.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<Box<crate::motion::Clip>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum LayerKind {
    Raster,
    Group { open: bool, children: Vec<Layer> },
    Adjustment(Adjustment),
    Fill(FillSpec),
    Text(TextSpec),
    Shape(ShapeSpec),
    Smart(SmartObject),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shadow {
    pub on: bool,
    pub color: [u8; 3],
    pub opacity: f32,
    pub angle: f32,
    pub distance: f32,
    pub spread: f32,
    pub size: f32,
    pub blend: BlendMode,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Glow {
    pub on: bool,
    pub color: [u8; 3],
    pub opacity: f32,
    pub spread: f32,
    pub size: f32,
    pub blend: BlendMode,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum StrokePos {
    Outside,
    Inside,
    Center,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StrokeFx {
    pub on: bool,
    pub color: [u8; 3],
    pub opacity: f32,
    pub size: f32,
    pub pos: StrokePos,
    pub blend: BlendMode,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bevel {
    pub on: bool,
    pub size: f32,
    pub depth: f32,
    pub angle: f32,
    pub altitude: f32,
    pub soften: f32,
    pub down: bool,
    pub highlight: [u8; 3],
    pub highlight_opacity: f32,
    pub shadow: [u8; 3],
    pub shadow_opacity: f32,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Satin {
    pub on: bool,
    pub color: [u8; 3],
    pub opacity: f32,
    pub angle: f32,
    pub distance: f32,
    pub size: f32,
    pub invert: bool,
    pub blend: BlendMode,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Overlay {
    pub on: bool,
    pub opacity: f32,
    pub blend: BlendMode,
    pub fill: FillSpec,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayerStyle {
    pub visible: bool,
    pub drop_shadow: Shadow,
    pub inner_shadow: Shadow,
    pub outer_glow: Glow,
    pub inner_glow: Glow,
    pub bevel: Bevel,
    pub satin: Satin,
    pub color: Overlay,
    pub gradient: Overlay,
    pub pattern: Overlay,
    pub stroke: StrokeFx,
}
impl Default for LayerStyle {
    fn default() -> Self {
        let shadow = Shadow {
            on: false,
            color: [0, 0, 0],
            opacity: 0.35,
            angle: 120.0,
            distance: 8.0,
            spread: 0.0,
            size: 12.0,
            blend: BlendMode::Multiply,
        };
        let glow = Glow { on: false, color: [255, 236, 170], opacity: 0.6, spread: 0.0, size: 16.0, blend: BlendMode::Screen };
        let overlay = |fill| Overlay { on: false, opacity: 1.0, blend: BlendMode::Normal, fill };
        Self {
            visible: true,
            inner_shadow: Shadow { distance: 5.0, size: 8.0, ..shadow.clone() },
            drop_shadow: shadow,
            inner_glow: glow.clone(),
            outer_glow: glow,
            bevel: Bevel {
                on: false,
                size: 7.0,
                depth: 100.0,
                angle: 120.0,
                altitude: 30.0,
                soften: 0.0,
                down: false,
                highlight: [255; 3],
                highlight_opacity: 0.6,
                shadow: [0; 3],
                shadow_opacity: 0.5,
            },
            satin: Satin {
                on: false,
                color: [0; 3],
                opacity: 0.5,
                angle: 19.0,
                distance: 11.0,
                size: 14.0,
                invert: true,
                blend: BlendMode::Multiply,
            },
            color: overlay(FillSpec::Solid([79, 140, 255, 255])),
            gradient: overlay(FillSpec::Gradient {
                gradient: GradientSpec {
                    kind: GradientKind::Linear,
                    stops: vec![
                        GradientStop { pos: 0.0, color: [79, 140, 255, 255] },
                        GradientStop { pos: 1.0, color: [240, 80, 154, 255] },
                    ],
                    reverse: false,
                    dither: true,
                },
                angle: 90.0,
                scale: 100.0,
            }),
            pattern: overlay(FillSpec::Pattern { kind: 0, a: [255; 4], b: [200, 200, 200, 255], size: 12.0 }),
            stroke: StrokeFx {
                on: false,
                color: [255; 3],
                opacity: 1.0,
                size: 3.0,
                pos: StrokePos::Outside,
                blend: BlendMode::Normal,
            },
        }
    }
}
impl LayerStyle {
    pub fn map_colors(&mut self, f: &dyn Fn(Rgba) -> Rgba) {
        for c in [
            &mut self.drop_shadow.color,
            &mut self.inner_shadow.color,
            &mut self.outer_glow.color,
            &mut self.inner_glow.color,
            &mut self.bevel.highlight,
            &mut self.bevel.shadow,
            &mut self.satin.color,
            &mut self.stroke.color,
        ] {
            let n = f([c[0], c[1], c[2], 255]);
            *c = [n[0], n[1], n[2]];
        }
        [&mut self.color, &mut self.gradient, &mut self.pattern].into_iter().for_each(|o| o.fill.map_colors(f));
    }
    pub fn any(&self) -> bool {
        self.drop_shadow.on
            || self.inner_shadow.on
            || self.outer_glow.on
            || self.inner_glow.on
            || self.bevel.on
            || self.satin.on
            || self.color.on
            || self.gradient.on
            || self.pattern.on
            || self.stroke.on
    }
    /// Wie weit Effekte über die Ebene hinausreichen.
    pub fn margin(&self) -> i32 {
        let mut m = 0f32;
        if self.drop_shadow.on {
            m = m.max(self.drop_shadow.distance + self.drop_shadow.size * 1.6);
        }
        if self.outer_glow.on {
            m = m.max(self.outer_glow.size * 1.6);
        }
        if self.stroke.on {
            m = m.max(self.stroke.size);
        }
        m.ceil() as i32 + 3
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    pub id: LayerId,
    pub name: String,
    pub visible: bool,
    pub opacity: f32,
    pub fill: f32,
    pub blend: BlendMode,
    /// Schnittmaske: nur dort sichtbar, wo die Ebene darunter Pixel hat.
    pub clip: bool,
    pub lock_alpha: bool,
    pub lock_pixels: bool,
    pub lock_position: bool,
    pub label: u8,
    pub x: i32,
    pub y: i32,
    pub kind: LayerKind,
    pub mask: Option<LayerMask>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vector: Option<VectorMask>,
    /// Ebenen mit derselben Zahl über 0 bewegen sich gemeinsam.
    #[serde(default, skip_serializing_if = "none")]
    pub link: u32,
    /// Macht eine Gruppe zur Zeichenfläche.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub board: Option<Board>,
    /// Macht eine Gruppe zur Tabelle; ihre Ebenen entstehen daraus.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<Box<crate::table::Table>>,
    /// Macht eine Gruppe mit Vektormaske zum Rahmen für Bilder.
    #[serde(default, skip_serializing_if = "off")]
    pub frame: bool,
    pub style: Option<Box<LayerStyle>>,
    /// Pixel der Rasterebene; bei Text, Form und Smartobjekt das gerenderte Ergebnis.
    #[serde(skip)]
    pub pixels: Arc<PixelBuf>,
}

fn none(v: &u32) -> bool {
    *v == 0
}
fn off(v: &bool) -> bool {
    !*v
}

/// Zeichenfläche: ein Blatt mit eigenem Rand, auf dem nur seine Ebenen erscheinen.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Board {
    pub rect: IRect,
    /// Papierfarbe, ohne Angabe durchsichtig.
    pub color: Option<Rgba>,
}

/// Pixel- und Vektormaske einer Ebene zusammen.
#[derive(Clone, Copy)]
pub struct Veil<'a>(pub Option<&'a LayerMask>, pub Option<&'a LayerMask>);
impl Veil<'_> {
    pub fn is_none(&self) -> bool {
        self.0.is_none() && self.1.is_none()
    }
    /// Sichtbarkeit von 0 bis 1.
    #[inline]
    pub fn at(&self, x: i32, y: i32) -> f32 {
        let a = self.0.map_or(255, |m| m.at(x, y)) as f32;
        let b = self.1.map_or(255, |m| m.at(x, y)) as f32;
        a * b / 65025.0
    }
}

impl Layer {
    pub fn veil(&self) -> Veil<'_> {
        Veil(self.mask.as_ref().filter(|m| m.enabled), self.vector.as_ref().filter(|v| v.enabled).and_then(|v| v.cover.as_ref()))
    }
    pub fn new(name: impl Into<String>, kind: LayerKind) -> Self {
        let blend = if matches!(kind, LayerKind::Group { .. }) { BlendMode::PassThrough } else { BlendMode::Normal };
        Self {
            id: new_id(),
            name: name.into(),
            visible: true,
            opacity: 1.0,
            fill: 1.0,
            blend,
            clip: false,
            lock_alpha: false,
            lock_pixels: false,
            lock_position: false,
            label: 0,
            x: 0,
            y: 0,
            kind,
            mask: None,
            vector: None,
            link: 0,
            board: None,
            table: None,
            frame: false,
            style: None,
            pixels: Arc::default(),
        }
    }
    pub fn raster(name: impl Into<String>, pixels: PixelBuf, x: i32, y: i32) -> Self {
        let mut l = Self::new(name, LayerKind::Raster);
        l.pixels = Arc::new(pixels);
        l.x = x;
        l.y = y;
        l
    }
    pub fn group(name: impl Into<String>, children: Vec<Layer>) -> Self {
        Self::new(name, LayerKind::Group { open: true, children })
    }
    pub fn text(name: impl Into<String>, spec: TextSpec) -> Self {
        let mut l = Self::new(name, LayerKind::Text(spec));
        l.rerender();
        l
    }
    pub fn shape(name: impl Into<String>, spec: ShapeSpec) -> Self {
        let mut l = Self::new(name, LayerKind::Shape(spec));
        l.rerender();
        l
    }

    /// Rendert Text, Formen und Smartobjekte neu. Muss nach jeder Änderung der Beschreibung laufen.
    pub fn rerender(&mut self) {
        let (buf, x, y) = match &self.kind {
            LayerKind::Text(t) => crate::text::render(t),
            LayerKind::Shape(s) => crate::shape::render(s),
            LayerKind::Smart(s) if s.clip.as_ref().is_some_and(|c| c.off) => crate::motion::nothing(),
            LayerKind::Smart(s) => crate::transform::render_smart(s),
            _ => return,
        };
        self.pixels = Arc::new(buf);
        self.x = x;
        self.y = y;
    }

    /// Übersetzt alle Farben, die nicht in den Pixeln, sondern in Beschreibungen stecken.
    fn map_colors(&mut self, f: &dyn Fn(Rgba) -> Rgba) {
        if let Some(s) = &mut self.style {
            s.map_colors(f);
        }
        match &mut self.kind {
            LayerKind::Adjustment(a) => a.map_colors(f),
            LayerKind::Fill(s) => s.map_colors(f),
            LayerKind::Text(t) => t.map_colors(f),
            LayerKind::Shape(s) => {
                if let Some(c) = &mut s.fill {
                    c.map_colors(f);
                }
                if let Some(c) = &mut s.stroke {
                    *c = f(*c);
                }
            }
            LayerKind::Smart(s) => s.filters.iter_mut().for_each(|s| (s.fg, s.bg) = (f(s.fg), f(s.bg))),
            LayerKind::Raster | LayerKind::Group { .. } => {}
        }
    }

    pub fn is_group(&self) -> bool {
        matches!(self.kind, LayerKind::Group { .. })
    }
    pub fn is_raster(&self) -> bool {
        matches!(self.kind, LayerKind::Raster)
    }
    /// Ebenen mit eigenen Pixeln, auch wenn diese aus einer Beschreibung entstehen.
    pub fn has_pixels(&self) -> bool {
        matches!(self.kind, LayerKind::Raster | LayerKind::Text(_) | LayerKind::Shape(_) | LayerKind::Smart(_))
    }
    pub fn children(&self) -> Option<&Vec<Layer>> {
        if let LayerKind::Group { children, .. } = &self.kind { Some(children) } else { None }
    }
    pub fn children_mut(&mut self) -> Option<&mut Vec<Layer>> {
        if let LayerKind::Group { children, .. } = &mut self.kind { Some(children) } else { None }
    }
    pub fn rect(&self) -> IRect {
        IRect::from_size(self.x, self.y, self.pixels.w, self.pixels.h)
    }
    /// Sichtbare Pixel in Dokumentkoordinaten, bei Gruppen über alle Kinder.
    pub fn content_bounds(&self) -> IRect {
        if let Some(b) = &self.board {
            return b.rect;
        }
        if let (true, Some(c)) = (self.frame, self.vector.as_ref().and_then(|v| v.cover.as_ref())) {
            return c.data.bounds().translate(c.x, c.y);
        }
        match &self.kind {
            LayerKind::Group { children, .. } => children.iter().fold(IRect::EMPTY, |r, c| r.union(&c.content_bounds())),
            _ if self.has_pixels() => {
                let b = self.pixels.content_bounds();
                if b.is_empty() { b } else { b.translate(self.x, self.y) }
            }
            _ => IRect::EMPTY,
        }
    }
    pub fn style_mut(&mut self) -> &mut LayerStyle {
        self.style.get_or_insert_with(Default::default)
    }

    pub fn translate(&mut self, dx: i32, dy: i32) {
        let (fx, fy) = (dx as f32, dy as f32);
        self.x += dx;
        self.y += dy;
        if let Some(m) = &mut self.mask {
            if m.linked {
                m.x += dx;
                m.y += dy;
            }
        }
        if let Some(v) = self.vector.as_mut().filter(|v| v.linked) {
            v.shift(dx, dy);
        }
        if let Some(b) = &mut self.board {
            b.rect = b.rect.translate(dx, dy);
        }
        match &mut self.kind {
            LayerKind::Text(t) => {
                t.matrix[4] += fx;
                t.matrix[5] += fy;
            }
            LayerKind::Shape(s) => {
                s.matrix[4] += fx;
                s.matrix[5] += fy;
            }
            LayerKind::Smart(s) => s.quad.iter_mut().for_each(|p| {
                p[0] += fx;
                p[1] += fy;
            }),
            LayerKind::Group { children, .. } => children.iter_mut().for_each(|c| c.translate(dx, dy)),
            _ => {}
        }
    }
    /// Vergrößert den Puffer so, dass er das Rechteck (Dokumentkoordinaten) abdeckt.
    pub fn ensure_covers(&mut self, r: IRect) {
        let cur = self.rect();
        let u = if self.pixels.w == 0 { r } else { cur.union(&r) };
        if u == cur || r.is_empty() {
            return;
        }
        let mut n = self.pixels.like(u.w() as u32, u.h() as u32);
        n.blit(&self.pixels, self.x - u.x0, self.y - u.y0);
        self.pixels = Arc::new(n);
        self.x = u.x0;
        self.y = u.y0;
    }
    /// Entfernt transparente Ränder.
    pub fn trim(&mut self) {
        if !self.is_raster() {
            return;
        }
        let b = self.pixels.content_bounds();
        if b != self.pixels.rect() {
            self.pixels = Arc::new(self.pixels.crop(b));
            self.x += b.x0;
            self.y += b.y0;
        }
    }
    pub fn rasterize(&mut self) {
        if self.has_pixels() {
            self.kind = LayerKind::Raster;
        }
    }
    /// Kopie mit neuen Kennungen, auch für alle Kinder.
    pub fn duplicate(&self) -> Layer {
        let mut l = self.clone();
        l.renumber();
        l
    }
    /// Ist das die gesuchte Ebene oder enthält sie sie?
    pub fn find(&self, id: LayerId) -> bool {
        self.id == id || self.children().is_some_and(|c| c.iter().any(|l| l.find(id)))
    }
    pub fn renumber(&mut self) {
        self.id = new_id();
        if let Some(c) = self.children_mut() {
            c.iter_mut().for_each(Layer::renumber);
        }
    }
    pub fn walk<'a>(&'a self, f: &mut dyn FnMut(&'a Layer)) {
        f(self);
        if let Some(c) = self.children() {
            c.iter().for_each(|l| l.walk(f));
        }
    }
    pub fn walk_mut(&mut self, f: &mut dyn FnMut(&mut Layer)) {
        f(self);
        if let Some(c) = self.children_mut() {
            c.iter_mut().for_each(|l| l.walk_mut(f));
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Channel {
    pub name: String,
    /// Volltonfarbe: `data` nennt dann die Farbmenge statt einer Auswahl.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spot: Option<Spot>,
    #[serde(skip)]
    pub data: Arc<Mask>,
}

/// Druckfarbe, die zusätzlich zum Bild gedruckt wird.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Spot {
    pub color: [u8; 3],
    /// 0 = lasierend, 1 = deckt alles darunter ab.
    pub solidity: f32,
}

/// Notiz am Bildrand oder im Bild.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Remark {
    pub at: [f32; 2],
    pub text: String,
    pub color: [u8; 3],
}
/// Eine Reihe gezählter Stellen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tally {
    pub name: String,
    pub color: [u8; 3],
    pub points: Vec<[f32; 2]>,
}
/// Maßstab: So viele Pixel entsprechen `length` Einheiten.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Scale {
    pub px: f32,
    pub length: f32,
    pub unit: String,
}
impl Scale {
    /// Einheiten je Pixel
    pub fn per_px(&self) -> f32 {
        if self.px > 0.0 { self.length / self.px } else { 1.0 }
    }
}
/// Zeile im Messprotokoll, Längen in der Einheit des Maßstabs zum Zeitpunkt der Messung.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Measured {
    pub name: String,
    pub count: u32,
    pub length: Option<f32>,
    pub angle: Option<f32>,
    pub area: Option<f32>,
    pub perimeter: Option<f32>,
    pub w: f32,
    pub h: f32,
    /// Grauwerte: kleinster, mittlerer, größter.
    pub gray: Option<[f32; 3]>,
    pub unit: String,
}
/// Bereich, der einzeln exportiert wird.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Slice {
    pub name: String,
    pub rect: IRect,
}
/// Gespeicherter Pfad.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedPath {
    pub name: String,
    pub subs: Vec<SubPath>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Document {
    pub width: u32,
    pub height: u32,
    pub dpi: f32,
    /// Unterste Ebene zuerst.
    pub layers: Vec<Layer>,
    pub active: LayerId,
    /// Weitere markierte Ebenen, `active` gehört immer dazu.
    pub selected: Vec<LayerId>,
    #[serde(skip)]
    pub selection: Option<Arc<Mask>>,
    /// Gespeicherte Auswahlen (Alphakanäle).
    pub channels: Vec<Channel>,
    pub guides_h: Vec<f32>,
    pub guides_v: Vec<f32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<Remark>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tallies: Vec<Tally>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slices: Vec<Slice>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<SavedPath>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub comps: Vec<crate::tidy::LayerComp>,
    /// Zeichen- und Absatzformate.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub text_styles: Vec<crate::text::TextStyle>,
    /// Farbaufnehmer: Stellen, deren Farbe das Info-Paneel ständig zeigt.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub samplers: Vec<[f32; 2]>,
    /// Maßstab für Messungen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<Scale>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub measured: Vec<Measured>,
    #[serde(default, skip_serializing_if = "crate::meta::FileInfo::is_empty")]
    pub info: crate::meta::FileInfo,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeline: Option<crate::anim::Timeline>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion: Option<crate::motion::Motion>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub book: Option<crate::pages::Book>,
    #[serde(default, skip_serializing_if = "crate::dataset::Variables::is_empty")]
    pub variables: crate::dataset::Variables,
    pub name_seq: u32,
    /// Farbmodell, Profil und eigene Druckfarben.
    #[serde(default)]
    pub color: ColorSetup,
    /// Bit je Kanal: 8, 16 oder 32.
    #[serde(default = "eight")]
    pub depth: u8,
}
fn eight() -> u8 {
    8
}

pub fn clean_depth(d: u8) -> u8 {
    if matches!(d, 16 | 32) { d } else { 8 }
}

/// Wie Werte über Weiß beim Verlassen von 32 Bit behandelt werden.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Tonemap {
    /// Belichtung in Blendenstufen und Gamma; der Rest wird abgeschnitten.
    Exposure { stops: f32, gamma: f32 },
    /// Presst die Lichter weich zusammen, Tiefen bleiben fast gleich.
    Compress { stops: f32 },
}
impl Tonemap {
    pub fn apply(self, p: &mut PixelBuf, peak: f32) {
        let (stops, gamma) = match self {
            Tonemap::Exposure { stops, gamma } => (stops, gamma.clamp(0.1, 10.0)),
            Tonemap::Compress { stops } => (stops, 1.0),
        };
        let k = 2f32.powf(stops);
        let white = (color::decode_srgb(peak) * k).max(1.0);
        p.rows(|_, r| {
            for x in 0..r.len() {
                let c = r.px(x);
                let mut l = [c[0], c[1], c[2]].map(|v| color::decode_srgb(v / 255.0) * k);
                match self {
                    Tonemap::Exposure { .. } => l = l.map(|v| v.powf(1.0 / gamma)),
                    // Der hellste Wert des Bildes landet genau auf Weiß.
                    Tonemap::Compress { .. } if white > 1.0 => l = l.map(|v| v * (1.0 + v / (white * white)) / (1.0 + v)),
                    Tonemap::Compress { .. } => {}
                }
                let o = l.map(|v| color::encode_srgb(v) * 255.0);
                r.put(x, [o[0].min(255.0), o[1].min(255.0), o[2].min(255.0), c[3]]);
            }
        });
    }
}

/// Größte erlaubte Kantenlänge; schützt vor Speicherüberlauf bei beschädigten Dateien.
pub const MAX_SIDE: u32 = 100_000;
pub const MAX_PIXELS: u64 = 1_000_000_000;

pub fn size_ok(w: u32, h: u32) -> bool {
    w > 0 && h > 0 && w <= MAX_SIDE && h <= MAX_SIDE && w as u64 * h as u64 <= MAX_PIXELS
}

impl Document {
    pub fn new(width: u32, height: u32, dpi: f32, background: Option<Rgba>, name: &str) -> Self {
        let px = match background {
            Some(c) => PixelBuf::filled(width, height, c),
            None => PixelBuf::new(width, height),
        };
        Self::from_layers(width, height, dpi, vec![Layer::raster(name, px, 0, 0)])
    }
    pub fn from_layers(width: u32, height: u32, dpi: f32, layers: Vec<Layer>) -> Self {
        let active = layers.last().map_or(0, |l| l.id);
        Self {
            width,
            height,
            dpi,
            layers,
            active,
            selected: vec![active],
            selection: None,
            channels: vec![],
            guides_h: vec![],
            guides_v: vec![],
            notes: vec![],
            tallies: vec![],
            slices: vec![],
            paths: vec![],
            comps: vec![],
            text_styles: vec![],
            samplers: vec![],
            scale: None,
            measured: vec![],
            info: Default::default(),
            timeline: None,
            motion: None,
            book: None,
            variables: Default::default(),
            name_seq: 0,
            color: ColorSetup::default(),
            depth: 8,
        }
    }
    pub fn rect(&self) -> IRect {
        IRect::from_size(0, 0, self.width, self.height)
    }
    pub fn deep(&self) -> bool {
        self.depth > 8
    }
    /// Leeres Bild mit Farbtiefe und Kanälen dieses Dokuments.
    pub fn blank(&self, w: u32, h: u32) -> PixelBuf {
        let mut p = PixelBuf::new(w, h);
        p.set_depth(self.depth);
        p.lab = self.color.is_lab();
        if self.color.is_cmyk() {
            p.k = Some(Box::new(p.clone()));
        }
        p
    }
    /// Bringt Pixel beliebiger Herkunft auf Farbmodell und Farbtiefe dieses Dokuments.
    pub fn adopt(&self, p: &mut Arc<PixelBuf>) {
        let c = &self.color;
        if p.w == 0 || p.h == 0 {
            if p.depth() != self.depth || p.k.is_some() != c.is_cmyk() || p.lab != c.is_lab() {
                *p = Arc::new(self.blank(p.w, p.h));
            }
            return;
        }
        if c.is_cmyk() != p.k.is_some() || c.is_lab() != p.lab || c.is_gray() && !p.is_grey() {
            // Woher die Pixel kommen, zeigen sie selbst: Schwarzkanal, Lab oder sonst sRGB.
            let from = if p.k.is_some() {
                Some(Mode::Cmyk)
            } else if p.lab {
                Some(Mode::Lab)
            } else {
                None
            };
            *p = Arc::new(match from {
                Some(m) => color::convert(&color::default_for(m), &c.profile(), Intent::Perceptual).buf(p),
                None => c.import(p),
            });
        }
        if p.depth() != self.depth {
            Arc::make_mut(p).set_depth(self.depth);
        }
    }
    /// Rechnet ein fremdes Bild samt seinem Profil in die Farben dieses Dokuments um.
    pub fn take(&self, p: &PixelBuf, from: &Profile) -> PixelBuf {
        if from.is_srgb() {
            // Hier bleiben reines Schwarz und gewählte Druckfarben erhalten.
            if self.color.translates() {
                return self.color.import(p);
            }
        }
        color::convert(from, &self.color.profile(), Intent::Perceptual).buf(p)
    }
    /// Nach jedem Schritt: Rasterebenen passen danach zu Farbmodell und Farbtiefe.
    pub fn settle(&mut self) {
        if self.color.table.is_some() {
            self.depth = 8;
        }
        self.color.hdr = self.depth == 32;
        let shell = Document { layers: vec![], selection: None, channels: vec![], ..self.clone() };
        for l in &mut self.layers {
            l.walk_mut(&mut |l| {
                if l.is_raster() {
                    shell.adopt(&mut l.pixels);
                    if let Some(t) = shell.color.table.as_ref().filter(|t| !t.fits(&l.pixels)) {
                        t.snap(Arc::make_mut(&mut l.pixels));
                    }
                }
            });
        }
    }
    pub fn set_depth(&mut self, depth: u8) {
        self.depth = clean_depth(depth);
        if self.depth > 8 {
            self.color.table = None;
        }
        self.settle();
    }
    /// Von 32 Bit auf 8 oder 16: `f` bringt helle Stellen vorher in den darstellbaren Bereich.
    pub fn tone_down(&mut self, depth: u8, how: Tonemap) {
        let peak = self.all_layers().iter().filter(|l| l.is_raster()).map(|l| l.pixels.peak()).fold(255.0, f32::max) / 255.0;
        for l in &mut self.layers {
            l.walk_mut(&mut |l| {
                if l.is_raster() && l.pixels.w > 0 && l.pixels.fl.is_some() {
                    how.apply(Arc::make_mut(&mut l.pixels), peak);
                }
            });
        }
        self.set_depth(depth);
    }
    /// Zerlegt das Bild in einzelne Druckfarben. Ebenen gibt es danach nicht mehr.
    pub fn to_multichannel(&mut self, comp: &crate::compose::Compositor, names: [&str; 5]) {
        if self.color.mode == Mode::Multichannel {
            return;
        }
        let p = comp.flatten(self);
        let (w, h) = (self.width, self.height);
        let grey = self.color.is_gray();
        let ink = |ch: usize| -> Arc<Mask> {
            let v = |i: usize| {
                let q = p.at(i * 4);
                let c = if ch == 3 && !grey { p.k.as_ref().map_or(255.0, |k| k.at(i * 4)[0]) } else { q[ch.min(2)] };
                ((255.0 - c.min(255.0)) * q[3] / 255.0 + 0.5) as u8
            };
            Arc::new(Mask { w, h, data: (0..w as usize * h as usize).map(v).collect() })
        };
        let plates: Vec<(usize, &str, [f32; 4])> = if grey {
            vec![(3, names[3], [0.0, 0.0, 0.0, 100.0])]
        } else {
            let mut v = vec![(0, names[0], [100.0, 0.0, 0.0, 0.0]), (1, names[1], [0.0, 100.0, 0.0, 0.0]), (2, names[2], [0.0, 0.0, 100.0, 0.0])];
            if p.k.is_some() {
                v.push((3, names[3], [0.0, 0.0, 0.0, 100.0]));
            }
            v
        };
        let show = ColorSetup { mode: Mode::Cmyk, ..Default::default() };
        let mut new: Vec<Channel> = plates.into_iter().map(|(i, n, c)| Channel { name: n.into(), spot: Some(Spot { color: show.rgb_of(c), solidity: 0.0 }), data: ink(i) }).collect();
        new.append(&mut self.channels);
        self.channels = new;
        self.color = ColorSetup { mode: Mode::Multichannel, ..Default::default() };
        self.layers = vec![Layer::raster(names[4], PixelBuf::filled(w, h, [255; 4]), 0, 0)];
        self.select_layer(self.layers[0].id);
        self.settle();
    }
    /// Fügt aus Mehrkanal wieder ein gewöhnliches Bild zusammen. Die Volltonfarben gehen darin auf.
    pub fn from_multichannel(&mut self, comp: &crate::compose::Compositor, to: Arc<Profile>, name: &str) {
        let (mut p, _) = comp.output(self);
        p.set_depth(self.depth);
        self.channels.retain(|c| c.spot.is_none());
        self.color = ColorSetup { mode: Mode::Rgb, ..Default::default() };
        self.layers = vec![Layer::raster(name, p, 0, 0)];
        self.select_layer(self.layers[0].id);
        self.convert_profile(to, Intent::Perceptual);
    }
    /// Wechselt in das Farbmodell von `to`, egal aus welchem. `name` heißt die Ebene, falls dabei alles zusammengefasst wird.
    pub fn change_mode(&mut self, to: Arc<Profile>, intent: Intent, comp: &crate::compose::Compositor, name: &str) {
        match (self.color.mode, to.mode) {
            (Mode::Multichannel, _) => self.from_multichannel(comp, to, name),
            // Die Tonwerte sind dieselben, es entfallen nur die Druckfarben.
            (Mode::Duotone, Mode::Gray) => {
                self.color.mode = Mode::Gray;
                self.color.duo.clear();
            }
            _ => self.convert_profile(to, intent),
        }
    }
    /// Schaltet auf Duplex um oder ändert dessen Druckfarben.
    pub fn set_duotone(&mut self, inks: Vec<color::DuoInk>) {
        if !self.color.is_gray() {
            self.convert_profile(color::default_for(Mode::Gray), Intent::Perceptual);
        }
        self.color.mode = Mode::Duotone;
        self.color.duo = inks;
    }
    /// Deutet die vorhandenen Zahlen nach einem anderen Profil. Das Bild sieht danach anders aus.
    pub fn assign_profile(&mut self, p: Arc<Profile>) -> bool {
        let ok = p.mode == self.color.mode && matches!(p.mode, Mode::Rgb | Mode::Cmyk);
        if ok {
            self.color.profile = Some(p);
        }
        ok
    }
    /// Rechnet alles in ein anderes Profil um, auch über Farbmodelle hinweg. Das Aussehen bleibt möglichst gleich.
    pub fn convert_profile(&mut self, to: Arc<Profile>, intent: Intent) {
        let from = self.color.profile();
        let c = color::convert(&from, &to, intent);
        let srgb = color::srgb();
        // Farben in Beschreibungen gelten bei RGB im Dokumentprofil, sonst in sRGB.
        let space = |p: &Arc<Profile>| if p.mode != Mode::Rgb { srgb.clone() } else { p.clone() };
        let colors = color::convert(&space(&from), &space(&to), Intent::Relative);
        let map = |v: Rgba| {
            let n = colors.one(v.into()).px;
            [(n[0] + 0.5) as u8, (n[1] + 0.5) as u8, (n[2] + 0.5) as u8, v[3]]
        };
        let old = self.color.clone();
        self.color.mode = to.mode;
        self.color.duo.clear();
        self.color.table = None;
        // Lab und Graustufen kennen nur ihr eingebautes Profil.
        self.color.profile = matches!(to.mode, Mode::Rgb | Mode::Cmyk).then(|| to.clone());
        if !self.color.is_cmyk() {
            self.color.inks.clear();
        }
        let color = &self.color;
        for l in &mut self.layers {
            l.walk_mut(&mut |l| {
                l.map_colors(&map);
                let conv = |p: &PixelBuf| {
                    let native = !old.translates() || old.is_gray() || old.is_cmyk() && p.k.is_some() || old.is_lab() && p.lab;
                    if !native {
                        // Eingebettete RGB-Bilder in anderen Farbmodellen sind in sRGB.
                        if color.translates() { p.clone() } else { color::convert(&srgb, &color.profile(), intent).buf(p) }
                    } else if old.mode == Mode::Duotone {
                        old.out(p, &to, intent)
                    } else {
                        c.buf(p)
                    }
                };
                match &mut l.kind {
                    LayerKind::Raster => l.pixels = Arc::new(conv(&l.pixels)),
                    LayerKind::Smart(s) => s.source = Arc::new(conv(&s.source)),
                    _ => {}
                }
                l.rerender();
            });
        }
        self.settle();
    }

    /// Weg durch den Baum: Index je Ebene der Verschachtelung.
    pub fn path_of(&self, id: LayerId) -> Option<Vec<usize>> {
        fn go(ls: &[Layer], id: LayerId, p: &mut Vec<usize>) -> bool {
            for (i, l) in ls.iter().enumerate() {
                p.push(i);
                if l.id == id || l.children().is_some_and(|c| go(c, id, p)) {
                    return true;
                }
                p.pop();
            }
            false
        }
        let mut p = vec![];
        go(&self.layers, id, &mut p).then_some(p)
    }
    pub fn layer(&self, id: LayerId) -> Option<&Layer> {
        fn go(ls: &[Layer], id: LayerId) -> Option<&Layer> {
            ls.iter().find_map(|l| if l.id == id { Some(l) } else { l.children().and_then(|c| go(c, id)) })
        }
        go(&self.layers, id)
    }
    pub fn layer_mut(&mut self, id: LayerId) -> Option<&mut Layer> {
        let p = self.path_of(id)?;
        let (last, parents) = p.split_last()?;
        self.siblings_mut(parents)?.get_mut(*last)
    }
    /// Kinderliste am Ende des Weges; leerer Weg = oberste Liste.
    pub fn siblings_mut(&mut self, parents: &[usize]) -> Option<&mut Vec<Layer>> {
        let mut v = &mut self.layers;
        for i in parents {
            v = v.get_mut(*i)?.children_mut()?;
        }
        Some(v)
    }
    pub fn active_layer(&self) -> Option<&Layer> {
        self.layer(self.active)
    }
    pub fn active_mut(&mut self) -> Option<&mut Layer> {
        self.layer_mut(self.active)
    }
    pub fn select_layer(&mut self, id: LayerId) {
        self.active = id;
        self.selected = vec![id];
    }
    /// Markierte Ebenen von unten nach oben, ohne Kinder markierter Gruppen.
    pub fn selected_roots(&self) -> Vec<LayerId> {
        fn go(ls: &[Layer], sel: &[LayerId], out: &mut Vec<LayerId>) {
            for l in ls {
                if sel.contains(&l.id) {
                    out.push(l.id);
                } else if let Some(c) = l.children() {
                    go(c, sel, out);
                }
            }
        }
        let mut o = vec![];
        go(&self.layers, &self.selected, &mut o);
        o
    }
    pub fn all_layers(&self) -> Vec<&Layer> {
        let mut v = vec![];
        for l in &self.layers {
            l.walk(&mut |l| v.push(l));
        }
        v
    }
    pub fn next_name(&mut self, base: &str) -> String {
        self.name_seq += 1;
        format!("{base} {}", self.name_seq)
    }

    /// Fügt direkt über der aktiven Ebene ein und wählt die neue Ebene aus.
    pub fn insert_above_active(&mut self, l: Layer) -> LayerId {
        let id = l.id;
        // Eine aktive Zeichenfläche nimmt neue Ebenen in sich auf.
        let onto = l.board.is_none() && self.active_layer().is_some_and(|a| a.board.is_some());
        if let (true, Some(c)) = (onto, self.active_mut().and_then(Layer::children_mut)) {
            c.push(l);
            self.select_layer(id);
            return id;
        }
        match self.path_of(self.active) {
            Some(p) => {
                let (last, parents) = p.split_last().expect("Weg ist nie leer");
                let (last, parents) = (*last, parents.to_vec());
                if let Some(s) = self.siblings_mut(&parents) {
                    s.insert(last + 1, l);
                }
            }
            None => self.layers.push(l),
        }
        self.select_layer(id);
        id
    }
    pub fn remove_layer(&mut self, id: LayerId) -> Option<Layer> {
        let p = self.path_of(id)?;
        let (last, parents) = p.split_last()?;
        let s = self.siblings_mut(parents)?;
        let l = s.remove(*last);
        let near = s.get(last.saturating_sub(1)).map(|l| l.id);
        self.selected.retain(|s| *s != id);
        if self.layer(self.active).is_none() {
            let n = near
                .or_else(|| parents.split_last().and_then(|_| self.layer_at(parents).map(|l| l.id)))
                .or_else(|| self.layers.last().map(|l| l.id))
                .unwrap_or(0);
            self.select_layer(n);
        }
        Some(l)
    }
    fn layer_at(&self, path: &[usize]) -> Option<&Layer> {
        let (first, rest) = path.split_first()?;
        let mut l = self.layers.get(*first)?;
        for i in rest {
            l = l.children()?.get(*i)?;
        }
        Some(l)
    }
    /// Verschiebt eine Ebene in der Reihenfolge; an Gruppengrenzen verlässt oder betritt sie Gruppen nicht.
    pub fn reorder(&mut self, id: LayerId, up: bool) -> bool {
        let Some(p) = self.path_of(id) else { return false };
        let Some((i, parents)) = p.split_last() else { return false };
        let i = *i;
        let Some(s) = self.siblings_mut(parents) else { return false };
        if up && i + 1 < s.len() {
            s.swap(i, i + 1);
            true
        } else if !up && i > 0 {
            s.swap(i, i - 1);
            true
        } else {
            false
        }
    }
    /// Legt `id` neben `target` ab (`above`) oder als oberstes Kind in eine Gruppe (`into`).
    pub fn move_layer_to(&mut self, id: LayerId, target: LayerId, above: bool, into: bool) -> bool {
        if id == target {
            return false;
        }
        let inside = self.layer(id).is_some_and(|l| {
            let mut f = false;
            l.walk(&mut |c| f |= c.id == target);
            f
        });
        if inside || self.layer(target).is_none() {
            return false;
        }
        let (active, selected) = (self.active, self.selected.clone());
        let Some(l) = self.remove_layer(id) else { return false };
        if into {
            if let Some(c) = self.layer_mut(target).and_then(Layer::children_mut) {
                c.push(l);
            }
        } else if let Some(p) = self.path_of(target) {
            let (i, parents) = p.split_last().expect("Weg ist nie leer");
            let at = if above { i + 1 } else { *i };
            if let Some(s) = self.siblings_mut(parents) {
                s.insert(at, l);
            }
        }
        self.active = active;
        self.selected = selected;
        true
    }
    /// Fasst die markierten Ebenen in einer Gruppe zusammen.
    pub fn group_selected(&mut self, name: &str) -> Option<LayerId> {
        let ids = self.selected_roots();
        let top = *ids.last()?;
        let mut g = Layer::group(name, vec![]);
        let gid = g.id;
        let p = self.path_of(top)?;
        let (i, parents) = p.split_last()?;
        self.siblings_mut(parents)?.insert(i + 1, std::mem::replace(&mut g, Layer::group("", vec![])));
        let mut kids = vec![];
        for id in ids {
            kids.extend(self.remove_layer(id));
        }
        *self.layer_mut(gid)?.children_mut()? = kids;
        self.select_layer(gid);
        Some(gid)
    }
    pub fn ungroup(&mut self, id: LayerId) -> bool {
        let Some(p) = self.path_of(id) else { return false };
        let Some((i, parents)) = p.split_last() else { return false };
        let Some(s) = self.siblings_mut(parents) else { return false };
        if !s[*i].is_group() {
            return false;
        }
        let mut g = s.remove(*i);
        let kids = g.children_mut().map(std::mem::take).unwrap_or_default();
        let ids: Vec<_> = kids.iter().map(|l| l.id).collect();
        s.splice(*i..*i, kids);
        if let Some(a) = ids.last() {
            self.active = *a;
            self.selected = ids;
        } else if let Some(l) = self.layers.last().map(|l| l.id) {
            self.select_layer(l);
        }
        true
    }
    pub fn selection_bounds(&self) -> IRect {
        self.selection.as_ref().map_or(self.rect(), |s| s.bounds())
    }
}
