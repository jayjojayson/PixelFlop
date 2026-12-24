//! Bildformate ohne Ebenen.

use super::{Error, Note, Opened, Result};
use crate::buffer::{PixelBuf, Rgba};
use crate::document::{Document, Layer, size_ok};
use crate::paint::paint_over;
use image::{DynamicImage, ImageDecoder, ImageEncoder, ImageFormat, ImageReader};
use std::io::Cursor;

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
}

fn err(e: image::ImageError) -> Error {
    match e {
        image::ImageError::Unsupported(u) => Error::Unsupported(u.to_string()),
        image::ImageError::Limits(_) => Error::TooLarge,
        image::ImageError::IoError(e) if e.kind() != std::io::ErrorKind::UnexpectedEof => Error::Io(e),
        _ => Error::Damaged("Bilddaten"),
    }
}

/// Liest Pixel, dreht nach EXIF und meldet, ob dabei die Farbtiefe sank.
pub fn decode_pixels(data: &[u8], ext: &str) -> Result<(PixelBuf, bool)> {
    let mut r = ImageReader::new(Cursor::new(data));
    match image::guess_format(data).ok().or_else(|| ImageFormat::from_extension(ext)) {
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
    let i = img.into_rgba8();
    let (w, h) = i.dimensions();
    Ok((PixelBuf { w, h, data: i.into_raw() }, deep))
}

pub fn open(data: &[u8], ext: &str, name: &str) -> Result<Opened> {
    let (p, deep) = decode_pixels(data, ext)?;
    let dpi = read_dpi(data).unwrap_or(72.0);
    let doc = Document::from_layers(p.w, p.h, dpi, vec![Layer::raster(name, p, 0, 0)]);
    Ok(Opened { doc, notes: if deep { vec![Note::ReducedTo8Bit] } else { vec![] } })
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
    Ok(PixelBuf { w, h, data: data.collect() })
}
pub fn open_svg(data: &[u8], name: &str) -> Result<Document> {
    let small = render_svg(data, None)?;
    // Winzige Symbole größer rastern, sonst wären sie kaum bearbeitbar.
    let p = if small.w.max(small.h) < 512 { render_svg(data, Some(1024.0))? } else { small };
    Ok(Document::from_layers(p.w, p.h, 72.0, vec![Layer::raster(name, p, 0, 0)]))
}

pub struct ExportOptions {
    pub format: Format,
    /// Gilt für JPEG, 1 bis 100.
    pub quality: u8,
    pub transparency: bool,
    pub matte: Rgba,
    pub dpi: f32,
}

pub fn encode(p: &PixelBuf, o: &ExportOptions) -> Result<Vec<u8>> {
    let alpha = o.transparency && o.format.has_alpha();
    let mut out = Vec::new();
    let rgba;
    let px: &PixelBuf = if alpha {
        p
    } else {
        let mut q = p.clone();
        q.data.chunks_exact_mut(4).for_each(|c| {
            let r = paint_over([o.matte[0], o.matte[1], o.matte[2], 255], [c[0], c[1], c[2], c[3]], 1.0, false);
            c.copy_from_slice(&r);
        });
        rgba = q;
        &rgba
    };
    let opaque = !alpha || px.data.chunks_exact(4).all(|c| c[3] == 255);
    let rgb = || -> Vec<u8> { px.data.chunks_exact(4).flat_map(|c| [c[0], c[1], c[2]]).collect() };
    let (w, h) = (px.w, px.h);
    use image::ExtendedColorType::{Rgb8, Rgba8};
    let cur = &mut Cursor::new(&mut out);
    match o.format {
        Format::Jpeg => {
            let mut e = image::codecs::jpeg::JpegEncoder::new_with_quality(cur, o.quality.clamp(1, 100));
            e.set_pixel_density(image::codecs::jpeg::PixelDensity::dpi(o.dpi.round().clamp(1.0, 65535.0) as u16));
            e.write_image(&rgb(), w, h, Rgb8).map_err(err)?;
        }
        Format::Png => {
            use image::codecs::png::*;
            let e = PngEncoder::new_with_quality(cur, CompressionType::Default, FilterType::Adaptive);
            if opaque { e.write_image(&rgb(), w, h, Rgb8) } else { e.write_image(&px.data, w, h, Rgba8) }.map_err(err)?;
        }
        Format::WebP => image::codecs::webp::WebPEncoder::new_lossless(cur).write_image(&px.data, w, h, Rgba8).map_err(err)?,
        Format::Gif => {
            image::codecs::gif::GifEncoder::new_with_speed(cur, 5).encode(&px.data, w, h, Rgba8).map_err(err)?;
        }
        Format::Ico => {
            let k = 256.0 / w.max(h) as f32;
            let q = if k < 1.0 {
                crate::transform::resample(px, ((w as f32 * k) as u32).max(1), ((h as f32 * k) as u32).max(1), crate::transform::Resample::Lanczos)
            } else {
                px.clone()
            };
            image::codecs::ico::IcoEncoder::new(cur).write_image(&q.data, q.w, q.h, Rgba8).map_err(err)?;
        }
        f => {
            let fmt = match f {
                Format::Tiff => ImageFormat::Tiff,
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
