//! Bildformate ohne Ebenen, dazu TIFF.

use super::{Error, Note, Opened, Result};
use crate::buffer::{PixelBuf, Rgba};
use crate::color::{self, ColorSetup, Intent, Mode, Profile};
use crate::document::{Document, Layer, size_ok};
use image::{DynamicImage, ImageDecoder, ImageEncoder, ImageFormat, ImageReader};
use rayon::prelude::*;
use std::io::Cursor;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Format {
    Png,
    Jpeg,
    WebP,
    Tiff,
    Bmp,
    Gif,
    Tga,
    Qoi,
    Ico,
    Exr,
    Hdr,
    Heic,
}
impl Format {
    pub const ALL: [Format; 11] = [
        Format::Png,
        Format::Jpeg,
        Format::WebP,
        Format::Tiff,
        Format::Bmp,
        Format::Gif,
        Format::Tga,
        Format::Qoi,
        Format::Ico,
        Format::Exr,
        Format::Hdr,
    ];
    /// Alle, die sich auf diesem System schreiben lassen.
    pub fn here() -> impl Iterator<Item = Format> {
        Self::ALL.into_iter().chain(super::heif::can_write().then_some(Format::Heic))
    }
    pub fn name(self) -> &'static str {
        match self {
            Format::Png => "PNG",
            Format::Jpeg => "JPEG",
            Format::WebP => "WebP",
            Format::Tiff => "TIFF",
            Format::Bmp => "BMP",
            Format::Gif => "GIF",
            Format::Tga => "TGA",
            Format::Qoi => "QOI",
            Format::Ico => "ICO",
            Format::Exr => "OpenEXR",
            Format::Hdr => "Radiance HDR",
            Format::Heic => "HEIC",
        }
    }
    pub fn ext(self) -> &'static str {
        match self {
            Format::Png => "png",
            Format::Jpeg => "jpg",
            Format::WebP => "webp",
            Format::Tiff => "tif",
            Format::Bmp => "bmp",
            Format::Gif => "gif",
            Format::Tga => "tga",
            Format::Qoi => "qoi",
            Format::Ico => "ico",
            Format::Exr => "exr",
            Format::Hdr => "hdr",
            Format::Heic => "heic",
        }
    }
    pub fn from_ext(e: &str) -> Option<Format> {
        Some(match e {
            "png" => Format::Png,
            "jpg" | "jpeg" | "jfif" => Format::Jpeg,
            "webp" => Format::WebP,
            "tif" | "tiff" => Format::Tiff,
            "bmp" => Format::Bmp,
            "gif" => Format::Gif,
            "tga" => Format::Tga,
            "qoi" => Format::Qoi,
            "ico" => Format::Ico,
            "exr" => Format::Exr,
            "hdr" => Format::Hdr,
            "heic" | "heif" | "hif" => Format::Heic,
            _ => return None,
        })
    }
    pub fn has_alpha(self) -> bool {
        !matches!(self, Format::Jpeg | Format::Bmp | Format::Hdr)
    }
    /// Höchste Farbtiefe je Kanal.
    pub fn max_depth(self) -> u8 {
        match self {
            Format::Png => 16,
            Format::Tiff | Format::Exr | Format::Hdr => 32,
            _ => 8,
        }
    }
    /// Speichert ausschließlich Gleitkommazahlen.
    pub fn only_float(self) -> bool {
        matches!(self, Format::Exr | Format::Hdr)
    }
    pub fn has_cmyk(self) -> bool {
        matches!(self, Format::Jpeg | Format::Tiff)
    }
    /// Kann ein Farbprofil aufnehmen.
    pub fn has_profile(self) -> bool {
        matches!(self, Format::Png | Format::Jpeg | Format::Tiff | Format::WebP | Format::Heic)
    }
}

fn err(e: image::ImageError) -> Error {
    match e {
        image::ImageError::Unsupported(u) => Error::Unsupported(u.to_string()),
        image::ImageError::Limits(_) => Error::TooLarge,
        image::ImageError::IoError(e) if e.kind() != std::io::ErrorKind::UnexpectedEof => Error::Io(e),
        _ => Error::Damaged("Bilddaten"),
    }
}

/// Gelesenes Bild in seinen eigenen Farbwerten.
pub struct Raster {
    pub pixels: PixelBuf,
    pub mode: Mode,
    pub profile: Option<Arc<Profile>>,
}
impl Raster {
    /// Umgerechnet auf 8 oder 16 Bit in einem anderen Profil, etwa beim Platzieren.
    pub fn into_profile(self, to: &Arc<Profile>) -> PixelBuf {
        let from = self.profile.unwrap_or_else(|| color::default_for(self.mode));
        color::convert(&from, to, Intent::Perceptual).buf(&self.pixels)
    }
}

/// Setzt ein CMYK-Bild aus Werten zusammen, bei denen 65535 „keine Farbe“ heißt.
fn cmyk(w: u32, h: u32, deep: bool, get: &(dyn Fn(usize) -> ([u16; 4], u16) + Sync)) -> PixelBuf {
    let mut p = PixelBuf::new(w, h);
    p.set_deep(deep);
    p.k = Some(Box::new(p.clone()));
    let n = w as usize;
    p.planes().par_iter_mut().enumerate().for_each(|(y, (row, black))| {
        for x in 0..n {
            let (c, a) = get(y * n + x);
            let f = |v: u16| v as f32 / 257.0;
            row.put(x, [f(c[0]), f(c[1]), f(c[2]), f(a)]);
            if let Some(b) = black {
                b.put(x, [f(c[3]), f(c[3]), f(c[3]), f(a)]);
            }
        }
    });
    p
}

fn jpeg_cmyk(data: &[u8]) -> Option<PixelBuf> {
    use zune_jpeg::zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};
    let mut d = zune_jpeg::JpegDecoder::new(ZCursor::new(data));
    d.decode_headers().ok()?;
    if !matches!(d.input_colorspace()?, ColorSpace::CMYK | ColorSpace::YCCK) {
        return None;
    }
    let o = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::CMYK).set_max_width(65_535).set_max_height(65_535);
    let mut d = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(data), o);
    let v = d.decode().ok()?;
    let (w, h) = d.dimensions()?;
    if v.len() != w * h * 4 {
        return None;
    }
    // Viele Druckprogramme legen die Werte umgekehrt ab und kennzeichnen das mit einem eigenen Block.
    let flip = !data.windows(7).take(1 << 20).any(|s| s == b"\xff\xee\x00\x0eAdo");
    Some(cmyk(w as u32, h as u32, false, &|i| {
        let c = [0, 1, 2, 3].map(|k| (if flip { 255 - v[i * 4 + k] } else { v[i * 4 + k] }) as u16 * 257);
        (c, 65535)
    }))
}
/// Liest Pixel samt Farbprofil und dreht nach EXIF. Farbmodell und Farbtiefe bleiben erhalten.
pub fn decode_pixels(data: &[u8], ext: &str) -> Result<Raster> {
    decode_with(data, ext, &mut None)
}
fn decode_with(data: &[u8], ext: &str, tiff: &mut Option<super::tiff::Read>) -> Result<Raster> {
    if super::heif::is(data) {
        return super::heif::decode(data);
    }
    let mut r = ImageReader::new(Cursor::new(data));
    let format = image::guess_format(data).ok().or_else(|| ImageFormat::from_extension(ext));
    match format {
        Some(f) => r.set_format(f),
        None => return Err(Error::Unsupported(if ext.is_empty() { "?".into() } else { ext.into() })),
    }
    let upright = |p: PixelBuf, o: image::metadata::Orientation| {
        use image::metadata::Orientation::*;
        match o {
            NoTransforms => p,
            Rotate90 => p.rot90(),
            Rotate180 => p.rot90().rot90(),
            Rotate270 => p.rot90().rot90().rot90(),
            FlipHorizontal => p.flip_h(),
            FlipVertical => p.flip_v(),
            Rotate90FlipH => p.rot90().flip_h(),
            Rotate270FlipH => p.rot90().rot90().rot90().flip_h(),
        }
    };
    if format == Some(ImageFormat::Tiff) {
        if let Some(t) = super::tiff::read(data) {
            let turn = if t.layers.is_empty() { t.turn } else { 1 };
            let pixels = upright(t.pixels.clone(), image::metadata::Orientation::from_exif(turn).unwrap_or(image::metadata::Orientation::NoTransforms));
            let (mode, float) = (t.mode, pixels.fl.is_some());
            let parse = if float { color::from_linear } else { Profile::parse };
            let profile = t.icc.as_deref().and_then(parse).filter(|p| p.mode == mode);
            *tiff = Some(t);
            return Ok(Raster { pixels, mode, profile });
        }
    }
    let mut lim = image::Limits::default();
    lim.max_alloc = Some(4 << 30);
    r.limits(lim);
    let mut d = r.into_decoder().map_err(err)?;
    let (w, h) = d.dimensions();
    if !size_ok(w, h) {
        return Err(Error::TooLarge);
    }
    let o = d.orientation().ok();
    let profile = d.icc_profile().ok().flatten().and_then(|p| Profile::parse(&p));
    if let Some(p) = jpeg_cmyk(data).filter(|_| format == Some(ImageFormat::Jpeg)) {
        let pixels = upright(p, o.unwrap_or(image::metadata::Orientation::NoTransforms));
        return Ok(Raster { pixels, mode: Mode::Cmyk, profile: profile.filter(|p| p.mode == Mode::Cmyk) });
    }
    let mut img = DynamicImage::from_decoder(d).map_err(err)?;
    if let Some(o) = o {
        img.apply_orientation(o);
    }
    let mode = match img {
        DynamicImage::ImageLuma8(_) | DynamicImage::ImageLumaA8(_) | DynamicImage::ImageLuma16(_) | DynamicImage::ImageLumaA16(_) => Mode::Gray,
        _ => Mode::Rgb,
    };
    let (w, h) = (img.width(), img.height());
    let pixels = match img {
        // Gleitkommabilder sind linear und werden hier in die übliche Tonkurve gebracht.
        DynamicImage::ImageRgb32F(_) | DynamicImage::ImageRgba32F(_) => {
            let mut f = img.into_rgba32f().into_raw();
            // OpenEXR speichert die Farben vormultipliziert.
            let pre = format == Some(ImageFormat::OpenExr);
            f.par_chunks_mut(4).for_each(|c| {
                let a = if c[3].is_finite() { c[3].clamp(0.0, 1.0) } else { 1.0 };
                let k = if pre && a > 0.0 { 1.0 / a } else { 1.0 };
                (0..3).for_each(|i| c[i] = color::encode_srgb((c[i] * k).max(0.0)) * 255.0);
                c[3] = a * 255.0;
            });
            return PixelBuf::from_f32(w, h, &f).map(|pixels| Raster { pixels, mode, profile: None }).ok_or(Error::Damaged("Bilddaten"));
        }
        DynamicImage::ImageLuma8(_) | DynamicImage::ImageLumaA8(_) | DynamicImage::ImageRgb8(_) | DynamicImage::ImageRgba8(_) => PixelBuf::from_raw(w, h, img.into_rgba8().into_raw()),
        _ => PixelBuf::from_u16(w, h, img.into_rgba16().as_raw()),
    };
    Ok(Raster { pixels: pixels.ok_or(Error::Damaged("Bilddaten"))?, mode, profile: profile.filter(|p| p.mode == mode) })
}

/// Farbtabelle einer Datei mit indizierten Farben.
fn table_of(data: &[u8]) -> Option<crate::palette::Table> {
    let colors: Vec<[u8; 3]> = if data.starts_with(b"\x89PNG") {
        let d = png::Decoder::new(Cursor::new(data)).read_info().ok()?;
        let i = d.info();
        if i.color_type != png::ColorType::Indexed {
            return None;
        }
        // Halb durchsichtige Farben lassen sich in einer Tabelle nicht halten.
        let t = i.trns.as_deref().unwrap_or(&[]);
        if t.iter().any(|a| !matches!(a, 0 | 255)) {
            return None;
        }
        i.palette.as_deref()?.chunks_exact(3).enumerate().filter(|(i, _)| t.get(*i) != Some(&0)).map(|(_, c)| [c[0], c[1], c[2]]).collect()
    } else if data.starts_with(b"GIF8") {
        let mut o = gif::DecodeOptions::new();
        o.set_color_output(gif::ColorOutput::Indexed);
        let mut d = o.read_info(Cursor::new(data)).ok()?;
        let f = d.read_next_frame().ok()??;
        let (own, clear) = (f.palette.clone(), f.transparent);
        let p = own.or_else(|| d.global_palette().map(<[u8]>::to_vec))?;
        p.chunks_exact(3).enumerate().filter(|(i, _)| clear != Some(*i as u8)).map(|(_, c)| [c[0], c[1], c[2]]).collect()
    } else {
        return None;
    };
    (!colors.is_empty()).then_some(crate::palette::Table { colors, bitmap: false })
}
pub fn open(data: &[u8], ext: &str, name: &str) -> Result<Opened> {
    if let Some(mut doc) = crate::anim::decode(data) {
        doc.info = crate::meta::read(data);
        return Ok(Opened { doc, notes: vec![] });
    }
    let mut t = None;
    let r = decode_with(data, ext, &mut t)?;
    let dpi = read_dpi(data).or(t.as_ref().and_then(|t| t.dpi)).unwrap_or(72.0);
    let (mut w, mut h, depth) = (r.pixels.w, r.pixels.h, r.pixels.depth());
    let (mut layers, notes) = t.map(|t| (t.layers, t.notes)).unwrap_or_default();
    if layers.is_empty() {
        layers.push(Layer::raster(name, r.pixels, 0, 0));
    } else {
        // Bei mehreren Seiten bestimmt die größte das Dokument.
        for l in layers.iter().filter(|l| l.name.starts_with("Seite ")) {
            (w, h) = (w.max(l.pixels.w), h.max(l.pixels.h));
        }
        if !size_ok(w, h) {
            return Err(Error::TooLarge);
        }
    }
    let mut doc = Document::from_layers(w, h, dpi, layers);
    doc.depth = depth;
    doc.color.mode = r.mode;
    doc.color.profile = r.profile;
    doc.info = crate::meta::read(data);
    if doc.color.mode == Mode::Rgb && doc.layers.len() == 1 {
        doc.color.table = table_of(data).filter(|t| t.fits(&doc.layers[0].pixels));
    }
    Ok(Opened { doc, notes })
}

pub fn render_svg(data: &[u8], max_side: Option<f32>) -> Result<PixelBuf> {
    use resvg::{tiny_skia as sk, usvg};
    let fonts = usvg::FontdbResolver::new(|| {
        let mut d = fontdb::Database::new();
        d.load_system_fonts();
        d
    });
    // Verweise auf andere Dateien bleiben unaufgelöst, damit fremde SVGs nichts vom Rechner einlesen.
    let mut res = usvg::Resolvers { font: &fonts, ..Default::default() };
    res.image_href.resolve_string = Box::new(|_, _, _| None);
    let t = usvg::Tree::from_data(data, &usvg::Options::default(), &res).map_err(|_| Error::Damaged("SVG"))?;
    let s = t.size();
    let k = max_side.map_or(1.0, |m| m / s.width().max(s.height()));
    let (w, h) = ((s.width() * k).ceil() as u32, (s.height() * k).ceil() as u32);
    if !size_ok(w, h) {
        return Err(Error::TooLarge);
    }
    let mut pm = sk::Pixmap::new(w, h).ok_or(Error::TooLarge)?;
    resvg::render(&t, sk::Transform::from_scale(k, k), &mut pm.as_mut());
    let data = pm.pixels().iter().flat_map(|p| {
        let c = p.demultiply();
        [c.red(), c.green(), c.blue(), c.alpha()]
    });
    Ok(PixelBuf::of(w, h, data.collect()))
}
pub fn open_svg(data: &[u8], name: &str) -> Result<Document> {
    let small = render_svg(data, None)?;
    // Winzige Symbole größer rastern, sonst wären sie kaum bearbeitbar.
    let p = if small.w.max(small.h) < 512 { render_svg(data, Some(1024.0))? } else { small };
    Ok(Document::from_layers(p.w, p.h, 72.0, vec![Layer::raster(name, p, 0, 0)]))
}

#[derive(Clone, Debug)]
pub struct ExportOptions {
    pub format: Format,
    /// Gilt für JPEG und HEIC, 1 bis 100.
    pub quality: u8,
    pub transparency: bool,
    /// Farbe unter durchsichtigen Stellen, in sRGB.
    pub matte: Rgba,
    pub dpi: f32,
    /// Höchste Farbtiefe je Kanal, soweit Bild und Format das hergeben.
    pub depth: u8,
    /// Nach sRGB umrechnen statt die Farben des Dokuments zu behalten.
    pub srgb: bool,
    /// Farbprofil in die Datei schreiben.
    pub embed: bool,
    /// Titel, Urheber und Aufnahmedaten für die Datei.
    pub info: crate::meta::FileInfo,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self { format: Format::Png, quality: 90, transparency: true, matte: [255; 4], dpi: 72.0, depth: 32, srgb: false, embed: true, info: Default::default() }
    }
}

/// Kann das Format die Farben des Dokuments unverändert aufnehmen?
fn keeps(setup: &ColorSetup, f: Format) -> bool {
    match setup.mode {
        Mode::Rgb | Mode::Gray => true,
        Mode::Cmyk => f.has_cmyk(),
        Mode::Lab => f == Format::Tiff,
        _ => false,
    }
}
/// Wird das Bild mit einem einzigen Farbkanal gespeichert?
fn as_gray(setup: &ColorSetup, f: Format) -> bool {
    setup.mode == Mode::Gray && matches!(f, Format::Png | Format::Jpeg | Format::Tiff)
}

/// Rechnet das Bild in die Farben um, in denen es gespeichert wird, und legt nötigenfalls eine Farbe darunter.
pub fn prepare(p: &PixelBuf, setup: &ColorSetup, o: &ExportOptions) -> (PixelBuf, Arc<Profile>) {
    let own = setup.profile();
    let float = o.format.only_float() || o.format.max_depth() == 32 && o.depth == 32 && p.fl.is_some();
    // Gleitkommadateien beziehen sich auf lineares sRGB.
    let keep = !o.srgb && !float && keeps(setup, o.format);
    let (mut q, profile) = if keep {
        (p.clone(), own)
    } else {
        let mut src = p.clone();
        if p.depth() == 8 && o.format.max_depth() > 8 && o.depth > 8 && setup.is_lab() {
            src.set_depth(16);
        }
        (setup.out(&src, &color::srgb(), Intent::Perceptual), color::srgb())
    };
    if !(o.transparency && o.format.has_alpha() && q.k.is_none()) {
        let m = [o.matte[0], o.matte[1], o.matte[2], 255];
        let t = if q.k.is_some() || q.lab {
            setup.tint(m)
        } else {
            color::convert(&color::srgb(), &profile, Intent::Relative).one(m.into())
        };
        crate::ops::on_matte(&mut q, t);
    }
    if q.w > 0 {
        q.set_depth(if o.format.only_float() { 32 } else { q.depth().min(o.depth).min(o.format.max_depth()) });
    }
    (q, profile)
}

/// TIFF mit Gesamtbild und allen Ebenen.
pub fn encode_layered(doc: &Document, comp: &crate::compose::Compositor) -> Result<(Vec<u8>, Vec<Note>)> {
    if matches!(doc.color.mode, Mode::Duotone | Mode::Multichannel) {
        return Err(Error::Unsupported("TIFF mit Ebenen in diesem Farbmodus".into()));
    }
    let mut own = doc.clone();
    if doc.depth == 32 {
        own.convert_profile(if doc.color.is_gray() { color::default_for(Mode::Gray) } else { color::srgb() }, Intent::Relative);
        own.settle();
    }
    let (layers, notes) = super::psd::to_tiff(&own)?;
    let icc = matches!(own.color.mode, Mode::Rgb | Mode::Cmyk).then(|| own.color.profile().icc.clone()).filter(|_| own.depth < 32);
    Ok((super::tiff::encode(&comp.flatten(&own), own.color.is_gray(), doc.dpi, icc.as_deref(), Some(&layers))?, notes))
}

pub fn encode(p: &PixelBuf, setup: &ColorSetup, o: &ExportOptions) -> Result<Vec<u8>> {
    encode_raw(p, setup, o).map(|b| crate::meta::write(b, &o.info))
}
/// Kleine Dateien für Bilder mit Farbtabelle. `None`, wenn das Bild andere Farben enthält.
fn indexed(px: &PixelBuf, t: &crate::palette::Table, o: &ExportOptions) -> Option<Vec<u8>> {
    let opaque = px.data.chunks_exact(4).all(|c| c[3] == 255);
    if !t.fits(px) || t.colors.len() + usize::from(!opaque) > 256 {
        return None;
    }
    let clear = t.colors.len() as u8;
    let idx = t.index(px, clear);
    let mut pal: Vec<u8> = t.colors.iter().flatten().copied().collect();
    if !opaque {
        pal.extend([0; 3]);
    }
    let mut out = Vec::new();
    if o.format == Format::Gif {
        let mut e = gif::Encoder::new(&mut out, u16::try_from(px.w).ok()?, u16::try_from(px.h).ok()?, &pal).ok()?;
        let f = gif::Frame { width: px.w as u16, height: px.h as u16, transparent: (!opaque).then_some(clear), buffer: idx.into(), ..Default::default() };
        e.write_frame(&f).ok()?;
        drop(e);
        return Some(out);
    }
    let bits: usize = match pal.len() / 3 {
        0..=2 => 1,
        3..=4 => 2,
        5..=16 => 4,
        _ => 8,
    };
    let rows: Vec<u8> = idx
        .chunks(px.w as usize)
        .flat_map(|r| r.chunks(8 / bits).map(move |c| c.iter().enumerate().fold(0u8, |a, (i, v)| a | v << (8 - bits * (i + 1)))))
        .collect();
    let mut e = png::Encoder::new(&mut out, px.w, px.h);
    e.set_color(png::ColorType::Indexed);
    e.set_depth(match bits {
        1 => png::BitDepth::One,
        2 => png::BitDepth::Two,
        4 => png::BitDepth::Four,
        _ => png::BitDepth::Eight,
    });
    e.set_palette(pal);
    if !opaque {
        e.set_trns((0..=clear).map(|i| if i == clear { 0 } else { 255 }).collect::<Vec<u8>>());
    }
    let mut w = e.write_header().ok()?;
    w.write_image_data(&rows).ok()?;
    w.finish().ok()?;
    set_png_dpi(&mut out, o.dpi);
    Some(out)
}
fn encode_raw(p: &PixelBuf, setup: &ColorSetup, o: &ExportOptions) -> Result<Vec<u8>> {
    let (px, profile) = prepare(p, setup, o);
    if let Some(b) = setup.table.as_ref().filter(|_| matches!(o.format, Format::Png | Format::Gif)).and_then(|t| indexed(&px, t, o)) {
        return Ok(b);
    }
    let gray = as_gray(setup, o.format);
    let icc = (o.embed && o.format.has_profile() && !gray && px.fl.is_none()).then(|| profile.icc.clone()).filter(|i| !i.is_empty());
    let opaque = px.data.chunks_exact(4).all(|c| c[3] == 255);
    let mut out = Vec::new();
    let rgb = || -> Vec<u8> { px.data.chunks_exact(4).flat_map(|c| [c[0], c[1], c[2]]).collect() };
    let (w, h) = (px.w, px.h);
    use image::ExtendedColorType::{L8, L16, La8, La16, Rgb8, Rgb16, Rgba8, Rgba16, Rgba32F};
    let cur = &mut Cursor::new(&mut out);
    match o.format {
        Format::Jpeg if px.k.is_some() => {
            let bad = |_| Error::Damaged("JPEG");
            let (w, h) = (u16::try_from(w).map_err(|_| Error::TooLarge)?, u16::try_from(h).map_err(|_| Error::TooLarge)?);
            let mut e = jpeg_encoder::Encoder::new(cur, o.quality.clamp(1, 100));
            e.set_density(jpeg_encoder::PixelDensity::dpi(o.dpi.round().clamp(1.0, 65535.0) as u16));
            if let Some(i) = &icc {
                e.add_icc_profile(i).map_err(bad)?;
            }
            e.encode(&inks(&px).iter().map(|v| (v >> 8) as u8).collect::<Vec<_>>(), w, h, jpeg_encoder::ColorType::Cmyk).map_err(bad)?;
        }
        Format::Jpeg => {
            let mut e = image::codecs::jpeg::JpegEncoder::new_with_quality(cur, o.quality.clamp(1, 100));
            e.set_pixel_density(image::codecs::jpeg::PixelDensity::dpi(o.dpi.round().clamp(1.0, 65535.0) as u16));
            if let Some(i) = icc {
                let _ = e.set_icc_profile(i);
            }
            if gray {
                e.write_image(&px.data.iter().step_by(4).copied().collect::<Vec<_>>(), w, h, L8).map_err(err)?;
            } else {
                e.write_image(&rgb(), w, h, Rgb8).map_err(err)?;
            }
        }
        Format::Png => {
            use image::codecs::png::*;
            let mut e = PngEncoder::new_with_quality(cur, CompressionType::Default, FilterType::Adaptive);
            if let Some(i) = icc {
                let _ = e.set_icc_profile(i);
            }
            if gray {
                let pick = |c: &[u16]| if opaque { vec![c[0]] } else { vec![c[0], c[3]] };
                let v = px.to_u16().chunks_exact(4).flat_map(pick).collect::<Vec<u16>>();
                if px.deep() {
                    e.write_image(&v.iter().flat_map(|v| v.to_ne_bytes()).collect::<Vec<_>>(), w, h, if opaque { L16 } else { La16 })
                } else {
                    e.write_image(&v.iter().map(|v| (v >> 8) as u8).collect::<Vec<_>>(), w, h, if opaque { L8 } else { La8 })
                }
            } else if px.deep() {
                let v = px.to_u16();
                let n = if opaque { 3 } else { 4 };
                let b: Vec<u8> = v.chunks_exact(4).flat_map(|c| c[..n].iter().flat_map(|v| v.to_ne_bytes())).collect();
                e.write_image(&b, w, h, if opaque { Rgb16 } else { Rgba16 })
            } else if opaque {
                e.write_image(&rgb(), w, h, Rgb8)
            } else {
                e.write_image(&px.data, w, h, Rgba8)
            }
            .map_err(err)?;
        }
        Format::Heic => {
            if !super::heif::can_write() {
                return Err(Error::Unsupported("HEIC".into()));
            }
            // Die Angaben reisen in einem winzigen JPEG mit.
            let like = encode(&PixelBuf::filled(1, 1, [255; 4]), &Default::default(), &ExportOptions { format: Format::Jpeg, dpi: o.dpi, info: o.info.clone(), ..Default::default() })?;
            return super::heif::encode(&px, icc.as_deref(), o.quality.clamp(1, 100), &like);
        }
        Format::Tiff => return super::tiff::encode(&px, gray, o.dpi, icc.as_deref(), None),
        Format::Exr => {
            let v: Vec<u8> = linear(&px, true).iter().flat_map(|v| v.to_ne_bytes()).collect();
            image::codecs::openexr::OpenExrEncoder::new(cur).write_image(&v, w, h, Rgba32F).map_err(err)?;
        }
        Format::Hdr => {
            let v: Vec<image::Rgb<f32>> = linear(&px, false).chunks_exact(4).map(|c| image::Rgb([c[0], c[1], c[2]])).collect();
            image::codecs::hdr::HdrEncoder::new(cur).encode(&v, w as usize, h as usize).map_err(err)?;
        }
        Format::WebP => {
            let mut e = image::codecs::webp::WebPEncoder::new_lossless(cur);
            if let Some(i) = icc {
                let _ = e.set_icc_profile(i);
            }
            e.write_image(&px.data, w, h, Rgba8).map_err(err)?;
        }
        Format::Gif => {
            image::codecs::gif::GifEncoder::new_with_speed(cur, 5).encode(&px.data, w, h, Rgba8).map_err(err)?;
        }
        Format::Ico => {
            let k = 256.0 / w.max(h) as f32;
            let q = if k < 1.0 {
                crate::transform::resample(&px, ((w as f32 * k) as u32).max(1), ((h as f32 * k) as u32).max(1), crate::transform::Resample::Lanczos)
            } else {
                px.clone()
            };
            image::codecs::ico::IcoEncoder::new(cur).write_image(&q.data, q.w, q.h, Rgba8).map_err(err)?;
        }
        f => {
            let fmt = match f {
                Format::Bmp => ImageFormat::Bmp,
                Format::Tga => ImageFormat::Tga,
                _ => ImageFormat::Qoi,
            };
            if opaque {
                image::write_buffer_with_format(cur, &rgb(), w, h, Rgb8, fmt).map_err(err)?;
            } else {
                image::write_buffer_with_format(cur, &px.data, w, h, Rgba8, fmt).map_err(err)?;
            }
        }
    }
    if o.format == Format::Png {
        set_png_dpi(&mut out, o.dpi);
    }
    Ok(out)
}

/// CMYK-Werte zum Schreiben, 0 = keine Farbe.
fn inks(p: &PixelBuf) -> Vec<u16> {
    let k = p.k.as_ref().map(|k| k.to_u16()).unwrap_or_default();
    let c = p.to_u16();
    c.chunks_exact(4).zip(k.chunks_exact(4)).flat_map(|(c, k)| [65535 - c[0], 65535 - c[1], 65535 - c[2], 65535 - k[0]]).collect()
}

/// Lineare Werte mit 1 als Weiß, für OpenEXR vormultipliziert.
fn linear(p: &PixelBuf, pre: bool) -> Vec<f32> {
    let mut v = vec![0f32; p.data.len()];
    v.par_chunks_mut(4).enumerate().for_each(|(i, o)| {
        let c = p.at(i * 4);
        let a = c[3] / 255.0;
        (0..3).for_each(|k| o[k] = color::decode_srgb(c[k] / 255.0) * if pre { a } else { 1.0 });
        o[3] = a;
    });
    v
}

fn crc(d: &[u8]) -> u32 {
    let mut c = flate2::Crc::new();
    c.update(d);
    c.sum()
}
/// Fügt die Auflösung als pHYs-Block direkt nach dem Kopf ein.
fn set_png_dpi(v: &mut Vec<u8>, dpi: f32) {
    if v.len() < 33 {
        return;
    }
    let ppm = (dpi / 0.0254).round() as u32;
    let mut body = b"pHYs".to_vec();
    body.extend(ppm.to_be_bytes());
    body.extend(ppm.to_be_bytes());
    body.push(1);
    let mut chunk = 9u32.to_be_bytes().to_vec();
    chunk.extend(&body);
    chunk.extend(crc(&body).to_be_bytes());
    v.splice(33..33, chunk);
}
fn read_dpi(d: &[u8]) -> Option<f32> {
    let be32 = |i: usize| Some(u32::from_be_bytes(d.get(i..i + 4)?.try_into().ok()?));
    if d.starts_with(b"\x89PNG") {
        let mut i = 8;
        while let Some(n) = be32(i) {
            let t = d.get(i + 4..i + 8)?;
            if t == b"pHYs" && *d.get(i + 16)? == 1 {
                return Some((be32(i + 8)? as f32 * 0.0254).round()).filter(|v| (1.0..=9600.0).contains(v));
            }
            if t == b"IDAT" {
                return None;
            }
            i = i.checked_add(n as usize + 12)?;
        }
    }
    if d.starts_with(&[0xff, 0xd8]) && d.get(6..10)? == b"JFIF" {
        let v = u16::from_be_bytes([*d.get(14)?, *d.get(15)?]) as f32;
        let v = match d.get(13)? {
            1 => v,
            2 => v * 2.54,
            _ => return None,
        };
        return Some(v).filter(|v| (1.0..=9600.0).contains(v));
    }
    None
}
