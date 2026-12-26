//! Schreibt Dokumente als mehrseitiges PDF für die Druckerei: Text und Formen als Vektoren, alles andere als Bild.
//! Dazu Beschnitt, Marken, PDF/X und die Montage auf Bögen.

use super::pdf::packed;
use super::{Error, Result};
use crate::blend::BlendMode;
use crate::buffer::{IRect, PixelBuf, Rgba};
use crate::color::{self, Intent, Mode};
use crate::compose::Compositor;
use crate::document::{Board, Document, FillSpec, Layer, LayerKind, StrokePos, Tonemap};
use crate::shape::{stroke_path, ts};
use crate::text::{TextSpec, outlines};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;
use tiny_skia::{Path, PathSegment};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Standard {
    /// Gewöhnliches PDF
    #[default]
    Plain,
    /// PDF/X-4: Transparenz bleibt erhalten.
    X4,
    /// PDF/X-1a: nur CMYK, ohne Transparenz.
    X1a,
}
/// Verteilung der Seiten auf Bögen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sheets {
    #[default]
    Single,
    /// Gegenüberliegende Seiten nebeneinander
    Spreads,
    /// Zum Falzen und Heften in der Mitte
    Booklet,
    /// Mehrere Nutzen auf einem Blatt, Maße in Millimetern.
    Grid { cols: usize, rows: usize, gap: [f32; 2], paper: [f32; 2], repeat: bool },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Job {
    /// Seiten ab 0; leer heißt alle.
    pub pages: Vec<usize>,
    /// Beschnitt in Millimetern
    pub bleed: f32,
    pub marks: bool,
    pub standard: Standard,
    pub sheets: Sheets,
    /// Text und Formen als Vektoren
    pub vectors: bool,
    pub title: String,
}
impl Default for Job {
    fn default() -> Self {
        Self { pages: vec![], bleed: 0.0, marks: false, standard: Standard::Plain, sheets: Sheets::Single, vectors: true, title: String::new() }
    }
}

/// Namensraum der Metadaten, wie ihn das Format vorschreibt.
const NS: &str = concat!("ado", "be");
const MM: f32 = 72.0 / 25.4;
/// Abstand der Marken vom Endformat und ihre Länge in Punkten.
const MARK: [f32; 2] = [3.0 * MM, 5.0 * MM];

/// Eine Seite auf einem Bogen: Nummer, linke untere Ecke des Endformats, Beschnitt links, unten, rechts, oben.
struct Place {
    page: usize,
    at: [f32; 2],
    bleed: [f32; 4],
}
struct Sheet {
    /// Fläche aller Nutzen zusammen
    size: [f32; 2],
    paper: Option<[f32; 2]>,
    places: Vec<Place>,
}

/// Sammelt die nummerierten Teile der Datei.
struct Parts(Vec<Vec<u8>>);
impl Parts {
    fn add(&mut self, o: Vec<u8>) -> usize {
        self.0.push(o);
        self.0.len()
    }
    fn stream(&mut self, dict: &str, d: &[u8]) -> Result<usize> {
        let z = packed(d)?;
        Ok(self.add([format!("<< {dict} /Filter /FlateDecode /Length {} >>\nstream\n", z.len()).into_bytes(), z, b"\nendstream".to_vec()].concat()))
    }
}

struct Look {
    mode: Mode,
    /// Transparenz ist erlaubt.
    soft: bool,
    vectors: bool,
    /// Name des Farbraums; Bilder nennen ihn direkt.
    space: String,
    n: usize,
}

fn plain(l: &Layer) -> bool {
    l.visible && !l.clip && l.veil().is_none() && !l.frame && l.style.as_ref().is_none_or(|s| !s.any())
}
fn alpha(l: &Layer) -> f32 {
    l.opacity * l.fill
}
fn vector(l: &Layer, k: &Look) -> bool {
    if !k.vectors || !plain(l) || l.blend != BlendMode::Normal || !k.soft && alpha(l) < 0.999 {
        return false;
    }
    let solid = |c: &Rgba| k.soft || c[3] == 255 || c[3] == 0;
    match &l.kind {
        LayerKind::Text(t) => t.segments().iter().all(|s| solid(&s.look.color)),
        LayerKind::Shape(s) => {
            let fill = match &s.fill {
                None => true,
                Some(FillSpec::Solid(c)) => solid(c),
                _ => false,
            };
            fill && s.stroke.is_none_or(|c| solid(&c) && (s.stroke_pos == StrokePos::Center || s.is_line() || s.stroke_width <= 0.0))
        }
        _ => false,
    }
}
/// Löst einfache Gruppen auf. Jede Einheit ist eine Ebene samt den darauf geschnittenen.
fn units(kids: &[Layer], out: &mut Vec<Vec<Layer>>) {
    let mut i = 0;
    while i < kids.len() {
        let n = 1 + kids[i + 1..].iter().take_while(|l| l.clip).count();
        let l = &kids[i];
        match l.children() {
            _ if !l.visible => {}
            Some(c) if n == 1 && plain(l) && l.board.is_none() && l.blend == BlendMode::PassThrough && alpha(l) > 0.999 => units(c, out),
            _ => out.push(kids[i..i + n].to_vec()),
        }
        i += n;
    }
}
/// Verrechnet sich die Einheit mit dem, was darunter liegt?
fn mixes(u: &[Layer]) -> bool {
    let l = &u[0];
    l.blend != BlendMode::Normal || matches!(l.kind, LayerKind::Adjustment(_)) || l.style.as_ref().is_some_and(|s| s.any())
}

/// Fläche in Dokumentpixeln, die eine Seite mit Beschnitt braucht, und die Umrechnung in Punkte ab der linken unteren Ecke des Endformats.
struct Frame {
    trim: IRect,
    k: f32,
}
impl Frame {
    fn pt(&self, p: tiny_skia::Point) -> (f32, f32) {
        ((p.x - self.trim.x0 as f32) * self.k, (self.trim.y1 as f32 - p.y) * self.k)
    }
    fn path(&self, p: &Path, o: &mut String) {
        let mut cur = tiny_skia::Point::zero();
        for s in p.segments() {
            match s {
                PathSegment::MoveTo(a) => {
                    let q = self.pt(a);
                    let _ = writeln!(o, "{:.3} {:.3} m", q.0, q.1);
                    cur = a;
                }
                PathSegment::LineTo(a) => {
                    let q = self.pt(a);
                    let _ = writeln!(o, "{:.3} {:.3} l", q.0, q.1);
                    cur = a;
                }
                PathSegment::QuadTo(c, a) => {
                    let mix = |p: tiny_skia::Point| tiny_skia::Point { x: p.x + (c.x - p.x) * 2.0 / 3.0, y: p.y + (c.y - p.y) * 2.0 / 3.0 };
                    let (b, d, q) = (self.pt(mix(cur)), self.pt(mix(a)), self.pt(a));
                    let _ = writeln!(o, "{:.3} {:.3} {:.3} {:.3} {:.3} {:.3} c", b.0, b.1, d.0, d.1, q.0, q.1);
                    cur = a;
                }
                PathSegment::CubicTo(b, d, a) => {
                    let (b, d, q) = (self.pt(b), self.pt(d), self.pt(a));
                    let _ = writeln!(o, "{:.3} {:.3} {:.3} {:.3} {:.3} {:.3} c", b.0, b.1, d.0, d.1, q.0, q.1);
                    cur = a;
                }
                PathSegment::Close => o.push_str("h\n"),
            }
        }
    }
}

fn paint(doc: &Document, c: Rgba, k: &Look) -> String {
    let t = doc.color.tint(c);
    let v = |x: f32| x / 255.0;
    match k.mode {
        Mode::Cmyk => format!("{:.4} {:.4} {:.4} {:.4}", 1.0 - v(t.px[0]), 1.0 - v(t.px[1]), 1.0 - v(t.px[2]), 1.0 - v(t.k)),
        Mode::Gray => format!("{:.4}", v(t.px[0])),
        _ => format!("{:.4} {:.4} {:.4}", v(t.px[0]), v(t.px[1]), v(t.px[2])),
    }
}

/// Zeichenbefehle einer Seite. Bilder kommen als Rohdaten zurück und werden später nummeriert.
fn draw(doc: &Document, comp: &Compositor, l: &Layer, trim: IRect, bleed: i32, look: &Look) -> (String, Vec<(PixelBuf, bool)>, Vec<f32>) {
    let area = trim.expand(bleed);
    let f = Frame { trim, k: 72.0 / doc.dpi.max(1.0) };
    let (mut o, mut images, mut alphas) = (String::new(), vec![], vec![]);
    let mut list = vec![];
    match l.children() {
        Some(c) if l.board.is_some() && plain(l) && alpha(l) > 0.999 => units(c, &mut list),
        _ => list.push(vec![l.clone()]),
    }
    let mut image = |o: &mut String, p: PixelBuf, at: IRect, solid: bool| {
        images.push((p, solid));
        let q = f.pt(tiny_skia::Point { x: at.x0 as f32, y: at.y1 as f32 });
        let _ = writeln!(o, "q {:.3} 0 0 {:.3} {:.3} {:.3} cm /I{} Do Q", at.w() as f32 * f.k, at.h() as f32 * f.k, q.0, q.1, images.len() - 1);
    };
    // Alles bis zur letzten Einheit, die sich mit dem Grund verrechnet, wird ein deckendes Bild.
    let flat = list.iter().rposition(|u| if look.soft { mixes(u) } else { u.len() > 1 || !vector(&u[0], look) }).map_or(0, |i| i + 1);
    let paper = l.board.and_then(|b| b.color);
    if flat > 0 {
        let mut g = Layer::group("", list[..flat].concat());
        g.board = Some(Board { rect: area, color: Some(paper.unwrap_or([255; 4])) });
        image(&mut o, comp.render_layers(doc, &[g], area), area, true);
    } else if let Some(c) = paper.filter(|c| c[3] > 0) {
        let (a, b) = (f.pt(tiny_skia::Point { x: area.x0 as f32, y: area.y1 as f32 }), f.k);
        let _ = writeln!(o, "{} sc\n{:.3} {:.3} {:.3} {:.3} re f", paint(doc, c, look), a.0, a.1, area.w() as f32 * b, area.h() as f32 * b);
    }
    let mut run: Vec<Layer> = vec![];
    let mut rest = list.into_iter().skip(flat).peekable();
    while let Some(u) = rest.next() {
        if u.len() == 1 && vector(&u[0], look) {
            let l = &u[0];
            let mut fills: Vec<(Rgba, Path)> = vec![];
            match &l.kind {
                LayerKind::Text(t) => fills = outlines(t).into_iter().filter_map(|(c, p)| Some((c, p.transform(ts(t.matrix))?))).collect(),
                LayerKind::Shape(s) => {
                    if let Some(p) = s.doc_path() {
                        let fill = if let Some(FillSpec::Solid(c)) = &s.fill { Some(*c) } else { None };
                        if s.is_line() {
                            fills.extend(s.stroke.filter(|_| s.stroke_width > 0.0).or(fill).and_then(|c| Some((c, stroke_path(&p, s.stroke_width.max(1.0), s.dash)?))));
                        } else {
                            fills.extend(fill.map(|c| (c, p.clone())));
                            fills.extend(s.stroke.filter(|_| s.stroke_width > 0.0).and_then(|c| Some((c, stroke_path(&p, s.stroke_width, s.dash)?))));
                        }
                    }
                }
                _ => {}
            }
            for (c, p) in fills.iter().filter(|f| f.0[3] > 0) {
                let a = c[3] as f32 / 255.0 * alpha(l);
                if look.soft {
                    let i = alphas.iter().position(|x: &f32| (x - a).abs() < 0.002).unwrap_or_else(|| {
                        alphas.push(a);
                        alphas.len() - 1
                    });
                    let _ = writeln!(o, "/G{i} gs");
                }
                let _ = writeln!(o, "{} sc", paint(doc, *c, look));
                f.path(p, &mut o);
                o.push_str("f\n");
            }
            continue;
        }
        run.extend(u);
        if rest.peek().is_none_or(|u| u.len() == 1 && vector(&u[0], look)) {
            let p = comp.render_layers(doc, &std::mem::take(&mut run), area);
            let b = p.content_bounds();
            if !b.is_empty() {
                if !alphas.is_empty() {
                    let i = alphas.iter().position(|a| *a == 1.0).unwrap_or_else(|| {
                        alphas.push(1.0);
                        alphas.len() - 1
                    });
                    let _ = writeln!(o, "/G{i} gs");
                }
                image(&mut o, p.crop(b), b.translate(area.x0, area.y0), false);
            }
        }
    }
    (o, images, alphas)
}

/// Farbwerte und Deckung eines Bildes, so wie PDF sie erwartet.
fn samples(p: &PixelBuf, mode: Mode) -> (Vec<u8>, Vec<u8>) {
    let v = match (mode, &p.k) {
        (Mode::Cmyk, Some(k)) => p.data.chunks_exact(4).zip(k.data.chunks_exact(4)).flat_map(|(c, k)| [255 - c[0], 255 - c[1], 255 - c[2], 255 - k[0]]).collect(),
        // Ohne eigenen Schwarzkanal steht hier RGB; Schwarz trägt dann nichts bei.
        (Mode::Cmyk, None) => p.data.chunks_exact(4).flat_map(|c| [255 - c[0], 255 - c[1], 255 - c[2], 0]).collect(),
        (Mode::Gray, _) => p.data.iter().step_by(4).copied().collect(),
        _ => p.data.chunks_exact(4).flat_map(|c| [c[0], c[1], c[2]]).collect(),
    };
    (v, p.data.iter().skip(3).step_by(4).copied().collect())
}

fn plan(n: usize, size: &dyn Fn(usize) -> [f32; 2], job: &Job, facing: bool) -> Vec<Sheet> {
    let b = job.bleed.max(0.0) * MM;
    let single = |i: usize| Sheet { size: size(i), paper: None, places: vec![Place { page: i, at: [0.0; 2], bleed: [b; 4] }] };
    // Zwei Seiten am Bund: innen gibt es keinen Beschnitt.
    let pair = |l: Option<usize>, r: Option<usize>| {
        let (a, c) = (l.map_or([0.0; 2], size), r.map_or([0.0; 2], size));
        let w = if l.is_some() { a[0] } else { c[0] };
        let mut places = vec![];
        places.extend(l.map(|page| Place { page, at: [0.0; 2], bleed: [b, b, 0.0, b] }));
        places.extend(r.map(|page| Place { page, at: [w, 0.0], bleed: [0.0, b, b, b] }));
        Sheet { size: [w + if r.is_some() { c[0] } else { a[0] }, a[1].max(c[1])], paper: None, places }
    };
    match job.sheets {
        Sheets::Single => (0..n).map(single).collect(),
        Sheets::Spreads => {
            let mut v = vec![];
            let mut i = 0;
            if facing && n > 0 {
                v.push(single(0));
                i = 1;
            }
            while i < n {
                v.push(if i + 1 < n { pair(Some(i), Some(i + 1)) } else { single(i) });
                i += 2;
            }
            v
        }
        Sheets::Booklet => {
            let m = n.next_multiple_of(4);
            let page = |i: usize| (i < n).then_some(i);
            (0..m / 2).map(|s| if s % 2 == 0 { pair(page(m - 1 - s), page(s)) } else { pair(page(s), page(m - 1 - s)) }).filter(|s| !s.places.is_empty()).collect()
        }
        Sheets::Grid { cols, rows, gap, paper, repeat } => {
            let (cols, rows) = (cols.clamp(1, 100), rows.clamp(1, 100));
            let per = cols * rows;
            let count = if repeat { n } else { n.div_ceil(per) };
            (0..count)
                .map(|s| {
                    let [w, h] = size(if repeat { s } else { s * per });
                    let g = gap.map(|v| v.max(0.0) * MM);
                    let own = [0, 1].map(|i| b.min(g[i] / 2.0));
                    let places = (0..per)
                        .map(|i| (i, if repeat { s } else { s * per + i }))
                        .filter(|p| p.1 < n)
                        .map(|(i, page)| {
                            let (c, r) = (i % cols, i / cols);
                            // Zwischen den Nutzen reicht der Beschnitt höchstens bis zur Mitte.
                            let e = [c == 0, r == rows - 1, c == cols - 1, r == 0];
                            Place { page, at: [c as f32 * (w + g[0]), (rows - 1 - r) as f32 * (h + g[1])], bleed: std::array::from_fn(|k| if e[k] { b } else { own[k % 2] }) }
                        })
                        .collect();
                    Sheet { size: [cols as f32 * (w + g[0]) - g[0], rows as f32 * (h + g[1]) - g[1]], paper: Some(paper.map(|v| v * MM)), places }
                })
                .collect()
        }
    }
}

fn marks(s: &Sheet, sizes: &dyn Fn(usize) -> [f32; 2], from: [f32; 2], bleed: f32, label: &str, k: &Look) -> String {
    let ink = match k.mode {
        Mode::Cmyk => "1 1 1 1",
        Mode::Gray => "0",
        _ => "0 0 0",
    };
    let mut o = format!("{ink} SC {ink} sc 0.25 w\n");
    let [w, h] = s.size;
    let (a, b) = (MARK[0].max(bleed), MARK[0].max(bleed) + MARK[1]);
    let mut seen: Vec<(bool, i32)> = vec![];
    let mut once = |x: bool, v: f32| {
        let q = (x, (v * 10.0).round() as i32);
        !seen.contains(&q) && {
            seen.push(q);
            true
        }
    };
    let line = |o: &mut String, x0: f32, y0: f32, x1: f32, y1: f32| {
        let _ = writeln!(o, "{:.3} {:.3} m {:.3} {:.3} l S", from[0] + x0, from[1] + y0, from[0] + x1, from[1] + y1);
    };
    for p in &s.places {
        let z = sizes(p.page);
        for x in [p.at[0], p.at[0] + z[0]] {
            if once(true, x) {
                line(&mut o, x, -a, x, -b);
                line(&mut o, x, h + a, x, h + b);
            }
        }
        for y in [p.at[1], p.at[1] + z[1]] {
            if once(false, y) {
                line(&mut o, -a, y, -b, y);
                line(&mut o, w + a, y, w + b, y);
            }
        }
    }
    // Passkreuze in der Mitte jeder Seite, etwas neben der Achse, damit sie keine Schneidmarke treffen
    let m = (a + b) / 2.0;
    for (x, y) in [(w * 0.5 + 9.0, -m), (w * 0.5 + 9.0, h + m), (-m, h * 0.5 + 9.0), (w + m, h * 0.5 + 9.0)] {
        line(&mut o, x - 5.0, y, x + 5.0, y);
        line(&mut o, x, y - 5.0, x, y + 5.0);
        let (cx, cy, r, q) = (from[0] + x, from[1] + y, 3.0f32, 3.0 * 0.5523);
        let _ = writeln!(
            o,
            "{:.3} {cy:.3} m {:.3} {:.3} {:.3} {:.3} {cx:.3} {:.3} c {:.3} {:.3} {:.3} {:.3} {:.3} {cy:.3} c {:.3} {:.3} {:.3} {:.3} {cx:.3} {:.3} c {:.3} {:.3} {:.3} {:.3} {:.3} {cy:.3} c S",
            cx + r, cx + r, cy + q, cx + q, cy + r, cy + r, cx - q, cy + r, cx - r, cy + q, cx - r, cx - r, cy - q, cx - q, cy - r, cy - r, cx + q, cy - r, cx + r, cy - q, cx + r
        );
    }
    // Farbkeil und Beschriftung
    let bars: &[&str] = match k.mode {
        Mode::Cmyk => &["1 0 0 0", "0 1 0 0", "0 0 1 0", "0 0 0 1", "1 1 0 0", "0 1 1 0", "1 0 1 0", "0 0 0 0.5"],
        Mode::Gray => &["0", "0.25", "0.5", "0.75"],
        _ => &["1 0 0", "0 1 0", "0 0 1", "0 0 0", "0.5 0.5 0.5"],
    };
    let z = 9.0;
    if w > 40.0 + z * bars.len() as f32 {
        for (i, c) in bars.iter().enumerate() {
            let _ = writeln!(o, "{c} sc {:.3} {:.3} {z} {z} re f", from[0] + 12.0 + i as f32 * z, from[1] + h + m - z / 2.0);
        }
        let _ = writeln!(o, "{ink} sc");
    }
    let t = TextSpec { text: label.into(), size: 6.5, color: [0, 0, 0, 255], ..Default::default() };
    let f = Frame { trim: IRect::new(0, 0, 1, 0), k: 1.0 };
    for (_, p) in outlines(&t) {
        if p.bounds().width() < w - 24.0 {
            if let Some(p) = p.transform(tiny_skia::Transform::from_translate(from[0] + 12.0, -(from[1] - m - 2.0))) {
                f.path(&p, &mut o);
                o.push_str("f\n");
            }
        }
    }
    o
}

/// Jahr, Monat, Tag, Stunde, Minute und Sekunde in Weltzeit.
pub fn clock(secs: u64) -> [u64; 6] {
    let (days, s) = (secs / 86400, secs % 86400);
    let z = days + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    [yoe + era * 400 + u64::from(m <= 2), m, doy - (153 * mp + 2) / 5 + 1, s / 3600, s / 60 % 60, s % 60]
}
fn hex(s: &str) -> String {
    s.encode_utf16().fold("<FEFF".to_string(), |mut o, c| {
        let _ = write!(o, "{c:04X}");
        o
    }) + ">"
}
fn xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Schreibt das Dokument. Ohne Seiten wird das ganze Bild eine.
pub fn encode(doc: &Document, comp: &Compositor, job: &Job) -> Result<Vec<u8>> {
    let mut d = doc.clone();
    if d.pages().is_empty() {
        let mut l = Layer::group("", std::mem::take(&mut d.layers));
        // Als PDF steht ein Bild immer auf Papier; durchsichtige Stellen bleiben frei.
        l.board = Some(Board { rect: d.rect(), color: None });
        l.visible = true;
        d.layers = vec![l];
    }
    let x = job.standard != Standard::Plain;
    if d.depth == 32 {
        d.tone_down(8, Tonemap::Exposure { stops: 0.0, gamma: 1.0 });
    }
    let to = match d.color.mode {
        Mode::Cmyk => None,
        _ if x => Some(color::coated()),
        Mode::Rgb | Mode::Gray => None,
        _ => Some(color::srgb()),
    };
    if let Some(p) = to {
        d.change_mode(p, Intent::Relative, comp, "");
        if d.pages().is_empty() {
            let mut l = Layer::group("", std::mem::take(&mut d.layers));
            l.board = Some(Board { rect: d.rect(), color: None });
            d.layers = vec![l];
        }
    }
    let mode = if d.color.mode.is_gray() { Mode::Gray } else { d.color.mode };
    let profile = d.color.profile();
    let all = d.pages();
    let pages: Vec<usize> = if job.pages.is_empty() { (0..all.len()).collect() } else { job.pages.iter().copied().filter(|p| *p < all.len()).collect() };
    if pages.is_empty() {
        return Err(Error::Damaged("PDF"));
    }
    let k = 72.0 / d.dpi.max(1.0);
    let mut parts = Parts(vec![vec![], vec![]]);
    let n = match mode {
        Mode::Cmyk => 4,
        Mode::Gray => 1,
        _ => 3,
    };
    let device = ["DeviceGray", "", "DeviceRGB", "DeviceCMYK"][n - 1];
    let icc = if mode != Mode::Gray && !profile.icc.is_empty() { Some(parts.stream(&format!("/N {n} /Alternate /{device}"), &profile.icc)?) } else { None };
    // PDF/X beschreibt CMYK über die Druckbedingung, nicht über ein Profil an jedem Bild.
    let space = icc.filter(|_| !x).map_or(format!("/{device}"), |i| format!("[/ICCBased {i} 0 R]"));
    let look = Look { mode, soft: job.standard != Standard::X1a, vectors: job.vectors, space, n };
    let bleed_px = (job.bleed.max(0.0) * d.dpi / 25.4).ceil() as i32;
    let drawn: Vec<_> = pages
        .par_iter()
        .map(|p| {
            let l = d.layer(all[*p].id).ok_or(Error::Damaged("PDF"))?;
            Ok(draw(&d, comp, l, all[*p].rect, bleed_px, &look))
        })
        .collect::<Result<Vec<_>>>()?;
    let size = |i: usize| {
        let r = all[pages[i]].rect;
        [r.w() as f32 * k, r.h() as f32 * k]
    };
    let mut forms = vec![];
    for (i, (ops, images, alphas)) in drawn.into_iter().enumerate() {
        let mut res = String::from("/XObject <<");
        for (j, (p, solid)) in images.iter().enumerate() {
            let (v, a) = samples(p, look.mode);
            let head = format!("/Type /XObject /Subtype /Image /Width {} /Height {} /BitsPerComponent 8", p.w, p.h);
            let mask = if *solid || a.iter().all(|a| *a == 255) { String::new() } else { format!(" /SMask {} 0 R", parts.stream(&format!("{head} /ColorSpace /DeviceGray"), &a)?) };
            let id = parts.stream(&format!("{head} /ColorSpace {}{mask}", look.space), &v)?;
            let _ = write!(res, " /I{j} {id} 0 R");
        }
        let _ = write!(res, " >> /ColorSpace << /C {} >> /ExtGState <<", look.space);
        for (j, a) in alphas.iter().enumerate() {
            let _ = write!(res, " /G{j} << /Type /ExtGState /ca {a:.4} /CA {a:.4} >>");
        }
        res += " >>";
        let ([w, h], b) = (size(i), bleed_px as f32 * k);
        forms.push(parts.stream(&format!("/Type /XObject /Subtype /Form /BBox [{:.3} {:.3} {:.3} {:.3}] /Resources << {res} >>", -b, -b, w + b, h + b), format!("/C cs /C CS\n{ops}").as_bytes())?);
    }
    let sheets = plan(pages.len(), &size, job, d.book.is_some_and(|b| b.facing));
    let count = sheets.len();
    let title = if job.title.is_empty() { "PixelFlop".to_string() } else { job.title.clone() };
    let bleed = job.bleed.max(0.0) * MM;
    let mut kids = vec![];
    for (i, s) in sheets.iter().enumerate() {
        let edge = if job.marks { MARK[0].max(bleed) + MARK[1] + 2.0 * MM } else { bleed };
        let paper = s.paper.unwrap_or(s.size.map(|v| v + 2.0 * edge));
        let from = [0, 1].map(|j| (paper[j] - s.size[j]) / 2.0);
        let mut o = String::from("/C cs /C CS\n");
        for p in &s.places {
            let (z, at) = (size(p.page), [from[0] + p.at[0], from[1] + p.at[1]]);
            let _ = writeln!(o, "q {:.3} {:.3} {:.3} {:.3} re W n 1 0 0 1 {:.3} {:.3} cm /P{} Do Q", at[0] - p.bleed[0], at[1] - p.bleed[1], z[0] + p.bleed[0] + p.bleed[2], z[1] + p.bleed[1] + p.bleed[3], at[0], at[1], p.page);
        }
        if job.marks {
            let l = format!("{title}   {} / {count}", i + 1);
            o += &marks(s, &size, from, bleed, &l, &look);
        }
        let used: std::collections::BTreeSet<usize> = s.places.iter().map(|p| p.page).collect();
        let list: String = used.iter().map(|p| format!(" /P{p} {} 0 R", forms[*p])).collect();
        let c = parts.stream("", o.as_bytes())?;
        let rect = |e: f32| {
            let v = [from[0] - e, from[1] - e, from[0] + s.size[0] + e, from[1] + s.size[1] + e];
            format!("[{:.3} {:.3} {:.3} {:.3}]", v[0].max(0.0), v[1].max(0.0), v[2].min(paper[0]), v[3].min(paper[1]))
        };
        let group = if look.soft { format!(" /Group << /S /Transparency /CS {} /I true >>", look.space) } else { String::new() };
        kids.push(parts.add(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {:.3} {:.3}] /BleedBox {} /TrimBox {} /Resources << /XObject <<{list} >> /ColorSpace << /C {} >> >> /Contents {c} 0 R{group} >>",
                paper[0], paper[1], rect(bleed), rect(0.0), look.space
            )
            .into_bytes(),
        ));
    }
    let list: String = kids.iter().map(|k| format!("{k} 0 R ")).collect();
    parts.0[1] = format!("<< /Type /Pages /Kids [{list}] /Count {} >>", kids.len()).into_bytes();
    let t = clock(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()));
    let date = format!("D:{:04}{:02}{:02}{:02}{:02}{:02}Z", t[0], t[1], t[2], t[3], t[4], t[5]);
    let iso = format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z", t[0], t[1], t[2], t[3], t[4], t[5]);
    let mut info = format!("<< /Title {} /Creator (PixelFlop) /Producer (PixelFlop) /CreationDate ({date}) /ModDate ({date}) /Trapped /False", hex(&title));
    if job.standard == Standard::X1a {
        info += " /GTS_PDFXVersion (PDF/X-1:2001) /GTS_PDFXConformance (PDF/X-1a:2001)";
    }
    let info = parts.add((info + " >>").into_bytes());
    let id = crate::history::fingerprint(format!("{title}{date}{}", parts.0.iter().map(Vec::len).sum::<usize>()).as_bytes());
    let id: String = id.chars().filter(char::is_ascii_hexdigit).chain("0".repeat(32).chars()).take(32).collect();
    let mark = if job.standard == Standard::X4 { "<pdfxid:GTS_PDFXVersion>PDF/X-4</pdfxid:GTS_PDFXVersion>" } else { "" };
    let meta = format!(
        "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n<x:xmpmeta xmlns:x=\"{NS}:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description rdf:about=\"\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:xmp=\"http://ns.{NS}.com/xap/1.0/\" xmlns:pdf=\"http://ns.{NS}.com/pdf/1.3/\" xmlns:xmpMM=\"http://ns.{NS}.com/xap/1.0/mm/\" xmlns:pdfxid=\"http://www.npes.org/pdfx/ns/id/\"><dc:format>application/pdf</dc:format><dc:title><rdf:Alt><rdf:li xml:lang=\"x-default\">{}</rdf:li></rdf:Alt></dc:title><xmp:CreatorTool>PixelFlop</xmp:CreatorTool><xmp:CreateDate>{iso}</xmp:CreateDate><xmp:ModifyDate>{iso}</xmp:ModifyDate><xmp:MetadataDate>{iso}</xmp:MetadataDate><pdf:Producer>PixelFlop</pdf:Producer><pdf:Trapped>False</pdf:Trapped><xmpMM:DocumentID>uuid:{id}</xmpMM:DocumentID><xmpMM:VersionID>1</xmpMM:VersionID><xmpMM:RenditionClass>default</xmpMM:RenditionClass>{mark}</rdf:Description></rdf:RDF></x:xmpmeta>\n<?xpacket end=\"w\"?>",
        xml(&title)
    );
    let meta = parts.add([format!("<< /Type /Metadata /Subtype /XML /Length {} >>\nstream\n", meta.len()).into_bytes(), meta.into_bytes(), b"\nendstream".to_vec()].concat());
    let intent = icc.filter(|_| x).map_or(String::new(), |i| format!(" /OutputIntents [<< /Type /OutputIntent /S /GTS_PDFX /OutputConditionIdentifier (Custom) /OutputCondition {0} /Info {0} /DestOutputProfile {i} 0 R >>]", hex(&profile.name)));
    let view = if matches!(job.sheets, Sheets::Single) && d.book.is_some_and(|b| b.facing) { " /PageLayout /TwoPageRight" } else { "" };
    parts.0[0] = format!("<< /Type /Catalog /Pages 2 0 R /Metadata {meta} 0 R{intent}{view} >>").into_bytes();
    let version = match job.standard {
        Standard::X1a => "1.3",
        Standard::X4 => "1.6",
        Standard::Plain => "1.5",
    };
    let mut out = super::pdf::file(&parts.0);
    out[5..8].copy_from_slice(version.as_bytes());
    // Kennung und Angaben gehören in den Anhang am Ende.
    let tail = format!("/Root 1 0 R /Info {info} 0 R /ID [<{id}> <{id}>]");
    let at = out.windows(11).rposition(|w| w == b"/Root 1 0 R").ok_or(Error::Damaged("PDF"))?;
    out.splice(at..at + 11, tail.bytes());
    debug_assert_eq!(look.n, n);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::super::pdfin;
    use super::*;
    use crate::shape::{ShapeKind, ShapeSpec};

    fn doc() -> Document {
        let mut d = Document::new(200, 300, 72.0, None, "");
        d.start_pages("1");
        let p = d.pages()[0].id;
        let photo = PixelBuf::filled(80, 60, [200, 40, 30, 255]);
        let shape = |x: f32, y: f32, w: f32, h: f32, c: Rgba| {
            Layer::shape("F", ShapeSpec { kind: ShapeKind::Rect { radius: 0.0 }, w, h, matrix: [1.0, 0.0, 0.0, 1.0, x, y], fill: Some(FillSpec::Solid(c)), stroke: None, stroke_width: 0.0, stroke_pos: StrokePos::Center, dash: 0.0 })
        };
        let k = d.layer_mut(p).unwrap().children_mut().unwrap();
        // Reicht über den Rand hinaus in den Beschnitt
        k.push(shape(-20.0, 200.0, 240.0, 120.0, [20, 60, 200, 255]));
        k.push(Layer::raster("Foto", photo, 60, 40));
        k.push(shape(80.0, 60.0, 40.0, 20.0, [255, 255, 255, 255]));
        let mut half = shape(100.0, 180.0, 60.0, 60.0, [0, 0, 0, 255]);
        half.opacity = 0.5;
        k.push(half);
        for i in 2..=6 {
            d.add_page(i - 2, &i.to_string(), true);
        }
        d
    }
    fn near(a: [u8; 4], b: [u8; 3], tol: u8) -> bool {
        (0..3).all(|i| a[i].abs_diff(b[i]) <= tol)
    }
    #[test]
    fn pages_read_back_as_drawn() {
        let d = doc();
        let c = Compositor::default();
        for vectors in [true, false] {
            let b = encode(&d, &c, &Job { vectors, ..Default::default() }).unwrap();
            let r = pdfin::Book::open(&b).unwrap();
            assert_eq!(r.len(), 6);
            assert_eq!(r.size(0), [200.0, 300.0]);
            let p = r.render(3, 72.0, true).unwrap();
            assert_eq!((p.w, p.h), (200, 300));
            for (x, y, q) in [(5, 5, [255, 255, 255]), (70, 50, [200, 40, 30]), (90, 70, [255, 255, 255]), (20, 280, [20, 60, 200]), (110, 190, [127, 127, 127]), (130, 230, [10, 30, 100])] {
                assert!(near(p.get(x, y), q, 4), "{vectors} {x},{y}: {:?} statt {q:?}", p.get(x, y));
            }
        }
        let small = encode(&d, &c, &Job::default()).unwrap().len();
        assert!(small < encode(&d, &c, &Job { vectors: false, ..Default::default() }).unwrap().len());
    }
    #[test]
    fn bleed_shows_what_lies_beyond_the_edge() {
        let j = Job { bleed: 25.4 / 72.0 * 10.0, pages: vec![0], ..Default::default() };
        let r = pdfin::Book::open(&encode(&doc(), &Compositor::default(), &j).unwrap()).unwrap();
        assert_eq!(r.size(0).map(f32::round), [220.0, 320.0]);
        let p = r.render(0, 72.0, true).unwrap();
        assert!(near(p.get(4, 300), [20, 60, 200], 4), "{:?}", p.get(4, 300));
        assert!(near(p.get(100, 315), [20, 60, 200], 4));
    }
    #[test]
    fn print_standards_carry_their_marks() {
        let d = doc();
        for (s, head, must) in [(Standard::X4, "%PDF-1.6", "PDF/X-4"), (Standard::X1a, "%PDF-1.3", "PDF/X-1a:2001")] {
            let b = encode(&d, &Compositor::default(), &Job { standard: s, bleed: 3.0, marks: true, title: "Größe".into(), ..Default::default() }).unwrap();
            let t = String::from_utf8_lossy(&b);
            assert!(t.starts_with(head));
            for m in [must, "/OutputIntents", "/TrimBox", "/BleedBox", "/ID [<", "/Trapped /False", "/DeviceCMYK"] {
                assert!(t.contains(m), "{m}");
            }
            // PDF/X-1a kennt keine Transparenz.
            assert_eq!(t.contains("/SMask") || t.contains("/ca ") || t.contains("/Transparency"), s == Standard::X4);
            assert_eq!(pdfin::Book::open(&b).unwrap().len(), 6);
        }
    }
    #[test]
    fn booklet_pairs_outer_pages() {
        let order = |n, job: &Job| -> Vec<Vec<usize>> { plan(n, &|_| [10.0, 20.0], job, true).iter().map(|s| s.places.iter().map(|p| p.page).collect()).collect() };
        let b = Job { sheets: Sheets::Booklet, ..Default::default() };
        assert_eq!(order(8, &b), [[7, 0], [1, 6], [5, 2], [3, 4]]);
        assert_eq!(order(6, &b), [vec![0], vec![1], vec![5, 2], vec![3, 4]]);
        assert_eq!(order(4, &Job { sheets: Sheets::Spreads, ..Default::default() }), [vec![0], vec![1, 2], vec![3]]);
        let g = Job { sheets: Sheets::Grid { cols: 2, rows: 2, gap: [0.0; 2], paper: [210.0, 297.0], repeat: false }, ..Default::default() };
        assert_eq!(order(5, &g), [vec![0, 1, 2, 3], vec![4]]);
    }
    #[test]
    fn dates_count_right() {
        assert_eq!(clock(0), [1970, 1, 1, 0, 0, 0]);
        assert_eq!(clock(1_709_210_096), [2024, 2, 29, 12, 34, 56]);
    }
}
