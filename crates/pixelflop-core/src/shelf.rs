//! Fotos verwalten: Vorschau und Angaben lesen, Marken neben den Originalen ablegen, suchen,
//! Serien erkennen und umbenennen. Die Fotos selbst bleiben dabei unberührt.

use crate::area::Recipe;
use crate::buffer::{PixelBuf, lumaf};
use crate::color::{self, Intent, Mode};
use crate::compose::Compositor;
use crate::io::{self, Result, flat, raw, write_atomic};
use crate::meta::{self, FileInfo, Shot, Side};
use crate::photo;
use crate::transform::{Resample, resample};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub fn is_raw(p: &Path) -> bool {
    raw::EXT.contains(&io::extension(p).as_str())
}

// ---- Begleitdateien ----

fn beside(p: &Path, end: &str) -> PathBuf {
    let mut n = p.file_name().unwrap_or_default().to_os_string();
    n.push(end);
    p.with_file_name(n)
}
/// Orte, an denen Angaben zu einem Foto liegen können. Der eigene steht vorn.
fn places(p: &Path) -> [PathBuf; 3] {
    [beside(p, ".pixelflop.xmp"), beside(p, ".xmp"), p.with_extension("xmp")]
}
/// Liest die Begleitdatei eines Fotos.
pub fn side(p: &Path) -> Option<Side> {
    places(p).iter().find_map(|f| std::fs::read(f).ok().and_then(|b| meta::side(&b)))
}
/// Schreibt die Begleitdatei. Dateien anderer Programme bleiben stehen, unsere liegt dann daneben.
pub fn set_side(p: &Path, s: &Side) -> Result<()> {
    let [own, plain, _] = places(p);
    let foreign = std::fs::read(&plain).is_ok_and(|b| !meta::side(&b).is_some_and(|s| s.own));
    write_atomic(if foreign || own.exists() { &own } else { &plain }, s.to_xmp().as_bytes())
}
/// Entfernt unsere Begleitdatei; danach gilt wieder, was im Foto steht.
pub fn clear_side(p: &Path) {
    let [own, plain, _] = places(p);
    for f in [own, plain] {
        if std::fs::read(&f).is_ok_and(|b| meta::side(&b).is_some_and(|s| s.own)) {
            let _ = std::fs::remove_file(f);
        }
    }
}
/// Begleitdateien und Ebenen, die nur zu diesem Foto gehören.
pub fn belongings(p: &Path) -> Vec<PathBuf> {
    followers(p, p).into_iter().map(|f| f.0).collect()
}
/// Unsere und fremde Begleitdateien, die genau zu diesem Foto gehören, und ihr Name neben `to`.
fn followers(p: &Path, to: &Path) -> Vec<(PathBuf, PathBuf)> {
    let [a, b, _] = places(p);
    let mut v = vec![(a, beside(to, ".pixelflop.xmp")), (b, beside(to, ".xmp"))];
    if is_copy(p) && layers(p) != p {
        let from = layers(p);
        let to = to.with_extension(from.extension().unwrap_or_default());
        v.push((from, to));
    }
    v.retain(|f| f.0.exists());
    v
}

// ---- Geänderte Fassungen ----

/// Anhang am Namen einer Fassung, die in der Bildbearbeitung entstanden ist.
pub const COPY: &str = "_changed_copy";

fn stem(p: &Path) -> String {
    p.file_stem().unwrap_or_default().to_string_lossy().into_owned()
}
/// Name des Originals und Rest hinter dem Anhang, etwa `-2`.
fn copied(stem: &str) -> Option<(&str, &str)> {
    let (a, n) = stem.rsplit_once(COPY)?;
    let nr = |n: &str| n.strip_prefix('-').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    (!a.is_empty() && (n.is_empty() || nr(n))).then_some((a, n))
}
pub fn is_copy(p: &Path) -> bool {
    copied(&stem(p)).is_some()
}
/// Datei mit den Ebenen einer geänderten Fassung. Sie liegt daneben und heißt genauso.
pub fn layers(copy: &Path) -> PathBuf {
    if io::is_own(copy) {
        return copy.into();
    }
    let (new, old) = (copy.with_extension(io::OWN), copy.with_extension(io::OWN_OLD));
    if !new.exists() && old.exists() { old } else { new }
}
/// Das passende Original unter mehreren Dateien gleichen Namens: erst dieselbe Endung, dann Kameradateien.
fn best<'a>(copy: &Path, list: impl Iterator<Item = &'a PathBuf>) -> Option<&'a PathBuf> {
    let ext = io::extension(copy);
    list.min_by_key(|p| (io::extension(p) != ext, !is_raw(p), (*p).clone()))
}
fn siblings(p: &Path) -> Vec<PathBuf> {
    let dir = p.parent().map(std::fs::read_dir);
    dir.into_iter().flatten().flatten().flatten().map(|e| e.path()).filter(|f| io::OPEN_EXT.contains(&io::extension(f).as_str())).collect()
}
/// Original einer geänderten Fassung, sofern es noch daneben liegt.
pub fn origin(copy: &Path) -> Option<PathBuf> {
    let s = stem(copy);
    let (a, _) = copied(&s)?;
    let v: Vec<PathBuf> = siblings(copy).into_iter().filter(|f| stem(f) == a).collect();
    best(copy, v.iter()).cloned()
}
/// Fertiges Bild zu einer Datei mit Ebenen.
pub fn flat_of(layers: &Path) -> Option<PathBuf> {
    let s = stem(layers);
    siblings(layers).into_iter().find(|f| f != layers && !io::is_own(f) && stem(f) == s)
}
/// Freier Name für eine neue geänderte Fassung. Formate, die sich nicht gut schreiben lassen, werden zu JPEG oder PNG.
pub fn copy_name(orig: &Path) -> PathBuf {
    let own = io::extension(orig);
    let ext = match own.as_str() {
        "png" | "webp" | "tif" | "tiff" | "bmp" | "tga" | "qoi" | "jpg" | "jpeg" | "psd" | "psb" => own.as_str(),
        io::OWN | io::OWN_OLD => io::OWN,
        "heic" if flat::Format::here().any(|f| f == flat::Format::Heic) => "heic",
        "gif" | "svg" | "ico" | "ora" | "kra" | "xcf" | "pdn" => "png",
        "exr" | "hdr" => "exr",
        _ => "jpg",
    };
    let s = stem(orig);
    let taken: HashSet<String> = siblings(orig).iter().map(|f| stem(f).to_lowercase()).collect();
    let name = (1..).map(|i| if i == 1 { format!("{s}{COPY}") } else { format!("{s}{COPY}-{i}") }).find(|n| !taken.contains(&n.to_lowercase())).unwrap_or_default();
    orig.with_file_name(format!("{name}.{ext}"))
}
/// Geänderte Fassungen und ihre Originale, beide aus der Liste.
pub fn pairs(list: &[Photo]) -> HashMap<PathBuf, PathBuf> {
    let mut by: HashMap<(Option<&Path>, String), Vec<&PathBuf>> = HashMap::new();
    for p in list {
        by.entry((p.path.parent(), stem(&p.path))).or_default().push(&p.path);
    }
    let of = |p: &PathBuf| {
        let s = stem(p);
        let v = by.get(&(p.parent(), copied(&s)?.0.to_string()))?;
        best(p, v.iter().copied()).cloned()
    };
    list.iter().filter_map(|p| Some((p.path.clone(), of(&p.path)?))).collect()
}
/// Stellt jede geänderte Fassung gleich hinter ihr Original.
pub fn together(v: &mut Vec<Photo>, pairs: &HashMap<PathBuf, PathBuf>) {
    let (mut copies, rest): (Vec<Photo>, Vec<Photo>) = std::mem::take(v).into_iter().partition(|p| pairs.contains_key(&p.path));
    copies.sort_by(|a, b| natural(&a.name(), &b.name()));
    let mut by: HashMap<&PathBuf, Vec<Photo>> = HashMap::new();
    copies.into_iter().for_each(|c| by.entry(&pairs[&c.path]).or_default().push(c));
    // Auch eine Fassung kann selbst wieder Original sein, daher von vorn nach hinten.
    let mut todo: Vec<Photo> = rest.into_iter().rev().collect();
    while let Some(p) = todo.pop() {
        todo.extend(by.remove(&p.path).into_iter().flatten().rev());
        v.push(p);
    }
}

// ---- Ansehen ----

/// Was sich aus der Datei selbst ergibt; lässt sich zwischenspeichern.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Facts {
    pub info: FileInfo,
    pub w: u32,
    pub h: u32,
    /// Fingerabdruck des Bildinhalts
    pub print: u64,
    /// Schärfe, nur zum Vergleichen ähnlicher Aufnahmen
    pub sharp: f32,
}

fn small(b: PixelBuf, side: u32) -> PixelBuf {
    let k = side as f32 / b.w.max(b.h).max(1) as f32;
    let n = |v: u32| ((v as f32 * k).round() as u32).max(1);
    if k >= 1.0 { b } else { resample(&b, n(b.w), n(b.h), if k < 0.25 { Resample::Bilinear } else { Resample::Bicubic }) }
}
/// Bild vor der Entwicklung.
pub struct Base {
    pub px: PixelBuf,
    /// Volle Größe
    pub full: [u32; 2],
    /// Womit die Entwicklung beginnt; bei fertigen Bildern steht alles auf null.
    pub start: Vec<f32>,
}
/// Unentwickeltes Bild in sRGB, höchstens `side` Pixel lang; bei Kameradateien aus den Rohdaten.
pub fn base(p: &Path, data: &[u8], side: u32) -> Result<Base> {
    let ext = io::extension(p);
    if raw::is_raw(data, &ext) {
        let b = raw::decode(data)?;
        return Ok(Base { full: [b.w, b.h], start: raw::start_values(&b), px: small(b, side) });
    }
    let start = vec![0.0; photo::COUNT];
    if flat::Format::from_ext(&ext).is_some() {
        if let Ok(r) = flat::decode_pixels(data, &ext) {
            let full = [r.pixels.w, r.pixels.h];
            let r = flat::Raster { pixels: small(r.pixels, side), ..r };
            return Ok(Base { px: r.into_profile(&color::srgb()), full, start });
        }
    }
    let mut d = io::open_bytes(data, &ext, "")?.doc;
    if d.color.mode != Mode::Rgb {
        d.convert_profile(color::srgb(), Intent::Perceptual);
    }
    let b = color::to_srgb(Compositor::default().flatten(&d), &d.color);
    Ok(Base { full: [b.w, b.h], px: small(b, side), start })
}
/// Bild in sRGB mit 8 Bit, höchstens `side` Pixel lang. Dazu die volle Größe.
pub fn picture(p: &Path, data: &[u8], develop: Option<&Recipe>, side: u32) -> Result<(PixelBuf, [u32; 2])> {
    if develop.is_none() && raw::is_raw(data, &io::extension(p)) {
        if let Some(b) = raw::preview(data) {
            let full = [b.w, b.h];
            return Ok((small(b, side), full));
        }
    }
    let b = base(p, data, side)?;
    let start = Recipe::from(b.start);
    let r = develop.unwrap_or(&start);
    let mut o = if r.is_plain() { b.px } else { r.develop(&b.px) };
    o.set_depth(8);
    Ok((o, b.full))
}
/// Foto in voller Größe, so wie die Begleitdatei es will: Pixel, Farben und Auflösung.
pub fn finished(p: &Path, s: Option<&Side>) -> Result<(PixelBuf, color::ColorSetup, f32)> {
    let dev = s.and_then(|s| s.develop.as_ref());
    if dev.is_none() && !is_raw(p) {
        let d = io::open(p)?.doc;
        return Ok((Compositor::default().flatten(&d), d.color.clone(), d.dpi));
    }
    let b = base(p, &std::fs::read(p)?, u32::MAX)?;
    let mut o = dev.unwrap_or(&b.start.into()).develop(&b.px);
    o.set_depth(if b.px.depth() > 8 { 16 } else { 8 });
    Ok((o, Default::default(), 300.0))
}

/// Liest Angaben und kleines Bild einer Datei.
pub fn look(p: &Path, side: u32) -> Result<(Facts, PixelBuf)> {
    let data = std::fs::read(p)?;
    let (b, [w, h]) = picture(p, &data, None, side)?;
    let info = if is_raw(p) { raw::info(&data) } else { meta::read(&data) };
    Ok((Facts { info, w, h, print: fingerprint(&b), sharp: sharpness(&b) }, b))
}
/// 64 Bit: Wird es von Feld zu Feld nach rechts heller?
pub fn fingerprint(b: &PixelBuf) -> u64 {
    if b.w == 0 || b.h == 0 {
        return 0;
    }
    let s = resample(b, 9, 8, Resample::Bilinear);
    let l = |x, y| lumaf(s.px(x, y));
    (0..64).fold(0, |a, i| a << 1 | u64::from(l(i % 8, i / 8) < l(i % 8 + 1, i / 8)))
}
fn sharpness(b: &PixelBuf) -> f32 {
    let (w, h) = (b.w as i32, b.h as i32);
    if w < 3 || h < 3 {
        return 0.0;
    }
    let l: Vec<f32> = (0..(w * h) as usize).map(|i| lumaf(b.at(i * 4))).collect();
    let at = |x: i32, y: i32| l[(y * w + x) as usize];
    let mut v: Vec<f32> = (1..h - 1).flat_map(|y| (1..w - 1).map(move |x| (x, y))).map(|(x, y)| (4.0 * at(x, y) - at(x - 1, y) - at(x + 1, y) - at(x, y - 1) - at(x, y + 1)).abs()).collect();
    // Nur die schärfsten Stellen zählen, sonst gewinnt ein unruhiger Hintergrund.
    v.sort_by(|a, b| b.total_cmp(a));
    let n = (v.len() / 50).max(1);
    v[..n].iter().sum::<f32>() / n as f32
}

// ---- Fotos und Suche ----

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Photo {
    pub path: PathBuf,
    pub size: u64,
    /// Letzte Änderung in Sekunden seit 1970
    pub changed: u64,
    /// `None`, solange die Datei noch nicht gelesen ist.
    pub facts: Option<Facts>,
    pub side: Option<Side>,
}
impl Photo {
    pub fn new(path: PathBuf) -> Self {
        let m = std::fs::metadata(&path).ok();
        let changed = m.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        Self { size: m.map_or(0, |m| m.len()), changed, side: side(&path), facts: None, path }
    }
    pub fn name(&self) -> String {
        self.path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned())
    }
    /// Angaben aus Begleitdatei und Foto; die Begleitdatei geht vor.
    pub fn marks(&self) -> Side {
        let own = self.facts.as_ref().map(|f| f.info.clone());
        match &self.side {
            // Was wir geschrieben haben, ist vollständig.
            Some(s) if s.own => Side { info: FileInfo { shot: own.and_then(|i| i.shot), ..s.info.clone() }, ..s.clone() },
            Some(s) => {
                let mut s = s.clone();
                if let Some(o) = own {
                    s.info.fill(o);
                }
                s
            }
            None => Side { info: own.unwrap_or_default(), ..Default::default() },
        }
    }
    pub fn shot(&self) -> Option<&Shot> {
        self.facts.as_ref().and_then(|f| f.info.shot.as_deref())
    }
    /// Aufnahmezeit in Sekunden, notfalls die der Datei.
    pub fn when(&self) -> i64 {
        self.shot().and_then(|s| seconds(&s.taken)).unwrap_or(self.changed as i64)
    }
}
/// Tage seit dem 1. 1. 1970.
fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let e = y.div_euclid(400);
    let yoe = y - e * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    e * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468
}
/// Jahr, Monat, Tag, Stunde, Minute, Sekunde.
pub fn date(sec: i64) -> [i64; 6] {
    let z = sec.div_euclid(86400) + 719468;
    let s = sec.rem_euclid(86400);
    let e = z.div_euclid(146097);
    let doe = z - e * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    [yoe + e * 400 + i64::from(m <= 2), m, doy - (153 * mp + 2) / 5 + 1, s / 3600, s / 60 % 60, s % 60]
}
/// Zeitangabe der Kamera in Sekunden.
pub fn seconds(s: &str) -> Option<i64> {
    let v: Vec<i64> = s.split([':', ' ', '-', 'T', '.', '/']).filter(|p| !p.is_empty()).map_while(|p| p.parse().ok()).collect();
    let [y, m, d] = *v.get(..3)? else { return None };
    if y < 1826 || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let g = |i: usize| v.get(i).copied().unwrap_or(0);
    Some(days(y, m, d) * 86400 + g(3) * 3600 + g(4) * 60 + g(5))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Sort {
    #[default]
    Taken,
    Name,
    Rating,
    Size,
    Label,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Which {
    #[default]
    All,
    Raw,
    Other,
    /// Mit eigenen Einstellungen entwickelt
    Developed,
    /// Teil einer Serie oder Belichtungsreihe
    Grouped,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Filter {
    /// Wörter, die alle vorkommen müssen; dazu Vergleiche wie `iso>800`, `f<2.8`, `mm>100`, `jahr=2025`.
    pub text: String,
    pub stars: u8,
    /// Erlaubte Farbmarken als Bits; 0 heißt alle.
    pub labels: u8,
    pub which: Which,
    /// Aussortierte: nicht zeigen, auch zeigen, nur sie zeigen
    pub rejects: u8,
    pub keywords: Vec<String>,
}
impl Filter {
    pub fn is_plain(&self) -> bool {
        *self == Self::default()
    }
    pub fn holds(&self, p: &Photo, grouped: bool) -> bool {
        let m = p.marks();
        let kind = match self.which {
            Which::All => true,
            Which::Raw => is_raw(&p.path),
            Which::Other => !is_raw(&p.path),
            Which::Developed => m.develop.is_some(),
            Which::Grouped => grouped,
        };
        let rejects = match self.rejects {
            0 => !m.reject,
            1 => true,
            _ => m.reject,
        };
        let has = |k: &String| m.info.keywords.iter().any(|x| x.to_lowercase() == k.to_lowercase());
        if !kind || !rejects || m.info.rating < self.stars || self.labels != 0 && self.labels >> m.label & 1 == 0 || !self.keywords.iter().all(has) {
            return false;
        }
        if self.text.trim().is_empty() {
            return true;
        }
        let i = &m.info;
        let s = i.shot.as_deref();
        let mut all = [&p.name(), &i.title, &i.caption, &i.author].map(|s| s.to_lowercase()).join("\n");
        if let Some(s) = s {
            all += &[&s.make, &s.model, &s.lens].map(|s| s.to_lowercase()).join("\n");
        }
        i.keywords.iter().for_each(|k| all += &format!("\n{}", k.to_lowercase()));
        let [y, mo, d, ..] = date(p.when());
        all += &format!("\n{y:04}-{mo:02}-{d:02} {d:02}.{mo:02}.{y:04}");
        self.text.to_lowercase().split_whitespace().all(|w| {
            let Some(at) = w.find(['<', '>', '=']) else { return all.contains(w) };
            let v = match &w[..at] {
                "iso" => s.map(|s| s.iso as f64),
                "f" => s.map(|s| s.aperture),
                "mm" => s.map(|s| s.focal),
                "mp" => p.facts.as_ref().map(|f| f.w as f64 * f.h as f64 / 1e6),
                "jahr" | "year" | "año" | "année" => Some(y as f64),
                _ => return all.contains(w),
            };
            let (Some(v), Ok(x)) = (v.filter(|v| *v > 0.0), w[at + 1..].trim_start_matches('=').replace(',', ".").parse::<f64>()) else { return false };
            let same = (v - x).abs() < 1e-6;
            match &w[at..at + 1] {
                "<" => v < x || same && w[at + 1..].starts_with('='),
                ">" => v > x || same && w[at + 1..].starts_with('='),
                _ => same,
            }
        })
    }
}
/// Vergleicht Namen so, dass „Bild 9“ vor „Bild 10“ steht.
pub fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    let parts = |s: &str| {
        let mut v: Vec<(bool, String)> = vec![];
        for c in s.to_lowercase().chars() {
            let n = c.is_ascii_digit();
            match v.last_mut() {
                Some(l) if l.0 == n => l.1.push(c),
                _ => v.push((n, c.into())),
            }
        }
        v
    };
    let (x, y) = (parts(a), parts(b));
    for (p, q) in x.iter().zip(&y) {
        let o = if p.0 && q.0 {
            let (p, q) = (p.1.trim_start_matches('0'), q.1.trim_start_matches('0'));
            p.len().cmp(&q.len()).then_with(|| p.cmp(q))
        } else {
            p.1.cmp(&q.1)
        };
        if o.is_ne() {
            return o;
        }
    }
    x.len().cmp(&y.len()).then_with(|| a.cmp(b))
}
pub fn sort(v: &mut [Photo], by: Sort, down: bool) {
    let mut k: Vec<(i64, String, usize)> = v
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let n = match by {
                Sort::Taken => p.when(),
                Sort::Name => 0,
                Sort::Rating => p.marks().info.rating as i64,
                Sort::Size => p.size as i64,
                Sort::Label => p.marks().label as i64,
            };
            (n, p.name(), i)
        })
        .collect();
    k.sort_by(|a, b| {
        let o = a.0.cmp(&b.0);
        let n = natural(&a.1, &b.1);
        let o = if by == Sort::Name && down || by != Sort::Name && down && o.is_ne() { if by == Sort::Name { n.reverse() } else { o.reverse() } } else { o.then(n) };
        o.then(a.2.cmp(&b.2))
    });
    let old: Vec<Photo> = v.iter_mut().map(std::mem::take).collect();
    let mut old: Vec<Option<Photo>> = old.into_iter().map(Some).collect();
    for (to, k) in v.iter_mut().zip(k) {
        *to = old[k.2].take().unwrap_or_default();
    }
}

// ---- Serien ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Kurz nacheinander fotografiert
    Burst,
    /// Dasselbe Motiv, verschieden hell
    Bracket,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub kind: Kind,
    pub items: Vec<PathBuf>,
    /// Schärfste Aufnahme einer Serie, mittlere einer Belichtungsreihe
    pub best: usize,
}
/// Helligkeit, die die Einstellungen der Kamera ergeben, in Blendenstufen.
pub fn exposure(s: &Shot) -> Option<f64> {
    (s.time > 0.0).then(|| (s.time * s.iso.max(1) as f64 / s.aperture.max(1.0).powi(2)).log2())
}
/// Findet Serien und Belichtungsreihen. `gap` ist der längste Abstand zweier Aufnahmen in Sekunden.
pub fn groups(list: &[Photo], gap: i64) -> Vec<Group> {
    // RAW und JPEG derselben Aufnahme zählen einmal.
    let mut seen = HashSet::new();
    // Geänderte Fassungen tragen die Zeit ihres Originals, sind aber keine eigene Aufnahme.
    let made = pairs(list);
    let mut v: Vec<&Photo> = list.iter().filter(|p| !made.contains_key(&p.path)).filter(|p| p.shot().is_some_and(|s| seconds(&s.taken).is_some())).collect();
    v.sort_by(|a, b| a.when().cmp(&b.when()).then_with(|| natural(&a.name(), &b.name())));
    v.retain(|p| seen.insert(p.path.with_extension("")));
    let near = |a: &Photo, b: &Photo| {
        let (Some(x), Some(y)) = (a.shot(), b.shot()) else { return false };
        // Lange Belichtungen verzögern die nächste Aufnahme.
        let wait = gap + x.time.max(y.time).ceil() as i64;
        let same = match (&a.facts, &b.facts) {
            (Some(x), Some(y)) => (x.print ^ y.print).count_ones() <= 26 && (x.w > x.h) == (y.w > y.h),
            _ => false,
        };
        same && b.when() - a.when() <= wait && x.model == y.model && (x.focal - y.focal).abs() <= 0.02 * x.focal.max(y.focal)
    };
    let mut out = vec![];
    for run in v.chunk_by(|a, b| near(a, b)) {
        if run.len() < 2 {
            continue;
        }
        let ev: Vec<f64> = run.iter().filter_map(|p| p.shot().and_then(exposure)).collect();
        let items = |r: &[&Photo]| r.iter().map(|p| p.path.clone()).collect();
        let n = bracket(&ev, run.len());
        if let Some(n) = n {
            for (r, e) in run.chunks(n).zip(ev.chunks(n)) {
                let mut o: Vec<usize> = (0..r.len()).collect();
                o.sort_by(|a, b| e[*a].total_cmp(&e[*b]));
                out.push(Group { kind: Kind::Bracket, items: items(r), best: o[o.len() / 2] });
            }
        } else {
            let best = (0..run.len()).max_by(|a, b| run[*a].facts.as_ref().map_or(0.0, |f| f.sharp).total_cmp(&run[*b].facts.as_ref().map_or(0.0, |f| f.sharp))).unwrap_or(0);
            out.push(Group { kind: Kind::Burst, items: items(run), best });
        }
    }
    out
}
/// Länge einer Belichtungsreihe, die sich im Lauf wiederholt.
fn bracket(ev: &[f64], count: usize) -> Option<usize> {
    if ev.len() != count {
        return None;
    }
    (2..=9).rev().filter(|n| count.is_multiple_of(*n)).find(|n| {
        let first = &ev[..*n];
        let apart = |r: &[f64]| (0..r.len()).all(|i| (0..i).all(|j| (r[i] - r[j]).abs() > 0.28));
        // Zwei Bilder reichen nur bei deutlichem Unterschied.
        apart(first) && (*n > 2 || (first[0] - first[1]).abs() > 0.9) && ev.chunks(*n).all(|c| c.iter().zip(first).all(|(a, b)| (a - b).abs() < 0.2))
    })
}

// ---- Umbenennen ----

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pattern {
    /// Text mit Platzhaltern: `{name}`, `{nr}`, `{datum}`, `{zeit}`, `{jahr}`, `{monat}`, `{tag}`, `{kamera}`, `{titel}`
    pub text: String,
    pub start: u32,
    pub digits: usize,
}
impl Default for Pattern {
    fn default() -> Self {
        Self { text: "{datum}_{nr}".into(), start: 1, digits: 4 }
    }
}
impl Pattern {
    /// Name ohne Endung für ein Foto.
    pub fn fill(&self, p: &Photo, nr: u32) -> String {
        let [y, mo, d, h, mi, s] = date(p.when());
        let mut o = String::new();
        let mut rest = self.text.as_str();
        while let Some(a) = rest.find('{') {
            o += &rest[..a];
            let Some(e) = rest[a..].find('}') else { break };
            o += &match rest[a + 1..a + e].to_lowercase().as_str() {
                "name" | "nom" | "nombre" => p.path.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
                "nr" | "no" | "n" => format!("{nr:0w$}", w = self.digits.clamp(1, 9)),
                "datum" | "date" | "fecha" => format!("{y:04}-{mo:02}-{d:02}"),
                "zeit" | "time" | "heure" | "hora" => format!("{h:02}-{mi:02}-{s:02}"),
                "jahr" | "year" | "année" | "año" => format!("{y:04}"),
                "monat" | "month" | "mois" | "mes" => format!("{mo:02}"),
                "tag" | "day" | "jour" | "día" => format!("{d:02}"),
                "kamera" | "camera" | "appareil" | "cámara" => p.shot().map_or_else(String::new, |s| s.model.clone()),
                "titel" | "title" | "titre" | "título" => p.marks().info.title,
                _ => rest[a..=a + e].into(),
            };
            rest = &rest[a + e + 1..];
        }
        clean(&(o + rest))
    }
}
/// Entfernt, was in Dateinamen nicht überall erlaubt ist.
fn clean(s: &str) -> String {
    let s: String = s.chars().map(|c| if c.is_control() || r#"/\:*?"<>|"#.contains(c) { '-' } else { c }).collect();
    s.trim().trim_matches('.').chars().take(180).collect::<String>().trim().into()
}
/// Neue Namen für die Fotos, ohne etwas zu ändern. Zusammengehörige Dateien (RAW und JPEG) bleiben zusammen,
/// geänderte Fassungen folgen ihrem Original, auch wenn sie nicht in der Liste stehen.
pub fn plan(list: &[&Photo], p: &Pattern) -> Vec<(PathBuf, PathBuf)> {
    let from: HashSet<&PathBuf> = list.iter().map(|p| &p.path).collect();
    let mut stems: HashMap<PathBuf, String> = HashMap::new();
    let mut taken: HashSet<PathBuf> = HashSet::new();
    let mut nr = p.start;
    // Gleiche Schreibweise in anderer Größe wäre auf vielen Datenträgern dieselbe Datei.
    let key = |f: &Path| PathBuf::from(f.to_string_lossy().to_lowercase());
    let old: HashSet<PathBuf> = from.iter().map(|f| key(f)).collect();
    let mut out = vec![];
    let mut later: Vec<(PathBuf, PathBuf)> = vec![];
    for q in list {
        if let Some(o) = origin(&q.path).filter(|o| from.contains(o)) {
            later.push((q.path.clone(), o));
            continue;
        }
        let group = q.path.with_extension("");
        let ext = q.path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        let fits = |s: &str, taken: &HashSet<PathBuf>| {
            let to = q.path.with_file_name(format!("{s}{ext}"));
            !taken.contains(&key(&to)) && (old.contains(&key(&to)) || !to.exists())
        };
        let s = match stems.get(&group) {
            Some(s) if fits(s, &taken) => s.clone(),
            _ => {
                let s = p.fill(q, nr);
                nr += 1;
                let s = if s.is_empty() { q.path.file_stem().unwrap_or_default().to_string_lossy().into_owned() } else { s };
                let s = if fits(&s, &taken) { s } else { (2..).map(|i| format!("{s}-{i}")).find(|s| fits(s, &taken)).unwrap_or(s) };
                stems.insert(group, s.clone());
                s
            }
        };
        let to = q.path.with_file_name(format!("{s}{ext}"));
        taken.insert(key(&to));
        out.push((q.path.clone(), to));
    }
    let mut dirs = HashSet::new();
    for q in list.iter().filter(|q| dirs.insert(q.path.parent())) {
        for f in siblings(&q.path).into_iter().filter(|f| is_copy(f) && !from.contains(f)) {
            // Die Datei mit den Ebenen geht beim Umbenennen von selbst mit.
            if io::is_own(&f) && flat_of(&f).is_some() {
                continue;
            }
            later.extend(origin(&f).filter(|o| from.contains(o)).map(|o| (f, o)));
        }
    }
    // Kurze Namen zuerst: Eine Fassung kann selbst wieder Original sein.
    later.sort_by_key(|l| (stem(&l.0).len(), l.0.clone()));
    for (f, o) in later {
        let (old, new) = (stem(&o), out.iter().find(|x| x.0 == o).map(|x| stem(&x.1)));
        let Some((new, tail)) = new.zip(stem(&f).strip_prefix(&old).map(str::to_string)) else { continue };
        let ext = f.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        let to = f.with_file_name(format!("{new}{tail}{ext}"));
        if to == f || !taken.contains(&key(&to)) && (!to.exists() || old_names(&out, &to)) {
            taken.insert(key(&to));
            out.push((f, to));
        }
    }
    out
}
/// Wird diese Datei selbst gerade umbenannt?
fn old_names(list: &[(PathBuf, PathBuf)], p: &Path) -> bool {
    list.iter().any(|l| l.0 == p)
}
/// Benennt um, samt Begleitdateien. Geht etwas schief, trägt am Ende alles wieder den alten Namen.
pub fn rename(list: &[(PathBuf, PathBuf)]) -> std::io::Result<()> {
    let mut all: Vec<(PathBuf, PathBuf)> = vec![];
    for (a, b) in list.iter().filter(|(a, b)| a != b) {
        all.push((a.clone(), b.clone()));
        all.extend(followers(a, b));
    }
    let mut done: Vec<(PathBuf, PathBuf)> = vec![];
    let mut go = || {
        // Erst alles beiseite, damit Namen auch untereinander wechseln können.
        let id = std::process::id();
        let mut mid = vec![];
        for (i, (a, b)) in all.iter().enumerate() {
            let m = a.with_file_name(format!(".pixelflop-{id}-{i}.tmp"));
            std::fs::rename(a, &m)?;
            done.push((a.clone(), m.clone()));
            mid.push((m, b));
        }
        for (m, b) in mid {
            if b.exists() {
                return Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, b.display().to_string()));
            }
            std::fs::rename(&m, b)?;
            done.push((m, b.clone()));
        }
        Ok(())
    };
    let r = go();
    if r.is_err() {
        for (a, b) in done.iter().rev() {
            let _ = std::fs::rename(b, a);
        }
    }
    r
}

// ---- Sammlungen ----

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Collection {
    pub name: String,
    pub files: Vec<PathBuf>,
    /// Kluge Sammlung: zeigt aus diesen Ordnern, was gerade zum Filter passt.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule: Option<(Vec<PathBuf>, Filter)>,
}
impl Collection {
    /// Trägt neue Namen nach.
    pub fn renamed(&mut self, list: &[(PathBuf, PathBuf)]) {
        let m: HashMap<_, _> = list.iter().map(|(a, b)| (a, b)).collect();
        for f in &mut self.files {
            if let Some(n) = m.get(f) {
                *f = (*n).clone();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::area::{Area, Form};

    fn photo(name: &str, taken: &str, time: f64, print: u64) -> Photo {
        let shot = Shot { model: "K".into(), taken: taken.into(), time, aperture: 8.0, iso: 100, focal: 50.0, ..Default::default() };
        let info = FileInfo { shot: Some(Box::new(shot)), ..Default::default() };
        Photo { path: PathBuf::from("/x").join(name), facts: Some(Facts { info, w: 600, h: 400, print, sharp: 1.0 }), ..Default::default() }
    }
    fn dir(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pixelflop-shelf-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn dates_go_both_ways() {
        for s in ["2025:12:25 22:55:56", "1970:01:01 00:00:00", "2000:02:29 23:59:59", "1969:12:31 01:02:03"] {
            let [y, m, d, h, i, e] = date(seconds(s).unwrap());
            assert_eq!(format!("{y:04}:{m:02}:{d:02} {h:02}:{i:02}:{e:02}"), s);
        }
        assert!(seconds("0000:00:00 00:00:00").is_none());
    }
    #[test]
    fn marks_live_beside_the_photo_and_spare_foreign_files() {
        let d = dir("side");
        let p = d.join("a.jpg");
        std::fs::write(&p, b"x").unwrap();
        let mut v = vec![0.0; photo::COUNT];
        v[2] = 0.35;
        let area = Area { edges: true, ..Area::new(Form::Round { mid: [0.25, 0.5], size: [0.1, 0.2], turn: 12.5, soft: 0.5 }) };
        let s = Side { info: FileInfo { rating: 4, keywords: vec!["Meer & Strand".into()], ..Default::default() }, label: 3, reject: true, develop: Some(Recipe { v, areas: vec![area] }), own: true };
        set_side(&p, &s).unwrap();
        assert_eq!(side(&p).unwrap(), s);
        assert!(d.join("a.jpg.xmp").exists() && std::fs::read(&p).unwrap() == b"x");
        // Eine Datei aus einem anderen Programm bleibt, wie sie ist.
        let q = d.join("b.jpg");
        let foreign = to_foreign();
        std::fs::write(d.join("b.jpg.xmp"), &foreign).unwrap();
        assert_eq!(side(&q).unwrap().info.rating, 2);
        set_side(&q, &s).unwrap();
        assert_eq!(std::fs::read_to_string(d.join("b.jpg.xmp")).unwrap(), foreign);
        assert_eq!(side(&q).unwrap().info.rating, 4);
    }
    fn to_foreign() -> String {
        Side { info: FileInfo { rating: 2, ..Default::default() }, ..Default::default() }.to_xmp().replace("pf:Version=\"1\"", "")
    }
    #[test]
    fn brackets_and_bursts_are_told_apart() {
        let t = |s: u32| format!("2025:06:01 10:00:{s:02}");
        let mut v: Vec<Photo> = [1.0 / 400.0, 1.0 / 100.0, 1.0 / 25.0, 1.0 / 400.0, 1.0 / 100.0, 1.0 / 25.0].iter().enumerate().map(|(i, e)| photo(&format!("a{i}.jpg"), &t(i as u32), *e, 7)).collect();
        v.extend((0..4).map(|i| photo(&format!("b{i}.jpg"), &t(30 + i / 2), 0.01, 1)));
        v[8].facts.as_mut().unwrap().sharp = 9.0;
        v.push(photo("c.jpg", &t(55), 0.01, 1));
        // RAW und JPEG derselben Aufnahme bilden keine Serie.
        v.push(photo("c.nef", &t(55), 0.01, 1));
        let g = groups(&v, 2);
        assert_eq!(g.iter().map(|g| (g.kind, g.items.len(), g.best)).collect::<Vec<_>>(), [(Kind::Bracket, 3, 1), (Kind::Bracket, 3, 1), (Kind::Burst, 4, 2)]);
    }
    #[test]
    fn changed_copies_belong_to_their_original() {
        let d = dir("copy");
        let make = |n: &str| {
            std::fs::write(d.join(n), n).unwrap();
            d.join(n)
        };
        let a = make("IMG_1.jpg");
        let c = copy_name(&a);
        assert_eq!(c, d.join("IMG_1_changed_copy.jpg"));
        make("IMG_1_changed_copy.jpg");
        assert_eq!(layers(&c), d.join("IMG_1_changed_copy.pfp"));
        // Ebenen aus früheren Versionen behalten ihre lange Endung.
        make("IMG_1_changed_copy.pixelflop");
        assert_eq!(layers(&c), d.join("IMG_1_changed_copy.pixelflop"));
        assert_eq!(copy_name(&a), d.join("IMG_1_changed_copy-2.jpg"));
        assert_eq!(copy_name(&d.join("X.NEF")), d.join("X_changed_copy.jpg"));
        assert!(origin(&c).as_ref() == Some(&a) && origin(&a).is_none() && flat_of(&layers(&c)) == Some(c.clone()));
        let b = make("IMG_2.jpg");
        let mut v: Vec<Photo> = [&c, &b, &a].map(|p| Photo::new(p.clone())).into();
        let m = pairs(&v);
        assert_eq!(m, HashMap::from([(c.clone(), a.clone())]));
        together(&mut v, &m);
        assert_eq!(v.iter().map(|p| &p.path).collect::<Vec<_>>(), [&b, &a, &c]);
        // Beim Umbenennen gehen die Fassung und ihre Ebenen mit dem Original.
        let l = plan(&[&v[1]], &Pattern { text: "Meer".into(), ..Default::default() });
        rename(&l).unwrap();
        for n in ["Meer.jpg", "Meer_changed_copy.jpg", "Meer_changed_copy.pixelflop"] {
            assert!(d.join(n).exists(), "{n}");
        }
        let back: Vec<_> = l.into_iter().map(|(a, b)| (b, a)).collect();
        rename(&back).unwrap();
        assert!(a.exists() && c.exists() && layers(&c).exists());
        // Als Serie zählen Original und Fassung nicht.
        let t = "2025:06:01 10:00:00";
        assert!(groups(&[photo("a.jpg", t, 0.01, 1), photo("a_changed_copy.jpg", t, 0.01, 1)], 2).is_empty());
    }
    #[test]
    fn search_understands_words_and_numbers() {
        let mut p = photo("Strand_01.jpg", "2024:07:09 12:00:00", 0.01, 0);
        p.side = Some(Side { info: FileInfo { rating: 3, keywords: vec!["Urlaub".into()], ..Default::default() }, label: 1, own: true, ..Default::default() });
        let f = |t: &str| Filter { text: t.into(), ..Default::default() }.holds(&p, false);
        assert!(f("strand urlaub") && f("iso<=100") && f("f>5,6 mm=50") && f("jahr=2024") && f("09.07.2024") && !f("iso>100") && !f("berg"));
        assert!(Filter { stars: 3, labels: 0b10, ..Default::default() }.holds(&p, false));
        assert!(!Filter { stars: 4, ..Default::default() }.holds(&p, false) && !Filter { labels: 0b100, ..Default::default() }.holds(&p, false));
        assert!(natural("Bild 9", "Bild 10").is_lt() && natural("a", "A2").is_lt());
    }
    #[test]
    fn renaming_swaps_names_and_takes_the_side_file_along() {
        let d = dir("ren");
        for n in ["2.jpg", "1.jpg", "1.nef", "frei.jpg"] {
            std::fs::write(d.join(n), n).unwrap();
        }
        set_side(&d.join("2.jpg"), &Side { label: 2, ..Default::default() }).unwrap();
        let v: Vec<Photo> = ["2.jpg", "1.jpg", "1.nef"].iter().map(|n| Photo::new(d.join(n))).collect();
        let r: Vec<&Photo> = v.iter().collect();
        let l = plan(&r, &Pattern { text: "{nr}".into(), start: 1, digits: 1 });
        assert_eq!(l.iter().map(|l| l.1.file_name().unwrap().to_str().unwrap()).collect::<Vec<_>>(), ["1.jpg", "2.jpg", "2.nef"]);
        rename(&l).unwrap();
        assert_eq!(std::fs::read(d.join("1.jpg")).unwrap(), b"2.jpg");
        assert_eq!(std::fs::read(d.join("2.nef")).unwrap(), b"1.nef");
        assert_eq!(side(&d.join("1.jpg")).unwrap().label, 2);
        assert!(side(&d.join("2.jpg")).is_none());
        // Ein fester Name wird durchgezählt und verdrängt nichts.
        let v = [Photo::new(d.join("1.jpg")), Photo::new(d.join("2.jpg"))];
        let l = plan(&[&v[0], &v[1]], &Pattern { text: "frei".into(), ..Default::default() });
        assert_eq!(l.iter().map(|l| l.1.file_name().unwrap().to_str().unwrap()).collect::<Vec<_>>(), ["frei-2.jpg", "frei-3.jpg"]);
        // Schlägt ein Schritt fehl, bleibt alles beim Alten.
        assert!(rename(&[(d.join("1.jpg"), d.join("9.jpg")), (d.join("fehlt.jpg"), d.join("8.jpg"))]).is_err());
        assert!(d.join("1.jpg").exists() && !d.join("9.jpg").exists());
    }
    #[test]
    fn looking_at_a_photo_gives_a_small_picture_and_facts() {
        let d = dir("look");
        let mut b = PixelBuf::filled(800, 400, [200, 60, 20, 255]);
        (0..400).for_each(|y| (0..400).for_each(|x| b.set(x, y, [20, 20, 20, 255])));
        let info = FileInfo { rating: 2, shot: Some(Box::new(Shot { model: "K".into(), taken: "2025:01:02 03:04:05".into(), ..Default::default() })), ..Default::default() };
        let o = flat::ExportOptions { format: flat::Format::Jpeg, info, ..Default::default() };
        let p = d.join("a.jpg");
        std::fs::write(&p, flat::encode(&b, &Default::default(), &o).unwrap()).unwrap();
        let (f, s) = look(&p, 200).unwrap();
        assert_eq!((f.w, f.h, s.w, s.h, f.info.rating), (800, 400, 200, 100, 2));
        let q = Photo { facts: Some(f), ..Photo::new(p.clone()) };
        assert_eq!(date(q.when()), [2025, 1, 2, 3, 4, 5]);
        let mut v = vec![0.0; photo::COUNT];
        v[photo::EXPOSURE] = 1.0;
        let light = picture(&p, &std::fs::read(&p).unwrap(), Some(&v.into()), 200).unwrap().0;
        assert!(light.get(150, 50)[1] > s.get(150, 50)[1] + 10);
    }
}
