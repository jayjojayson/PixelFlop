//! Inhalt von Smartobjekten, Berechnungen über viele Ebenen und Rahmen für Bilder.

use crate::buffer::{IRect, PixelBuf, Row};
use crate::compose::Compositor;
use crate::document::{Document, Layer, LayerId, LayerKind, SmartObject};
use crate::shape::{Anchor, SubPath, VectorMask};
use crate::transform::{affine, map, rect_quad, rect_to_quad, transform_layer};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::sync::Arc;

/// Datei, der ein Smartobjekt folgt, mit dem Stand, der zuletzt gelesen wurde.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileLink {
    /// Vollständiger Pfad oder, nach dem Sichern als Paket, relativ zum Ordner des Dokuments.
    pub path: String,
    pub time: u64,
    pub len: u64,
}

/// Rechnet die Ebenen eines Smartobjekts zu einem Bild zusammen, statt sie übereinanderzulegen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StackMode {
    Mean,
    Median,
    Minimum,
    Maximum,
    Sum,
    Range,
    Deviation,
    Variance,
    Skewness,
    Kurtosis,
    Entropy,
}
impl StackMode {
    pub const ALL: [StackMode; 11] = [
        StackMode::Mean,
        StackMode::Median,
        StackMode::Minimum,
        StackMode::Maximum,
        StackMode::Sum,
        StackMode::Range,
        StackMode::Deviation,
        StackMode::Variance,
        StackMode::Skewness,
        StackMode::Kurtosis,
        StackMode::Entropy,
    ];
    pub fn name(self, de: bool) -> &'static str {
        let (d, e) = match self {
            StackMode::Mean => ("Mittelwert", "Mean"),
            StackMode::Median => ("Median", "Median"),
            StackMode::Minimum => ("Minimum", "Minimum"),
            StackMode::Maximum => ("Maximum", "Maximum"),
            StackMode::Sum => ("Summe", "Sum"),
            StackMode::Range => ("Spannweite", "Range"),
            StackMode::Deviation => ("Standardabweichung", "Standard Deviation"),
            StackMode::Variance => ("Varianz", "Variance"),
            StackMode::Skewness => ("Schiefe", "Skewness"),
            StackMode::Kurtosis => ("Wölbung", "Kurtosis"),
            StackMode::Entropy => ("Entropie", "Entropy"),
        };
        if de { d } else { e }
    }
    /// Verrechnet die Werte einer Stelle, 0 bis 255. Die Liste ist nie leer.
    fn of(self, v: &mut [f32]) -> f32 {
        let n = v.len() as f32;
        let mean = v.iter().sum::<f32>() / n;
        let moment = |p: i32| v.iter().map(|x| (x - mean).powi(p)).sum::<f32>() / n;
        let (lo, hi) = v.iter().fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(*x), b.max(*x)));
        match self {
            StackMode::Mean => mean,
            StackMode::Median => {
                let m = v.len() / 2;
                let odd = v.len() % 2 == 1;
                let (below, mid, _) = v.select_nth_unstable_by(m, f32::total_cmp);
                let mid = *mid;
                if odd { mid } else { (mid + below.iter().copied().fold(f32::MIN, f32::max)) / 2.0 }
            }
            StackMode::Minimum => lo,
            StackMode::Maximum => hi,
            StackMode::Sum => mean * n,
            StackMode::Range => hi - lo,
            StackMode::Deviation => moment(2).sqrt(),
            // Die größtmögliche Streuung ergibt Weiß.
            StackMode::Variance => moment(2) / 63.75,
            // Schiefe 0 ist mittleres Grau, die Wölbung einer Glockenkurve ebenso.
            StackMode::Skewness => {
                let s = moment(2).sqrt();
                if s < 1e-3 { 127.5 } else { 127.5 + moment(3) / s.powi(3) * 42.5 }
            }
            StackMode::Kurtosis => {
                let s = moment(2);
                if s < 1e-3 { 0.0 } else { moment(4) / (s * s) * 42.5 }
            }
            StackMode::Entropy => {
                v.sort_unstable_by(f32::total_cmp);
                let e: f32 = v.chunk_by(|a, b| (a - b).abs() < 0.5).map(|c| c.len() as f32 / n).map(|p| -p * p.log2()).sum();
                e * 255.0 / 8.0
            }
        }
    }
}

/// Verrechnet gleich große Bilder. Durchsichtige Stellen zählen nicht mit.
pub fn combine(bufs: &[PixelBuf], mode: StackMode) -> Option<PixelBuf> {
    let first = bufs.first()?;
    if bufs.iter().any(|b| (b.w, b.h) != (first.w, first.h)) {
        return None;
    }
    let mut out = first.like(first.w, first.h);
    out.set_depth(bufs.iter().map(PixelBuf::depth).max().unwrap_or(8));
    let plane = |list: Vec<&PixelBuf>, y: usize, r: &mut Row| {
        let mut v = Vec::with_capacity(list.len());
        for x in 0..r.len() {
            let px: Vec<[f32; 4]> = list.iter().map(|b| b.px(x as i32, y as i32)).filter(|p| p[3] > 0.0).collect();
            if px.is_empty() {
                continue;
            }
            let mut o = [0.0; 4];
            for (c, o) in o.iter_mut().enumerate().take(3) {
                v.clear();
                v.extend(px.iter().map(|p| p[c]));
                *o = mode.of(&mut v).max(0.0);
            }
            o[3] = px.iter().map(|p| p[3]).fold(0.0, f32::max);
            if r.fl.is_none() {
                o = o.map(|v| v.min(255.0));
            }
            r.put(x, o);
        }
    };
    let mut k = out.k.take();
    out.rows(|y, r| plane(bufs.iter().collect(), y, r));
    if let Some(k) = &mut k {
        k.rows(|y, r| plane(bufs.iter().filter_map(|b| b.k.as_deref()).collect(), y, r));
    }
    out.k = k;
    Some(out)
}

/// In der Projektdatei steht vom eingebetteten Dokument nur, dass es da ist; der Inhalt folgt als Datenblock.
pub(crate) mod shell {
    use super::*;
    pub fn serialize<S: Serializer>(v: &Option<Arc<Document>>, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_bool(v.is_some())
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Arc<Document>>, D::Error> {
        Ok(bool::deserialize(d)?.then(|| Arc::new(Document::new(1, 1, 72.0, None, ""))))
    }
}

impl SmartObject {
    pub fn new(source: Arc<PixelBuf>, quad: [[f32; 2]; 4]) -> Self {
        Self { source, quad, warp: None, filters: vec![], inner: None, link: None, stack: None, clip: None }
    }
    /// Tauscht das Bild aus. Mit `fit` passt es sich in den bisherigen Umriss ein, sonst behält es den Maßstab.
    /// Die Mitte, Drehung und Verzerrung bleiben.
    pub fn set_source(&mut self, p: Arc<PixelBuf>, fit: bool) {
        let (ow, oh) = (self.source.w as f32, self.source.h as f32);
        let (w, h) = (p.w as f32, p.h as f32);
        if ow > 0.0 && oh > 0.0 && w > 0.0 && h > 0.0 && (ow, oh) != (w, h) {
            let k = if fit { (ow / w).min(oh / h) } else { 1.0 };
            let (cx, cy, hw, hh) = (ow / 2.0, oh / 2.0, w * k / 2.0, h * k / 2.0);
            let m = rect_to_quad(ow, oh, &self.quad);
            self.quad = [[cx - hw, cy - hh], [cx + hw, cy - hh], [cx + hw, cy + hh], [cx - hw, cy + hh]].map(|p| map(&m, p));
        }
        self.source = p;
    }
}

/// Ein Dokument mit nur einem Bild.
pub fn single(like: &Document, name: &str, p: Arc<PixelBuf>) -> Document {
    let mut l = Layer::new(name, LayerKind::Raster);
    let (w, h) = (p.w, p.h);
    l.pixels = p;
    let mut d = Document::from_layers(w, h, like.dpi, vec![l]);
    d.color = like.color.clone();
    d.depth = like.depth;
    d.settle();
    d
}

/// Berechnet das Bild, das ein Smartobjekt aus seinem Inhalt zeigt, in den Farben des äußeren Dokuments.
fn picture(outer: &Document, inner: &Document, stack: Option<StackMode>, c: &Compositor) -> Option<PixelBuf> {
    let Some(m) = stack else {
        let (p, setup) = c.output(inner);
        return Some(outer.take(&p, &setup.profile()));
    };
    let mut bufs = vec![];
    let mut i = 0;
    while i < inner.layers.len() {
        // Schnittmasken gehören zu ihrer Grundebene.
        let n = 1 + inner.layers[i + 1..].iter().take_while(|l| l.clip).count();
        if inner.layers[i].visible {
            bufs.push(c.render_layers(inner, &inner.layers[i..i + n], inner.rect()));
        }
        i += n;
    }
    Some(outer.take(&combine(&bufs, m)?, &inner.color.profile()))
}

impl Document {
    /// Inhalt eines Smartobjekts als eigenes Dokument.
    pub fn smart_content(&self, id: LayerId) -> Option<Document> {
        let l = self.layer(id)?;
        let LayerKind::Smart(s) = &l.kind else { return None };
        match &s.inner {
            Some(d) => Some((**d).clone()),
            None if s.source.w > 0 && s.source.h > 0 => Some(single(self, &l.name, s.source.clone())),
            None => None,
        }
    }
    /// Setzt den Inhalt eines Smartobjekts. Eine einzelne schlichte Rasterebene wird nicht doppelt gespeichert.
    pub fn set_smart_content(&mut self, id: LayerId, inner: Document, c: &Compositor, fit: bool) -> bool {
        let stack = match self.layer(id).map(|l| &l.kind) {
            Some(LayerKind::Smart(s)) => s.stack,
            _ => return false,
        };
        let Some(p) = picture(self, &inner, stack, c).filter(|p| p.w > 0 && p.h > 0) else { return false };
        let self_depth = self.depth;
        let Some(l) = self.layer_mut(id) else { return false };
        let LayerKind::Smart(s) = &mut l.kind else { return false };
        s.set_source(Arc::new(p), fit);
        s.inner = keep(inner, stack, self_depth);
        l.rerender();
        true
    }
    /// Neue Ebene in der Bildmitte, die ein ganzes Dokument als Smartobjekt enthält.
    pub fn smart_layer(&self, name: &str, inner: Document, c: &Compositor) -> Option<Layer> {
        let p = picture(self, &inner, None, c).filter(|p| p.w > 0 && p.h > 0)?;
        let (x, y) = ((self.width as i32 - p.w as i32) / 2, (self.height as i32 - p.h as i32) / 2);
        let mut s = SmartObject::new(Arc::new(p), [[0.0; 2]; 4]);
        s.quad = rect_quad(IRect::from_size(x, y, s.source.w, s.source.h));
        s.inner = keep(inner, None, self.depth);
        let mut l = Layer::new(name, LayerKind::Smart(s));
        l.rerender();
        Some(l)
    }
    /// Stellt um, wie die Ebenen im Smartobjekt verrechnet werden; `None` legt sie wieder übereinander.
    pub fn set_stack(&mut self, id: LayerId, mode: Option<StackMode>, c: &Compositor) -> bool {
        let Some(LayerKind::Smart(s)) = self.layer(id).map(|l| &l.kind) else { return false };
        if s.stack == mode {
            return false;
        }
        let Some(inner) = s.inner.clone() else { return false };
        let Some(p) = picture(self, &inner, mode, c) else { return false };
        let Some(l) = self.layer_mut(id) else { return false };
        if let LayerKind::Smart(s) = &mut l.kind {
            s.stack = mode;
            s.set_source(Arc::new(p), false);
        }
        l.rerender();
        true
    }

    // ---- Rahmen ----

    /// Leerer Rahmen, der später ein Bild aufnimmt.
    pub fn add_frame(&mut self, name: &str, path: Vec<SubPath>) -> Option<LayerId> {
        let f = frame(name, path)?;
        Some(self.insert_above_active(f))
    }
    /// Macht die aktive Ebene zum Rahmen: Text und Formen geben ihren Umriss, Bilder kommen in einen passenden Rahmen.
    pub fn frame_from_active(&mut self) -> bool {
        let Some(l) = self.active_layer().cloned() else { return false };
        let path = match &l.kind {
            LayerKind::Shape(s) if !s.is_line() => s.doc_subs(),
            LayerKind::Text(t) => crate::tidy::text_paths(t).into_iter().flat_map(|p| p.1).collect(),
            LayerKind::Raster | LayerKind::Smart(_) => {
                let b = l.content_bounds();
                if b.is_empty() {
                    return false;
                }
                vec![SubPath::rect(b)]
            }
            _ => return false,
        };
        let Some(mut f) = frame(&l.name, path) else { return false };
        (f.id, f.link, f.label, f.opacity, f.clip, f.visible) = (l.id, l.link, l.label, l.opacity, l.clip, l.visible);
        f.blend = l.blend;
        f.style = l.style.clone();
        let Some(slot) = self.layer_mut(l.id) else { return false };
        if matches!(l.kind, LayerKind::Raster | LayerKind::Smart(_)) {
            let mut inner = l.duplicate();
            (inner.opacity, inner.clip, inner.visible, inner.link, inner.style) = (1.0, false, true, 0, None);
            inner.blend = crate::blend::BlendMode::Normal;
            if let Some(c) = f.children_mut() {
                c.push(inner);
            }
        }
        *slot = f;
        true
    }
    /// Der Rahmen, zu dem eine Ebene gehört oder der sie selbst ist.
    pub fn frame_of(&self, id: LayerId) -> Option<LayerId> {
        let p = self.path_of(id)?;
        let mut v = &self.layers;
        let mut found = None;
        for i in p {
            let l = v.get(i)?;
            if l.frame {
                found = Some(l.id);
            }
            let Some(c) = l.children() else { break };
            v = c;
        }
        found
    }
    /// Setzt ein Bild in den Rahmen; es füllt ihn ganz aus und ersetzt den bisherigen Inhalt.
    pub fn fill_frame(&mut self, frame: LayerId, mut l: Layer) -> bool {
        let Some(f) = self.layer(frame).filter(|l| l.frame) else { return false };
        let (r, b) = (f.content_bounds(), l.content_bounds());
        if r.is_empty() || b.is_empty() {
            return false;
        }
        let k = (r.w() as f32 / b.w() as f32).max(r.h() as f32 / b.h() as f32);
        let mid = |r: IRect| [(r.x0 + r.x1) as f32 / 2.0, (r.y0 + r.y1) as f32 / 2.0];
        let (a, c) = (mid(b), mid(r));
        transform_layer(&mut l, &affine([k, 0.0, 0.0, k, c[0] - a[0] * k, c[1] - a[1] * k]));
        let id = l.id;
        let Some(v) = self.layer_mut(frame).and_then(Layer::children_mut) else { return false };
        *v = vec![l];
        self.select_layer(id);
        true
    }
    /// Passt den Inhalt des Rahmens neu ein: `cover` füllt ihn aus, sonst ist das Bild ganz zu sehen.
    pub fn fit_frame(&mut self, frame: LayerId, cover: bool) -> bool {
        let Some(f) = self.layer(frame).filter(|l| l.frame) else { return false };
        let r = f.content_bounds();
        let b = f.children().map_or(IRect::EMPTY, |v| v.iter().fold(IRect::EMPTY, |r, l| r.union(&l.content_bounds())));
        if r.is_empty() || b.is_empty() {
            return false;
        }
        let (kx, ky) = (r.w() as f32 / b.w() as f32, r.h() as f32 / b.h() as f32);
        let k = if cover { kx.max(ky) } else { kx.min(ky) };
        let (dx, dy) = ((r.x0 + r.x1) as f32 / 2.0 - (b.x0 + b.x1) as f32 / 2.0 * k, (r.y0 + r.y1) as f32 / 2.0 - (b.y0 + b.y1) as f32 / 2.0 * k);
        let Some(v) = self.layer_mut(frame).and_then(Layer::children_mut) else { return false };
        v.iter_mut().for_each(|l| transform_layer(l, &affine([k, 0.0, 0.0, k, dx, dy])));
        true
    }
}

/// Was vom Inhalt mitgespeichert wird: bei einem einzelnen schlichten Bild nichts, das steckt schon in `source`.
fn keep(mut d: Document, stack: Option<StackMode>, depth: u8) -> Option<Arc<Document>> {
    let r = d.rect();
    let flat = matches!(&d.layers[..], [l] if l.is_raster() && l.visible && l.opacity >= 1.0 && l.fill >= 1.0 && l.mask.is_none() && l.vector.is_none() && l.style.is_none() && l.rect() == r);
    d.selection = None;
    (!flat || stack.is_some() || d.depth > depth).then(|| Arc::new(d))
}

fn frame(name: &str, path: Vec<SubPath>) -> Option<Layer> {
    let v = VectorMask::new(path);
    v.cover.as_ref().filter(|c| !c.data.is_blank())?;
    let mut l = Layer::group(name, vec![]);
    l.blend = crate::blend::BlendMode::Normal;
    l.vector = Some(v);
    l.frame = true;
    Some(l)
}

impl SubPath {
    pub fn rect(r: IRect) -> SubPath {
        SubPath { anchors: rect_quad(r).map(Anchor::corner).to_vec(), closed: true, op: None }
    }
}
