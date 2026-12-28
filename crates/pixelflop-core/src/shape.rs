//! Vektorformen und Pfade. Sie bleiben bearbeitbar und werden bei Änderungen neu gerastert.

use crate::buffer::{IRect, Mask, PixelBuf, Rgba};
use crate::compose::fill_color;
use crate::document::{FillSpec, StrokePos};
use crate::paint::paint_over;
use i_overlay::core::fill_rule::FillRule as FillRule2;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::float::simplify::SimplifyShape;
use i_overlay::float::single::SingleFloatOverlay;
use serde::{Deserialize, Serialize};
pub use tiny_skia::{Path, PathSegment, Point};
use tiny_skia::{FillRule, LineCap, LineJoin, PathBuilder, Rect, Stroke, StrokeDash, Transform};

/// Ankerpunkt mit Griffen, alle in Formkoordinaten.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Anchor {
    pub p: [f32; 2],
    pub hin: [f32; 2],
    pub hout: [f32; 2],
}
impl Anchor {
    pub fn corner(p: [f32; 2]) -> Self {
        Self { p, hin: p, hout: p }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SubPath {
    pub anchors: Vec<Anchor>,
    pub closed: bool,
    /// Beginnt hier ein neuer Bestandteil, wird er so mit allem davor verrechnet. Ohne Angabe gehört der Teilpfad zum vorigen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub op: Option<BoolOp>,
}
impl SubPath {
    /// Rundet die Linie um Punkt `i` herum. Runde Punkte bekommen die Tangente des Kreises durch sich und ihre Nachbarn,
    /// so werden Punkte auf einem Kreis auch wieder einer. Punkte ohne `smooth` bleiben Ecken.
    pub fn round_at(&mut self, smooth: &[bool], i: usize) {
        let n = self.anchors.len();
        if i >= n || smooth.len() != n {
            return;
        }
        let ring = self.closed && n > 2;
        let near = |d: isize| {
            let k = i as isize + d;
            if ring { Some(k.rem_euclid(n as isize) as usize) } else { usize::try_from(k).ok().filter(|k| *k < n) }
        };
        for k in [-1, 0, 1].into_iter().filter_map(near).filter(|k| ring || (*k > 0 && k + 1 < n)) {
            let (a, p, b) = (self.anchors[(k + n - 1) % n].p, self.anchors[k].p, self.anchors[(k + 1) % n].p);
            self.anchors[k] = if smooth[k] { bend(a, p, b) } else { Anchor::corner(p) };
        }
        if ring {
            return;
        }
        // Die Enden setzen den Bogen ihres Nachbarn spiegelbildlich fort.
        for (k, m) in [(0, 1), (n - 1, n.saturating_sub(2))] {
            let p = self.anchors[k].p;
            self.anchors[k] = Anchor::corner(p);
            if n < 3 || !smooth[k] || !smooth[m] {
                continue;
            }
            let q = self.anchors[m];
            let h = if k == 0 { q.hin } else { q.hout };
            let (t, v) = ([h[0] - q.p[0], h[1] - q.p[1]], [p[0] - q.p[0], p[1] - q.p[1]]);
            let f = 2.0 * (t[0] * v[0] + t[1] * v[1]) / (v[0] * v[0] + v[1] * v[1]).max(1e-9);
            let e = [p[0] + t[0] - f * v[0], p[1] + t[1] - f * v[1]];
            if k == 0 { self.anchors[k].hout = e } else { self.anchors[k].hin = e }
        }
    }
    /// Welche Punkte rund sind. Enden zählen als rund, ihnen sieht man es nicht an.
    pub fn smooth(&self) -> Vec<bool> {
        let n = self.anchors.len();
        self.anchors.iter().enumerate().map(|(i, a)| a.hin != a.p || a.hout != a.p || (!self.closed && (i == 0 || i + 1 == n))).collect()
    }
    /// Abschnitt, der `q` am nächsten kommt, mit seinem Abstand.
    pub fn nearest(&self, q: [f32; 2]) -> Option<(usize, f32)> {
        let n = self.anchors.len();
        let segs = if self.closed { n } else { n.saturating_sub(1) };
        let mut best: Option<(usize, f32)> = None;
        for i in 0..segs {
            let (a, b) = (&self.anchors[i], &self.anchors[(i + 1) % n]);
            let at = |t: f32| {
                let u = 1.0 - t;
                [0, 1].map(|c| u * u * u * a.p[c] + 3.0 * u * u * t * a.hout[c] + 3.0 * u * t * t * b.hin[c] + t * t * t * b.p[c])
            };
            let mut last = a.p;
            for j in 1..=32 {
                let next = at(j as f32 / 32.0);
                let (v, w) = ([next[0] - last[0], next[1] - last[1]], [q[0] - last[0], q[1] - last[1]]);
                let t = ((v[0] * w[0] + v[1] * w[1]) / (v[0] * v[0] + v[1] * v[1]).max(1e-9)).clamp(0.0, 1.0);
                let d = (w[0] - t * v[0]).hypot(w[1] - t * v[1]);
                if best.is_none_or(|b| d < b.1) {
                    best = Some((i, d));
                }
                last = next;
            }
        }
        best
    }
}
/// Punkt mit Griffen für den Bogen von `a` über `p` nach `b`.
fn bend(a: [f32; 2], p: [f32; 2], b: [f32; 2]) -> Anchor {
    let (v, w) = ([p[0] - a[0], p[1] - a[1]], [b[0] - p[0], b[1] - p[1]]);
    let (l, m) = (v[0].hypot(v[1]), w[0].hypot(w[1]));
    if l < 1e-3 || m < 1e-3 {
        return Anchor::corner(p);
    }
    let t = [v[0] / l * m + w[0] / m * l, v[1] / l * m + w[1] / m * l];
    let s = t[0].hypot(t[1]);
    // Genau zurück: Dort gibt es keine Tangente.
    if s < 1e-3 * (l + m) {
        return Anchor::corner(p);
    }
    let t = [t[0] / s, t[1] / s];
    // Grifflänge, mit der ein Kreisbogen über dieser Sehne getroffen wird.
    let len = |c: [f32; 2], l: f32| 2.0 * l / (3.0 * (1.0 + ((c[0] * t[0] + c[1] * t[1]) / l).max(0.0)));
    let (x, y) = (len(v, l), len(w, m));
    Anchor { p, hin: [p[0] - t[0] * x, p[1] - t[1] * x], hout: [p[0] + t[0] * y, p[1] + t[1] * y] }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BoolOp {
    #[default]
    Add,
    Subtract,
    Intersect,
    Exclude,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ShapeKind {
    Rect { radius: f32 },
    Ellipse,
    Triangle,
    /// `inner` = 1 ergibt ein Vieleck, kleinere Werte einen Stern.
    Polygon { sides: u32, inner: f32 },
    Line,
    Arrow,
    Heart,
    Bubble,
    Path(Vec<SubPath>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShapeSpec {
    pub kind: ShapeKind,
    pub w: f32,
    pub h: f32,
    /// Affine Abbildung in Dokumentkoordinaten: a, b, c, d, e, f.
    pub matrix: [f32; 6],
    pub fill: Option<FillSpec>,
    pub stroke: Option<Rgba>,
    pub stroke_width: f32,
    pub stroke_pos: StrokePos,
    pub dash: f32,
}

pub fn ts(m: [f32; 6]) -> Transform {
    Transform::from_row(m[0], m[1], m[2], m[3], m[4], m[5])
}

pub fn subpaths_to_path(subs: &[SubPath]) -> Option<Path> {
    let mut b = PathBuilder::new();
    for s in subs {
        let Some(f) = s.anchors.first() else { continue };
        b.move_to(f.p[0], f.p[1]);
        let n = s.anchors.len();
        for i in 1..if s.closed { n + 1 } else { n } {
            let (a, c) = (&s.anchors[i - 1], &s.anchors[i % n]);
            if a.hout == a.p && c.hin == c.p {
                b.line_to(c.p[0], c.p[1]);
            } else {
                b.cubic_to(a.hout[0], a.hout[1], c.hin[0], c.hin[1], c.p[0], c.p[1]);
            }
        }
        if s.closed {
            b.close();
        }
    }
    b.finish()
}

fn rounded(b: &mut PathBuilder, w: f32, h: f32, r: f32) {
    let r = r.clamp(0.0, w.min(h) / 2.0);
    let k = r * 0.447_715;
    b.move_to(r, 0.0);
    b.line_to(w - r, 0.0);
    b.cubic_to(w - k, 0.0, w, k, w, r);
    b.line_to(w, h - r);
    b.cubic_to(w, h - k, w - k, h, w - r, h);
    b.line_to(r, h);
    b.cubic_to(k, h, 0.0, h - k, 0.0, h - r);
    b.line_to(0.0, r);
    b.cubic_to(0.0, k, k, 0.0, r, 0.0);
    b.close();
}

/// Zerlegt einen Pfad in Teilpfade mit Ankerpunkten.
pub fn subpaths(path: &Path) -> Vec<SubPath> {
    use PathSegment as S;
    let dist = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
    let mut out: Vec<SubPath> = vec![];
    let v = |p: Point| [p.x, p.y];
    for s in path.segments() {
        let cur = out.last_mut();
        match (s, cur) {
            (S::MoveTo(p), _) => out.push(SubPath { anchors: vec![Anchor::corner(v(p))], ..Default::default() }),
            (S::LineTo(p), Some(c)) => c.anchors.push(Anchor::corner(v(p))),
            (S::QuadTo(q, p), Some(c)) => {
                let (q, p) = (v(q), v(p));
                if let Some(a) = c.anchors.last_mut() {
                    a.hout = [a.p[0] + (q[0] - a.p[0]) * 2.0 / 3.0, a.p[1] + (q[1] - a.p[1]) * 2.0 / 3.0];
                }
                c.anchors.push(Anchor { p, hin: [p[0] + (q[0] - p[0]) * 2.0 / 3.0, p[1] + (q[1] - p[1]) * 2.0 / 3.0], hout: p });
            }
            (S::CubicTo(a, b, p), Some(c)) => {
                if let Some(l) = c.anchors.last_mut() {
                    l.hout = v(a);
                }
                c.anchors.push(Anchor { p: v(p), hin: v(b), hout: v(p) });
            }
            (S::Close, Some(c)) => {
                c.closed = true;
                // Der letzte Punkt liegt oft auf dem ersten.
                if c.anchors.len() > 1 && dist(c.anchors[0].p, c.anchors[c.anchors.len() - 1].p) < 0.01 {
                    if let Some(l) = c.anchors.pop() {
                        c.anchors[0].hin = l.hin;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Bildet einen Punkt samt Griffen ab.
pub fn map_subs(subs: &mut [SubPath], f: &dyn Fn([f32; 2]) -> [f32; 2]) {
    for a in subs.iter_mut().flat_map(|s| &mut s.anchors) {
        *a = Anchor { p: f(a.p), hin: f(a.hin), hout: f(a.hout) };
    }
}

pub(crate) type Rings = Vec<Vec<[f32; 2]>>;
/// Kurven in feine Geradenzüge auflösen.
pub(crate) fn rings(subs: &[SubPath], tol: f32) -> Rings {
    let mut out = vec![];
    for s in subs {
        let n = s.anchors.len();
        if n < 2 {
            continue;
        }
        let mut v = vec![];
        for i in 0..n {
            let (a, b) = (&s.anchors[i], &s.anchors[(i + 1) % n]);
            v.push(a.p);
            let last = i + 1 == n;
            if (last && !s.closed) || a.hout == a.p && b.hin == b.p {
                continue;
            }
            let q = [a.p, a.hout, b.hin, b.p];
            let len: f32 = q.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum();
            let m = ((len / tol.max(1e-3)).sqrt() * 0.6).ceil().clamp(2.0, 200.0) as i32;
            for k in 1..m {
                let t = k as f32 / m as f32;
                let u = 1.0 - t;
                let c = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
                v.push([0, 1].map(|i| (0..4).map(|j| c[j] * q[j][i]).sum::<f32>()));
            }
        }
        out.push(v);
    }
    out
}

/// Verrechnet die Bestandteile der Reihe nach. Ohne Verrechnung bleibt der Pfad mit seinen Kurven, wie er ist.
pub fn combined(subs: &[SubPath]) -> Option<Path> {
    if subs.iter().skip(1).all(|s| s.op.is_none()) {
        return subpaths_to_path(subs);
    }
    let mut parts: Vec<(BoolOp, Vec<SubPath>)> = vec![];
    for s in subs {
        match (s.op, parts.last_mut()) {
            (None, Some(p)) => p.1.push(s.clone()),
            (op, _) => parts.push((op.unwrap_or_default(), vec![s.clone()])),
        }
    }
    let tol = 0.02;
    let mut it = parts.into_iter();
    // Der erste Bestandteil ist immer die Grundfläche.
    let base = rings(&it.next()?.1, tol);
    let clean = |r: &Rings| -> Rings { r.simplify_shape(FillRule2::NonZero).into_iter().flatten().collect() };
    let mut acc = clean(&base);
    for (op, s) in it {
        let b = clean(&rings(&s, tol));
        let rule = match op {
            BoolOp::Add => OverlayRule::Union,
            BoolOp::Subtract => OverlayRule::Difference,
            BoolOp::Intersect => OverlayRule::Intersect,
            BoolOp::Exclude => OverlayRule::Xor,
        };
        acc = if acc.is_empty() {
            if matches!(op, BoolOp::Add | BoolOp::Exclude) { b } else { vec![] }
        } else if b.is_empty() {
            if op == BoolOp::Intersect { vec![] } else { acc }
        } else {
            acc.overlay(&b, rule, FillRule2::EvenOdd).into_iter().flatten().collect()
        };
    }
    let mut b = PathBuilder::new();
    for r in &acc {
        for (i, p) in r.iter().enumerate() {
            if i == 0 { b.move_to(p[0], p[1]) } else { b.line_to(p[0], p[1]) }
        }
        b.close();
    }
    b.finish()
}

/// Vektormaske: begrenzt eine Ebene mit einem Pfad in Dokumentkoordinaten.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VectorMask {
    pub path: Vec<SubPath>,
    pub enabled: bool,
    pub linked: bool,
    /// Der gerasterte Pfad.
    #[serde(skip)]
    pub cover: Option<crate::document::LayerMask>,
}
impl VectorMask {
    pub fn new(path: Vec<SubPath>) -> Self {
        let mut v = Self { path, enabled: true, linked: true, cover: None };
        v.refresh();
        v
    }
    /// Muss nach jeder Änderung des Pfads laufen.
    pub fn refresh(&mut self) {
        let (m, x, y) = combined(&self.path).as_ref().and_then(rasterize_path).unwrap_or((Mask::new(1, 1, 0), 0, 0));
        self.cover = Some(crate::document::LayerMask { x, y, ..crate::document::LayerMask::new(m) });
    }
    /// Um ganze Pixel verschieben, ohne neu zu rastern.
    pub fn shift(&mut self, dx: i32, dy: i32) {
        map_subs(&mut self.path, &|p| [p[0] + dx as f32, p[1] + dy as f32]);
        if let Some(c) = &mut self.cover {
            c.x += dx;
            c.y += dy;
        }
    }
    pub fn map(&mut self, f: &dyn Fn([f32; 2]) -> [f32; 2]) {
        map_subs(&mut self.path, f);
        self.refresh();
    }
}

impl ShapeSpec {
    pub fn is_line(&self) -> bool {
        matches!(self.kind, ShapeKind::Line)
    }

    /// Pfad in Formkoordinaten.
    pub fn path(&self) -> Option<Path> {
        let (w, h) = (self.w, self.h);
        let mut b = PathBuilder::new();
        let poly = |b: &mut PathBuilder, pts: &[(f32, f32)]| {
            for (i, (x, y)) in pts.iter().enumerate() {
                if i == 0 { b.move_to(x * w, y * h) } else { b.line_to(x * w, y * h) }
            }
            b.close();
        };
        match &self.kind {
            ShapeKind::Rect { radius } if *radius > 0.0 => rounded(&mut b, w, h, *radius),
            ShapeKind::Rect { .. } => b.push_rect(Rect::from_xywh(0.0, 0.0, w, h)?),
            ShapeKind::Ellipse => b.push_oval(Rect::from_xywh(0.0, 0.0, w, h)?),
            ShapeKind::Triangle => poly(&mut b, &[(0.5, 0.0), (1.0, 1.0), (0.0, 1.0)]),
            ShapeKind::Polygon { sides, inner } => {
                let n = (*sides).clamp(3, 100);
                let star = *inner < 0.999;
                let m = if star { n * 2 } else { n };
                let pts: Vec<_> = (0..m)
                    .map(|i| {
                        let a = i as f32 / m as f32 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
                        let r = if star && i % 2 == 1 { 0.5 * inner } else { 0.5 };
                        (0.5 + a.cos() * r, 0.5 + a.sin() * r)
                    })
                    .collect();
                poly(&mut b, &pts);
            }
            ShapeKind::Line => {
                b.move_to(0.0, 0.0);
                b.line_to(w, h);
            }
            ShapeKind::Arrow => {
                poly(&mut b, &[(0.0, 0.32), (0.6, 0.32), (0.6, 0.0), (1.0, 0.5), (0.6, 1.0), (0.6, 0.68), (0.0, 0.68)]);
            }
            ShapeKind::Heart => {
                b.move_to(0.5 * w, h);
                b.cubic_to(0.15 * w, 0.72 * h, 0.0, 0.5 * h, 0.0, 0.28 * h);
                b.cubic_to(0.0, -0.02 * h, 0.4 * w, -0.1 * h, 0.5 * w, 0.2 * h);
                b.cubic_to(0.6 * w, -0.1 * h, w, -0.02 * h, w, 0.28 * h);
                b.cubic_to(w, 0.5 * h, 0.85 * w, 0.72 * h, 0.5 * w, h);
                b.close();
            }
            ShapeKind::Bubble => {
                let body = h * 0.78;
                rounded(&mut b, w, body, w.min(body) * 0.25);
                b.move_to(w * 0.2, body - 1.0);
                b.line_to(w * 0.16, h);
                b.line_to(w * 0.42, body - 1.0);
                b.close();
            }
            ShapeKind::Path(s) => return combined(s),
        }
        b.finish()
    }

    /// Pfad in Dokumentkoordinaten.
    pub fn doc_path(&self) -> Option<Path> {
        if let ShapeKind::Path(s) = &self.kind {
            // Erst abbilden, dann verrechnen: So bleiben Kurven auch vergrößert glatt.
            let mut s = s.clone();
            let m = self.matrix;
            map_subs(&mut s, &|p| [m[0] * p[0] + m[2] * p[1] + m[4], m[1] * p[0] + m[3] * p[1] + m[5]]);
            return combined(&s);
        }
        self.path()?.transform(ts(self.matrix))
    }
    /// Alle Bestandteile in Dokumentkoordinaten, auch bei fertigen Formen.
    pub fn doc_subs(&self) -> Vec<SubPath> {
        let m = self.matrix;
        let mut s = match &self.kind {
            ShapeKind::Path(s) => s.clone(),
            _ => self.path().map_or(vec![], |p| subpaths(&p)),
        };
        map_subs(&mut s, &|p| [m[0] * p[0] + m[2] * p[1] + m[4], m[1] * p[0] + m[3] * p[1] + m[5]]);
        s
    }
}

/// Größter zulässiger Puffer für eine Form oder einen Text.
fn bounded(r: tiny_skia::Rect, m: f32) -> Option<IRect> {
    let lim = crate::document::MAX_SIDE as f32;
    let f = |v: f32| v.clamp(-lim, lim);
    let i = IRect::new(
        f(r.left() - m).floor() as i32,
        f(r.top() - m).floor() as i32,
        f(r.right() + m).ceil() as i32 + 1,
        f(r.bottom() + m).ceil() as i32 + 1,
    );
    (!i.is_empty() && i.w() as i64 * i.h() as i64 <= crate::document::MAX_PIXELS as i64).then_some(i)
}

/// Rastert einen Pfad geglättet; liefert Maske und Lage im Dokument.
pub fn rasterize_path(p: &Path) -> Option<(Mask, i32, i32)> {
    let r = bounded(p.bounds(), 1.0)?;
    let mut m = tiny_skia::Mask::new(r.w() as u32, r.h() as u32)?;
    m.fill_path(p, FillRule::Winding, true, Transform::from_translate(-r.x0 as f32, -r.y0 as f32));
    Some((Mask { w: m.width(), h: m.height(), data: m.data().to_vec().into() }, r.x0, r.y0))
}

pub fn stroke_path(p: &Path, width: f32, dash: f32) -> Option<Path> {
    let s = Stroke { width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
    if dash > 0.0 {
        let d = StrokeDash::new(vec![dash, dash + width], 0.0)?;
        return p.clone().dash(&d, 1.0)?.stroke(&s, 1.0);
    }
    p.stroke(&s, 1.0)
}

pub fn render(s: &ShapeSpec) -> (PixelBuf, i32, i32) {
    let empty = (PixelBuf::default(), 0, 0);
    let Some(path) = s.doc_path() else { return empty };
    let stroke = s.stroke.filter(|_| s.stroke_width > 0.0);
    let Some(r) = bounded(path.bounds(), if stroke.is_some() { s.stroke_width + 1.0 } else { 1.0 }) else { return empty };
    let mut out = PixelBuf::new(r.w() as u32, r.h() as u32);
    let b = path.bounds();
    let area = IRect::new(b.left() as i32, b.top() as i32, b.right().ceil() as i32, b.bottom().ceil() as i32);
    let inside = rasterize_path(&path);
    let line = s.is_line();
    if let (Some(f), Some((m, mx, my)), false) = (&s.fill, &inside, line) {
        for y in 0..m.h as i32 {
            for x in 0..m.w as i32 {
                let a = m.get(x, y);
                if a > 0 {
                    let (dx, dy) = (x + mx, y + my);
                    let c = fill_color(f, dx, dy, area).map(|v| (v * 255.0 + 0.5) as u8);
                    out.set(dx - r.x0, dy - r.y0, [c[0], c[1], c[2], (c[3] as u32 * a as u32 / 255) as u8]);
                }
            }
        }
    }
    let line_fill = match &s.fill {
        Some(FillSpec::Solid(c)) if line => Some(*c),
        _ => None,
    };
    if let Some(c) = stroke.or(line_fill) {
        // Innen und außen: doppelt breit zeichnen und mit der Fläche beschneiden.
        let centered = line || s.stroke_pos == StrokePos::Center;
        let w = if centered { s.stroke_width.max(1.0) } else { s.stroke_width * 2.0 };
        if let Some((m, mx, my)) = stroke_path(&path, w, s.dash).as_ref().and_then(rasterize_path) {
            for y in 0..m.h as i32 {
                for x in 0..m.w as i32 {
                    let mut a = m.get(x, y) as f32 / 255.0;
                    if a <= 0.0 {
                        continue;
                    }
                    let (dx, dy) = (x + mx, y + my);
                    if !centered {
                        let k = inside.as_ref().map_or(0, |(i, ix, iy)| i.get(dx - ix, dy - iy)) as f32 / 255.0;
                        a *= if s.stroke_pos == StrokePos::Inside { k } else { 1.0 - k };
                    }
                    let (ox, oy) = (dx - r.x0, dy - r.y0);
                    let o = paint_over(out.px(ox, oy), c.map(f32::from), a, false);
                    out.put(ox, oy, o);
                }
            }
        }
    }
    (out, r.x0, r.y0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn points_on_a_circle_round_to_that_circle() {
        let at = |i: usize| {
            let a = [0.0f32, 0.9, 1.6, 2.9, 3.6, 5.0][i];
            [100.0 + 50.0 * a.cos(), 80.0 + 50.0 * a.sin()]
        };
        let mut s = SubPath { anchors: (0..6).map(|i| Anchor::corner(at(i))).collect(), closed: true, op: None };
        (0..6).for_each(|i| s.round_at(&[true; 6], i));
        for i in 0..120 {
            let a = i as f32 / 120.0 * std::f32::consts::TAU;
            let d = s.nearest([100.0 + 50.0 * a.cos(), 80.0 + 50.0 * a.sin()]).unwrap().1;
            assert!(d < 0.12, "{i}: {d}");
        }
        // Offen bleiben die Bögen zwischen den Punkten Kreisbögen.
        s.closed = false;
        (0..6).for_each(|i| s.round_at(&[true; 6], i));
        let d = s.nearest([100.0 + 50.0 * 0.45f32.cos(), 80.0 + 50.0 * 0.45f32.sin()]).unwrap().1;
        assert!(d < 0.1, "{d}");
        assert_eq!(s.smooth(), [true; 6]);
    }

    #[test]
    fn corners_and_short_paths_stay_straight() {
        let mut s = SubPath { anchors: [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]].map(Anchor::corner).to_vec(), closed: false, op: None };
        s.round_at(&[true, false, true], 1);
        assert!(s.anchors.iter().all(|a| a.hin == a.p && a.hout == a.p));
        s.anchors.truncate(2);
        s.round_at(&[true, true], 1);
        assert!(s.anchors.iter().all(|a| a.hin == a.p && a.hout == a.p));
        // Doppelte und genau zurücklaufende Punkte haben keine Tangente.
        s.anchors.push(Anchor::corner([0.0, 0.0]));
        s.round_at(&[true; 3], 1);
        assert!(s.anchors.iter().all(|a| a.hin.iter().chain(&a.hout).all(|v| v.is_finite())));
        s.anchors.clear();
        s.round_at(&[], 0);
    }
}
