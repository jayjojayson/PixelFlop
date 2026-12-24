//! Textebenen: Systemschriften, Formung mit rustybuzz, Umrisse als Pfade.

use crate::buffer::{PixelBuf, Rgba};
use crate::shape::{rasterize_path, ts};
use fontdb::{Database, Family, ID, Query, Style, Weight};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;
use tiny_skia::{Path, PathBuilder, Transform};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Align {
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextSpec {
    pub text: String,
    pub family: String,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub caps: bool,
    pub color: Rgba,
    pub align: Align,
    /// Zeilenabstand als Vielfaches der Größe.
    pub leading: f32,
    /// Laufweite in Tausendstel Geviert.
    pub tracking: f32,
    /// Breite des Absatztextes; ohne Wert läuft jede Zeile frei.
    pub box_width: Option<f32>,
    /// Verkrümmung: 0 aus, 1 Bogen, 2 Flagge, 3 Wulst.
    pub warp: u8,
    pub warp_amount: f32,
    pub matrix: [f32; 6],
}
impl Default for TextSpec {
    fn default() -> Self {
        Self {
            text: String::new(),
            family: default_family(),
            size: 48.0,
            bold: false,
            italic: false,
            underline: false,
            strike: false,
            caps: false,
            color: [79, 140, 255, 255],
            align: Align::Left,
            leading: 1.2,
            tracking: 0.0,
            box_width: None,
            warp: 0,
            warp_amount: 0.3,
            matrix: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        }
    }
}

fn db() -> &'static Database {
    static DB: OnceLock<Database> = OnceLock::new();
    DB.get_or_init(|| {
        let mut d = Database::new();
        d.load_system_fonts();
        d
    })
}

/// Alle installierten Schriftfamilien, alphabetisch.
pub fn families() -> &'static [String] {
    static F: OnceLock<Vec<String>> = OnceLock::new();
    F.get_or_init(|| {
        let mut v: Vec<String> =
            db().faces().filter_map(|f| f.families.first().map(|n| n.0.clone())).filter(|n| !n.starts_with('.')).collect();
        v.sort_by_key(|s| s.to_lowercase());
        v.dedup();
        v
    })
}

pub fn default_family() -> String {
    let f = families();
    ["Helvetica Neue", "Arial", "Segoe UI", "Noto Sans", "DejaVu Sans", "Liberation Sans"]
        .iter()
        .find(|n| f.iter().any(|x| x == *n))
        .map(|s| s.to_string())
        .or_else(|| f.first().cloned())
        .unwrap_or_default()
}

fn query(name: &str, bold: bool, italic: bool) -> Option<ID> {
    db().query(&Query {
        families: &[Family::Name(name), Family::SansSerif],
        weight: if bold { Weight::BOLD } else { Weight::NORMAL },
        style: if italic { Style::Italic } else { Style::Normal },
        ..Default::default()
    })
}

struct Outline<'a> {
    b: &'a mut PathBuilder,
    x: f32,
    y: f32,
    k: f32,
    slant: f32,
}
impl Outline<'_> {
    fn t(&self, x: f32, y: f32) -> (f32, f32) {
        (self.x + (x + y * self.slant) * self.k, self.y - y * self.k)
    }
}
impl rustybuzz::ttf_parser::OutlineBuilder for Outline<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        let p = self.t(x, y);
        self.b.move_to(p.0, p.1);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.t(x, y);
        self.b.line_to(p.0, p.1);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (a, p) = (self.t(x1, y1), self.t(x, y));
        self.b.quad_to(a.0, a.1, p.0, p.1);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (a, c, p) = (self.t(x1, y1), self.t(x2, y2), self.t(x, y));
        self.b.cubic_to(a.0, a.1, c.0, c.1, p.0, p.1);
    }
    fn close(&mut self) {
        self.b.close();
    }
}

struct Glyph {
    font: ID,
    id: u16,
    adv: f32,
    dx: f32,
    dy: f32,
    space: bool,
}

fn has_char(id: ID, c: char) -> bool {
    db().with_face_data(id, |d, i| rustybuzz::Face::from_slice(d, i).is_some_and(|f| f.glyph_index(c).is_some())).unwrap_or(false)
}

fn fallback(c: char, bold: bool, italic: bool) -> Option<ID> {
    ["Arial Unicode MS", "Segoe UI Symbol", "Noto Sans", "Noto Sans CJK SC", "Hiragino Sans", "PingFang SC", "Microsoft YaHei", "DejaVu Sans", "Apple Symbols", "Noto Emoji"]
        .iter()
        .filter_map(|n| query(n, bold, italic))
        .find(|id| has_char(*id, c))
}

/// Formt eine Zeile; fehlende Zeichen kommen aus Ersatzschriften.
fn shape_line(s: &TextSpec, font: ID, line: &str) -> Vec<Glyph> {
    let mut runs: Vec<(ID, String)> = vec![];
    for c in line.chars() {
        let id = if c.is_whitespace() || has_char(font, c) { font } else { fallback(c, s.bold, s.italic).unwrap_or(font) };
        match runs.last_mut() {
            Some((f, t)) if *f == id => t.push(c),
            _ => runs.push((id, c.to_string())),
        }
    }
    let mut out = vec![];
    for (id, t) in runs {
        db().with_face_data(id, |data, idx| {
            let Some(face) = rustybuzz::Face::from_slice(data, idx) else { return };
            let k = s.size / face.units_per_em() as f32;
            let mut buf = rustybuzz::UnicodeBuffer::new();
            buf.push_str(&t);
            let g = rustybuzz::shape(&face, &[], buf);
            for (i, p) in g.glyph_infos().iter().zip(g.glyph_positions()) {
                out.push(Glyph {
                    font: id,
                    id: i.glyph_id as u16,
                    adv: p.x_advance as f32 * k + s.tracking / 1000.0 * s.size,
                    dx: p.x_offset as f32 * k,
                    dy: p.y_offset as f32 * k,
                    space: t[i.cluster as usize..].starts_with(char::is_whitespace),
                });
            }
        });
    }
    out
}

fn width(g: &[Glyph]) -> f32 {
    let end = g.iter().rposition(|g| !g.space).map_or(0, |i| i + 1);
    g[..end].iter().map(|g| g.adv).sum()
}

/// Bricht einen Absatz an Wortgrenzen um.
fn wrap(g: Vec<Glyph>, max: f32) -> Vec<Vec<Glyph>> {
    let mut lines = vec![];
    let mut line: Vec<Glyph> = vec![];
    let mut word: Vec<Glyph> = vec![];
    let flush = |line: &mut Vec<Glyph>, word: &mut Vec<Glyph>, lines: &mut Vec<Vec<Glyph>>| {
        let lw: f32 = line.iter().map(|g| g.adv).sum();
        if !line.is_empty() && lw + width(word) > max {
            lines.push(std::mem::take(line));
        }
        line.append(word);
    };
    for x in g {
        let sp = x.space;
        word.push(x);
        if sp {
            flush(&mut line, &mut word, &mut lines);
        }
    }
    flush(&mut line, &mut word, &mut lines);
    lines.push(line);
    lines
}

/// Umriss des Textes in Textkoordinaten; die erste Grundlinie liegt bei y = 0.
pub fn outline(s: &TextSpec) -> Option<Path> {
    let font = query(&s.family, s.bold, s.italic)?;
    let mut b = PathBuilder::new();
    // Schräg stellen, wenn die Familie keinen kursiven Schnitt hat.
    let slant = if s.italic && db().face(font).is_some_and(|f| f.style == Style::Normal) { 0.21 } else { 0.0 };
    let text = if s.caps { s.text.to_uppercase() } else { s.text.clone() };
    let mut lines: Vec<(Vec<Glyph>, bool)> = vec![];
    for para in text.split('\n') {
        let g = shape_line(s, font, para);
        match s.box_width {
            Some(w) if w > 0.0 => {
                let l = wrap(g, w);
                let n = l.len();
                lines.extend(l.into_iter().enumerate().map(|(i, g)| (g, i + 1 == n)));
            }
            _ => lines.push((g, true)),
        }
    }
    let mut y = 0.0;
    for (g, last) in &lines {
        let w = width(g);
        let bw = s.box_width.unwrap_or(0.0);
        let free = s.box_width.is_some();
        let mut x = match s.align {
            Align::Center => (if free { bw } else { 0.0 } - w) / 2.0,
            Align::Right => (if free { bw } else { 0.0 }) - w,
            _ => 0.0,
        };
        let end = g.iter().rposition(|g| !g.space).map_or(0, |i| i + 1);
        let gaps = g[..end].iter().filter(|g| g.space).count();
        let extra = if s.align == Align::Justify && free && !last && gaps > 0 { (bw - w) / gaps as f32 } else { 0.0 };
        let x0 = x;
        for gl in g {
            db().with_face_data(gl.font, |d, i| {
                if let Some(f) = rustybuzz::Face::from_slice(d, i) {
                    let k = s.size / f.units_per_em() as f32;
                    let mut o = Outline { b: &mut b, x: x + gl.dx, y: y - gl.dy, k, slant };
                    f.outline_glyph(rustybuzz::ttf_parser::GlyphId(gl.id), &mut o);
                }
            });
            x += gl.adv + if gl.space { extra } else { 0.0 };
        }
        let th = (s.size * 0.06).max(1.0);
        let mut bar = |top: f32| {
            if let Some(r) = tiny_skia::Rect::from_xywh(x0, top, (w + extra * gaps as f32).max(0.0), th) {
                b.push_rect(r);
            }
        };
        if s.underline {
            bar(y + s.size * 0.12);
        }
        if s.strike {
            bar(y - s.size * 0.3);
        }
        y += s.size * s.leading;
    }
    let p = b.finish()?;
    if s.warp == 0 { Some(p) } else { warp_path(&p, s.warp, s.warp_amount) }
}

/// Verkrümmt einen Umriss. Lange Strecken werden vorher unterteilt.
fn warp_path(p: &Path, kind: u8, amount: f32) -> Option<Path> {
    use tiny_skia::PathSegment::*;
    let r = p.bounds();
    let (w, h) = (r.width().max(1.0), r.height().max(1.0));
    let f = |x: f32, y: f32| -> (f32, f32) {
        let u = (x - r.left()) / w;
        let v = (y - r.top()) / h;
        match kind {
            1 => {
                // Bogen: Text liegt auf einem Kreisabschnitt.
                let a = amount * std::f32::consts::PI;
                if a.abs() < 1e-3 {
                    return (x, y);
                }
                let rad = w / a;
                let t = (u - 0.5) * a;
                let q = rad + (r.bottom() - y);
                (r.left() + w / 2.0 + q * t.sin(), r.bottom() + rad - q * t.cos())
            }
            2 => (x, y - (u * std::f32::consts::TAU).sin() * amount * h * 0.6),
            _ => {
                let k = 1.0 + (u * std::f32::consts::PI).sin() * amount * 1.4;
                (x, r.top() + h / 2.0 + (v - 0.5) * h * k)
            }
        }
    };
    let mut b = PathBuilder::new();
    let mut cur = (0.0f32, 0.0f32);
    let mut start = cur;
    let line = |b: &mut PathBuilder, a: (f32, f32), e: (f32, f32)| {
        let n = (((e.0 - a.0).hypot(e.1 - a.1) / (h * 0.06).max(1.0)).ceil() as usize).clamp(1, 64);
        for i in 1..=n {
            let t = i as f32 / n as f32;
            let q = f(a.0 + (e.0 - a.0) * t, a.1 + (e.1 - a.1) * t);
            b.line_to(q.0, q.1);
        }
    };
    for s in p.segments() {
        match s {
            MoveTo(q) => {
                let t = f(q.x, q.y);
                b.move_to(t.0, t.1);
                cur = (q.x, q.y);
                start = cur;
            }
            LineTo(q) => {
                line(&mut b, cur, (q.x, q.y));
                cur = (q.x, q.y);
            }
            QuadTo(c, q) => {
                let (c, t) = (f(c.x, c.y), f(q.x, q.y));
                b.quad_to(c.0, c.1, t.0, t.1);
                cur = (q.x, q.y);
            }
            CubicTo(c, d, q) => {
                let (c, d, t) = (f(c.x, c.y), f(d.x, d.y), f(q.x, q.y));
                b.cubic_to(c.0, c.1, d.0, d.1, t.0, t.1);
                cur = (q.x, q.y);
            }
            Close => {
                line(&mut b, cur, start);
                b.close();
                cur = start;
            }
        }
    }
    b.finish()
}

pub fn render(s: &TextSpec) -> (PixelBuf, i32, i32) {
    let empty = (PixelBuf::default(), s.matrix[4] as i32, s.matrix[5] as i32);
    let t: Transform = ts(s.matrix);
    let Some((m, x, y)) = outline(s).and_then(|p| p.transform(t)).as_ref().and_then(rasterize_path) else { return empty };
    let c = s.color;
    let data = m.data.iter().flat_map(|a| [c[0], c[1], c[2], (*a as u32 * c[3] as u32 / 255) as u8]).collect();
    (PixelBuf { w: m.w, h: m.h, data }, x, y)
}
