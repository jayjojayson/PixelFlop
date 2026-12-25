//! Maße, Mittellinien, Hinweise und Zeichen, die an Kanten, Punkten und Flächen des Modells hängen.

use super::lines::{Sort, Src};
use super::*;
use crate::refs::BodyId;
use std::cell::RefCell;
use std::collections::HashMap;

/// Richtung eines Längenmaßes.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Way {
    Flat,
    Upright,
    #[default]
    Along,
}
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tol {
    #[default]
    None,
    /// Gleiche Abweichung nach oben und unten.
    Even(f64),
    /// Oberes und unteres Abmaß.
    Limits(f64, f64),
    /// Passung, etwa H7.
    Fit(String),
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    #[default]
    Plain,
    /// Hilfsmaß in Klammern.
    Extra,
    /// Theoretisch genaues Maß im Rahmen.
    Exact,
}
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Text {
    pub before: String,
    pub after: String,
    pub tol: Tol,
    pub style: Style,
}
/// Bearbeitung der Oberfläche.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rough {
    Any,
    /// Abgetragen, etwa gefräst.
    #[default]
    Cut,
    /// Bleibt, wie sie ist.
    Raw,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Seam {
    #[default]
    Fillet,
    Square,
    V,
    HalfV,
    Y,
    U,
    Spot,
    Plug,
}
impl Seam {
    pub const ALL: [Seam; 8] = [Seam::Fillet, Seam::Square, Seam::V, Seam::HalfV, Seam::Y, Seam::U, Seam::Spot, Seam::Plug];
}
/// Form, Richtung, Ort und Lauf.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Geo {
    Straight,
    #[default]
    Flat,
    Round,
    Cylinder,
    Line,
    Surface,
    Parallel,
    Square,
    Angle,
    Position,
    Concentric,
    Symmetry,
    Runout,
    TotalRunout,
}
impl Geo {
    pub const ALL: [Geo; 14] = [Geo::Straight, Geo::Flat, Geo::Round, Geo::Cylinder, Geo::Line, Geo::Surface, Geo::Parallel, Geo::Square, Geo::Angle, Geo::Position, Geo::Concentric, Geo::Symmetry, Geo::Runout, Geo::TotalRunout];
}
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum What {
    Length { a: Spot, b: Spot, #[serde(default)] way: Way, /** Durchmesser von der Seite. */ #[serde(default)] round: bool, #[serde(default)] text: Text },
    Round { edge: EdgeRef, #[serde(default)] radius: bool, #[serde(default)] text: Text },
    Angle { a: EdgeRef, b: EdgeRef, #[serde(default)] text: Text },
    /// Mittenkreuz eines Kreises.
    Cross { edge: EdgeRef },
    /// Achse einer runden Fläche.
    Axis { face: FaceRef },
    /// Mittellinie zwischen zwei Punkten.
    Middle { a: Spot, b: Spot },
    Note { #[serde(default)] to: Option<Spot>, text: String },
    Rough { to: Spot, #[serde(default)] sort: Rough, #[serde(default)] text: String },
    Weld { to: Spot, #[serde(default)] seam: Seam, #[serde(default)] size: String, #[serde(default)] long: String, #[serde(default)] tail: String, #[serde(default)] both: bool, #[serde(default)] around: bool, #[serde(default)] site: bool },
    Shape { to: Spot, #[serde(default)] sort: Geo, value: String, #[serde(default)] round: bool, #[serde(default)] datums: Vec<String> },
    Datum { to: Spot, letter: String },
    Balloon { to: Spot },
}
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Mark {
    pub id: u32,
    /// 0 steht frei auf dem Blatt.
    #[serde(default)]
    pub view: u32,
    /// Lage des Textes auf dem Papier, gemessen von der Mitte der Ansicht.
    #[serde(default)]
    pub at: V2,
    #[serde(flatten)]
    pub what: What,
}

/// Breite eines Textes mit der Höhe 1.
pub fn wide(text: &str) -> f64 {
    thread_local!(static SEEN: RefCell<HashMap<String, f64>> = RefCell::default());
    SEEN.with(|s| {
        if let Some(w) = s.borrow().get(text) {
            return *w;
        }
        let w = glyphs(text, false).iter().flatten().map(|p| p[0]).fold(0.0, f64::max);
        let mut s = s.borrow_mut();
        if s.len() > 4000 {
            s.clear();
        }
        s.insert(text.into(), w);
        w
    })
}
/// Umrisse eines Textes, dessen Großbuchstaben die Höhe 1 haben.
pub fn glyphs(text: &str, bold: bool) -> Vec<Vec<V2>> {
    thread_local!(static CAP: std::cell::OnceCell<f64> = const { std::cell::OnceCell::new() });
    let cap = CAP.with(|c| *c.get_or_init(|| crate::sketch::text_outline("H", "", false, false, 1.0).iter().flatten().map(|p| p[1]).fold(0.0, f64::max).max(0.3)));
    crate::sketch::text_outline(text, "", bold, false, 1.0 / cap)
}

/// Sammelt, was zu einem Zeichen gehört.
pub(super) struct Pad<'a> {
    pub ink: &'a mut Vec<Ink>,
    pub of: Owner,
    /// Schrifthöhe
    pub h: f64,
}
impl Pad<'_> {
    pub fn draw(&mut self, p: Path, pen: Pen) {
        self.ink.push(Ink { shape: Shape::Line(p, pen), of: self.of });
    }
    pub fn line(&mut self, a: V2, b: V2) {
        self.draw(Path::line(a, b), Pen::Dim);
    }
    pub fn poly(&mut self, p: Vec<V2>) {
        self.draw(Path::Poly(p), Pen::Dim);
    }
    pub fn fill(&mut self, p: Vec<V2>) {
        self.ink.push(Ink { shape: Shape::Fill(p), of: self.of });
    }
    pub fn text(&mut self, at: V2, text: &str, size: f64, angle: f64, align: i8) {
        if !text.is_empty() {
            self.ink.push(Ink { shape: Shape::Text { at, text: text.into(), size, angle, align, bold: false }, of: self.of });
        }
    }
    /// Pfeilspitze bei `tip`, die in Richtung `d` zeigt.
    pub fn arrow(&mut self, tip: V2, d: V2) {
        let (l, w) = (self.h * 0.86, self.h * 0.15);
        let b = add2(tip, mul2(d, -l));
        self.fill(vec![tip, add2(b, mul2(perp(d), w)), add2(b, mul2(perp(d), -w))]);
    }
    /// Text entlang einer Richtung, mittig über `mid`. Gibt die halbe Breite an.
    fn dim_text(&mut self, mid: V2, u: V2, t: &Label) -> f64 {
        let half = t.width(self.h) / 2.0;
        let (n, a) = (perp(u), angle2(u));
        let gap = self.h * 0.35;
        let mut x = -half;
        let at = |x: f64, y: f64| add2(mid, add2(mul2(u, x), mul2(n, gap + y)));
        self.text(at(x, 0.0), &t.main, self.h, a, -1);
        x += wide(&t.main) * self.h + self.h * 0.25;
        if let Some([up, low]) = &t.limits {
            self.text(at(x, self.h * 0.72), up, self.h * 0.62, a, -1);
            self.text(at(x, -self.h * 0.08), low, self.h * 0.62, a, -1);
        }
        if t.boxed {
            let (g, y0, y1) = (self.h * 0.3, -self.h * 0.25, self.h * 1.25);
            let c = [at(-half - g, y0), at(half + g, y0), at(half + g, y1), at(-half - g, y1), at(-half - g, y0)];
            self.poly(c.to_vec());
        }
        half
    }
    /// Hinweislinie von einer Stelle zu einem Text; der letzte Abschnitt liegt waagerecht. Gibt an, ob der Text rechts steht.
    fn leader(&mut self, tip: V2, at: V2, dot: bool) -> bool {
        let right = at[0] >= tip[0];
        let knee = [at[0] - if right { self.h } else { -self.h }, at[1]];
        self.poly(vec![tip, knee, at]);
        let d = unit2(sub2(tip, knee));
        if dot {
            let r = self.h * 0.14;
            self.fill((0..12).map(|i| polar(tip, r, TAU * i as f64 / 12.0)).collect());
        } else {
            self.arrow(tip, d);
        }
        right
    }
}
/// Beschriftung eines Maßes.
struct Label {
    main: String,
    limits: Option<[String; 2]>,
    boxed: bool,
}
impl Label {
    fn new(v: String, t: &Text, comma: bool) -> Label {
        let n = |v: f64| {
            let s = crate::expr::show(v.abs());
            format!("{}{}", if v > 0.0 { "+" } else if v < 0.0 { "−" } else { "" }, if comma { s.replace('.', ",") } else { s })
        };
        let mut main = format!("{}{v}", t.before);
        let mut limits = None;
        match &t.tol {
            Tol::None => {}
            Tol::Even(x) => main += &format!(" ±{}", n(x.abs()).trim_start_matches('+')),
            Tol::Limits(a, b) => limits = Some([n(a.max(*b)), n(a.min(*b))]),
            Tol::Fit(f) => main += &format!(" {f}"),
        }
        if limits.is_none() {
            main += &t.after;
        }
        if t.style == Style::Extra {
            main = format!("({main})");
        }
        Label { main, limits, boxed: t.style == Style::Exact }
    }
    fn width(&self, h: f64) -> f64 {
        let more = self.limits.as_ref().map_or(0.0, |l| l.iter().map(|s| wide(s) * h * 0.62).fold(0.0, f64::max) + h * 0.25);
        wide(&self.main) * h + more
    }
}
/// Dreht eine Richtung so, dass Text darauf von unten oder rechts lesbar ist.
fn upright(u: V2) -> V2 {
    if u[0] < -1e-6 || (u[0].abs() <= 1e-6 && u[1] < 0.0) { mul2(u, -1.0) } else { u }
}

/// Zeichnet ein Zeichen. Der Fehler sagt, woran es nicht mehr hängt.
pub(super) fn draw(m: &Mark, s: &Sheet, v: Option<&Shown>, facts: &Facts, ink: &mut Vec<Ink>) -> Result<(), Error> {
    let mut p = Pad { ink, of: Owner::Mark(m.id), h: s.setup.text };
    let h = p.h;
    let (k, d) = if m.view == 0 { (1.0, [0.0; 2]) } else { s.map(m.view) };
    let on = |q: V2| add2(mul2(q, k), d);
    let at = if m.view == 0 { m.at } else { add2(s.place(m.view), m.at) };
    let spot = |x: &Spot| -> Result<V2, Error> {
        Ok(match (x, v) {
            (Spot::Free(q), _) => on(*q),
            (x, Some(v)) => on(v.spot(x)?),
            _ => return Err(Error::NoPoint),
        })
    };
    let v = || v.ok_or(Error::NoBody);
    let num = |x: f64, digits: usize| {
        let e = 10f64.powi(digits as i32);
        let t = crate::expr::show((x * e).round() / e);
        if facts.comma { t.replace('.', ",") } else { t }
    };
    let digits = s.setup.digits.min(6);
    match &m.what {
        What::Length { a, b, way, round, text } => {
            let (a, b) = (spot(a)?, spot(b)?);
            let u = match way {
                Way::Flat => [1.0, 0.0],
                Way::Upright => [0.0, 1.0],
                Way::Along => upright(unit2(sub2(b, a))),
            };
            let long = dot2(sub2(b, a), u);
            if long.abs() < 1e-6 {
                return Err(Error::NoPoint);
            }
            let (a, b) = if long < 0.0 { (b, a) } else { (a, b) };
            let n = perp(u);
            let lift = dot2(sub2(at, a), n);
            let foot = |q: V2| add2(q, mul2(n, lift - dot2(sub2(q, a), n)));
            for q in [a, b] {
                let f = foot(q);
                let l = dist2(q, f);
                if l > h * 0.3 {
                    let e = unit2(sub2(f, q));
                    p.line(add2(q, mul2(e, (h * 0.25).min(l))), add2(f, mul2(e, h * 0.5)));
                }
            }
            let t = Label::new(format!("{}{}", if *round { "⌀" } else { "" }, num(long.abs() / k, digits)), text, facts.comma);
            line_with(&mut p, foot(a), foot(b), at, &t);
        }
        What::Round { edge, radius, text } => {
            let (c, r, _) = v()?.round(edge)?;
            let (c, r) = (on(c), r * k);
            let t = Label::new(format!("{}{}", if *radius { "R" } else { "⌀" }, num(r / k * if *radius { 1.0 } else { 2.0 }, digits)), text, facts.comma);
            let to = sub2(at, c);
            let e = if len2(to) < 1e-6 { [std::f64::consts::FRAC_1_SQRT_2; 2] } else { unit2(to) };
            let w = t.width(h);
            if len2(to) < r && r > w * 0.6 + h * 2.0 {
                // Innen: durch die Mitte, bei Halbmessern von ihr aus
                let u = upright(e);
                let (far, near) = (add2(c, mul2(e, r)), add2(c, mul2(e, -r)));
                p.line(if *radius { c } else { near }, far);
                p.arrow(far, e);
                if !radius {
                    p.arrow(near, mul2(e, -1.0));
                }
                let mid = add2(c, mul2(e, len2(to).clamp(w / 2.0 + h * 0.6, (r - w / 2.0 - h).max(w / 2.0 + h * 0.6))));
                p.dim_text(mid, u, &t);
            } else {
                let tip = add2(c, mul2(e, r));
                let right = at[0] >= c[0];
                let end = [at[0] + if right { w + h * 0.4 } else { -w - h * 0.4 }, at[1]];
                let inside = len2(to) < r;
                p.poly(vec![tip, at, end]);
                p.arrow(tip, unit2(sub2(tip, if inside || dist2(tip, at) < 1e-6 { c } else { at })));
                p.dim_text([(at[0] + end[0]) / 2.0, at[1]], [1.0, 0.0], &t);
            }
        }
        What::Angle { a, b, text } => {
            let (a, b) = (v()?.line(a)?.map(on), v()?.line(b)?.map(on));
            let (u, w) = (unit2(sub2(a[1], a[0])), unit2(sub2(b[1], b[0])));
            let x = cross2(u, w);
            if x.abs() < 1e-6 {
                return Err(Error::NoEdge);
            }
            let c = add2(a[0], mul2(u, cross2(sub2(b[0], a[0]), w) / x));
            let to = sub2(at, c);
            let r = len2(to).max(h * 2.0);
            // Der Winkel, in dem der Text steht
            let mut dirs: Vec<(f64, [V2; 2])> = vec![(angle2(u), a), (angle2(mul2(u, -1.0)), a), (angle2(w), b), (angle2(mul2(w, -1.0)), b)];
            dirs.sort_by(|a, b| a.0.total_cmp(&b.0));
            let t = angle2(to);
            let i = (0..4).find(|i| (t - dirs[*i].0).rem_euclid(TAU) <= (dirs[(i + 1) % 4].0 - dirs[*i].0).rem_euclid(TAU)).unwrap_or(0);
            let (from, till) = (dirs[i], dirs[(i + 1) % 4]);
            let wide_ = (till.0 - from.0).rem_euclid(TAU);
            for (ang, l) in [from, till] {
                let q = polar(c, r, ang);
                // Verlängert die Kante bis zum Bogen, wenn sie nicht so weit reicht.
                let e = polar([0.0; 2], 1.0, ang);
                let far = l.iter().map(|x| dot2(sub2(*x, c), e)).fold(f64::NEG_INFINITY, f64::max).max(0.0);
                if far < r - h * 0.3 {
                    p.line(add2(c, mul2(e, far + h * 0.25)), add2(q, mul2(e, h * 0.5)));
                }
            }
            let t = Label::new(format!("{}°", num(wide_.to_degrees(), digits.min(2))), text, facts.comma);
            let (q0, q1) = (polar(c, r, from.0), polar(c, r, till.0));
            let turn = h * 0.43 / r;
            let mid = angle2(to);
            if wide_ * r > h * 3.0 {
                p.draw(Path::Arc { c, r, a: from.0, w: wide_ }, Pen::Dim);
                p.arrow(q0, polar([0.0; 2], 1.0, from.0 - PI / 2.0 + turn));
                p.arrow(q1, polar([0.0; 2], 1.0, till.0 + PI / 2.0 - turn));
            } else {
                let more = h * 2.5 / r;
                p.draw(Path::Arc { c, r, a: from.0 - more, w: wide_ + 2.0 * more }, Pen::Dim);
                p.arrow(q0, polar([0.0; 2], 1.0, from.0 + PI / 2.0 - turn));
                p.arrow(q1, polar([0.0; 2], 1.0, till.0 - PI / 2.0 + turn));
            }
            let along = upright(perp(polar([0.0; 2], 1.0, mid)));
            let q = polar(c, r, mid);
            p.dim_text(q, along, &t);
        }
        What::Cross { edge } => {
            let (c, r, _) = v()?.round(edge)?;
            let (c, r) = (on(c), r * k + h * 0.8);
            for e in [[1.0, 0.0], [0.0, 1.0]] {
                p.draw(Path::line(add2(c, mul2(e, -r)), add2(c, mul2(e, r))), Pen::Center);
            }
        }
        What::Axis { face } => {
            let [a, b] = v()?.axis(face)?.map(on);
            middle(&mut p, a, b);
        }
        What::Middle { a, b } => {
            let (a, b) = (spot(a)?, spot(b)?);
            middle(&mut p, a, b);
        }
        What::Note { to, text } => {
            let rows: Vec<&str> = text.lines().collect();
            let w = rows.iter().map(|r| wide(r)).fold(0.0, f64::max) * h;
            let step = h * 1.6;
            let right = match to {
                Some(t) => {
                    let tip = spot(t)?;
                    p.leader(tip, at, matches!(t, Spot::Face(_)))
                }
                None => true,
            };
            let (x, y) = if to.is_some() { (if right { at[0] + h * 0.4 } else { at[0] - h * 0.4 - w }, at[1] - h * 0.5) } else { (at[0], at[1]) };
            for (i, r) in rows.iter().enumerate() {
                p.text([x, y - i as f64 * step], r, h, 0.0, -1);
            }
        }
        What::Rough { to, sort, text } => {
            let tip = spot(to)?;
            let mut foot = at;
            if dist2(tip, at) > h * 0.6 {
                p.line(tip, at);
                p.arrow(tip, unit2(sub2(tip, at)));
                foot = [at[0] + h * 0.9, at[1]];
                p.line(at, [at[0] + h * 1.6, at[1]]);
            } else if dist2(tip, at) > 1e-9 {
                foot = tip;
            }
            rough(&mut p, foot, *sort, text);
        }
        What::Weld { to, seam, size, long, tail, both, around, site } => {
            let tip = spot(to)?;
            let right = at[0] >= tip[0];
            p.line(tip, at);
            p.arrow(tip, unit2(sub2(tip, at)));
            let mid = h * 1.3 + wide(size) * h + h * 0.7;
            let total = mid + h * 0.9 + wide(long) * h + h * 0.8;
            let x = |t: f64| if right { at[0] + t } else { at[0] - total + t };
            p.line([x(0.0), at[1]], [x(total), at[1]]);
            if !both {
                // Gestrichelte Bezugslinie für die Gegenseite
                p.draw(Path::line([x(0.0), at[1] - h * 0.35], [x(total), at[1] - h * 0.35]), Pen::Hidden);
            }
            for up in if *both { vec![1.0, -1.0] } else { vec![1.0] } {
                let y = |t: f64| at[1] + up * t;
                seam_ink(&mut p, *seam, [x(mid), at[1]], up);
                let base = if up > 0.0 { y(h * 0.3) } else { y(h * 1.3) };
                p.text([x(mid - h * 0.75), base], size, h, 0.0, 1);
                p.text([x(mid + h * 0.8), base], long, h, 0.0, -1);
            }
            if *around {
                p.draw(Path::circle(at, h * 0.45), Pen::Dim);
            }
            if *site {
                let top = [at[0], at[1] + h * 2.2];
                p.line(at, top);
                p.fill(vec![top, [top[0] + h * 0.9 * if right { 1.0 } else { -1.0 }, top[1] - h * 0.4], [top[0], top[1] - h * 0.8]]);
            }
            if !tail.is_empty() {
                let (e, s) = if right { (x(total), 1.0) } else { (x(0.0), -1.0) };
                p.poly(vec![[e + s * h * 0.8, at[1] + h * 0.8], [e, at[1]], [e + s * h * 0.8, at[1] - h * 0.8]]);
                p.text([e + s * h * 1.1, at[1] - h * 0.5], tail, h, 0.0, if right { -1 } else { 1 });
            }
        }
        What::Shape { to, sort, value, round, datums } => {
            let tip = spot(to)?;
            let val = format!("{}{value}", if *round { "⌀" } else { "" });
            let cells: Vec<&str> = std::iter::once(val.as_str()).chain(datums.iter().map(String::as_str).filter(|d| !d.is_empty())).collect();
            let hh = h * 2.0;
            let wd: Vec<f64> = cells.iter().map(|c| (wide(c) * h + h).max(hh)).collect();
            let total = hh + wd.iter().sum::<f64>();
            let right = at[0] >= tip[0];
            let x0 = if right { at[0] } else { at[0] - total };
            if dist2(tip, at) > 1e-6 {
                let knee = [at[0] - if right { h } else { -h }, at[1]];
                p.poly(vec![tip, knee, at]);
                p.arrow(tip, unit2(sub2(tip, knee)));
            }
            let (lo, hi) = (at[1] - h, at[1] + h);
            p.draw(Path::rect([x0, lo], [x0 + total, hi]), Pen::Dim);
            geo(&mut p, *sort, [x0 + h, at[1]], h * 0.62);
            let mut x = x0 + hh;
            for (c, w) in cells.iter().zip(&wd) {
                p.line([x, lo], [x, hi]);
                p.text([x + w / 2.0, at[1] - h / 2.0], c, h, 0.0, 0);
                x += w;
            }
        }
        What::Datum { to, letter } => {
            let tip = spot(to)?;
            let e = if dist2(tip, at) < h { [0.0, 1.0] } else { unit2(sub2(at, tip)) };
            let at = if dist2(tip, at) < h * 2.4 { add2(tip, mul2(e, h * 3.0)) } else { at };
            let base = add2(tip, mul2(e, h * 0.9));
            let w = h * 0.55;
            p.fill(vec![base, add2(tip, mul2(perp(e), w)), add2(tip, mul2(perp(e), -w))]);
            // Bis zum Rand des Kastens
            let edge = h / e[0].abs().max(e[1].abs());
            p.line(base, add2(at, mul2(e, -edge)));
            p.draw(Path::rect([at[0] - h, at[1] - h], [at[0] + h, at[1] + h]), Pen::Dim);
            p.text([at[0], at[1] - h / 2.0], letter, h, 0.0, 0);
        }
        What::Balloon { to } => {
            let tip = spot(to)?;
            let no = v()?.body(to).and_then(|b| number(facts, b));
            let text = no.map_or("?".into(), |n| n.to_string());
            let r = h * 1.35;
            let e = unit2(sub2(tip, at));
            if dist2(tip, at) > r {
                p.line(add2(at, mul2(e, r)), tip);
                if matches!(to, Spot::Face(_)) {
                    p.fill((0..12).map(|i| polar(tip, h * 0.16, TAU * i as f64 / 12.0)).collect());
                } else {
                    p.arrow(tip, e);
                }
            }
            p.draw(Path::circle(at, r), Pen::Dim);
            p.text([at[0], at[1] - h * 0.55], &text, h * 1.1, 0.0, 0);
        }
    }
    Ok(())
}
/// Nummer eines Körpers in der Stückliste.
pub fn number(f: &Facts, b: BodyId) -> Option<usize> {
    f.parts.iter().position(|p| p.bodies.contains(&b)).map(|i| i + 1)
}
/// Maßlinie mit Pfeilen und Text. Passt der Text nicht dazwischen, rückt er nach außen.
fn line_with(p: &mut Pad, a: V2, b: V2, at: V2, t: &Label) {
    let h = p.h;
    let u = unit2(sub2(b, a));
    let l = dist2(a, b);
    let w = t.width(h);
    let x = dot2(sub2(at, a), u);
    let tight = l < h * 2.4;
    let fits = l > w + if tight { 0.0 } else { h * 2.0 };
    // Der Text darf stehen, wo er hingezogen wurde, nur nicht auf den Pfeilen.
    let mid = if fits && x > -h && x < l + h { x.clamp(w / 2.0 + h * 0.4, l - w / 2.0 - h * 0.4) } else if x > l / 2.0 { x.max(l + w / 2.0 + h * 1.6) } else { x.min(-w / 2.0 - h * 1.6) };
    let at = |x: f64| add2(a, mul2(u, x));
    let (mut lo, mut hi) = (0.0f64, l);
    if tight {
        (lo, hi) = (-h * 1.7, l + h * 1.7);
        p.arrow(a, u);
        p.arrow(b, mul2(u, -1.0));
    } else {
        p.arrow(a, mul2(u, -1.0));
        p.arrow(b, u);
    }
    lo = lo.min(if mid < 0.0 { mid - w / 2.0 } else { 0.0 });
    hi = hi.max(if mid > l { mid + w / 2.0 } else { l });
    p.line(at(lo), at(hi));
    p.dim_text(at(mid), upright(u), t);
}
fn middle(p: &mut Pad, a: V2, b: V2) {
    let e = mul2(unit2(sub2(b, a)), p.h * 0.8);
    p.draw(Path::line(sub2(a, e), add2(b, e)), Pen::Center);
}
/// Oberflächenzeichen, dessen Spitze auf `o` steht.
pub(super) fn rough(p: &mut Pad, o: V2, sort: Rough, text: &str) {
    let h = p.h;
    let s = (PI / 3.0).tan();
    let (low, top) = (h * 1.4, h * 2.9);
    let (l, r) = ([o[0] - low / s, o[1] + low], [o[0] + top / s, o[1] + top]);
    p.poly(vec![l, o, r]);
    match sort {
        Rough::Any => {}
        Rough::Cut => p.line(l, [o[0] + low / s, o[1] + low]),
        Rough::Raw => {
            let c = low * 0.62;
            p.draw(Path::circle([o[0], o[1] + c], c * 0.5), Pen::Dim);
        }
    }
    if !text.is_empty() {
        p.line(r, [r[0] + wide(text) * h + h * 0.6, r[1]]);
        p.text([r[0] + h * 0.3, r[1] - h * 1.3], text, h, 0.0, -1);
    }
}
/// Schweißnaht auf der Bezugslinie; `up` ist die Seite.
fn seam_ink(p: &mut Pad, s: Seam, o: V2, up: f64) {
    let w = p.h * 0.55;
    let q = |x: f64, y: f64| [o[0] + x * w, o[1] + y * w * up];
    match s {
        Seam::Fillet => p.poly(vec![q(-0.8, 0.0), q(-0.8, 2.0), q(0.9, 0.0)]),
        Seam::Square => {
            p.line(q(-0.4, 0.0), q(-0.4, 2.0));
            p.line(q(0.4, 0.0), q(0.4, 2.0));
        }
        Seam::V => p.poly(vec![q(-1.0, 2.0), q(0.0, 0.0), q(1.0, 2.0)]),
        Seam::HalfV => {
            p.line(q(-0.4, 0.0), q(-0.4, 2.0));
            p.line(q(-0.4, 0.0), q(0.9, 2.0));
        }
        Seam::Y => {
            p.poly(vec![q(-0.9, 2.0), q(0.0, 0.9), q(0.9, 2.0)]);
            p.line(q(0.0, 0.0), q(0.0, 0.9));
        }
        Seam::U => {
            p.line(q(0.0, 0.0), q(0.0, 0.7));
            let (c, r) = (q(0.0, 1.6), w * 0.9);
            p.draw(Path::Arc { c, r, a: if up > 0.0 { PI } else { 0.0 }, w: PI }, Pen::Dim);
        }
        Seam::Spot => p.draw(Path::circle(q(0.0, 1.0), w * 0.9), Pen::Dim),
        Seam::Plug => p.poly(vec![q(-1.0, 0.0), q(-1.0, 1.6), q(1.0, 1.6), q(1.0, 0.0)]),
    }
}
/// Zeichen einer Form- oder Lagetoleranz um `c`, mit der halben Größe `r`.
pub(super) fn geo(p: &mut Pad, g: Geo, c: V2, r: f64) {
    let q = |x: f64, y: f64| [c[0] + x * r, c[1] + y * r];
    let ring = |c: V2, k: f64| Path::circle(c, r * k);
    let run = |p: &mut Pad, x: f64| {
        let (a, b) = ([c[0] + (x - 0.6) * r, c[1] - 0.9 * r], [c[0] + (x + 0.6) * r, c[1] + 0.9 * r]);
        p.line(a, b);
        let d = unit2(sub2(b, a));
        let s = r * 0.62;
        let m = add2(b, mul2(d, -s));
        p.fill(vec![b, add2(m, mul2(perp(d), s * 0.25)), add2(m, mul2(perp(d), -s * 0.25))]);
    };
    match g {
        Geo::Straight => p.line(q(-1.0, 0.0), q(1.0, 0.0)),
        Geo::Flat => p.poly(vec![q(-1.1, -0.5), q(0.5, -0.5), q(1.1, 0.5), q(-0.5, 0.5), q(-1.1, -0.5)]),
        Geo::Round => p.draw(ring(c, 0.8), Pen::Dim),
        Geo::Cylinder => {
            p.draw(ring(c, 0.55), Pen::Dim);
            for s in [-1.0, 1.0] {
                p.line(q(s * 0.62 - 0.45, -0.9), q(s * 0.62 + 0.45, 0.9));
            }
        }
        Geo::Line => p.draw(Path::Arc { c: q(0.0, -0.4), r: r * 0.9, a: 0.0, w: PI }, Pen::Dim),
        Geo::Surface => {
            p.draw(Path::Arc { c: q(0.0, -0.4), r: r * 0.9, a: 0.0, w: PI }, Pen::Dim);
            p.line(q(-0.9, -0.4), q(0.9, -0.4));
        }
        Geo::Parallel => {
            for s in [-0.35, 0.35] {
                p.line(q(s - 0.45, -0.9), q(s + 0.45, 0.9));
            }
        }
        Geo::Square => {
            p.line(q(-0.9, -0.8), q(0.9, -0.8));
            p.line(q(0.0, -0.8), q(0.0, 0.9));
        }
        Geo::Angle => p.poly(vec![q(0.9, 0.7), q(-0.9, -0.6), q(0.9, -0.6)]),
        Geo::Position => {
            p.draw(ring(c, 0.6), Pen::Dim);
            p.line(q(-1.0, 0.0), q(1.0, 0.0));
            p.line(q(0.0, -1.0), q(0.0, 1.0));
        }
        Geo::Concentric => {
            p.draw(ring(c, 0.85), Pen::Dim);
            p.draw(ring(c, 0.45), Pen::Dim);
        }
        Geo::Symmetry => {
            p.line(q(-1.0, 0.0), q(1.0, 0.0));
            p.line(q(-0.6, 0.5), q(0.6, 0.5));
            p.line(q(-0.6, -0.5), q(0.6, -0.5));
        }
        Geo::Runout => run(p, 0.0),
        Geo::TotalRunout => {
            run(p, -0.45);
            run(p, 0.45);
            p.line(q(-1.05, -0.9), q(-0.15, -0.9));
        }
    }
}

/// Zeichen, die sich von selbst ergeben.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Auto {
    /// Breite und Höhe der Ansicht.
    Size,
    /// Mittenkreuze und Achsen aller Bohrungen und Wellen.
    Middle,
    /// Durchmesser verschieden großer Bohrungen.
    Holes,
    /// Eine Nummer je Teil.
    Balloons,
}
/// Legt Zeichen für eine Ansicht an; was es schon gibt, kommt nicht noch einmal.
pub fn marks_auto(s: &Sheet, id: u32, v: &Shown, facts: &Facts, what: Auto) -> Vec<(V2, What)> {
    let mut out: Vec<(V2, What)> = vec![];
    let old: Vec<&What> = s.marks.iter().filter(|m| m.view == id).map(|m| &m.what).collect();
    let (k, d) = s.map(id);
    let mid = s.place(id);
    let on = |q: V2| sub2(add2(mul2(q, k), d), mid);
    let (lo, hi) = (on(v.lo), on(v.hi));
    let h = s.setup.text;
    let edge = |b: BodyId, i: usize| {
        let s = &v.state.body(b).ok()?.solid;
        Some(EdgeRef::to(b, s, s.edges().get(i)?))
    };
    let rounds = || {
        let mut l: Vec<(EdgeRef, V2, f64, bool)> = vec![];
        for x in v.strokes.iter().filter(|x| x.sort == Sort::Seen) {
            if let (Path::Arc { c, r, .. }, Src::Edge(b, i)) = (&x.path, x.src) {
                if let Some(e) = edge(b, i).filter(|_| x.path.full() && !l.iter().any(|y| dist2(y.1, *c) < 1e-6 && (y.2 - r).abs() < 1e-6)) {
                    // Eine Bohrung ist es, wenn die Wand nach innen zeigt.
                    let hole = v.state.body(b).is_ok_and(|b| {
                        let s = &b.solid;
                        s.edges()[i].faces.iter().any(|f| matches!(s.faces[*f as usize].surf, Surf::Cylinder { .. }) && (0..s.tris.len()).find(|t| s.of[*t] == *f).is_some_and(|t| s.faces[*f as usize].surf.dist(s.tri(t)[0]).is_some_and(|d| dot(d.1, s.tri_normal(t)) < 0.0)))
                    });
                    l.push((e, *c, *r, hole));
                }
            }
        }
        l
    };
    match what {
        Auto::Size => {
            // Die Punkte, die am weitesten außen liegen
            let far = |d: V2| {
                let mut best: Option<(f64, Spot)> = None;
                for x in v.strokes.iter().filter(|x| x.sort == Sort::Seen) {
                    let Src::Edge(b, i) = x.src else { continue };
                    let Some(e) = edge(b, i) else { continue };
                    let s = Spot::Rim(e, d);
                    let Ok(q) = v.spot(&s) else { continue };
                    let w = dot2(q, d);
                    if best.as_ref().is_none_or(|b| w > b.0 + 1e-6) {
                        best = Some((w, s));
                    }
                }
                best.map(|b| b.1)
            };
            for (way, a, b, at) in [(Way::Flat, [-1.0, 0.0], [1.0, 0.0], [(lo[0] + hi[0]) / 2.0, lo[1] - h * 3.2]), (Way::Upright, [0.0, -1.0], [0.0, 1.0], [lo[0] - h * 3.2, (lo[1] + hi[1]) / 2.0])] {
                if let (Some(a), Some(b)) = (far(a), far(b)) {
                    out.push((at, What::Length { a, b, way, round: false, text: Text::default() }));
                }
            }
        }
        Auto::Middle => {
            let mut at: Vec<V2> = vec![];
            for (e, c, ..) in rounds().into_iter().rev() {
                if !at.iter().any(|x| dist2(*x, c) < 1e-6) {
                    at.push(c);
                    out.push(([0.0; 2], What::Cross { edge: e }));
                }
            }
            for b in &v.state.bodies {
                for (i, f) in b.solid.faces.iter().enumerate().filter(|f| matches!(f.1.surf, Surf::Cylinder { .. })) {
                    let Some(r) = FaceRef::to(b.id, &b.solid, i as u32).filter(|_| f.name.feat != KNIFE) else { continue };
                    if let (Ok([p, q]), Some((_, a))) = (v.axis(&r), f.surf.axis()) {
                        // Rundungen von Kanten sind schmaler als ihr Durchmesser und bekommen keine Achse.
                        let (n, wide) = (perp(unit2(sub2(q, p))), if let Surf::Cylinder { r, .. } = f.surf { r * 1.9 } else { 0.0 });
                        let side = || (0..b.solid.tris.len()).filter(|t| b.solid.of[*t] == i as u32).flat_map(|t| b.solid.tri(t)).map(|x| dot2(v.frame.to2(x), n));
                        if dot(a, v.frame.n()).abs() > 0.01 || side().fold(f64::NEG_INFINITY, f64::max) - side().fold(f64::INFINITY, f64::min) < wide {
                            continue;
                        }
                        // Bohrung und Senkung auf derselben Achse bekommen eine Linie.
                        if !out.iter().any(|o| matches!(&o.1, What::Axis { face } if v.axis(face).is_ok_and(|[a, b]| seg_dist(a, b, p) < 1e-6 && seg_dist(a, b, q) < 1e-6))) {
                            out.push(([0.0; 2], What::Axis { face: r }));
                        }
                    }
                }
            }
        }
        Auto::Holes => {
            let mut done: Vec<(f64, usize)> = vec![];
            let all: Vec<_> = rounds().into_iter().filter(|r| r.3).collect();
            for (e, c, r, _) in &all {
                if done.iter().any(|d| (d.0 - r).abs() < 1e-6) {
                    continue;
                }
                let n = all.iter().filter(|x| (x.2 - r).abs() < 1e-6).count();
                let before = if n > 1 { format!("{n}× ") } else { String::new() };
                let c = on(*c);
                let side = if c[0] * 2.0 < lo[0] + hi[0] { -1.0 } else { 1.0 };
                let row = done.iter().filter(|d| d.1 == usize::from(side > 0.0)).count() as f64;
                let at = [if side > 0.0 { hi[0] + h * 2.0 } else { lo[0] - h * 2.0 }, hi[1] + h * (1.5 + row * 2.2)];
                done.push((*r, usize::from(side > 0.0)));
                out.push((at, What::Round { edge: *e, radius: false, text: Text { before, ..Default::default() } }));
            }
        }
        Auto::Balloons => {
            let mut spots: Vec<(V2, Spot)> = vec![];
            for item in &facts.parts {
                let hit = v.state.bodies.iter().filter(|b| item.bodies.contains(&b.id)).find_map(|b| {
                    let x = v.strokes.iter().filter(|x| x.sort == Sort::Seen).filter(|x| matches!(x.src, Src::Edge(i, _) | Src::Face(i, _) if i == b.id)).max_by(|p, q| p.path.len().total_cmp(&q.path.len()))?;
                    let Src::Edge(_, i) = x.src else { return None };
                    let s = Spot::On(edge(b.id, i)?, 0.5);
                    Some((on(v.spot(&s).ok()?), s))
                });
                spots.extend(hit);
            }
            // Oben und unten aufgereiht, in der Reihenfolge der Teile von links nach rechts
            let c = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
            spots.sort_by(|a, b| a.0[0].total_cmp(&b.0[0]));
            for up in [true, false] {
                let row: Vec<&(V2, Spot)> = spots.iter().filter(|s| (s.0[1] >= c[1]) == up).collect();
                let step = h * 4.0;
                let mut last = f64::NEG_INFINITY;
                for (p, s) in row {
                    let x = (p[0] + (p[0] - c[0]) * 0.15).max(last + step);
                    last = x;
                    out.push(([x, if up { hi[1] + h * 4.0 } else { lo[1] - h * 4.0 }], What::Balloon { to: s.clone() }));
                }
            }
            let done: Vec<BodyId> = old.iter().filter_map(|w| if let What::Balloon { to } = w { v.body(to) } else { None }).collect();
            out.retain(|o| if let What::Balloon { to } = &o.1 { !v.body(to).is_some_and(|b| done.iter().any(|d| number(facts, *d) == number(facts, b))) } else { true });
        }
    }
    let same = |a: &What, b: &What| match (a, b) {
        (What::Round { edge: a, .. }, What::Round { edge: b, .. }) | (What::Cross { edge: a }, What::Cross { edge: b }) => (a.body, a.names, a.at) == (b.body, b.names, b.at),
        (a, b) => a == b,
    };
    out.retain(|o| !old.iter().any(|x| same(x, &o.1)));
    out
}
