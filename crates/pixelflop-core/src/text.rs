//! Textebenen: Systemschriften, Formung mit rustybuzz, Umrisse als Pfade.

use crate::buffer::{IRect, PixelBuf, Rgba};
use crate::shape::{rasterize_path, ts};
use fontdb::{Database, Family, ID, Query, Style, Weight};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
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
    /// Teile mit eigenem Format; alles andere folgt den Angaben oben.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spans: Vec<Span>,
    #[serde(default)]
    pub dir: Dir,
}

/// Schreibrichtung der Absätze.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Dir {
    /// Das erste Zeichen mit eindeutiger Richtung entscheidet.
    #[default]
    Auto,
    Ltr,
    Rtl,
}

/// Zeichenformat.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Look {
    pub family: String,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub caps: bool,
    pub color: Rgba,
    pub tracking: f32,
}
impl Look {
    /// Überträgt nur, was sich zwischen `a` und `b` geändert hat.
    fn patch(&mut self, a: &Look, b: &Look) {
        macro_rules! each {
            ($($f:ident)*) => { $(if a.$f != b.$f { self.$f = b.$f.clone(); })* };
        }
        each!(family size bold italic underline strike caps color tracking);
    }
}

/// Format eines Abschnitts, gezählt in Zeichen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Span {
    pub from: usize,
    pub to: usize,
    pub look: Look,
}

impl TextSpec {
    pub fn look(&self) -> Look {
        Look {
            family: self.family.clone(),
            size: self.size,
            bold: self.bold,
            italic: self.italic,
            underline: self.underline,
            strike: self.strike,
            caps: self.caps,
            color: self.color,
            tracking: self.tracking,
        }
    }
    pub fn set_look(&mut self, l: Look) {
        (self.family, self.size, self.bold, self.italic, self.underline) = (l.family, l.size, l.bold, l.italic, l.underline);
        (self.strike, self.caps, self.color, self.tracking) = (l.strike, l.caps, l.color, l.tracking);
    }
    /// Der ganze Text, lückenlos in Abschnitte gleichen Formats geteilt. Nie leer.
    pub fn segments(&self) -> Vec<Span> {
        let n = self.text.chars().count();
        let base = self.look();
        let mut v = vec![];
        let mut at = 0;
        for s in &self.spans {
            let (a, b) = (s.from.clamp(at, n), s.to.min(n));
            if b <= a {
                continue;
            }
            if a > at {
                v.push(Span { from: at, to: a, look: base.clone() });
            }
            v.push(Span { from: a, to: b, look: s.look.clone() });
            at = b;
        }
        if at < n || v.is_empty() {
            v.push(Span { from: at, to: n, look: base });
        }
        v
    }
    /// Format an einer Stelle.
    pub fn look_at(&self, i: usize) -> Look {
        self.segments().into_iter().find(|s| i < s.to).map_or_else(|| self.look(), |s| s.look)
    }
    /// Ändert das Format im Bereich, ohne Bereich im ganzen Text.
    pub fn restyle(&mut self, range: Option<(usize, usize)>, old: &Look, new: &Look) {
        let mut segs = self.segments();
        let Some((a, b)) = range.filter(|r| r.0 < r.1) else {
            let mut l = self.look();
            l.patch(old, new);
            self.set_look(l);
            segs.iter_mut().for_each(|s| s.look.patch(old, new));
            self.set_segments(segs);
            return;
        };
        let mut out = vec![];
        for s in segs {
            let (x, y) = (a.clamp(s.from, s.to), b.clamp(s.from, s.to));
            let mut mid = s.look.clone();
            mid.patch(old, new);
            for (from, to, look) in [(s.from, x, s.look.clone()), (x, y, mid), (y, s.to, s.look)] {
                if from < to {
                    out.push(Span { from, to, look });
                }
            }
        }
        self.set_segments(out);
    }
    fn set_segments(&mut self, v: Vec<Span>) {
        let base = self.look();
        self.spans.clear();
        for s in v.into_iter().filter(|s| s.from < s.to && s.look != base) {
            match self.spans.last_mut() {
                Some(l) if l.to == s.from && l.look == s.look => l.to = s.to,
                _ => self.spans.push(s),
            }
        }
    }
    /// Ersetzt den Text. Formate bleiben an ihren Zeichen, Neues folgt dem Zeichen davor.
    pub fn retype(&mut self, text: String) {
        if !self.spans.is_empty() {
            let (old, new): (Vec<char>, Vec<char>) = (self.text.chars().collect(), text.chars().collect());
            let a = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
            let most = old.len().min(new.len()) - a;
            let e = old.iter().rev().zip(new.iter().rev()).take(most).take_while(|(a, b)| a == b).count();
            let cut = old.len() - e;
            // Ersetztes gibt sein Format weiter, sonst das Zeichen davor.
            let donor = if cut > a { a } else { a.saturating_sub(1) };
            let look = self.segments();
            let mut ids: Vec<usize> = look.iter().enumerate().flat_map(|(i, s)| std::iter::repeat_n(i, s.to - s.from)).collect();
            let id = ids.get(donor).copied().unwrap_or(0);
            ids.splice(a..cut, std::iter::repeat_n(id, new.len() - e - a));
            let segs = ids.iter().enumerate().map(|(i, k)| Span { from: i, to: i + 1, look: look[*k].look.clone() }).collect();
            self.set_segments(segs);
        }
        self.text = text;
        if self.text.is_empty() {
            self.spans.clear();
        }
    }
    pub fn map_colors(&mut self, f: &dyn Fn(Rgba) -> Rgba) {
        self.color = f(self.color);
        self.spans.iter_mut().for_each(|s| s.look.color = f(s.look.color));
    }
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
            spans: vec![],
            dir: Dir::Auto,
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

/// Familien, in denen sich lateinische Schrift lesen lässt, also ohne Symbolschriften.
pub fn readable_families() -> &'static [String] {
    static F: OnceLock<Vec<String>> = OnceLock::new();
    F.get_or_init(|| {
        let known = |n: &String| db().query(&Query { families: &[Family::Name(n)], ..Default::default() });
        families().iter().filter(|n| known(n).is_some_and(|id| "aZ4äßéñ".chars().all(|c| has_char(id, c)))).cloned().collect()
    })
}
/// Daten und Nummer einer installierten Familie.
pub fn font_data(name: &str, bold: bool) -> Option<(Vec<u8>, u32)> {
    let id = db().query(&Query { families: &[Family::Name(name)], weight: if bold { Weight::SEMIBOLD } else { Weight::NORMAL }, ..Default::default() })?;
    db().with_face_data(id, |d, i| (d.to_vec(), i))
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

fn has_char(id: ID, c: char) -> bool {
    db().with_face_data(id, |d, i| rustybuzz::Face::from_slice(d, i).is_some_and(|f| f.glyph_index(c).is_some())).unwrap_or(false)
}

fn fallback(c: char, bold: bool, italic: bool) -> Option<ID> {
    type Key = (char, bool, bool);
    static SEEN: OnceLock<Mutex<HashMap<Key, Option<ID>>>> = OnceLock::new();
    let seen = SEEN.get_or_init(Default::default);
    if let Some(v) = seen.lock().ok().and_then(|m| m.get(&(c, bold, italic)).copied()) {
        return v;
    }
    const FIRST: [&str; 14] = [
        "Arial", "Geeza Pro", "Arial Hebrew", "Arial Unicode MS", "Segoe UI", "Segoe UI Symbol", "Noto Sans", "Noto Sans Arabic", "Noto Sans Hebrew", "Noto Sans CJK SC",
        "Hiragino Sans", "PingFang SC", "Microsoft YaHei", "DejaVu Sans",
    ];
    let v = FIRST.iter().filter_map(|n| query(n, bold, italic)).find(|id| has_char(*id, c)).or_else(|| db().faces().map(|f| f.id).find(|id| has_char(*id, c)));
    if let Ok(mut m) = seen.lock() {
        m.insert((c, bold, italic), v);
    }
    v
}

/// Daten und Nummer einer installierten Schrift, die das Zeichen enthält.
pub fn font_for(c: char) -> Option<(Vec<u8>, u32)> {
    db().with_face_data(fallback(c, false, false)?, |d, i| (d.to_vec(), i))
}

struct Glyph {
    font: ID,
    id: u16,
    adv: f32,
    dx: f32,
    dy: f32,
    space: bool,
    /// Zugehöriges Format und Schreibrichtung (ungerade: von rechts nach links).
    look: usize,
    level: u8,
}

/// Formt einen Absatz; die Zeichen kommen in Lesereihenfolge zurück.
/// Fehlende Zeichen kommen aus Ersatzschriften.
fn shape_par(looks: &[Look], par: &[(char, usize)], base: Option<unicode_bidi::Level>) -> (Vec<Glyph>, bool) {
    let text: String = par.iter().map(|c| c.0).collect();
    let info = unicode_bidi::BidiInfo::new(&text, base);
    let right = info.paragraphs.first().map_or(base.is_some_and(|l| l.is_rtl()), |p| p.level.is_rtl());
    // Abschnitte mit gleicher Schrift, Richtung und gleichem Format.
    let mut runs: Vec<(ID, usize, u8, String)> = vec![];
    let mut at = 0;
    for &(c, k) in par {
        let level = info.levels[at].number();
        at += c.len_utf8();
        let l = &looks[k];
        let Some(font) = query(&l.family, l.bold, l.italic) else { continue };
        let same = runs.last().filter(|r| r.1 == k && r.2 == level).map(|r| r.0);
        let id = match same {
            Some(f) if c.is_whitespace() || (f == font && has_char(f, c)) => f,
            _ if c.is_whitespace() || has_char(font, c) => font,
            _ => fallback(c, l.bold, l.italic).unwrap_or(font),
        };
        match runs.last_mut() {
            Some(r) if (r.0, r.1, r.2) == (id, k, level) => r.3.push(c),
            _ => runs.push((id, k, level, c.to_string())),
        }
    }
    let mut out = vec![];
    for (id, look, level, t) in runs {
        let l = &looks[look];
        db().with_face_data(id, |data, idx| {
            let Some(face) = rustybuzz::Face::from_slice(data, idx) else { return };
            let k = l.size / face.units_per_em() as f32;
            let mut buf = rustybuzz::UnicodeBuffer::new();
            buf.push_str(&t);
            let rtl = level % 2 == 1;
            buf.set_direction(if rtl { rustybuzz::Direction::RightToLeft } else { rustybuzz::Direction::LeftToRight });
            let g = rustybuzz::shape(&face, &[], buf);
            let from = out.len();
            for (i, p) in g.glyph_infos().iter().zip(g.glyph_positions()) {
                // Laufweite trennt keine Zeichen, die übereinander stehen.
                let track = if p.x_advance == 0 { 0.0 } else { l.tracking / 1000.0 * l.size };
                out.push(Glyph {
                    font: id,
                    id: i.glyph_id as u16,
                    adv: p.x_advance as f32 * k + track,
                    dx: p.x_offset as f32 * k,
                    dy: p.y_offset as f32 * k,
                    space: t[i.cluster as usize..].starts_with(char::is_whitespace),
                    look,
                    level,
                });
            }
            if rtl {
                out[from..].reverse();
            }
        });
    }
    (out, right)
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

/// Bringt eine Zeile von der Lese- in die Anzeigereihenfolge.
fn reorder(g: &mut [Glyph]) {
    let max = g.iter().map(|g| g.level).max().unwrap_or(0);
    for level in (1..=max).rev() {
        let mut i = 0;
        while i < g.len() {
            let n = g[i..].iter().take_while(|g| g.level >= level).count();
            g[i..i + n].reverse();
            i += n.max(1);
        }
    }
}

/// Umrisse des Textes in Textkoordinaten, einer je Farbe; die erste Grundlinie liegt bei y = 0.
pub fn outlines(s: &TextSpec) -> Vec<(Rgba, Path)> {
    let segs = s.segments();
    let looks: Vec<Look> = segs.iter().map(|s| s.look.clone()).collect();
    let mut pars: Vec<(Vec<(char, usize)>, usize)> = vec![];
    let mut cur = vec![];
    let mut k = 0;
    for (i, c) in s.text.chars().enumerate() {
        while segs[k].to <= i {
            k += 1;
        }
        if c == '\n' {
            pars.push((std::mem::take(&mut cur), k));
        } else if looks[k].caps {
            cur.extend(c.to_uppercase().map(|c| (c, k)));
        } else {
            cur.push((c, k));
        }
    }
    pars.push((cur, k));
    let base = match s.dir {
        Dir::Auto => None,
        Dir::Ltr => Some(unicode_bidi::Level::ltr()),
        Dir::Rtl => Some(unicode_bidi::Level::rtl()),
    };
    // Zeile, letzte im Absatz, von rechts nach links, Höhe
    let mut lines: Vec<(Vec<Glyph>, bool, bool, f32)> = vec![];
    for (par, k) in &pars {
        let (g, right) = shape_par(&looks, par, base);
        let parts = match s.box_width {
            Some(w) if w > 0.0 => wrap(g, w),
            _ => vec![g],
        };
        let n = parts.len();
        for (i, g) in parts.into_iter().enumerate() {
            let h = g.iter().map(|g| looks[g.look].size).reduce(f32::max).unwrap_or(looks[*k].size);
            lines.push((g, i + 1 == n, right, h * s.leading));
        }
    }
    let mut out: Vec<(Rgba, PathBuilder)> = vec![];
    let (bw, free) = (s.box_width.unwrap_or(0.0), s.box_width.is_some());
    let mut y = 0.0;
    for (n, (mut g, last, right, high)) in lines.into_iter().enumerate() {
        if n > 0 {
            y += high;
        }
        let w = width(&g);
        let end = g.iter().rposition(|g| !g.space).map_or(0, |i| i + 1);
        let gaps = g[..end].iter().filter(|g| g.space).count();
        let full = s.align == Align::Justify && free && !last && gaps > 0;
        let extra = if full { (bw - w) / gaps as f32 } else { 0.0 };
        let mut x = match s.align {
            Align::Center => (bw - w) / 2.0,
            Align::Right => bw - w,
            Align::Justify if right && !full => bw - w,
            _ => 0.0,
        };
        // Leerraum am Zeilenende steht in Leserichtung hinter der Zeile.
        g[end..].iter_mut().for_each(|g| g.level = right as u8);
        if right {
            x -= g[end..].iter().map(|g| g.adv).sum::<f32>();
        }
        let tail = g.len() - end;
        reorder(&mut g);
        let shown = if right { tail..g.len() } else { 0..end };
        let mut bars: Vec<(usize, f32, f32)> = vec![];
        for (i, gl) in g.iter().enumerate() {
            let l = &looks[gl.look];
            let b = match out.iter().position(|o| o.0 == l.color) {
                Some(i) => &mut out[i].1,
                None => {
                    out.push((l.color, PathBuilder::new()));
                    &mut out.last_mut().expect("eben angelegt").1
                }
            };
            // Schräg stellen, wenn die Familie keinen kursiven Schnitt hat.
            let slant = if l.italic && db().face(gl.font).is_some_and(|f| f.style == Style::Normal) { 0.21 } else { 0.0 };
            db().with_face_data(gl.font, |d, i| {
                if let Some(f) = rustybuzz::Face::from_slice(d, i) {
                    let k = l.size / f.units_per_em() as f32;
                    let mut o = Outline { b, x: x + gl.dx, y: y - gl.dy, k, slant };
                    f.outline_glyph(rustybuzz::ttf_parser::GlyphId(gl.id), &mut o);
                }
            });
            let inner = shown.contains(&i);
            let x1 = x + gl.adv + if gl.space && inner { extra } else { 0.0 };
            if inner {
                match bars.last_mut() {
                    Some(b) if b.0 == gl.look => b.2 = x1,
                    _ => bars.push((gl.look, x, x1)),
                }
            }
            x = x1;
        }
        for (k, a, e) in bars {
            let l = &looks[k];
            let Some(b) = out.iter_mut().find(|o| o.0 == l.color) else { continue };
            for (on, top) in [(l.underline, y + l.size * 0.12), (l.strike, y - l.size * 0.3)] {
                if let (true, Some(r)) = (on, tiny_skia::Rect::from_xywh(a, top, (e - a).max(0.0), (l.size * 0.06).max(1.0))) {
                    b.1.push_rect(r);
                }
            }
        }
    }
    let v: Vec<(Rgba, Path)> = out.into_iter().filter_map(|(c, b)| Some((c, b.finish()?))).collect();
    if s.warp == 0 {
        return v;
    }
    let Some(r) = v.iter().map(|p| p.1.bounds()).reduce(|a, b| {
        tiny_skia::Rect::from_ltrb(a.left().min(b.left()), a.top().min(b.top()), a.right().max(b.right()), a.bottom().max(b.bottom())).unwrap_or(a)
    }) else {
        return v;
    };
    v.into_iter().filter_map(|(c, p)| Some((c, warp_path(&p, r, s.warp, s.warp_amount)?))).collect()
}

/// Verkrümmt einen Umriss. Lange Strecken werden vorher unterteilt.
fn warp_path(p: &Path, r: tiny_skia::Rect, kind: u8, amount: f32) -> Option<Path> {
    use tiny_skia::PathSegment::*;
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
    let parts: Vec<_> = outlines(s).into_iter().filter_map(|(c, p)| Some((c, rasterize_path(&p.transform(t)?)?))).collect();
    let Some(r) = parts.iter().map(|(_, (m, x, y))| IRect::from_size(*x, *y, m.w, m.h)).reduce(|a, b| a.union(&b)) else { return empty };
    let mut out = PixelBuf::new(r.w() as u32, r.h() as u32);
    for (c, (m, x, y)) in &parts {
        for (i, a) in m.data.iter().enumerate().filter(|a| *a.1 > 0) {
            let (px, py) = (x - r.x0 + (i as u32 % m.w) as i32, y - r.y0 + (i as u32 / m.w) as i32);
            let (a, o) = ((*a as u32 * c[3] as u32 / 255) as f32 / 255.0, out.get(px, py));
            let b = o[3] as f32 / 255.0 * (1.0 - a);
            // Wo sich Farben berühren, mischen sie sich nach ihrer Deckung.
            let mix = |i: usize| ((c[i] as f32 * a + o[i] as f32 * b) / (a + b).max(1e-6) + 0.5) as u8;
            out.set(px, py, [mix(0), mix(1), mix(2), ((a + b) * 255.0 + 0.5) as u8]);
        }
    }
    (out, r.x0, r.y0)
}
