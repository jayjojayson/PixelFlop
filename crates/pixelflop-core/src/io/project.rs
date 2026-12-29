//! Das eigene Format `.pfp`, bis 0.3.4 `.pixelflop`.
//!
//! Aufbau: `PIXELFLOP` | Version (1 Byte) | Länge des Kopfes (4 Byte, little endian) | Kopf als JSON | Datenblöcke.
//! Version 1 stammt aus dem HTML-Entwurf und enthält je Ebene ein PNG. Version 2 legt Pixel und Masken als
//! komprimierte Blöcke in der Reihenfolge ab, in der `visit` den Ebenenbaum durchläuft. Version 3 ergänzt 16 Bit,
//! CMYK und Farbprofile, Version 4 weitere Farbmodi, 32 Bit und neue Ebeneninhalte, Version 5 Smartobjekte mit
//! eigenen Ebenen (als vollständige Projektdatei im Datenblock) und Bildmuster. PixelFlop schreibt immer die
//! niedrigste Version, die reicht, damit ältere Fassungen mitlesen.

use super::{Error, Result};
use crate::blend::BlendMode;
use crate::buffer::{Mask, PixelBuf};
use crate::color::{Mode, Profile};
use crate::document::*;
use crate::shape::ShapeKind;
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::sync::Arc;

pub const MAGIC: &[u8] = b"PIXELFLOP";
pub const VERSION: u8 = 6;
/// So tief dürfen Smartobjekte ineinander stecken.
const NESTED: u32 = 24;

#[derive(Serialize, Deserialize, Clone, Copy)]
struct Block {
    w: u32,
    h: u32,
    /// Werte je Pixel: 4 für Farbe, 1 für Masken, 0 für das Farbprofil, 2 für eine
    /// eingebettete Projektdatei (`w` ist dann jeweils die Länge).
    ch: u32,
    /// Auf die oberen Bytes folgt eine zweite Fläche mit den unteren.
    #[serde(default, skip_serializing_if = "is_false")]
    deep: bool,
    /// Danach kommt der Schwarzkanal, ein Wert je Pixel.
    #[serde(default, skip_serializing_if = "is_false")]
    ink: bool,
    /// Nur Gleitkommazahlen: vier Flächen je Byte, die höchstwertigen zuerst.
    #[serde(default, skip_serializing_if = "is_false")]
    float: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    lab: bool,
    len: u64,
}
fn is_false(b: &bool) -> bool {
    !*b
}
#[derive(Serialize, Deserialize)]
struct Header {
    app: String,
    doc: Document,
    has_selection: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    has_profile: bool,
    blocks: Vec<Block>,
}

pub(crate) enum Slot<'a> {
    Pixels(&'a mut Arc<PixelBuf>),
    Mask(&'a mut Arc<Mask>),
    Doc(&'a mut Arc<Document>),
}

/// Einzige Stelle, die die Reihenfolge der Datenblöcke festlegt.
fn visit(l: &mut Layer, f: &mut dyn FnMut(Slot) -> Result<()>) -> Result<()> {
    if l.has_pixels() {
        f(Slot::Pixels(&mut l.pixels))?;
    }
    if let Some(m) = &mut l.mask {
        f(Slot::Mask(&mut m.data))?;
    }
    match &mut l.kind {
        LayerKind::Smart(s) => {
            f(Slot::Pixels(&mut s.source))?;
            if let Some(d) = &mut s.inner {
                f(Slot::Doc(d))?;
            }
        }
        LayerKind::Group { children, .. } => {
            for c in children {
                visit(c, f)?;
            }
        }
        _ => {}
    }
    Ok(())
}
pub(crate) fn visit_doc(d: &mut Document, sel: bool, f: &mut dyn FnMut(Slot) -> Result<()>) -> Result<()> {
    for l in &mut d.layers {
        visit(l, f)?;
    }
    for c in &mut d.channels {
        f(Slot::Mask(&mut c.data))?;
    }
    if sel {
        let mut m = d.selection.take().unwrap_or_default();
        f(Slot::Mask(&mut m))?;
        d.selection = Some(m);
    }
    Ok(())
}

enum Raw {
    P(Arc<PixelBuf>),
    M(Arc<Mask>),
    D(Vec<u8>),
}

pub fn encode(doc: &Document) -> Result<Vec<u8>> {
    let mut d = doc.clone();
    let mut raws = vec![];
    let sel = d.selection.is_some();
    visit_doc(&mut d, sel, &mut |s| {
        raws.push(match s {
            Slot::Pixels(p) => Raw::P(p.clone()),
            Slot::Mask(m) => Raw::M(m.clone()),
            Slot::Doc(d) => Raw::D(encode(d)?),
        });
        Ok(())
    })?;
    let mut packed: Vec<(Block, Vec<u8>)> = raws
        .par_iter()
        .map(|r| {
            // Eingebettete Projektdateien sind schon gepackt.
            let mut e = ZlibEncoder::new(Vec::new(), if matches!(r, Raw::D(_)) { Compression::none() } else { Compression::fast() });
            let mut b = match r {
                Raw::D(d) => {
                    e.write_all(d)?;
                    let w = u32::try_from(d.len()).map_err(std::io::Error::other)?;
                    Block { w, h: 1, ch: 2, deep: false, ink: false, float: false, lab: false, len: 0 }
                }
                Raw::P(p) if p.fl.is_some() => {
                    let f = p.fl.as_deref().unwrap_or_default();
                    for k in 0..4 {
                        let b: Vec<u8> = f.iter().map(|v| v.to_be_bytes()[k]).collect();
                        e.write_all(&filter(&b, p.w as usize * 4, 4))?;
                    }
                    Block { w: p.w, h: p.h, ch: 4, deep: true, ink: false, float: true, lab: false, len: 0 }
                }
                Raw::P(p) => {
                    let row = p.w as usize * 4;
                    e.write_all(&filter(&p.data, row, 4))?;
                    if let Some(l) = &p.lo {
                        e.write_all(l)?;
                    }
                    if let Some(k) = &p.k {
                        let one = |d: &[u8]| -> Vec<u8> { d.iter().step_by(4).copied().collect() };
                        e.write_all(&filter(&one(&k.data), p.w as usize, 1))?;
                        if let Some(l) = &k.lo {
                            e.write_all(&one(l))?;
                        }
                    }
                    Block { w: p.w, h: p.h, ch: 4, deep: p.deep(), ink: p.k.is_some(), float: false, lab: p.lab, len: 0 }
                }
                Raw::M(m) => {
                    e.write_all(&filter(&m.data, m.w as usize, 1))?;
                    Block { w: m.w, h: m.h, ch: 1, deep: false, ink: false, float: false, lab: false, len: 0 }
                }
            };
            let v = e.finish()?;
            b.len = v.len() as u64;
            Ok((b, v))
        })
        .collect::<std::io::Result<_>>()?;
    let profile = d.color.profile.clone();
    if let Some(p) = &profile {
        let mut e = ZlibEncoder::new(Vec::new(), Compression::fast());
        e.write_all(&p.icc)?;
        let v = e.finish()?;
        packed.push((Block { w: p.icc.len() as u32, h: 1, ch: 0, deep: false, ink: false, float: false, lab: false, len: v.len() as u64 }, v));
    }
    let new = profile.is_some() || d.depth != 8 || d.color.is_cmyk() || packed.iter().any(|b| b.0.deep || b.0.ink);
    let newest = needs_v4(&d) || packed.iter().any(|b| b.0.float || b.0.lab);
    let brandnew = needs_v6(&d);
    let latest = d.all_layers().iter().any(|l| needs_v5(l));
    let header = Header {
        app: env!("CARGO_PKG_VERSION").into(),
        doc: d,
        has_selection: sel,
        has_profile: profile.is_some(),
        blocks: packed.iter().map(|b| b.0).collect(),
    };
    let json = serde_json::to_vec(&header).map_err(|_| Error::Damaged("JSON"))?;
    let mut out = Vec::with_capacity(json.len() + 32 + packed.iter().map(|b| b.1.len()).sum::<usize>());
    out.extend_from_slice(MAGIC);
    out.push(if brandnew { 6 } else if latest { 5 } else if newest { 4 } else if new { 3 } else { 2 });
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(&json);
    packed.iter().for_each(|b| out.extend_from_slice(&b.1));
    Ok(out)
}

/// Enthält das Dokument etwas, das Fassungen vor 0.2.7 stillschweigend verlieren würden?
fn needs_v6(d: &Document) -> bool {
    d.color.table.is_some() || d.timeline.is_some() || !d.variables.is_empty() || !d.info.is_empty() || !(d.samplers.is_empty() && d.measured.is_empty() && d.scale.is_none())
}
/// Enthält die Ebene etwas, das Fassungen vor 0.2.5 nicht kennen?
fn needs_v5(l: &Layer) -> bool {
    let tile = |f: &FillSpec| matches!(f, FillSpec::Tile { .. });
    l.style.as_ref().is_some_and(|s| [&s.color, &s.gradient, &s.pattern].iter().any(|o| tile(&o.fill)))
        || match &l.kind {
            LayerKind::Smart(s) => s.inner.is_some(),
            LayerKind::Fill(f) => tile(f),
            LayerKind::Shape(s) => s.fill.as_ref().is_some_and(tile),
            _ => false,
        }
}

/// Enthält das Dokument etwas, das Fassungen vor 0.2.1 nicht kennen?
fn needs_v4(d: &Document) -> bool {
    let layer = |l: &&Layer| {
        l.vector.is_some() || l.link > 0 || l.board.is_some() || match &l.kind {
            LayerKind::Smart(s) => s.warp.is_some(),
            LayerKind::Text(s) => !s.spans.is_empty() || s.dir != crate::text::Dir::Auto || s.flow.is_some() || !s.pars.is_empty(),
            LayerKind::Shape(s) => matches!(&s.kind, ShapeKind::Path(p) if p.iter().any(|s| s.op.is_some())),
            _ => false,
        }
    };
    !matches!(d.color.mode, Mode::Rgb | Mode::Cmyk)
        || d.channels.iter().any(|c| c.spot.is_some())
        || !(d.notes.is_empty() && d.tallies.is_empty() && d.slices.is_empty() && d.paths.is_empty())
        || d.all_layers().iter().any(layer)
}

/// Speichert Unterschiede zum linken Nachbarn; Fotos lassen sich so deutlich besser packen.
fn filter(d: &[u8], stride: usize, ch: usize) -> Vec<u8> {
    let mut o = d.to_vec();
    if stride > 0 {
        o.par_chunks_mut(stride).zip(d.par_chunks(stride)).for_each(|(o, d)| {
            for i in ch..d.len() {
                o[i] = d[i].wrapping_sub(d[i - ch]);
            }
        });
    }
    o
}
fn unfilter(d: &mut [u8], stride: usize, ch: usize) {
    if stride > 0 {
        d.par_chunks_mut(stride).for_each(|r| {
            for i in ch..r.len() {
                r[i] = r[i].wrapping_add(r[i - ch]);
            }
        });
    }
}

pub fn decode(data: &[u8]) -> Result<Document> {
    decode_at(data, 0)
}
fn decode_at(data: &[u8], depth: u32) -> Result<Document> {
    let n = MAGIC.len();
    if data.len() < n + 5 || !data.starts_with(MAGIC) {
        return Err(Error::Damaged("Kopf"));
    }
    let version = data[n];
    if version > VERSION {
        return Err(Error::NewerVersion);
    }
    let len = u32::from_le_bytes([data[n + 1], data[n + 2], data[n + 3], data[n + 4]]) as usize;
    let json = data.get(n + 5..n + 5 + len).ok_or(Error::Damaged("Kopf"))?;
    let rest = &data[n + 5 + len..];
    if version == 1 { decode_v1(json, rest) } else { decode_v2(json, rest, depth) }
}

fn decode_v2(json: &[u8], rest: &[u8], depth: u32) -> Result<Document> {
    let Header { mut doc, has_selection, has_profile, blocks, .. } = serde_json::from_slice(json).map_err(|_| Error::Damaged("JSON"))?;
    if !size_ok(doc.width, doc.height) {
        return Err(Error::TooLarge);
    }
    let mut parts = vec![];
    let mut pos = 0usize;
    for b in &blocks {
        let end = pos.checked_add(b.len as usize).filter(|e| *e <= rest.len()).ok_or(Error::Damaged("Daten"))?;
        let ok = match b.ch {
            0 => b.h == 1 && b.w <= 32 << 20,
            2 => b.h == 1 && b.w as u64 <= b.len && depth < NESTED,
            1 | 4 => b.w == 0 || b.h == 0 || size_ok(b.w, b.h),
            _ => false,
        };
        if !ok {
            return Err(Error::TooLarge);
        }
        parts.push((*b, &rest[pos..end]));
        pos = end;
    }
    let bufs: Vec<(Block, Vec<u8>)> = parts
        .par_iter()
        .map(|(b, d)| {
            let n = b.w as usize * b.h as usize;
            let want = if b.ch == 2 { n } else if b.float { n * 16 } else { n * (b.ch.max(1) as usize + usize::from(b.ink)) * if b.deep { 2 } else { 1 } };
            let mut v = Vec::with_capacity(want);
            ZlibDecoder::new(*d).take(want as u64 + 1).read_to_end(&mut v).map_err(|_| Error::Damaged("Daten"))?;
            if v.len() != want {
                return Err(Error::Damaged("Daten"));
            }
            if b.ch == 2 {
                return Ok((*b, v));
            }
            if b.float {
                v.chunks_mut((n * 4).max(1)).for_each(|p| unfilter(p, b.w as usize * 4, 4));
            } else if b.ch > 0 {
                let c = b.ch as usize;
                unfilter(&mut v[..n * c], b.w as usize * c, c);
                if b.ink {
                    let at = n * 4 * if b.deep { 2 } else { 1 };
                    unfilter(&mut v[at..at + n], b.w as usize, 1);
                }
            }
            Ok((*b, v))
        })
        .collect::<Result<_>>()?;
    let mut it = bufs.into_iter();
    visit_doc(&mut doc, has_selection, &mut |s| {
        let (b, data) = it.next().ok_or(Error::Damaged("Daten"))?;
        match s {
            Slot::Pixels(p) if b.ch == 4 => *p = Arc::new(unpack(&b, data)),
            Slot::Mask(m) if b.ch == 1 => *m = Arc::new(Mask { w: b.w, h: b.h, data: data.into() }),
            Slot::Doc(d) if b.ch == 2 => *d = Arc::new(decode_at(&data, depth + 1)?),
            _ => return Err(Error::Damaged("Daten")),
        }
        Ok(())
    })?;
    if has_profile {
        let (b, data) = it.next().ok_or(Error::Damaged("Farbprofil"))?;
        let p = Profile::parse(&data).filter(|p| b.ch == 0 && p.mode == doc.color.mode);
        doc.color.profile = Some(p.ok_or(Error::Damaged("Farbprofil"))?);
    }
    doc.depth = clean_depth(doc.depth);
    doc.layers.iter_mut().for_each(|l| l.walk_mut(&mut |l| if let Some(v) = &mut l.vector { v.refresh() }));
    let full = |m: &Mask| m.w == doc.width && m.h == doc.height;
    if doc.selection.as_ref().is_some_and(|s| !full(s)) || doc.channels.iter().any(|c| !full(&c.data)) {
        return Err(Error::Damaged("Auswahl"));
    }
    // Kennungen neu vergeben, damit sie in dieser Sitzung eindeutig sind.
    let path = doc.path_of(doc.active);
    let old: Vec<LayerId> = doc.all_layers().iter().map(|l| l.id).collect();
    doc.layers.iter_mut().for_each(Layer::renumber);
    let new: std::collections::HashMap<LayerId, LayerId> = old.into_iter().zip(doc.all_layers().iter().map(|l| l.id)).collect();
    for c in &mut doc.comps {
        c.states.retain_mut(|s| new.get(&s.id).map(|i| s.id = *i).is_some());
    }
    let mut id = doc.layers.last().map_or(0, |l| l.id);
    if let Some(p) = path {
        let mut list = &doc.layers;
        for i in p {
            let l = &list[i];
            id = l.id;
            if let Some(c) = l.children() {
                list = c;
            }
        }
    }
    doc.select_layer(id);
    Ok(doc)
}

fn unpack(b: &Block, mut data: Vec<u8>) -> PixelBuf {
    let n = b.w as usize * b.h as usize;
    if b.float {
        let q = n * 4;
        let f: Vec<f32> = (0..q).map(|i| f32::from_be_bytes([data[i], data[q + i], data[2 * q + i], data[3 * q + i]])).collect();
        return PixelBuf::from_f32(b.w, b.h, &f).unwrap_or_default();
    }
    let mut ink = data.split_off(n * 4 * if b.deep { 2 } else { 1 });
    let lo = b.deep.then(|| data.split_off(n * 4));
    let mut p = PixelBuf::of(b.w, b.h, data);
    p.lo = lo.map(Into::into);
    p.lab = b.lab;
    if b.ink {
        let low = b.deep.then(|| ink.split_off(n));
        // Der Schwarzkanal trägt dieselbe Deckkraft wie die Farben.
        let wide = |v: &[u8], a: &[u8]| -> Vec<u8> { v.iter().zip(a.chunks_exact(4)).flat_map(|(v, a)| [*v, *v, *v, a[3]]).collect() };
        let mut k = PixelBuf::of(b.w, b.h, wide(&ink, &p.data));
        k.lo = low.zip(p.lo.as_ref()).map(|(l, a)| wide(&l, a).into());
        p.k = Some(Box::new(k));
    }
    p
}

#[derive(Deserialize)]
struct V1Header {
    width: u32,
    height: u32,
    #[serde(default)]
    dpi: Option<f32>,
    #[serde(default, rename = "activeIndex")]
    active: Option<f32>,
    #[serde(default, rename = "nameSeq")]
    seq: Option<f32>,
    layers: Vec<V1Layer>,
}
#[derive(Deserialize)]
struct V1Layer {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    visible: Option<bool>,
    #[serde(default)]
    opacity: Option<f32>,
    #[serde(default, rename = "blendMode")]
    blend: Option<String>,
    #[serde(default)]
    tint: Option<String>,
    #[serde(default)]
    x: Option<f32>,
    #[serde(default)]
    y: Option<f32>,
    #[serde(default)]
    locked: Option<bool>,
    bytes: usize,
}

fn decode_v1(json: &[u8], rest: &[u8]) -> Result<Document> {
    let h: V1Header = serde_json::from_slice(json).map_err(|_| Error::Damaged("JSON"))?;
    if !size_ok(h.width, h.height) {
        return Err(Error::TooLarge);
    }
    let mut pos = 0usize;
    let mut layers = vec![];
    for l in h.layers {
        let end = pos.checked_add(l.bytes).filter(|e| *e <= rest.len()).ok_or(Error::Damaged("Daten"))?;
        let p = super::flat::decode_pixels(&rest[pos..end], "png")?.into_profile(&crate::color::srgb());
        pos = end;
        let mut n = Layer::raster(l.name.unwrap_or_else(|| "Ebene".into()), p, l.x.unwrap_or(0.0).round() as i32, l.y.unwrap_or(0.0).round() as i32);
        n.visible = l.visible.unwrap_or(true);
        n.opacity = l.opacity.unwrap_or(1.0).clamp(0.0, 1.0);
        n.blend = l.blend.as_deref().map_or(BlendMode::Normal, BlendMode::from_canvas);
        n.lock_pixels = l.locked.unwrap_or(false);
        n.lock_position = n.lock_pixels;
        // Die Einfärbung des Entwurfs entspricht einer Farbüberlagerung.
        if let Some(c) = l.tint.as_deref().and_then(|t| u32::from_str_radix(t.trim_start_matches('#'), 16).ok()) {
            let s = n.style_mut();
            s.color.on = true;
            s.color.fill = FillSpec::Solid([(c >> 16) as u8, (c >> 8) as u8, c as u8, 255]);
        }
        layers.push(n);
    }
    if layers.is_empty() {
        return Err(Error::Damaged("Ebenen"));
    }
    let a = (h.active.unwrap_or(0.0).max(0.0) as usize).min(layers.len() - 1);
    let id = layers[a].id;
    let mut d = Document::from_layers(h.width, h.height, h.dpi.unwrap_or(72.0).clamp(1.0, 9600.0), layers);
    d.name_seq = h.seq.unwrap_or(0.0).max(0.0) as u32;
    d.select_layer(id);
    Ok(d)
}
