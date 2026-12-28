//! Rohdaten von Kameras. Das Lesen der Herstellerformate übernimmt `rawler`, Farbe und Entwicklung rechnen wir selbst.

use super::{Error, Result};
use crate::area::Recipe;
use crate::buffer::{PixelBuf, lumaf};
use crate::color::{decode_srgb, encode_srgb};
use crate::document::{Document, Layer, size_ok};
use crate::meta::{FileInfo, Shot};
use crate::photo;
use rawler::imgop::develop::{Intermediate, ProcessingStep, RawDevelop};
use rawler::imgop::xyz::Illuminant;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

pub const EXT: &[&str] = &[
    "dng", "cr2", "cr3", "crw", "nef", "nrw", "arw", "srf", "sr2", "raf", "rw2", "orf", "ori", "pef", "srw", "raw", "rwl", "3fr", "fff", "iiq", "erf", "mef", "mos", "mrw", "dcr", "dcs", "kdc", "x3f",
    "ari", "crm",
];

pub fn is_raw(data: &[u8], ext: &str) -> bool {
    EXT.contains(&ext) || data.starts_with(b"FUJIFILMCCD-RAW") || data.get(4..11) == Some(b"ftypcrx") || data.starts_with(b"II") && data.get(8..10) == Some(b"CR")
}

/// Liest die Aufnahme als Bild mit 32 Bit. Helle Stellen über Weiß bleiben erhalten.
pub fn decode(data: &[u8]) -> Result<PixelBuf> {
    // Unbekannte Kameras lassen die Bibliothek mitunter abbrechen.
    match catch_unwind(AssertUnwindSafe(|| read(data))) {
        Ok(r) => r,
        Err(_) => Err(Error::Unsupported("RAW".into())),
    }
}

/// Lässt `f` mit dem passenden Leser arbeiten; Abstürze der Bibliothek werden zu „nichts“.
fn with<T>(data: &[u8], f: impl FnOnce(&dyn rawler::decoders::Decoder, &rawler::rawsource::RawSource) -> Option<T>) -> Option<T> {
    catch_unwind(AssertUnwindSafe(|| {
        let src = rawler::rawsource::RawSource::new_from_shared_vec(Arc::new(data.to_vec()));
        let dec = rawler::get_decoder(&src).ok()?;
        f(&*dec, &src)
    }))
    .ok()
    .flatten()
}
/// Vorschau, die die Kamera in die Datei gelegt hat, schon richtig gedreht.
pub fn preview(data: &[u8]) -> Option<PixelBuf> {
    with(data, |d, s| {
        let p = Default::default();
        let turn = d.raw_metadata(s, &p).ok().and_then(|m| m.exif.orientation).unwrap_or(1);
        let i = [d.preview_image(s, &p), d.full_image(s, &p), d.thumbnail_image(s, &p)].into_iter().find_map(|i| i.ok().flatten())?;
        let i = i.to_rgba8();
        Some(turned(PixelBuf::from_raw(i.width(), i.height(), i.into_raw())?, turn))
    })
}
/// Aufnahmedaten, auch aus Formaten ohne gewöhnliches EXIF.
pub fn info(data: &[u8]) -> FileInfo {
    let mut o = crate::meta::read(data);
    if o.shot.as_ref().is_some_and(|s| !s.taken.is_empty() && s.time > 0.0) {
        return o;
    }
    let got = with(data, |d, s| {
        let m = d.raw_metadata(s, &Default::default()).ok()?;
        let e = m.exif;
        let q = |r: Option<rawler::formats::tiff::Rational>| r.filter(|r| r.d != 0).map_or(0.0, |r| r.n as f64 / r.d as f64);
        Some(Shot {
            make: m.make,
            model: m.model,
            lens: e.lens_model.unwrap_or_default(),
            taken: e.date_time_original.or(e.create_date).unwrap_or_default(),
            time: q(e.exposure_time),
            aperture: q(e.fnumber),
            iso: e.iso_speed_ratings.map(u32::from).or(e.iso_speed).unwrap_or(0),
            focal: q(e.focal_length),
            place: None,
        })
    });
    if let Some(mut s) = got {
        s.place = o.shot.take().and_then(|s| s.place);
        o.shot = Some(Box::new(s));
    }
    o
}

/// Startwerte für den Entwickler, die Helligkeit richtet sich nach der Aufnahme.
pub fn start_values(p: &PixelBuf) -> Vec<f32> {
    let mut v = photo::raw_defaults();
    let n = (p.w * p.h) as usize;
    let mut l: Vec<f32> = (0..n).step_by((n / 40000).max(1)).map(|i| decode_srgb(lumaf(p.at(i * 4)) / 255.0)).collect();
    l.sort_by(f32::total_cmp);
    let top = l.get(l.len() * 98 / 100).copied().unwrap_or(1.0).max(1e-4);
    v[photo::EXPOSURE] = ((0.8 / top).log2().clamp(0.0, 2.0) * 20.0).round() / 20.0;
    v
}

/// Entwickeltes Bild als Dokument mit 16 Bit.
pub fn document(p: &PixelBuf, r: &Recipe, name: &str) -> Result<Document> {
    let mut o = r.develop(p);
    o.set_depth(16);
    let mut d = Document::from_layers(o.w, o.h, 300.0, vec![Layer::raster(name, o, 0, 0)]);
    d.depth = 16;
    d.settle();
    Ok(d)
}

fn read(data: &[u8]) -> Result<PixelBuf> {
    let fail = |e: rawler::RawlerError| Error::Unsupported(format!("RAW: {e}"));
    let src = rawler::rawsource::RawSource::new_from_shared_vec(Arc::new(data.to_vec()));
    let params = Default::default();
    let dec = rawler::get_decoder(&src).map_err(fail)?;
    let raw = dec.raw_image(&src, &params, false).map_err(fail)?;
    let turn = dec.raw_metadata(&src, &params).ok().and_then(|m| m.exif.orientation).unwrap_or(1);
    let mut steps = vec![ProcessingStep::Rescale, ProcessingStep::Demosaic, ProcessingStep::FujiRotate, ProcessingStep::CropDefault];
    if raw.fuji_rotation_width.is_none() {
        steps.push(ProcessingStep::CropActiveArea);
    }
    let img = RawDevelop::new_with(&steps).develop_intermediate(&raw).map_err(fail)?;
    let wb = if raw.wb_coeffs[..3].iter().all(|v| v.is_finite() && *v > 0.0) { raw.wb_coeffs } else { [1.0; 4] };
    let low = wb[0].min(wb[1]).min(wb[2]);
    let mut wb = wb.map(|v| if v.is_finite() && v > 0.0 { v / low } else { wb[1] / low });
    let matrix = [Illuminant::D65, Illuminant::Daylight, Illuminant::D55, Illuminant::D50, Illuminant::D75, Illuminant::Flash, Illuminant::B, Illuminant::C, Illuminant::A];
    let matrix = raw.color_matrix_find_first(matrix).map(|m| m.1).or_else(|| raw.color_matrix.values().next().cloned()).unwrap_or_default();
    let d = img.dim();
    let (w, h) = (d.w as u32, d.h as u32);
    if !size_ok(w, h) {
        return Err(Error::TooLarge);
    }
    let mut p = PixelBuf::new(w, h);
    p.set_depth(32);
    let put = |v: [f32; 3]| [encode_srgb(v[0].max(0.0)) * 255.0, encode_srgb(v[1].max(0.0)) * 255.0, encode_srgb(v[2].max(0.0)) * 255.0, 255.0];
    match img {
        Intermediate::Monochrome(m) => p.rows(|y, r| (0..r.len()).for_each(|x| r.put(x, put([m.data[y * d.w + x]; 3])))),
        Intermediate::ThreeColor(m) => {
            wb[3] = 0.0;
            let to = to_srgb::<3>(&matrix);
            p.rows(|y, r| (0..r.len()).for_each(|x| r.put(x, put(colored(&m.data[y * d.w + x], &wb, &to)))));
        }
        Intermediate::FourColor(m) => {
            let to = to_srgb::<4>(&matrix);
            p.rows(|y, r| (0..r.len()).for_each(|x| r.put(x, put(colored(&m.data[y * d.w + x], &wb, &to)))));
        }
    }
    Ok(turned(p, turn))
}
/// Dreht nach der Angabe der Kamera.
fn turned(p: PixelBuf, turn: u16) -> PixelBuf {
    use image::metadata::Orientation::*;
    match image::metadata::Orientation::from_exif(turn as u8).unwrap_or(NoTransforms) {
        NoTransforms => p,
        Rotate90 => p.rot90(),
        Rotate180 => p.rot90().rot90(),
        Rotate270 => p.rot90().rot90().rot90(),
        FlipHorizontal => p.flip_h(),
        FlipVertical => p.flip_v(),
        Rotate90FlipH => p.rot90().flip_h(),
        Rotate270FlipH => p.rot90().rot90().rot90().flip_h(),
    }
}

/// Kamerawerte weißabgleichen und umrechnen. Ausgebrannte Stellen werden neutral statt rosa.
fn colored<const N: usize>(c: &[f32; N], wb: &[f32; 4], to: &[[f32; N]; 3]) -> [f32; 3] {
    let v: [f32; N] = std::array::from_fn(|i| c[i] * wb[i]);
    let o: [f32; 3] = std::array::from_fn(|i| (0..N).map(|k| to[i][k] * v[k]).sum());
    let burnt = ((c.iter().copied().fold(0.0, f32::max) - 0.92) / 0.07).clamp(0.0, 1.0);
    let top = v.iter().copied().fold(0.0, f32::max);
    o.map(|x| x + (top - x) * burnt)
}

/// Matrix von Kamerafarben nach linearem sRGB. Neutrales bleibt dabei neutral.
fn to_srgb<const N: usize>(xyz_to_cam: &[f32]) -> [[f32; N]; 3] {
    const XYZ: [[f64; 3]; 3] = [[0.4124564, 0.3575761, 0.1804375], [0.2126729, 0.7151522, 0.0721750], [0.0193339, 0.1191920, 0.9503041]];
    let plain = || std::array::from_fn(|i| std::array::from_fn(|k| if N == 4 && i == 1 && (k == 1 || k == 3) { 0.5 } else { f32::from(u8::from(i == k)) }));
    if xyz_to_cam.len() < N * 3 {
        return plain();
    }
    let mut m = [[0f64; 3]; N];
    for (i, row) in m.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            *v = (0..3).map(|k| xyz_to_cam[i * 3 + k] as f64 * XYZ[k][j]).sum();
        }
        let s: f64 = row.iter().sum();
        if s.abs() < 1e-6 {
            return plain();
        }
        row.iter_mut().for_each(|v| *v /= s);
    }
    // Pseudoinverse (MᵀM)⁻¹Mᵀ.
    let q: [[f64; 3]; 3] = std::array::from_fn(|i| std::array::from_fn(|j| (0..N).map(|k| m[k][i] * m[k][j]).sum()));
    let cof = |r: usize, c: usize| {
        let (a, b, d, e) = ((r + 1) % 3, (r + 2) % 3, (c + 1) % 3, (c + 2) % 3);
        q[a][d] * q[b][e] - q[a][e] * q[b][d]
    };
    let det: f64 = (0..3).map(|c| q[0][c] * cof(0, c)).sum();
    if det.abs() < 1e-9 {
        return plain();
    }
    std::array::from_fn(|i| std::array::from_fn(|k| ((0..3).map(|j| cof(j, i) / det * m[k][j]).sum::<f64>()) as f32))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    include!("../../tests/common/dng.rs");

    #[test]
    fn reads_colors_orientation_and_highlights() {
        let f = dng(120, 80, 1, |x, _| if x < 40 { [0.2, 0.2, 0.2] } else if x < 80 { [0.4, 0.1, 0.05] } else { [2.0, 2.0, 2.0] });
        let p = decode(&f).unwrap();
        assert_eq!((p.w, p.h, p.depth()), (120, 80, 32));
        let near = |x: i32, want: [f32; 3]| {
            let c = p.px(x, 40);
            (0..3).for_each(|i| assert!((decode_srgb(c[i] / 255.0) - want[i]).abs() < 0.012, "{x}: {c:?}"));
        };
        near(20, [0.2; 3]);
        near(60, [0.4, 0.1, 0.05]);
        let c = p.px(100, 40);
        assert!(c[0] > 255.0 && (c[0] - c[1]).abs() < 1.0 && (c[1] - c[2]).abs() < 1.0, "{c:?}");
        let p = decode(&dng(120, 80, 6, |x, _| [if x < 60 { 0.1 } else { 0.8 }; 3])).unwrap();
        assert_eq!((p.w, p.h), (80, 120));
        assert!(p.get(40, 20)[1] < p.get(40, 100)[1]);
        // Kaputte Dateien melden einen Fehler, statt das Programm mitzureißen.
        assert!(decode(&f[..200]).is_err() && decode(b"nichts").is_err());
        let d = crate::io::open_bytes(&f, "dng", "a").unwrap().doc;
        assert_eq!((d.width, d.depth), (120, 16));
    }
}
