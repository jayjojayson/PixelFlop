//! Schreibt ein Bild als PDF-Seite, für den Druck oder zur Weitergabe.
//! CMYK und Graustufen bleiben erhalten, das Farbprofil steht in der Datei.

use super::flat::{ExportOptions, Format, prepare};
use super::{Error, Result};
use crate::buffer::PixelBuf;
use crate::color::{ColorSetup, Mode};
use flate2::{Compression, write::ZlibEncoder};
use std::io::Write;

/// Blatt in Millimetern, gemessen von links oben.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Page {
    pub paper: [f32; 2],
    /// Lage des Bildes: links, oben, Breite, Höhe.
    pub image: [f32; 4],
    /// Schnittmarken an den Ecken des Bildes.
    pub marks: bool,
}
impl Page {
    /// Blatt, das genau so groß ist wie das Bild.
    pub fn exact(w: u32, h: u32, dpi: f32) -> Page {
        let mm = |v: u32| v as f32 * 25.4 / dpi.max(1.0);
        Page { paper: [mm(w), mm(h)], image: [0.0, 0.0, mm(w), mm(h)], marks: false }
    }
}

const PT: f32 = 72.0 / 25.4;

pub fn encode(p: &PixelBuf, setup: &ColorSetup, page: &Page) -> Result<Vec<u8>> {
    let (px, profile) = prepare(p, setup, &ExportOptions { format: Format::Jpeg, transparency: false, depth: 8, ..Default::default() });
    let gray = setup.mode == Mode::Gray;
    let (n, raw): (u8, Vec<u8>) = match &px.k {
        Some(k) => (4, px.data.chunks_exact(4).zip(k.data.chunks_exact(4)).flat_map(|(c, k)| [255 - c[0], 255 - c[1], 255 - c[2], 255 - k[0]]).collect()),
        None if gray => (1, px.data.iter().step_by(4).copied().collect()),
        None => (3, px.data.chunks_exact(4).flat_map(|c| [c[0], c[1], c[2]]).collect()),
    };
    let [pw, ph] = page.paper.map(|v| v * PT);
    let [x, y, w, h] = page.image.map(|v| v * PT);
    if ![pw, ph, w, h].iter().all(|v| v.is_finite() && *v > 0.0) {
        return Err(Error::Damaged("PDF"));
    }
    // PDF zählt von unten.
    let bottom = ph - y - h;
    let mut draw = format!("q {w:.3} 0 0 {h:.3} {x:.3} {bottom:.3} cm /Im0 Do Q\n");
    if page.marks {
        draw += "0.25 w 0 G\n";
        let (a, b) = (3.0 * PT, 8.0 * PT);
        for (cx, sx) in [(x, -1.0), (x + w, 1.0)] {
            for (cy, sy) in [(bottom, -1.0), (bottom + h, 1.0)] {
                draw += &format!("{:.3} {cy:.3} m {:.3} {cy:.3} l S\n", cx + sx * a, cx + sx * b);
                draw += &format!("{cx:.3} {:.3} m {cx:.3} {:.3} l S\n", cy + sy * a, cy + sy * b);
            }
        }
    }
    let plain = ["DeviceGray", "", "DeviceRGB", "DeviceCMYK"][n as usize - 1];
    let icc = !gray && !profile.icc.is_empty();
    let space = if icc { "[/ICCBased 6 0 R]".into() } else { format!("/{plain}") };
    let stream = |dict: String, d: Vec<u8>| [format!("<< {dict} /Length {} >>\nstream\n", d.len()).into_bytes(), d, b"\nendstream".to_vec()].concat();
    let mut objs = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pw:.3} {ph:.3}] /Resources << /XObject << /Im0 5 0 R >> >> /Contents 4 0 R >>").into_bytes(),
        stream(String::new(), draw.into_bytes()),
        stream(format!("/Type /XObject /Subtype /Image /Width {} /Height {} /BitsPerComponent 8 /ColorSpace {space} /Interpolate true /Filter /FlateDecode", px.w, px.h), packed(&raw)?),
    ];
    if icc {
        objs.push(stream(format!("/N {n} /Alternate /{plain} /Filter /FlateDecode"), packed(&profile.icc)?));
    }
    Ok(file(&objs))
}
/// Gepackter Inhalt für einen Datenstrom.
pub fn packed(d: &[u8]) -> Result<Vec<u8>> {
    let mut z = ZlibEncoder::new(vec![], Compression::default());
    z.write_all(d)?;
    Ok(z.finish()?)
}
/// Setzt nummerierte Teile zu einer Datei zusammen; der erste ist der Katalog.
pub fn file(objs: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"%PDF-1.5\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut at = vec![];
    for (i, o) in objs.iter().enumerate() {
        at.push(out.len());
        out.extend(format!("{} 0 obj\n", i + 1).bytes());
        out.extend(o);
        out.extend(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).bytes());
    at.iter().for_each(|a| out.extend(format!("{a:010} 00000 n \n").bytes()));
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).bytes());
    out
}
