//! Das eigene Format `.pixelflop`.
//!
//! Aufbau: `PIXELFLOP` | Version (1 Byte) | Länge des Kopfes (4 Byte, little endian) | Kopf als JSON | Datenblöcke.
//! Version 1 stammt aus dem HTML-Entwurf und enthält je Ebene ein PNG. Version 2 legt Pixel und Masken als
//! komprimierte Blöcke in der Reihenfolge ab, in der `visit` den Ebenenbaum durchläuft.

use super::{Error, Result};
use crate::blend::BlendMode;
use crate::buffer::{Mask, PixelBuf};
use crate::document::*;
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::sync::Arc;

pub const MAGIC: &[u8] = b"PIXELFLOP";
pub const VERSION: u8 = 2;

#[derive(Serialize, Deserialize, Clone, Copy)]
struct Block {
    w: u32,
    h: u32,
    /// Bytes je Pixel: 4 für Farbe, 1 für Masken.
    ch: u32,
    len: u64,
}
#[derive(Serialize, Deserialize)]
struct Header {
    app: String,
    doc: Document,
    has_selection: bool,
    blocks: Vec<Block>,
}

enum Slot<'a> {
    Pixels(&'a mut Arc<PixelBuf>),
    Mask(&'a mut Arc<Mask>),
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
        LayerKind::Smart(s) => f(Slot::Pixels(&mut s.source))?,
        LayerKind::Group { children, .. } => {
            for c in children {
                visit(c, f)?;
            }
        }
        _ => {}
    }
    Ok(())
}
fn visit_doc(d: &mut Document, sel: bool, f: &mut dyn FnMut(Slot) -> Result<()>) -> Result<()> {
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
}

pub fn encode(doc: &Document) -> Result<Vec<u8>> {
    let mut d = doc.clone();
    let mut raws = vec![];
    let sel = d.selection.is_some();
    visit_doc(&mut d, sel, &mut |s| {
        raws.push(match s {
            Slot::Pixels(p) => Raw::P(p.clone()),
            Slot::Mask(m) => Raw::M(m.clone()),
        });
        Ok(())
    })?;
    let packed: Vec<(Block, Vec<u8>)> = raws
        .par_iter()
        .map(|r| {
            let (w, h, ch, data): (u32, u32, u32, &[u8]) = match r {
                Raw::P(p) => (p.w, p.h, 4, &p.data),
                Raw::M(m) => (m.w, m.h, 1, &m.data),
            };
            let mut e = ZlibEncoder::new(Vec::new(), Compression::fast());
            e.write_all(&filter(data, w as usize * ch as usize, ch as usize))?;
            let v = e.finish()?;
            Ok((Block { w, h, ch, len: v.len() as u64 }, v))
        })
        .collect::<std::io::Result<_>>()?;
    let header = Header { app: env!("CARGO_PKG_VERSION").into(), doc: d, has_selection: sel, blocks: packed.iter().map(|b| b.0).collect() };
    let json = serde_json::to_vec(&header).map_err(|_| Error::Damaged("JSON"))?;
    let mut out = Vec::with_capacity(json.len() + 32 + packed.iter().map(|b| b.1.len()).sum::<usize>());
    out.extend_from_slice(MAGIC);
    out.push(VERSION);
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(&json);
    packed.iter().for_each(|b| out.extend_from_slice(&b.1));
    Ok(out)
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
    if version == 1 { decode_v1(json, rest) } else { decode_v2(json, rest) }
}

fn decode_v2(json: &[u8], rest: &[u8]) -> Result<Document> {
    let Header { mut doc, has_selection, blocks, .. } = serde_json::from_slice(json).map_err(|_| Error::Damaged("JSON"))?;
    if !size_ok(doc.width, doc.height) {
        return Err(Error::TooLarge);
    }
    let mut parts = vec![];
    let mut pos = 0usize;
    for b in &blocks {
        let end = pos.checked_add(b.len as usize).filter(|e| *e <= rest.len()).ok_or(Error::Damaged("Daten"))?;
        if !(b.w == 0 || b.h == 0 || size_ok(b.w, b.h)) || !(b.ch == 1 || b.ch == 4) {
            return Err(Error::TooLarge);
        }
        parts.push((*b, &rest[pos..end]));
        pos = end;
    }
    let bufs: Vec<(Block, Vec<u8>)> = parts
        .par_iter()
        .map(|(b, d)| {
            let want = b.w as usize * b.h as usize * b.ch as usize;
            let mut v = Vec::with_capacity(want);
            ZlibDecoder::new(*d).take(want as u64 + 1).read_to_end(&mut v).map_err(|_| Error::Damaged("Daten"))?;
            if v.len() != want {
                return Err(Error::Damaged("Daten"));
            }
            unfilter(&mut v, b.w as usize * b.ch as usize, b.ch as usize);
            Ok((*b, v))
        })
        .collect::<Result<_>>()?;
    let mut it = bufs.into_iter();
    visit_doc(&mut doc, has_selection, &mut |s| {
        let (b, data) = it.next().ok_or(Error::Damaged("Daten"))?;
        match s {
            Slot::Pixels(p) if b.ch == 4 => *p = Arc::new(PixelBuf { w: b.w, h: b.h, data }),
            Slot::Mask(m) if b.ch == 1 => *m = Arc::new(Mask { w: b.w, h: b.h, data }),
            _ => return Err(Error::Damaged("Daten")),
        }
        Ok(())
    })?;
    let full = |m: &Mask| m.w == doc.width && m.h == doc.height;
    if doc.selection.as_ref().is_some_and(|s| !full(s)) || doc.channels.iter().any(|c| !full(&c.data)) {
        return Err(Error::Damaged("Auswahl"));
    }
    // Kennungen neu vergeben, damit sie in dieser Sitzung eindeutig sind.
    let path = doc.path_of(doc.active);
    doc.layers.iter_mut().for_each(Layer::renumber);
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
        let p = super::flat::decode_pixels(&rest[pos..end], "png")?.0;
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
