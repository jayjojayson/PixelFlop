//! Dokument und Ebenenbaum.

use crate::adjust::{Adjustment, GradientStop};
use crate::blend::BlendMode;
use crate::buffer::{IRect, Mask, PixelBuf, Rgba};
use crate::shape::ShapeSpec;
use crate::text::TextSpec;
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
    pub filters: Vec<SmartFilter>,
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
    pub style: Option<Box<LayerStyle>>,
    /// Pixel der Rasterebene; bei Text, Form und Smartobjekt das gerenderte Ergebnis.
    #[serde(skip)]
    pub pixels: Arc<PixelBuf>,
}

impl Layer {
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
            LayerKind::Smart(s) => crate::transform::render_smart(s),
            _ => return,
        };
        self.pixels = Arc::new(buf);
        self.x = x;
        self.y = y;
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
        let mut n = PixelBuf::new(u.w() as u32, u.h() as u32);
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
    #[serde(skip)]
    pub data: Arc<Mask>,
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
    pub name_seq: u32,
}

/// Größte erlaubte Kantenlänge; schützt vor Speicherüberlauf bei beschädigten Dateien.
pub const MAX_SIDE: u32 = 30_000;
pub const MAX_PIXELS: u64 = 400_000_000;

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
            name_seq: 0,
        }
    }
    pub fn rect(&self) -> IRect {
        IRect::from_size(0, 0, self.width, self.height)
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
