//! Vektorformen und Pfade. Sie bleiben bearbeitbar und werden bei Änderungen neu gerastert.

use crate::buffer::{IRect, Mask, PixelBuf, Rgba};
use crate::compose::fill_color;
use crate::document::{FillSpec, StrokePos};
use crate::paint::paint_over;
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
            ShapeKind::Path(s) => return subpaths_to_path(s),
        }
        b.finish()
    }

    /// Pfad in Dokumentkoordinaten.
    pub fn doc_path(&self) -> Option<Path> {
        self.path()?.transform(ts(self.matrix))
    }
}

/// Größter zulässiger Puffer für eine Form oder einen Text.
fn bounded(r: tiny_skia::Rect, m: f32) -> Option<IRect> {
    let lim = 30_000.0;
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
    Some((Mask { w: m.width(), h: m.height(), data: m.data().to_vec() }, r.x0, r.y0))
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
