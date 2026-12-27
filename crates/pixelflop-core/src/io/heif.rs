//! HEIC, HEIF und AVIF. Die Bilddaten entpackt das System, siehe `pixelflop_sys::heif`. Was daneben in der Datei steht,
//! liest dieses Modul selbst: Größe, Drehung, Farben und Angaben zur Aufnahme.

use super::flat::Raster;
use super::{Error, Result};
use crate::buffer::PixelBuf;
use crate::color::{self, Mode, Profile};
use crate::document::size_ok;
use pixelflop_sys::heif as os;
use std::sync::Arc;

pub const EXT: &[&str] = &["heic", "heif", "hif", "avif"];

/// Eine Drehung oder Spiegelung auf dem Weg vom gespeicherten zum aufrechten Bild.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Turn {
    /// Viertel gegen den Uhrzeigersinn
    Left(u8),
    /// Oben und unten tauschen
    Rows,
    /// Links und rechts tauschen
    Columns,
}
/// Was über das Hauptbild in der Datei steht.
#[derive(Default)]
pub struct Head<'a> {
    /// Größe, wie sie gespeichert ist, vor dem Drehen
    size: Option<(u32, u32)>,
    turns: Vec<Turn>,
    icc: Option<&'a [u8]>,
    /// Kennzahl der Grundfarben, falls kein Profil beiliegt
    primaries: u16,
    /// Block mit den Aufnahmedaten, beginnt mit dem TIFF-Kopf
    pub exif: Option<&'a [u8]>,
    pub xmp: Option<&'a [u8]>,
}

pub fn is(d: &[u8]) -> bool {
    const BRANDS: [&[u8]; 10] = [b"heic", b"heix", b"hevc", b"hevx", b"heim", b"heis", b"avif", b"avis", b"mif1", b"msf1"];
    if d.get(4..8) != Some(b"ftyp") {
        return false;
    }
    let n = be(d, 4).clamp(16, 256).min(d.len());
    d.get(8..n).is_some_and(|b| b.chunks_exact(4).enumerate().any(|(i, c)| i != 1 && BRANDS.contains(&c)))
}

/// Zahl aus den ersten `n` Bytes; fehlende zählen als null.
fn be(d: &[u8], n: usize) -> usize {
    (0..n).fold(0usize, |a, i| a << 8 | usize::from(d.get(i).copied().unwrap_or(0)))
}
/// Nacheinander gelesene Zahlen.
struct Cur<'a>(&'a [u8]);
impl<'a> Cur<'a> {
    fn n(&mut self, n: usize) -> Option<usize> {
        self.take(n).map(|b| be(b, n))
    }
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }
}
/// Kästen hintereinander: Art und Inhalt.
fn boxes(mut d: &[u8]) -> Vec<(&[u8], &[u8])> {
    let mut v = vec![];
    while d.len() >= 8 {
        let (n, head) = match be(d, 4) {
            0 => (d.len(), 8),
            1 => (be(d.get(8..).unwrap_or(&[]), 8), 16),
            n => (n, 8),
        };
        if n < head || n > d.len() {
            break;
        }
        v.push((&d[4..8], &d[head..n]));
        d = &d[n..];
    }
    v
}
fn child<'a>(d: &'a [u8], kind: &[u8]) -> Option<&'a [u8]> {
    boxes(d).into_iter().find(|b| b.0 == kind).map(|b| b.1)
}

pub fn head(d: &[u8]) -> Head<'_> {
    let mut h = Head::default();
    let Some(meta) = child(d, b"meta").and_then(|m| m.get(4..)) else { return h };
    let main = child(meta, b"pitm").map_or(0, |b| be(b.get(4..).unwrap_or(&[]), if b.first() == Some(&0) { 2 } else { 4 }));
    if let Some(p) = child(meta, b"iprp") {
        props(p, main, &mut h);
    }
    for (id, kind) in child(meta, b"iinf").map(items).unwrap_or_default() {
        let get = || place(d, meta, id);
        match kind {
            Kind::Exif if h.exif.is_none() => {
                // Davor steht, wie weit es bis zum TIFF-Kopf ist.
                h.exif = get().and_then(|b| b.get(4usize.checked_add(be(b, 4))?..));
            }
            Kind::Xmp if h.xmp.is_none() => h.xmp = get(),
            _ => {}
        }
    }
    h
}
fn props<'a>(p: &'a [u8], main: usize, h: &mut Head<'a>) {
    let all = child(p, b"ipco").map(boxes).unwrap_or_default();
    let list = boxes(p).into_iter().filter(|b| b.0 == b"ipma").find_map(|b| owned(b.1, main)).unwrap_or_default();
    for (kind, b) in list.into_iter().filter_map(|i| all.get(i.checked_sub(1)?)) {
        match *kind {
            b"ispe" => h.size = Some((be(b.get(4..).unwrap_or(&[]), 4) as u32, be(b.get(8..).unwrap_or(&[]), 4) as u32)),
            b"irot" => h.turns.push(Turn::Left(b.first().map_or(0, |v| v & 3))),
            b"imir" => h.turns.push(if b.first().is_some_and(|v| v & 1 == 1) { Turn::Columns } else { Turn::Rows }),
            b"colr" => match b.get(..4) {
                Some(b"prof" | b"rICC") => h.icc = b.get(4..),
                Some(b"nclx") => h.primaries = be(b.get(4..).unwrap_or(&[]), 2) as u16,
                _ => {}
            },
            _ => {}
        }
    }
}
/// Nummern der Eigenschaften eines Bildes.
fn owned(b: &[u8], id: usize) -> Option<Vec<usize>> {
    let (v, wide) = (*b.first()?, b.get(3)? & 1 == 1);
    let mut c = Cur(b.get(4..)?);
    for _ in 0..c.n(4)? {
        let i = c.n(if v < 1 { 2 } else { 4 })?;
        let n = c.n(1)?;
        let l: Option<Vec<usize>> = (0..n).map(|_| if wide { c.n(2).map(|v| v & 0x7fff) } else { c.n(1).map(|v| v & 0x7f) }).collect();
        let l = l?;
        if i == id {
            return Some(l);
        }
    }
    None
}
#[derive(PartialEq)]
enum Kind {
    Exif,
    Xmp,
    Other,
}
fn items(b: &[u8]) -> Vec<(usize, Kind)> {
    let skip = if b.first() == Some(&0) { 6 } else { 8 };
    let one = |b: &[u8]| {
        let v = *b.first()?;
        let mut c = Cur(b.get(4..)?);
        let id = c.n(if v < 3 { 2 } else { 4 })?;
        c.n(2)?;
        let kind = c.take(4).filter(|_| v >= 2)?;
        // Hinter dem Namen steht die genaue Art.
        let mime = c.0.split(|v| *v == 0).nth(1);
        Some((id, if kind == b"Exif" { Kind::Exif } else if kind == b"mime" && mime == Some(b"application/rdf+xml") { Kind::Xmp } else { Kind::Other }))
    };
    boxes(b.get(skip..).unwrap_or(&[])).into_iter().filter(|b| b.0 == b"infe").filter_map(|b| one(b.1)).collect()
}
/// Inhalt eines Eintrags, wenn er am Stück in der Datei liegt.
fn place<'a>(d: &'a [u8], meta: &'a [u8], id: usize) -> Option<&'a [u8]> {
    let b = child(meta, b"iloc")?;
    let v = *b.first()?;
    let mut c = Cur(b.get(4..)?);
    let s = c.n(2)?;
    let (off, len, base, index) = (s >> 12, s >> 8 & 15, s >> 4 & 15, if v > 0 { s & 15 } else { 0 });
    let wide = if v < 2 { 2 } else { 4 };
    for _ in 0..c.n(wide)? {
        let i = c.n(wide)?;
        let from = if v > 0 { c.n(2)? & 15 } else { 0 };
        c.n(2)?;
        let start = c.n(base)?;
        let n = c.n(2)?;
        let mut first = None;
        for _ in 0..n {
            c.n(index)?;
            let at = (c.n(off)?, c.n(len)?);
            first.get_or_insert(at);
        }
        if i == id && n == 1 {
            let (o, l) = first?;
            let src = match from {
                0 => d,
                1 => child(meta, b"idat")?,
                _ => return None,
            };
            let a = start.checked_add(o)?;
            return src.get(a..a.checked_add(l)?);
        }
    }
    None
}

fn fail(e: os::Fail) -> Error {
    match e {
        os::Fail::Missing => Error::NoHeif,
        os::Fail::Damaged => Error::Damaged("HEIF"),
    }
}
pub fn decode(d: &[u8]) -> Result<Raster> {
    let h = head(d);
    if h.size.is_some_and(|(w, h)| !size_ok(w, h)) {
        return Err(Error::TooLarge);
    }
    let bad = || Error::Damaged("HEIF");
    let (mut p, icc, mut done) = match os::read(d).map_err(fail)? {
        os::Got::Pixels { w, h, px, icc, upright } => {
            let p = match px {
                os::Px::Eight(v) => PixelBuf::from_raw(w, h, v),
                os::Px::Sixteen(v) => PixelBuf::from_u16(w, h, &v),
            };
            (p.ok_or_else(bad)?, icc.as_deref().and_then(Profile::parse), upright)
        }
        // Hilfsprogramme liefern ein PNG, schon aufrecht.
        os::Got::Png(v) => {
            let r = super::flat::decode_pixels(&v, "png")?;
            (r.pixels, r.profile, true)
        }
    };
    if !size_ok(p.w, p.h) {
        return Err(Error::TooLarge);
    }
    let across = h.turns.iter().filter(|t| matches!(t, Turn::Left(1 | 3))).count() % 2 == 1;
    if let Some((w, h)) = h.size.filter(|(w, h)| across && w != h) {
        // Hier verrät die Größe, ob das System schon gedreht hat.
        done = if (p.w, p.h) == (h, w) { true } else if (p.w, p.h) == (w, h) { false } else { done };
    }
    if !done {
        for t in &h.turns {
            p = match t {
                Turn::Left(n) => (0..(4 - n) % 4).fold(p, |p, _| p.rot90()),
                Turn::Rows => p.flip_v(),
                Turn::Columns => p.flip_h(),
            };
        }
    }
    let named = |n: &str| color::builtins().into_iter().find(|p| p.name == n);
    let profile: Option<Arc<Profile>> = icc.or_else(|| h.icc.and_then(Profile::parse)).or_else(|| match h.primaries {
        9 => named("Rec. 2020"),
        11 | 12 => named("Display P3"),
        _ => None,
    });
    Ok(Raster { pixels: p, mode: Mode::Rgb, profile: profile.filter(|p| p.mode == Mode::Rgb) })
}

pub fn can_write() -> bool {
    os::can_write()
}
/// Schreibt HEIC. `like` ist ein kleines JPEG, dessen Angaben übernommen werden.
pub fn encode(p: &PixelBuf, icc: Option<&[u8]>, quality: u8, like: &[u8]) -> Result<Vec<u8>> {
    os::write(p.w, p.h, &p.data, icc, f64::from(quality) / 100.0, like).map_err(fail)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::ColorSetup;
    use crate::io::flat::{self, ExportOptions, Format};

    fn bx(kind: &[u8], b: &[u8]) -> Vec<u8> {
        [&(b.len() as u32 + 8).to_be_bytes(), kind, b].concat()
    }
    /// Rahmen einer Datei ohne Bilddaten
    fn shell() -> Vec<u8> {
        let ipco = [bx(b"ispe", &[0, 0, 0, 0, 0, 0, 0, 40, 0, 0, 0, 30]), bx(b"irot", &[3]), bx(b"colr", b"nclx\0\x0c\0\x0d\0\x06\x80"), bx(b"imir", &[1])].concat();
        let iprp = [bx(b"ipco", &ipco), bx(b"ipma", &[0, 0, 0, 0, 0, 0, 0, 1, 0, 1, 4, 1, 3, 0x82, 0x84])].concat();
        let infe = |id: u8, t: &[u8]| bx(b"infe", &[&[2, 0, 0, 0, 0, id, 0, 0], t].concat());
        let iinf = [&[0, 0, 0, 0, 0, 3][..], &infe(1, b"hvc1\0"), &infe(2, b"Exif\0"), &infe(3, b"mime\0application/rdf+xml\0")].concat();
        // Beide Texte liegen im Kasten „idat“.
        let iloc = [&[1, 0, 0, 0, 0x44, 0, 0, 2][..], &[0, 2, 0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 14], &[0, 3, 0, 1, 0, 0, 0, 1, 0, 0, 0, 14, 0, 0, 0, 5]].concat();
        let meta = [&[0; 4][..], &bx(b"pitm", &[0, 0, 0, 0, 0, 1]), &bx(b"iinf", &iinf), &bx(b"iloc", &iloc), &bx(b"iprp", &iprp), &bx(b"idat", b"\0\0\0\x06Exif\0\0MM\0*<xmp>")].concat();
        [bx(b"ftyp", b"heic\0\0\0\0mif1"), bx(b"meta", &meta)].concat()
    }
    #[test]
    fn the_frame_tells_size_turn_and_colors() {
        let d = shell();
        assert!(is(&d) && !is(b"\0\0\0\x18ftypisom\0\0\0\0mp42") && !is(b"\0\0\0\x18ftypcrx "));
        let h = head(&d);
        assert_eq!((h.size, h.primaries, h.turns.as_slice()), (Some((40, 30)), 12, &[Turn::Left(3), Turn::Columns][..]));
        assert_eq!((h.exif, h.xmp), (Some(&b"MM\0*"[..]), Some(&b"<xmp>"[..])));
        for n in 0..d.len() {
            head(&d[..n]);
            for x in [1, 0x7f, 0xff] {
                let mut v = d.clone();
                v[n] ^= x;
                head(&v);
            }
        }
    }
    #[test]
    fn heic_returns_upright_with_its_colors() {
        if !can_write() {
            eprintln!("Dieses System schreibt kein HEIC.");
            return;
        }
        let px: Vec<u8> = (0..60u32).flat_map(|y| (0..100u32).flat_map(move |x| if y < 30 { [230, 40, 30, 255] } else if x < 50 { [20, 180, 60, 255] } else { [30, 60, 220, 255] })).collect();
        let p = PixelBuf::from_raw(100, 60, px).unwrap();
        let c = ColorSetup { profile: color::builtins().into_iter().find(|p| p.name == "Display P3"), ..Default::default() };
        let info = crate::meta::FileInfo { title: "Blaue Stunde".into(), shot: Some(Box::new(crate::meta::Shot { model: "X 1".into(), iso: 400, ..Default::default() })), ..Default::default() };
        let v = flat::encode(&p, &c, &ExportOptions { format: Format::Heic, quality: 95, info, ..Default::default() }).unwrap();
        assert!(is(&v));
        let near = |d: &PixelBuf, x, y, want: [u8; 3]| {
            let g = d.px(x, y);
            assert!((0..3).all(|i| (g[i] - f32::from(want[i])).abs() < 14.0), "{x} {y}: {g:?} statt {want:?}");
        };
        let o = crate::io::open_bytes(&v, "heic", "x").unwrap().doc;
        assert_eq!((o.width, o.height, o.color.profile().name.as_str()), (100, 60, "Display P3"));
        assert_eq!((o.info.title.as_str(), o.info.shot.as_ref().unwrap().iso), ("Blaue Stunde", 400));
        let q = &o.layers[0].pixels;
        near(q, 20, 10, [230, 40, 30]);
        near(q, 20, 50, [20, 180, 60]);
        near(q, 80, 50, [30, 60, 220]);
        // Jede Lage, wie sie Handys ablegen
        let small = |c: &PixelBuf| [c.px(8, 8), c.px(c.w as i32 - 8, 8), c.px(8, c.h as i32 - 8), c.px(c.w as i32 - 8, c.h as i32 - 8)];
        for turn in 1..=8u8 {
            let v = os::write_turned(100, 60, &p.data, turn).unwrap();
            let want = match turn {
                1 => p.clone(),
                2 => p.flip_h(),
                3 => p.rot90().rot90(),
                4 => p.flip_v(),
                5 => p.rot90().flip_h(),
                6 => p.rot90(),
                7 => p.rot90().rot90().rot90().flip_h(),
                _ => p.rot90().rot90().rot90(),
            };
            let got = decode(&v).unwrap().pixels;
            assert_eq!((got.w, got.h), (want.w, want.h), "{turn} {:?}", head(&v).turns);
            for (a, b) in small(&got).iter().zip(small(&want)) {
                assert!((0..3).all(|i| (a[i] - b[i]).abs() < 24.0), "{turn} {:?}: {a:?} statt {b:?}", head(&v).turns);
            }
        }
        assert!(decode(&v[..v.len() / 2]).is_err() || cfg!(target_os = "macos"));
        assert!(decode(&shell()).is_err());
    }
}
