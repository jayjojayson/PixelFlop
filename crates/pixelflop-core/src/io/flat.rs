//! Bildformate ohne Ebenen.

use super::{Error, Note, Opened, Result};
use crate::buffer::{PixelBuf, Rgba};
use crate::color::{self, ColorSetup, Intent, Mode, Profile};
use crate::document::{Document, Layer, size_ok};
use image::{DynamicImage, ImageDecoder, ImageEncoder, ImageFormat, ImageReader};
use rayon::prelude::*;
use std::io::Cursor;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
}
impl Format {
    pub const ALL: [Format; 9] =
        [Format::Png, Format::Jpeg, Format::WebP, Format::Tiff, Format::Bmp, Format::Gif, Format::Tga, Format::Qoi, Format::Ico];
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
            _ => return None,
        })
    }
    pub fn has_alpha(self) -> bool {
        !matches!(self, Format::Jpeg | Format::Bmp)
    }
    /// Speichert 16 Bit je Kanal.
    pub fn has_deep(self) -> bool {
        matches!(self, Format::Png | Format::Tiff)
    }
    pub fn has_cmyk(self) -> bool {
        matches!(self, Format::Jpeg | Format::Tiff)
    }
    /// Kann ein Farbprofil aufnehmen.
    pub fn has_profile(self) -> bool {
        matches!(self, Format::Png | Format::Jpeg | Format::Tiff | Format::WebP)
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
    pub profile: Option<Arc<Profile>>,
}
impl Raster {
    /// Umgerechnet auf 8 oder 16 Bit in einem anderen Profil, etwa beim Platzieren.
    pub fn into_profile(self, to: &Arc<Profile>) -> PixelBuf {
        let mode = if self.pixels.k.is_some() { Mode::Cmyk } else { Mode::Rgb };
        let from = self.profile.unwrap_or_else(|| color::default_for(mode));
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
    let o = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::CMYK).set_max_width(30_000).set_max_height(30_000);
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
fn tiff_cmyk(data: &[u8]) -> Option<PixelBuf> {
    use tiff::{ColorType, decoder::{Decoder, DecodingResult, Limits}};
    let mut lim = Limits::default();
    lim.decoding_buffer_size = 4 << 30;
    let mut d = Decoder::new(Cursor::new(data)).ok()?.with_limits(lim);
    let n = match d.colortype().ok()? {
        ColorType::CMYK(8 | 16) => 4,
        ColorType::CMYKA(8 | 16) => 5,
        _ => return None,
    };
    let (w, h) = d.dimensions().ok()?;
    let (v, deep): (Vec<u16>, bool) = match d.read_image().ok()? {
        DecodingResult::U8(v) => (v.iter().map(|v| *v as u16 * 257).collect(), false),
        DecodingResult::U16(v) => (v, true),
        _ => return None,
    };
    if v.len() != w as usize * h as usize * n {
        return None;
    }
    Some(cmyk(w, h, deep, &|i| ([0, 1, 2, 3].map(|k| 65535 - v[i * n + k]), if n == 5 { v[i * n + 4] } else { 65535 })))
}

/// Liest Pixel samt Farbprofil und dreht nach EXIF. 16 Bit und CMYK bleiben erhalten.
pub fn decode_pixels(data: &[u8], ext: &str) -> Result<Raster> {
    let mut r = ImageReader::new(Cursor::new(data));
    let format = image::guess_format(data).ok().or_else(|| ImageFormat::from_extension(ext));
    match format {
        Some(f) => r.set_format(f),
        None => return Err(Error::Unsupported(if ext.is_empty() { "?".into() } else { ext.into() })),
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
    let ink = match format {
        Some(ImageFormat::Jpeg) => jpeg_cmyk(data),
        Some(ImageFormat::Tiff) => tiff_cmyk(data),
        _ => None,
    };
    if let Some(p) = ink {
        use image::metadata::Orientation::*;
        let pixels = match o.unwrap_or(NoTransforms) {
            NoTransforms => p,
            Rotate90 => p.rot90(),
            Rotate180 => p.rot90().rot90(),
            Rotate270 => p.rot90().rot90().rot90(),
            FlipHorizontal => p.flip_h(),
            FlipVertical => p.flip_v(),
            Rotate90FlipH => p.rot90().flip_h(),
            Rotate270FlipH => p.rot90().rot90().rot90().flip_h(),
        };
        return Ok(Raster { pixels, profile: profile.filter(|p| p.mode == Mode::Cmyk) });
    }
    let mut img = DynamicImage::from_decoder(d).map_err(err)?;
    if let Some(o) = o {
        img.apply_orientation(o);
    }
    let deep = !matches!(img, DynamicImage::ImageLuma8(_) | DynamicImage::ImageLumaA8(_) | DynamicImage::ImageRgb8(_) | DynamicImage::ImageRgba8(_));
    // Gleitkommabilder sind linear und müssen für die Anzeige kodiert werden.
    if let DynamicImage::ImageRgb32F(_) | DynamicImage::ImageRgba32F(_) = img {
        let mut f = img.into_rgba32f();
        f.pixels_mut().for_each(|p| {
            for c in p.0.iter_mut().take(3) {
                let v = c.clamp(0.0, 1.0);
                *c = if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
            }
        });
        img = DynamicImage::ImageRgba32F(f);
    }
    let pixels = if deep {
        let i = img.into_rgba16();
        PixelBuf::from_u16(i.width(), i.height(), i.as_raw())
    } else {
        let i = img.into_rgba8();
        PixelBuf::from_raw(i.width(), i.height(), i.into_raw())
    };
    Ok(Raster { pixels: pixels.ok_or(Error::Damaged("Bilddaten"))?, profile: profile.filter(|p| p.mode == Mode::Rgb) })
}

pub fn open(data: &[u8], ext: &str, name: &str) -> Result<Opened> {
    let r = decode_pixels(data, ext)?;
    let dpi = read_dpi(data).unwrap_or(72.0);
    let (w, h, deep, ink) = (r.pixels.w, r.pixels.h, r.pixels.deep(), r.pixels.k.is_some());
    let mut doc = Document::from_layers(w, h, dpi, vec![Layer::raster(name, r.pixels, 0, 0)]);
    doc.depth = if deep { 16 } else { 8 };
    doc.color.mode = if ink { Mode::Cmyk } else { Mode::Rgb };
    doc.color.profile = r.profile;
    let float = matches!(image::guess_format(data), Ok(ImageFormat::Hdr | ImageFormat::OpenExr));
    Ok(Opened { doc, notes: if float { vec![Note::ReducedTo16Bit] } else { vec![] } })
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
    /// Gilt für JPEG, 1 bis 100.
    pub quality: u8,
    pub transparency: bool,
    /// Farbe unter durchsichtigen Stellen, in sRGB.
    pub matte: Rgba,
    pub dpi: f32,
    /// 16 Bit je Kanal, soweit Bild und Format das hergeben.
    pub deep: bool,
    /// Nach sRGB umrechnen statt die Farben des Dokuments zu behalten.
    pub srgb: bool,
    /// Farbprofil in die Datei schreiben.
    pub embed: bool,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self { format: Format::Png, quality: 90, transparency: true, matte: [255; 4], dpi: 72.0, deep: true, srgb: false, embed: true }
    }
}

/// Rechnet das Bild in die Farben um, in denen es gespeichert wird, und legt nötigenfalls eine Farbe darunter.
pub fn prepare(p: &PixelBuf, setup: &ColorSetup, o: &ExportOptions) -> (PixelBuf, Arc<Profile>) {
    let own = setup.profile();
    let keep = !o.srgb && (!setup.is_cmyk() || o.format.has_cmyk());
    let (mut q, profile) = if keep { (p.clone(), own) } else { (color::convert(&own, &color::srgb(), Intent::Perceptual).buf(p), color::srgb()) };
    if !(o.transparency && o.format.has_alpha() && q.k.is_none()) {
        let m = [o.matte[0], o.matte[1], o.matte[2], 255];
        let t = if q.k.is_some() {
            setup.tint(m)
        } else {
            color::convert(&color::srgb(), &profile, Intent::Relative).one(m.into())
        };
        crate::ops::on_matte(&mut q, t);
    }
    q.set_deep(q.deep() && o.deep && o.format.has_deep());
    (q, profile)
}

pub fn encode(p: &PixelBuf, setup: &ColorSetup, o: &ExportOptions) -> Result<Vec<u8>> {
    let (px, profile) = prepare(p, setup, o);
    let icc = (o.embed && o.format.has_profile()).then(|| profile.icc.clone());
    let opaque = px.data.chunks_exact(4).all(|c| c[3] == 255);
    let mut out = Vec::new();
    let rgb = || -> Vec<u8> { px.data.chunks_exact(4).flat_map(|c| [c[0], c[1], c[2]]).collect() };
    let (w, h) = (px.w, px.h);
    use image::ExtendedColorType::{Rgb8, Rgb16, Rgba8, Rgba16};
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
            e.write_image(&rgb(), w, h, Rgb8).map_err(err)?;
        }
        Format::Png => {
            use image::codecs::png::*;
            let mut e = PngEncoder::new_with_quality(cur, CompressionType::Default, FilterType::Adaptive);
            if let Some(i) = icc {
                let _ = e.set_icc_profile(i);
            }
            if px.deep() {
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
        Format::Tiff => write_tiff(cur, &px, opaque, o.dpi, icc.as_deref()).map_err(|_| Error::Damaged("TIFF"))?,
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

fn write_tiff(cur: &mut Cursor<&mut Vec<u8>>, p: &PixelBuf, opaque: bool, dpi: f32, icc: Option<&[u8]>) -> tiff::TiffResult<()> {
    use tiff::encoder::{Compression, DeflateLevel, Rational, TiffEncoder, colortype::*};
    use tiff::tags::{ExtraSamples, ResolutionUnit, Tag};
    let mut t = TiffEncoder::new(cur)?.with_compression(Compression::Deflate(DeflateLevel::Balanced));
    macro_rules! write {
        ($c:ty, $extra:expr, $d:expr) => {{
            let mut i = t.new_image::<$c>(p.w, p.h)?;
            let r = || Rational { n: (dpi * 100.0).round().max(100.0) as u32, d: 100 };
            i.resolution(ResolutionUnit::Inch, r());
            if $extra {
                i.extra_samples(&[ExtraSamples::UnassociatedAlpha])?;
            }
            if let Some(b) = icc {
                i.encoder().write_tag(Tag::IccProfile, b)?;
            }
            i.write_data(&$d)
        }};
    }
    let hi = |v: Vec<u16>| -> Vec<u8> { v.iter().map(|v| (v >> 8) as u8).collect() };
    let rgb = |v: Vec<u16>| -> Vec<u16> { v.chunks_exact(4).flat_map(|c| [c[0], c[1], c[2]]).collect() };
    match (p.k.is_some(), p.deep(), opaque) {
        (true, true, _) => write!(CMYK16, false, inks(p)),
        (true, false, _) => write!(CMYK8, false, hi(inks(p))),
        (_, true, true) => write!(RGB16, false, rgb(p.to_u16())),
        (_, false, true) => write!(RGB8, false, hi(rgb(p.to_u16()))),
        // Als RGB mit Zusatzkanal, damit die Deckkraft als nicht vormultipliziert gekennzeichnet ist.
        (_, true, false) => write!(RGB16, true, p.to_u16()),
        (_, false, false) => write!(RGB8, true, p.data),
    }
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
