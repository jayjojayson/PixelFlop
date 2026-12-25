//! Krita-Dokumente: ein ZIP-Archiv mit `maindoc.xml` und gekachelten Bilddaten.

use super::plain::{Can, plain, thumb};
use super::{Error, Note, Opened, Result, flat, zip};
use crate::blend::BlendMode;
use crate::buffer::{IRect, Mask, PixelBuf};
use crate::color::{self, Mode, Profile};
use crate::document::{Document, Layer, LayerKind, LayerMask, size_ok};
use rayon::prelude::*;
use resvg::usvg::roxmltree::{Document as Xml, Node, ParsingOptions};
use std::fmt::Write;

pub const MIME: &[u8] = b"application/x-krita";
const TILE: i32 = 64;

const MODES: [(BlendMode, &str); 28] = [
    (BlendMode::Normal, "normal"),
    (BlendMode::Dissolve, "dissolve"),
    (BlendMode::Darken, "darken"),
    (BlendMode::Multiply, "multiply"),
    (BlendMode::ColorBurn, "burn"),
    (BlendMode::LinearBurn, "linear_burn"),
    (BlendMode::DarkerColor, "darker color"),
    (BlendMode::Lighten, "lighten"),
    (BlendMode::Screen, "screen"),
    (BlendMode::ColorDodge, "dodge"),
    (BlendMode::LinearDodge, "linear_dodge"),
    (BlendMode::LinearDodge, "add"),
    (BlendMode::LighterColor, "lighter color"),
    (BlendMode::Overlay, "overlay"),
    (BlendMode::SoftLight, "soft_light"),
    (BlendMode::HardLight, "hard_light"),
    (BlendMode::VividLight, "vivid_light"),
    (BlendMode::LinearLight, "linear light"),
    (BlendMode::PinLight, "pin_light"),
    (BlendMode::HardMix, "hard mix"),
    (BlendMode::Difference, "diff"),
    (BlendMode::Exclusion, "exclusion"),
    (BlendMode::Subtract, "subtract"),
    (BlendMode::Divide, "divide"),
    (BlendMode::Hue, "hue"),
    (BlendMode::Saturation, "saturation"),
    (BlendMode::Color, "color"),
    (BlendMode::Luminosity, "luminize"),
];
pub fn blend_id(m: BlendMode) -> &'static str {
    MODES.iter().find(|x| x.0 == m).map_or("normal", |x| x.1)
}
pub fn blend_from(id: &str) -> BlendMode {
    match id {
        "soft_light_svg" => BlendMode::SoftLight,
        // Krita führt den Modus unter zwei Kennungen.
        _ if id.starts_with("hard_mix") => BlendMode::HardMix,
        "pass through" => BlendMode::PassThrough,
        _ => MODES.iter().find(|x| x.1 == id).map(|x| x.0).unwrap_or_default(),
    }
}

// ---- Kacheln ----

fn unlzf(src: &[u8], want: usize) -> Option<Vec<u8>> {
    let mut o = Vec::with_capacity(want);
    let mut i = 0;
    while i < src.len() {
        let c = src[i] as usize;
        i += 1;
        if c < 32 {
            o.extend_from_slice(src.get(i..i + c + 1)?);
            i += c + 1;
        } else {
            let mut n = c >> 5;
            if n == 7 {
                n += *src.get(i)? as usize;
                i += 1;
            }
            let back = ((c & 31) << 8) + *src.get(i)? as usize + 1;
            i += 1;
            let from = o.len().checked_sub(back)?;
            for k in 0..n + 2 {
                o.push(o[from + k]);
            }
        }
        if o.len() > want {
            return None;
        }
    }
    (o.len() == want).then_some(o)
}

/// Bilddaten einer Ebene: Bereich und dicht gepackte Pixel zu je `size` Byte.
struct Tiles {
    r: IRect,
    size: usize,
    data: Vec<u8>,
}

fn read_tiles(d: &[u8], base: &[u8]) -> Option<Tiles> {
    let mut at = 0;
    let mut line = || -> Option<&str> {
        let n = d.get(at..)?.iter().take(200).position(|b| *b == b'\n')?;
        let s = std::str::from_utf8(&d[at..at + n]).ok()?;
        at += n + 1;
        Some(s)
    };
    let field = |s: &str, k: &str| s.strip_prefix(k)?.trim().parse::<usize>().ok();
    if field(line()?, "VERSION")? != 2 {
        return None;
    }
    let (tw, th, size, count) = (field(line()?, "TILEWIDTH")?, field(line()?, "TILEHEIGHT")?, field(line()?, "PIXELSIZE")?, field(line()?, "DATA")?);
    if !(1..=1024).contains(&tw) || !(1..=1024).contains(&th) || !(1..=64).contains(&size) {
        return None;
    }
    let mut list = Vec::new();
    for _ in 0..count {
        let n = d.get(at..)?.iter().take(100).position(|b| *b == b'\n')?;
        let s = std::str::from_utf8(&d[at..at + n]).ok()?;
        at += n + 1;
        let mut p = s.split(',');
        let (x, y): (i32, i32) = (p.next()?.trim().parse().ok()?, p.next()?.trim().parse().ok()?);
        p.next()?;
        let len: usize = p.next()?.trim().parse().ok()?;
        list.push((x, y, d.get(at..at.checked_add(len)?)?));
        at += len;
    }
    if x_far(&list) {
        return None;
    }
    let r = list.iter().map(|t| IRect::from_size(t.0, t.1, tw as u32, th as u32)).reduce(|a, b| a.union(&b)).unwrap_or(IRect::EMPTY);
    let (w, h) = (r.w() as usize, r.h() as usize);
    if w > 0 && !size_ok(w as u32, h as u32) {
        return None;
    }
    let mut data = vec![0u8; w * h * size];
    if base.len() == size && base.iter().any(|b| *b != 0) {
        data.chunks_exact_mut(size).for_each(|c| c.copy_from_slice(base));
    }
    let want = tw * th * size;
    let plain: Option<Vec<Vec<u8>>> = list
        .par_iter()
        .map(|(_, _, t)| {
            let (flag, body) = t.split_first()?;
            if *flag == 0 {
                return (body.len() == want).then(|| body.to_vec());
            }
            // Gepackt stehen erst alle ersten Bytes der Pixel, dann alle zweiten und so fort.
            let v = unlzf(body, want)?;
            let n = tw * th;
            Some((0..want).map(|i| v[(i % size) * n + i / size]).collect())
        })
        .collect();
    for ((x, y, _), t) in list.iter().zip(plain?) {
        for row in 0..th {
            let to = ((*y - r.y0) as usize + row) * w + (*x - r.x0) as usize;
            data[to * size..(to + tw) * size].copy_from_slice(&t[row * tw * size..(row + 1) * tw * size]);
        }
    }
    Some(Tiles { r, size, data })
}
fn x_far(l: &[(i32, i32, &[u8])]) -> bool {
    l.iter().any(|t| t.0.unsigned_abs().max(t.1.unsigned_abs()) > 1_000_000)
}

/// Schreibt Kacheln unverpackt; das übernimmt danach das Archiv.
fn write_tiles(r: IRect, size: usize, pixel: &(dyn Fn(i32, i32, &mut Vec<u8>) + Sync)) -> Vec<u8> {
    let mut list = vec![];
    if !r.is_empty() {
        for y in r.y0.div_euclid(TILE)..=(r.y1 - 1).div_euclid(TILE) {
            for x in r.x0.div_euclid(TILE)..=(r.x1 - 1).div_euclid(TILE) {
                list.push((x * TILE, y * TILE));
            }
        }
    }
    let mut out = format!("VERSION 2\nTILEWIDTH {TILE}\nTILEHEIGHT {TILE}\nPIXELSIZE {size}\nDATA {}\n", list.len()).into_bytes();
    let n = (TILE * TILE) as usize * size + 1;
    let tiles: Vec<Vec<u8>> = list
        .par_iter()
        .map(|(x, y)| {
            let mut t = format!("{x},{y},LZF,{n}\n").into_bytes();
            t.push(0);
            for (py, px) in (0..TILE).flat_map(|j| (0..TILE).map(move |i| (y + j, x + i))) {
                pixel(px, py, &mut t);
            }
            t
        })
        .collect();
    out.extend(tiles.concat());
    out
}

// ---- Farben ----

/// Farbmodell und Zahlenart eines Bildes: Name in der Datei, Bytes je Wert.
#[derive(Clone, Copy)]
struct Space {
    mode: Mode,
    bytes: usize,
    float: bool,
}
impl Space {
    fn parse(s: &str) -> Option<Space> {
        let (head, bytes, float) = if let Some(h) = s.strip_suffix("F16") {
            (h, 2, true)
        } else if let Some(h) = s.strip_suffix("F32") {
            (h, 4, true)
        } else if let Some(h) = s.strip_suffix("16") {
            (h, 2, false)
        } else {
            (s, 1, false)
        };
        let mode = match head {
            "RGBA" => Mode::Rgb,
            "GRAYA" | "GRAYAU" => Mode::Gray,
            "CMYK" | "CMYKA" | "CMYKAU" => Mode::Cmyk,
            "LABA" if !float => Mode::Lab,
            // Ältere Schreibweise für Lab mit 16 Bit.
            "LABAU" => return Some(Space { mode: Mode::Lab, bytes: if bytes == 1 { 2 } else { bytes }, float }),
            _ => return None,
        };
        Some(Space { mode, bytes, float })
    }
    fn count(self) -> usize {
        match self.mode {
            Mode::Gray => 2,
            Mode::Cmyk => 5,
            _ => 4,
        }
    }
    /// Ein Wert von 0 bis 1, bei Gleitkomma auch darüber.
    fn value(self, d: &[u8]) -> f32 {
        match (self.bytes, self.float) {
            (1, _) => d[0] as f32 / 255.0,
            (2, false) => u16::from_le_bytes([d[0], d[1]]) as f32 / 65535.0,
            (2, true) => half(u16::from_le_bytes([d[0], d[1]])),
            _ => f32::from_le_bytes([d[0], d[1], d[2], d[3]]),
        }
    }
    fn pixels(self, t: &Tiles) -> Option<PixelBuf> {
        let n = self.count();
        if t.size != n * self.bytes {
            return None;
        }
        let (w, h) = (t.r.w() as u32, t.r.h() as u32);
        let mut p = PixelBuf::new(w, h);
        p.set_depth(if self.float { 32 } else { self.bytes as u8 * 8 });
        p.lab = self.mode == Mode::Lab;
        if self.mode == Mode::Cmyk {
            p.k = Some(Box::new(p.plane_like(w, h)));
        }
        if w == 0 {
            return Some(p);
        }
        for (y, (mut row, mut black)) in p.planes().into_iter().enumerate() {
            for x in 0..row.len() {
                let at = (y * w as usize + x) * t.size;
                let v = |i: usize| self.value(&t.data[at + i * self.bytes..]);
                // Gleitkommawerte sind linear, Masken und Deckkraft immer.
                let c = |i: usize| if self.float { color::encode_srgb(v(i)) } else { v(i) } * 255.0;
                let a = v(n - 1).clamp(0.0, 1.0) * 255.0;
                match self.mode {
                    Mode::Gray => row.put(x, [c(0), c(0), c(0), a]),
                    Mode::Cmyk => {
                        let ink = |i: usize| 255.0 - v(i).clamp(0.0, 1.0) * 255.0;
                        row.put(x, [ink(0), ink(1), ink(2), a]);
                        if let Some(k) = &mut black {
                            k.put(x, [ink(3), ink(3), ink(3), a]);
                        }
                    }
                    Mode::Lab => {
                        let ab = |i: usize| if self.bytes == 1 { v(i) * 255.0 } else { v(i) * 65535.0 / 256.0 };
                        row.put(x, [v(0) * 255.0, ab(1), ab(2), a]);
                    }
                    // Ganzzahlige RGB-Werte liegen als Blau, Grün, Rot in der Datei.
                    _ if !self.float => row.put(x, [c(2), c(1), c(0), a]),
                    _ => row.put(x, [c(0), c(1), c(2), a]),
                }
            }
        }
        Some(p)
    }
}
pub fn half(h: u16) -> f32 {
    let (s, e, m) = ((h >> 15) as u32, (h >> 10 & 31) as i32, (h & 1023) as f32);
    let v = match e {
        0 => m / 1024.0 * 2f32.powi(-14),
        31 => 65504.0,
        _ => (1.0 + m / 1024.0) * 2f32.powi(e - 15),
    };
    if s == 1 { -v } else { v }
}

// ---- Schreiben ----

const NAME: &str = "PixelFlop";

pub fn encode(doc: &Document) -> Result<(Vec<u8>, Vec<Note>)> {
    let (d, whole, notes) = plain(doc, &Can { cmyk: true, masks: true, group_masks: true })?;
    let profile = d.color.profile();
    let (space, bytes) = match (d.color.is_cmyk(), d.depth) {
        (false, 8) => ("RGBA", 1),
        (false, 16) => ("RGBA16", 2),
        (false, _) => ("RGBAF32", 4),
        (true, 8) => ("CMYK", 1),
        (true, _) => ("CMYKA16", 2),
    };
    // Mit 32 Bit rechnet Krita linear; dafür bringt es selbst ein Profil mit.
    let float = bytes == 4;
    let pname = if float { "sRGB-elle-V2-g10.icc".to_string() } else { zip::esc(&profile.name) };
    let mut files = vec![("mimetype".to_string(), MIME.to_vec(), false)];
    let mut xml = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE DOC PUBLIC '-//KDE//DTD krita 2.0//EN' 'http://www.calligra.org/DTD/krita-2.0.dtd'>\n<DOC xmlns=\"http://www.calligra.org/DTD/krita\" editor=\"Krita\" kritaVersion=\"5.2.2\" syntaxVersion=\"2.0\">\n");
    _ = writeln!(
        xml,
        "<IMAGE name=\"{NAME}\" mime=\"application/x-kra\" description=\"\" width=\"{}\" height=\"{}\" x-res=\"{}\" y-res=\"{}\" colorspacename=\"{space}\" profile=\"{pname}\">\n<layers>",
        d.width, d.height, d.dpi, d.dpi
    );
    struct Out<'a> {
        files: Vec<(String, Vec<u8>, bool)>,
        n: usize,
        space: &'a str,
        bytes: usize,
        pname: &'a str,
        icc: Option<&'a [u8]>,
        doc: IRect,
    }
    impl Out<'_> {
        fn list(&mut self, ls: &[Layer], xml: &mut String) {
            for l in ls.iter().rev() {
                self.n += 1;
                let id = self.n + 1;
                let group = l.is_group();
                let pass = l.blend == BlendMode::PassThrough;
                _ = write!(
                    xml,
                    "<layer name=\"{}\" filename=\"layer{id}\" uuid=\"{}\" nodetype=\"{}\" compositeop=\"{}\" opacity=\"{}\" visible=\"{}\" locked=\"{}\" x=\"0\" y=\"0\" channelflags=\"\" collapsed=\"{}\" colorlabel=\"0\" intimeline=\"0\"",
                    zip::esc(&l.name),
                    uuid(id),
                    if group { "grouplayer" } else { "paintlayer" },
                    blend_id(l.blend),
                    (l.opacity * 255.0).round() as u8,
                    u8::from(l.visible),
                    u8::from(l.lock_pixels),
                    u8::from(matches!(l.kind, LayerKind::Group { open: false, .. })),
                );
                if group {
                    _ = write!(xml, " passthrough=\"{}\">", u8::from(pass));
                } else {
                    _ = write!(xml, " colorspacename=\"{}\" profile=\"{}\" channellockflags=\"{}\" onionskin=\"0\">", self.space, self.pname, if l.lock_alpha { "1110" } else { "" });
                    self.pixels(l, id);
                }
                if let Some(m) = &l.mask {
                    self.n += 1;
                    let id = self.n + 1;
                    _ = write!(
                        xml,
                        "\n<masks><mask name=\"Maske\" filename=\"mask{id}\" uuid=\"{}\" nodetype=\"transparencymask\" compositeop=\"normal\" opacity=\"255\" visible=\"{}\" locked=\"0\" x=\"0\" y=\"0\" channelflags=\"\" collapsed=\"0\" colorlabel=\"0\" intimeline=\"0\"/></masks>",
                        uuid(id),
                        u8::from(m.enabled)
                    );
                    let path = format!("{NAME}/layers/mask{id}.pixelselection");
                    let r = IRect::from_size(m.x, m.y, m.data.w, m.data.h).intersect(&self.doc);
                    self.files.push((path.clone(), write_tiles(r, 1, &|x, y, o| o.push(m.at(x, y))), true));
                    self.files.push((path + ".defaultpixel", vec![m.outside], false));
                }
                if let LayerKind::Group { children, .. } = &l.kind {
                    xml.push_str("\n<layers>\n");
                    self.list(children, xml);
                    xml.push_str("</layers>");
                }
                xml.push_str("\n</layer>\n");
            }
        }
        fn pixels(&mut self, l: &Layer, id: usize) {
            let p = &*l.pixels;
            let bytes = self.bytes;
            let size = bytes * if p.k.is_some() || self.space.starts_with("CMYK") { 5 } else { 4 };
            let put = |o: &mut Vec<u8>, v: f32| match bytes {
                1 => o.push((v + 0.5) as u8),
                2 => o.extend(((v * 257.0).round() as u16).to_le_bytes()),
                _ => o.extend((v / 255.0).to_le_bytes()),
            };
            let data = write_tiles(l.rect(), size, &|x, y, o| {
                let (x, y) = (x - l.x, y - l.y);
                if !p.rect().contains(x, y) {
                    o.resize(o.len() + size, 0);
                    return;
                }
                let c = p.px(x, y);
                if size == bytes * 5 {
                    let k = p.black(x, y);
                    [c[0], c[1], c[2], k].iter().for_each(|v| put(o, 255.0 - v));
                } else if bytes == 4 {
                    c[..3].iter().for_each(|v| put(o, color::decode_srgb(v / 255.0) * 255.0));
                } else {
                    c[..3].iter().rev().for_each(|v| put(o, *v));
                }
                put(o, c[3]);
            });
            let path = format!("{NAME}/layers/layer{id}");
            self.files.push((path.clone(), data, true));
            self.files.push((format!("{path}.defaultpixel"), vec![0; size], false));
            if let Some(icc) = self.icc {
                self.files.push((format!("{path}.icc"), icc.to_vec(), true));
            }
        }
    }
    let icc = (!float).then_some(profile.icc.as_slice());
    let mut o = Out { files: vec![], n: 0, space, bytes, pname: &pname, icc, doc: d.rect() };
    o.list(&d.layers, &mut xml);
    xml.push_str("</layers>\n</IMAGE>\n</DOC>\n");
    files.push(("maindoc.xml".into(), xml.into_bytes(), true));
    let info = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE document-info PUBLIC '-//KDE//DTD document-info 1.1//EN' 'http://www.calligra.org/DTD/document-info-1.1.dtd'>\n<document-info xmlns=\"http://www.calligra.org/DTD/document-info\">\n<about><title>{NAME}</title></about>\n<author/>\n</document-info>\n");
    files.push(("documentinfo.xml".into(), info.into_bytes(), true));
    files.extend(o.files);
    if let Some(i) = icc {
        files.push((format!("{NAME}/annotations/icc"), i.to_vec(), true));
    }
    let png = |p: &PixelBuf| flat::encode(p, &d.color, &flat::ExportOptions { srgb: true, depth: 8, dpi: d.dpi, ..Default::default() });
    files.push(("mergedimage.png".into(), png(&whole)?, false));
    files.push(("preview.png".into(), png(&thumb(&whole, 256))?, false));
    Ok((zip::write(&files)?, notes))
}

/// Kennungen müssen nur innerhalb der Datei eindeutig sein.
fn uuid(n: usize) -> String {
    format!("{{{:08x}-5046-4c4f-8f50-{:012x}}}", 0x50465801u32.wrapping_mul(n as u32 * 2 + 1), n)
}

// ---- Lesen ----

pub fn decode(z: &zip::Archive, title: &str) -> Result<Opened> {
    let raw = z.need("maindoc.xml")?;
    let text = String::from_utf8_lossy(&raw);
    let bad = Error::Damaged("maindoc.xml");
    let xml = Xml::parse_with_options(&text, ParsingOptions { allow_dtd: true, ..Default::default() }).map_err(|_| Error::Damaged("maindoc.xml"))?;
    let Some(img) = xml.descendants().find(|n| n.tag_name().name() == "IMAGE") else { return Err(bad) };
    let num = |k: &str| img.attribute(k).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
    let (w, h) = (num("width") as u32, num("height") as u32);
    if !size_ok(w, h) {
        return Err(Error::TooLarge);
    }
    let main = img.attribute("colorspacename").unwrap_or("RGBA");
    let space = Space::parse(main).ok_or_else(|| Error::Unsupported(format!("Krita: {main}")))?;
    let name = img.attribute("name").unwrap_or_default();
    let profile = z.get(&format!("{name}/annotations/icc")).filter(|_| !space.float).and_then(|i| Profile::parse(&i)).filter(|p| p.mode == space.mode);
    struct In<'a> {
        z: &'a zip::Archive<'a>,
        dir: String,
        space: Space,
        page: IRect,
        notes: Vec<Note>,
    }
    impl In<'_> {
        fn list(&mut self, n: Node, deep: usize) -> Result<Vec<Layer>> {
            let mut out = vec![];
            if deep > 64 {
                return Err(Error::Damaged("maindoc.xml"));
            }
            for c in n.children().filter(|c| c.tag_name().name() == "layer") {
                let a = |k: &str| c.attribute(k).unwrap_or_default();
                let int = |k: &str| a(k).parse::<i32>().unwrap_or(0);
                let sub = |n: &str| c.children().find(|c| c.tag_name().name().eq_ignore_ascii_case(n));
                let mut l = match a("nodetype") {
                    "grouplayer" => {
                        let mut g = Layer::group(a("name"), sub("layers").map_or(Ok(vec![]), |n| self.list(n, deep + 1))?);
                        if let LayerKind::Group { open, .. } = &mut g.kind {
                            *open = a("collapsed") != "1";
                        }
                        g
                    }
                    "paintlayer" => match self.pixels(a("filename"), a("colorspacename")) {
                        Some((p, x, y)) => Layer::raster(a("name"), p, x + int("x"), y + int("y")),
                        None => return Err(Error::Damaged("Krita-Ebene")),
                    },
                    _ => {
                        if !self.notes.contains(&Note::LayersSkipped) {
                            self.notes.push(Note::LayersSkipped);
                        }
                        continue;
                    }
                };
                l.opacity = a("opacity").parse::<f32>().unwrap_or(255.0).clamp(0.0, 255.0) / 255.0;
                l.visible = a("visible") != "0";
                l.lock_pixels = a("locked") == "1";
                l.lock_alpha = a("channellockflags").ends_with('0');
                l.blend = if l.is_group() && a("passthrough") == "1" { BlendMode::PassThrough } else { blend_from(a("compositeop")) };
                for m in sub("masks").into_iter().flat_map(|n| n.children()).filter(|m| m.tag_name().name() == "mask") {
                    if m.attribute("nodetype") != Some("transparencymask") || l.mask.is_some() {
                        continue;
                    }
                    if let Some(k) = self.mask(m.attribute("filename").unwrap_or_default()) {
                        l.mask = Some(LayerMask { enabled: m.attribute("visible") != Some("0"), ..k });
                    }
                }
                out.push(l);
            }
            out.reverse();
            Ok(out)
        }
        fn pixels(&self, file: &str, space: &str) -> Option<(PixelBuf, i32, i32)> {
            let s = if space.is_empty() { self.space } else { Space::parse(space)? };
            // Einzelne Ebenen mit anderem Farbmodell als das Bild gibt PixelFlop nicht wieder.
            if s.mode != self.space.mode {
                return None;
            }
            let path = format!("{}{file}", self.dir);
            let base = self.z.get(&format!("{path}.defaultpixel")).unwrap_or_default();
            let mut t = read_tiles(&self.z.get(&path)?, &base)?;
            if base.len() == t.size && base[t.size - s.bytes..].iter().any(|b| *b != 0) {
                t = grow(t, self.page, &base);
            }
            let p = s.pixels(&t)?;
            let b = p.content_bounds();
            Some((p.crop(b), t.r.x0 + b.x0, t.r.y0 + b.y0))
        }
        fn mask(&self, file: &str) -> Option<LayerMask> {
            let path = format!("{}{file}.pixelselection", self.dir);
            let base = self.z.get(&format!("{path}.defaultpixel")).unwrap_or_default();
            let t = read_tiles(&self.z.get(&path)?, &base).filter(|t| t.size == 1)?;
            let mut m = LayerMask::new(Mask { w: t.r.w() as u32, h: t.r.h() as u32, data: t.data.into() });
            (m.x, m.y, m.outside) = (t.r.x0, t.r.y0, base.first().copied().unwrap_or(0));
            Some(m)
        }
    }
    let mut r = In { z, dir: format!("{name}/layers/"), space, page: IRect::from_size(0, 0, w, h), notes: vec![] };
    let list = img.children().find(|n| n.tag_name().name().eq_ignore_ascii_case("layers"));
    let mut layers = list.map_or(Ok(vec![]), |n| r.list(n, 0))?;
    if layers.is_empty() {
        layers.push(Layer::raster(title, PixelBuf::new(w, h), 0, 0));
    }
    let mut doc = Document::from_layers(w, h, Some(num("x-res")).filter(|v| *v > 1.0).unwrap_or(72.0), layers);
    doc.color.mode = space.mode;
    doc.color.profile = profile;
    doc.depth = if space.float { 32 } else { space.bytes as u8 * 8 };
    doc.settle();
    Ok(Opened { doc, notes: r.notes })
}

/// Dehnt eine Ebene mit deckender Grundfarbe auf die ganze Seite aus.
fn grow(t: Tiles, page: IRect, base: &[u8]) -> Tiles {
    let r = if t.r.is_empty() { page } else { t.r.union(&page) };
    let (w, size) = (r.w() as usize, t.size);
    let mut data = base.repeat(w * r.h() as usize);
    for y in 0..t.r.h() as usize {
        let n = t.r.w() as usize * size;
        let to = ((t.r.y0 - r.y0) as usize + y) * w + (t.r.x0 - r.x0) as usize;
        data[to * size..to * size + n].copy_from_slice(&t.data[y * n..(y + 1) * n]);
    }
    Tiles { r, size, data }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unpacks_lzf() {
        // „abc“ wörtlich, dann sechs Zeichen von drei Stellen zurück.
        assert_eq!(unlzf(&[2, b'a', b'b', b'c', 4 << 5, 2], 9).unwrap(), b"abcabcabc");
        assert!(unlzf(&[1 << 5, 9], 3).is_none());
        assert_eq!((half(0x3c00), half(0xc000), half(0)), (1.0, -2.0, 0.0));
    }

    #[test]
    fn reads_packed_tiles() {
        // Eine Kachel aus lauter gleichen Pixeln: je Farbkanal eine lange Wiederholung.
        let mut body = vec![1u8];
        for v in [10u8, 20, 30, 255] {
            body.extend([0, v]);
            let mut left = 4095;
            while left > 0 {
                let n = left.clamp(9, 264);
                body.extend([7 << 5, (n - 9) as u8, 0]);
                left -= n;
                if (1..9).contains(&left) {
                    body.push(left as u8 - 1);
                    body.extend(std::iter::repeat_n(v, left));
                    left = 0;
                }
            }
        }
        let mut d = format!("VERSION 2\nTILEWIDTH 64\nTILEHEIGHT 64\nPIXELSIZE 4\nDATA 1\n-64,64,LZF,{}\n", body.len()).into_bytes();
        d.extend(body);
        let t = read_tiles(&d, &[0; 4]).unwrap();
        assert_eq!((t.r.x0, t.r.y0), (-64, 64));
        let p = Space::parse("RGBA").unwrap().pixels(&t).unwrap();
        assert_eq!(p.get(40, 63), [30, 20, 10, 255]);
    }
}
