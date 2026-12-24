//! OpenRaster: ein ZIP-Archiv mit `stack.xml` und einem PNG je Ebene.

use super::plain::{Can, plain, thumb};
use super::{Error, Note, Opened, Result, flat, zip};
use crate::blend::BlendMode;
use crate::document::{Document, Layer, LayerKind, size_ok};
use resvg::usvg::roxmltree::{Document as Xml, Node};
use std::fmt::Write;

pub const MIME: &[u8] = b"image/openraster";

const MODES: [(BlendMode, &str); 16] = [
    (BlendMode::Normal, "svg:src-over"),
    (BlendMode::Multiply, "svg:multiply"),
    (BlendMode::Screen, "svg:screen"),
    (BlendMode::Overlay, "svg:overlay"),
    (BlendMode::Darken, "svg:darken"),
    (BlendMode::Lighten, "svg:lighten"),
    (BlendMode::ColorDodge, "svg:color-dodge"),
    (BlendMode::ColorBurn, "svg:color-burn"),
    (BlendMode::HardLight, "svg:hard-light"),
    (BlendMode::SoftLight, "svg:soft-light"),
    (BlendMode::Difference, "svg:difference"),
    (BlendMode::Color, "svg:color"),
    (BlendMode::Luminosity, "svg:luminosity"),
    (BlendMode::Hue, "svg:hue"),
    (BlendMode::Saturation, "svg:saturation"),
    (BlendMode::LinearDodge, "svg:plus"),
];

pub fn encode(doc: &Document) -> Result<(Vec<u8>, Vec<Note>)> {
    let (d, whole, mut notes) = plain(doc, &Can { cmyk: false, masks: false, group_masks: false })?;
    let png = |p: &crate::buffer::PixelBuf| flat::encode(p, &d.color, &flat::ExportOptions { srgb: true, embed: false, depth: 16, dpi: d.dpi, ..Default::default() });
    let mut files = vec![("mimetype".to_string(), MIME.to_vec(), false)];
    let mut xml = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<image version=\"0.0.3\" w=\"{}\" h=\"{}\" xres=\"{}\" yres=\"{}\">\n<stack>\n", d.width, d.height, d.dpi.round(), d.dpi.round());
    type Png<'a> = &'a dyn Fn(&crate::buffer::PixelBuf) -> Result<Vec<u8>>;
    fn list(ls: &[Layer], xml: &mut String, files: &mut Vec<(String, Vec<u8>, bool)>, notes: &mut Vec<Note>, png: Png) -> Result<()> {
        for l in ls.iter().rev() {
            let pass = l.blend == BlendMode::PassThrough;
            let op = MODES.iter().find(|m| m.0 == l.blend).map(|m| m.1.to_string()).unwrap_or_else(|| {
                if pass {
                    return MODES[0].1.into();
                }
                if !notes.contains(&Note::BlendChanged) {
                    notes.push(Note::BlendChanged);
                }
                format!("krita:{}", super::kra::blend_id(l.blend))
            });
            let common = format!(
                "name=\"{}\" opacity=\"{:.4}\" visibility=\"{}\" composite-op=\"{op}\"{}",
                zip::esc(&l.name),
                l.opacity,
                if l.visible { "visible" } else { "hidden" },
                if l.lock_pixels { " edit-locked=\"true\"" } else { "" }
            );
            if let LayerKind::Group { children, .. } = &l.kind {
                _ = writeln!(xml, "<stack {common} isolation=\"{}\">", if pass { "auto" } else { "isolate" });
                list(children, xml, files, notes, png)?;
                xml.push_str("</stack>\n");
                continue;
            }
            // Leere Ebenen bekommen einen durchsichtigen Bildpunkt.
            let blank = crate::buffer::PixelBuf::new(1, 1);
            let src = format!("data/layer{:03}.png", files.len());
            files.push((src.clone(), png(if l.pixels.w > 0 { &l.pixels } else { &blank })?, false));
            _ = writeln!(xml, "<layer {common} x=\"{}\" y=\"{}\" src=\"{src}\"/>", l.x, l.y);
        }
        Ok(())
    }
    list(&d.layers, &mut xml, &mut files, &mut notes, &png)?;
    xml.push_str("</stack>\n</image>\n");
    files.insert(1, ("stack.xml".into(), xml.into_bytes(), true));
    files.push(("mergedimage.png".into(), png(&whole)?, false));
    let mut small = thumb(&whole, 256);
    small.set_depth(8);
    files.push(("Thumbnails/thumbnail.png".into(), png(&small)?, false));
    Ok((zip::write(&files)?, notes))
}

pub fn decode(z: &zip::Archive, name: &str) -> Result<Opened> {
    let raw = z.need("stack.xml")?;
    let text = String::from_utf8_lossy(&raw);
    let xml = Xml::parse(text.trim_start_matches('\u{feff}')).map_err(|_| Error::Damaged("stack.xml"))?;
    let root = xml.root_element();
    let num = |n: &Node, k: &str| n.attribute(k).and_then(|v| v.trim().parse::<f32>().ok());
    let (w, h) = (num(&root, "w").unwrap_or(0.0) as u32, num(&root, "h").unwrap_or(0.0) as u32);
    if !size_ok(w, h) {
        return Err(Error::TooLarge);
    }
    let mut depth = 8;
    fn list(n: Node, z: &zip::Archive, at: (i32, i32), depth: &mut u8, deep: usize) -> Result<Vec<Layer>> {
        let mut out = vec![];
        if deep > 64 {
            return Err(Error::Damaged("stack.xml"));
        }
        for c in n.children().filter(Node::is_element) {
            let int = |k: &str| c.attribute(k).and_then(|v| v.trim().parse::<f32>().ok()).unwrap_or(0.0) as i32;
            let (x, y) = (at.0 + int("x"), at.1 + int("y"));
            let name = c.attribute("name").unwrap_or("Ebene");
            let mut l = match c.tag_name().name() {
                "stack" => Layer::group(name, list(c, z, (x, y), depth, deep + 1)?),
                "layer" => {
                    let p = flat::decode_pixels(&z.need(c.attribute("src").unwrap_or_default())?, "png")?.pixels;
                    *depth = p.depth().max(*depth);
                    Layer::raster(name, p, x, y)
                }
                _ => continue,
            };
            l.opacity = c.attribute("opacity").and_then(|v| v.trim().parse::<f32>().ok()).unwrap_or(1.0).clamp(0.0, 1.0);
            l.visible = c.attribute("visibility") != Some("hidden");
            l.lock_pixels = c.attribute("edit-locked") == Some("true");
            let op = c.attribute("composite-op").unwrap_or_default();
            l.blend = match op.strip_prefix("krita:") {
                Some(k) => super::kra::blend_from(k),
                None => MODES.iter().find(|m| m.1 == op).map(|m| m.0).unwrap_or_default(),
            };
            if l.is_group() && l.blend == BlendMode::Normal && c.attribute("isolation") == Some("auto") {
                l.blend = BlendMode::PassThrough;
            }
            out.push(l);
        }
        out.reverse();
        Ok(out)
    }
    let Some(stack) = root.children().find(|n| n.has_tag_name("stack")) else { return Err(Error::Damaged("stack.xml")) };
    let mut layers = list(stack, z, (0, 0), &mut depth, 0)?;
    if layers.is_empty() {
        layers.push(Layer::raster(name, crate::buffer::PixelBuf::new(w, h), 0, 0));
    }
    let mut doc = Document::from_layers(w, h, num(&root, "xres").filter(|v| *v > 1.0).unwrap_or(72.0), layers);
    doc.depth = depth;
    doc.settle();
    Ok(Opened { doc, notes: vec![] })
}
