//! OpenEXR mit mehreren Teilen oder mehreren Kanalgruppen: Jede wird eine Ebene.

use super::{Error, Note, Opened, Result};
use crate::blend::BlendMode;
use crate::buffer::PixelBuf;
use crate::color::{decode_srgb, encode_srgb};
use crate::document::{Document, Layer, size_ok};
use exr::prelude::{AnyChannel, AnyChannels, Encoding, FlatSamples, Image, ImageAttributes, IntegerBounds, LayerAttributes, Text, Vec2, read};
use exr::prelude::{Layer as Part, ReadChannels as _, ReadLayers as _, WritableImage as _};
use rayon::prelude::*;
use std::collections::BTreeMap;
use std::io::Cursor;

pub const MAGIC: &[u8] = &[0x76, 0x2f, 0x31, 0x01];

/// Liest alle Ebenen. `None`, wenn die Datei nur ein gewöhnliches Bild enthält.
pub fn decode(data: &[u8]) -> Option<Result<Opened>> {
    // Erst der Kopf: Fehlangaben zur Größe sollen keinen Speicher belegen.
    let meta = exr::meta::MetaData::read_from_buffered(Cursor::new(data), false).ok()?;
    let group = |n: &str| n.rfind('.').map_or("", |i| &n[..i]).to_string();
    let groups = |c: &exr::meta::attribute::ChannelList| {
        let mut v: Vec<String> = c.list.iter().map(|c| group(&c.name.to_string())).collect();
        v.dedup();
        v.len()
    };
    if meta.headers.iter().map(|h| groups(&h.channels)).sum::<usize>() < 2 {
        return None;
    }
    let screen = meta.headers.first()?.shared_attributes.display_window;
    let (w, h) = (screen.size.0, screen.size.1);
    let area: usize = meta.headers.iter().map(|h| h.layer_size.area() * h.channels.list.len()).sum();
    if !size_ok(w as u32, h as u32) || meta.headers.iter().any(|h| !size_ok(h.layer_size.0 as u32, h.layer_size.1 as u32)) || area > 1 << 30 {
        return Some(Err(Error::TooLarge));
    }
    let img = read().no_deep_data().largest_resolution_level().all_channels().all_layers().all_attributes().from_buffered(Cursor::new(data));
    let Ok(img) = img else { return Some(Err(Error::Damaged("OpenEXR"))) };
    let mut layers = vec![];
    for l in &img.layer_data {
        let (lw, lh) = (l.size.0, l.size.1);
        let at = l.attributes.layer_position - screen.position;
        let title = l.attributes.layer_name.as_ref().map(|n| n.to_string()).unwrap_or_default();
        let mut sets: BTreeMap<String, Vec<(String, &FlatSamples)>> = BTreeMap::new();
        for c in &l.channel_data.list {
            // Unterabgetastete Kanäle (Farbdifferenzen) lassen sich nicht einzeln zeigen.
            if c.sampling != Vec2(1, 1) || c.sample_data.len() != lw * lh {
                continue;
            }
            let n = c.name.to_string();
            let g = group(&n);
            sets.entry(g.clone()).or_default().push((n[if g.is_empty() { 0 } else { g.len() + 1 }..].to_uppercase(), &c.sample_data));
        }
        for (g, list) in sets {
            let get = |names: &[&str]| names.iter().find_map(|n| list.iter().find(|c| c.0 == *n)).map(|c| c.1);
            let rgb = [get(&["R", "RED", "X"]), get(&["G", "GREEN", "Y"]), get(&["B", "BLUE", "Z"])];
            // Ohne Rot, Grün und Blau zeigt die Ebene ihren ersten Kanal als Grau.
            let c = match rgb {
                [Some(r), Some(g), Some(b)] => [r, g, b],
                _ => {
                    let one = get(&["Y", "L"]).or(list.iter().find(|c| !matches!(c.0.as_str(), "A" | "ALPHA")).map(|c| c.1));
                    let Some(one) = one.or(list.first().map(|c| c.1)) else { continue };
                    [one; 3]
                }
            };
            let alpha = get(&["A", "ALPHA"]);
            let mut v = vec![0f32; lw * lh * 4];
            v.par_chunks_mut(4).enumerate().for_each(|(i, o)| {
                let f = |s: &FlatSamples| s.value_by_flat_index(i).to_f32();
                let a = alpha.map_or(1.0, f);
                let a = if a.is_finite() { a.clamp(0.0, 1.0) } else { 1.0 };
                let k = if a > 0.0 { 1.0 / a } else { 1.0 };
                for (o, c) in o.iter_mut().zip(c) {
                    let v = f(c) * k;
                    *o = encode_srgb(if v.is_finite() { v.max(0.0) } else { 0.0 }) * 255.0;
                }
                o[3] = a * 255.0;
            });
            let Some(p) = PixelBuf::from_f32(lw as u32, lh as u32, &v) else { continue };
            let name = match (title.is_empty(), g.is_empty()) {
                (false, false) => format!("{title} {g}"),
                (false, true) => title.clone(),
                (true, false) => g,
                _ => format!("Ebene {}", layers.len() + 1),
            };
            layers.push(Layer::raster(name, p, at.0, at.1));
        }
    }
    if layers.is_empty() {
        return Some(Err(Error::Damaged("OpenEXR")));
    }
    let mut doc = Document::from_layers(w as u32, h as u32, 72.0, layers);
    doc.depth = 32;
    doc.settle();
    Some(Ok(Opened { doc, notes: vec![] }))
}

/// Schreibt jede Ebene als eigenen Teil, lineare Werte in 32 Bit.
pub fn encode(doc: &Document) -> Result<(Vec<u8>, Vec<Note>)> {
    let mut notes = vec![];
    let float = doc.depth == 32;
    let (d, _, layers) = if float { floats(doc, &mut notes) } else { super::pdn::unfold(doc, &mut notes)? };
    if layers.iter().any(|l| l.blend != BlendMode::Normal) {
        notes.push(Note::BlendChanged);
    }
    let mut used: Vec<String> = vec![];
    let list: Vec<Part<AnyChannels<FlatSamples>>> = layers
        .iter()
        .filter(|l| l.pixels.w > 0)
        .map(|l| {
            let p = &l.pixels;
            // Namen müssen eindeutig sein und dürfen nicht leer bleiben.
            let base = if l.name.trim().is_empty() { "Layer" } else { l.name.trim() };
            let name = std::iter::once(base.to_string()).chain((2..).map(|i| format!("{base} {i}"))).find(|n| !used.contains(n)).unwrap_or_default();
            used.push(name.clone());
            let o = l.opacity * l.fill;
            let ch = |k: usize| -> FlatSamples {
                FlatSamples::F32((0..p.w as usize * p.h as usize).into_par_iter().map(|i| {
                    let c = p.at(i * 4);
                    let a = c[3] / 255.0 * o;
                    if k == 3 { a } else { decode_srgb(c[k] / 255.0) * a }
                }).collect())
            };
            let c = [("A", 3), ("B", 2), ("G", 1), ("R", 0)].into_iter().map(|(n, k)| AnyChannel::new(n, ch(k))).collect();
            let mut at = LayerAttributes::named(Text::new_or_none(&name).unwrap_or_else(|| Text::from("Layer")));
            at.layer_position = Vec2(l.x, l.y);
            Part::new((p.w as usize, p.h as usize), at, Encoding::SMALL_LOSSLESS, AnyChannels::sort(c))
        })
        .collect();
    if list.is_empty() {
        return Err(Error::Damaged("Bilddaten"));
    }
    let img = Image::from_layers(ImageAttributes::new(IntegerBounds::from_dimensions((d.width as usize, d.height as usize))), list);
    let mut out = vec![];
    img.write().to_buffered(Cursor::new(&mut out)).map_err(|_| Error::Damaged("OpenEXR"))?;
    Ok((out, notes))
}
/// Bei 32 Bit bleiben Werte über Weiß erhalten: Jede Ebene wird für sich gerechnet statt über den Umweg mit 16 Bit.
fn floats(doc: &Document, notes: &mut Vec<Note>) -> (Document, PixelBuf, Vec<Layer>) {
    let comp = crate::compose::Compositor::default();
    let mut out = vec![];
    for l in &doc.layers {
        if matches!(l.kind, crate::document::LayerKind::Adjustment(_)) {
            if !notes.contains(&Note::AdjustmentsNotSaved) {
                notes.push(Note::AdjustmentsNotSaved);
            }
            continue;
        }
        if l.is_group() && !notes.contains(&Note::Merged) {
            notes.push(Note::Merged);
        }
        let mut c = l.clone();
        (c.visible, c.opacity, c.clip, c.blend) = (true, 1.0, false, BlendMode::Normal);
        let p = comp.render_layers(doc, &[c], doc.rect());
        let b = p.content_bounds();
        if b.is_empty() {
            continue;
        }
        let mut o = Layer::raster(l.name.clone(), p.crop(b), b.x0, b.y0);
        (o.visible, o.opacity) = (l.visible, l.opacity);
        o.blend = if l.blend == BlendMode::PassThrough { BlendMode::Normal } else { l.blend };
        out.push(o);
    }
    (doc.clone(), PixelBuf::new(0, 0), out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parts_become_layers_and_back() {
        let bright = PixelBuf::from_f32(4, 3, &[600.0, 100.0, 50.0, 255.0].repeat(12)).unwrap();
        let mut top = Layer::raster("Licht", PixelBuf::from_f32(2, 2, &[20.0, 30.0, 40.0, 127.5].repeat(4)).unwrap(), 6, 5);
        top.opacity = 0.5;
        let mut d = Document::from_layers(10, 8, 72.0, vec![Layer::raster("Grund", bright, 1, 2), top]);
        d.depth = 32;
        d.settle();
        let (f, _) = encode(&d).unwrap();
        assert!(f.starts_with(MAGIC));
        let o = crate::io::open_bytes(&f, "exr", "x").unwrap().doc;
        assert_eq!((o.width, o.height, o.depth, o.layers.len()), (10, 8, 32, 2));
        assert_eq!((o.layers[0].name.as_str(), o.layers[0].x, o.layers[1].x, o.layers[1].y), ("Grund", 1, 6, 5));
        assert!((o.layers[0].pixels.px(0, 0)[0] - 600.0).abs() < 0.5);
        let q = o.layers[1].pixels.px(1, 1);
        assert!((q[1] - 30.0).abs() < 0.5 && (q[3] - 63.75).abs() < 0.5, "{q:?}");
        // Ein einzelnes Bild geht den gewohnten Weg.
        d.layers.pop();
        assert!(decode(&encode(&d).unwrap().0).is_none());
        for n in (0..f.len()).step_by(5) {
            let _ = decode(&f[..n]);
            let mut g = f.clone();
            g[n] ^= 0x55;
            let _ = decode(&g);
        }
    }
}
