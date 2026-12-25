//! Flache Teile platzsparend auf Platten verteilen und als DXF oder SVG ausgeben.
//!
//! Gerechnet wird auf einem feinen Raster: Jedes Teil ist ein Muster aus Zellen, um den Abstand verbreitert.
//! Es kommt an die unterste, dann linkeste Stelle, an der es frei liegt, auch in Aussparungen anderer Teile.

use crate::Error;
use crate::make::{Loop, Trace};
use crate::math::*;
use crate::metal::{Bend, Flat};
use crate::solid::{Solid, Surf};
use serde::{Deserialize, Serialize};
use std::fmt::Write;

/// Ein Zuschnitt und wie oft er gebraucht wird.
#[derive(Clone, Debug, Default)]
pub struct Piece {
    pub name: String,
    pub flat: Flat,
    pub count: usize,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stock {
    pub size: V2,
    pub gap: f64,
    pub margin: f64,
    /// Schritte, in denen gedreht werden darf: 1 gar nicht, 2 um 180°, 4 um 90°, 8 um 45°.
    pub turns: u32,
}
impl Default for Stock {
    fn default() -> Self {
        Self { size: [1000.0, 500.0], gap: 3.0, margin: 5.0, turns: 4 }
    }
}
/// Wo ein Teil liegt: erst drehen, dann schieben.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub piece: usize,
    pub sheet: usize,
    pub angle: f64,
    pub at: V2,
}
impl Spot {
    pub fn map(&self, p: V2) -> V2 {
        let (s, c) = self.angle.sin_cos();
        [p[0] * c - p[1] * s + self.at[0], p[0] * s + p[1] * c + self.at[1]]
    }
}
#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub spots: Vec<Spot>,
    pub sheets: usize,
    /// Anteil der Plattenfläche, der zu Teilen wird; bei der letzten Platte zählt nur die gebrauchte Länge.
    pub used: f64,
}

/// Flaches Teil aus einem Körper: Platte oder abgewickeltes Blech.
pub fn flat_of(s: &Solid, k: f64) -> Result<Flat, Error> {
    let f = crate::metal::main_face(s).ok_or(Error::NotSheet)?;
    let flat = crate::metal::unfold(s, f, k)?;
    // Eine Platte hat überall dieselbe Dicke, sonst fehlte im Zuschnitt etwas.
    let v = s.mass().volume;
    if (flat.region.area() * flat.t - v).abs() > 0.05 * v { Err(Error::NotSheet) } else { Ok(flat) }
}
/// Decken sich zwei Zuschnitte nach Drehen und Schieben? Spiegelbilder sind verschiedene Teile.
pub fn same(a: &Flat, b: &Flat) -> bool {
    let (p, q) = (&a.region.outer.pts, &b.region.outer.pts);
    let n = p.len();
    if n != q.len() || (a.t - b.t).abs() > 1e-3 || a.region.holes.len() != b.region.holes.len() || a.bends.len() != b.bends.len() {
        return false;
    }
    let tol = 1e-3 * (1.0 + a.size()[0].max(a.size()[1]) * 1e-3);
    let near = |x: V2, y: V2| dist2(x, y) < tol;
    // Die längste Strecke legt die Drehung am genauesten fest.
    let long = |i: usize| dist2(p[i], p[(i + 1) % n]);
    let i = (0..n).max_by(|x, y| long(*x).total_cmp(&long(*y))).unwrap_or(0);
    let d = sub2(p[(i + 1) % n], p[i]);
    (0..n).any(|s| {
        let e = sub2(q[(s + 1) % n], q[s]);
        if (len2(d) - len2(e)).abs() > tol {
            return false;
        }
        let r = Spot { piece: 0, sheet: 0, angle: angle2(e) - angle2(d), at: [0.0; 2] };
        let r = Spot { at: sub2(q[s], r.map(p[i])), ..r };
        (0..n).all(|k| near(r.map(p[(i + k) % n]), q[(s + k) % n]))
            && a.region.holes.iter().all(|h| b.region.holes.iter().any(|g| h.pts.len() == g.pts.len() && h.pts.iter().all(|x| g.pts.iter().any(|y| near(r.map(*x), *y)))))
            && a.bends.iter().all(|x| b.bends.iter().any(|y| {
                let (u, v) = (r.map(x.a), r.map(x.b));
                x.up == y.up && (x.angle - y.angle).abs() < 1e-3 && (x.r - y.r).abs() < 1e-3 && (near(u, y.a) && near(v, y.b) || near(u, y.b) && near(v, y.a))
            }))
    })
}
/// Ist die Fläche eben?
pub fn is_flat(s: &Solid, f: u32) -> bool {
    matches!(s.faces[f as usize].surf, Surf::Plane { .. })
}

/// Bitmuster mit `w` Zellen je Zeile.
#[derive(Clone)]
struct Bits {
    w: usize,
    h: usize,
    row: usize,
    b: Vec<u64>,
}
impl Bits {
    fn new(w: usize, h: usize) -> Bits {
        // Ein Wort Reserve, damit verschobene Muster nicht über das Zeilenende lesen.
        let row = w.div_ceil(64) + 1;
        Bits { w, h, row, b: vec![0; row * h] }
    }
    fn set(&mut self, x: usize, y: usize) {
        if x < self.w && y < self.h {
            self.b[y * self.row + x / 64] |= 1 << (x % 64);
        }
    }
    /// Verschiebt `p` um x und y; liefert das erste Wort, in dem sich beide treffen.
    fn hits(&self, p: &Bits, x: usize, y: usize) -> bool {
        let (word, bit) = (x / 64, x % 64);
        (0..p.h).any(|r| {
            let (a, b) = (&self.b[(y + r) * self.row + word..(y + r + 1) * self.row], &p.b[r * p.row..(r + 1) * p.row]);
            let mut carry = 0;
            b.iter().zip(a.iter().chain(std::iter::repeat(&0))).any(|(q, s)| {
                let v = q << bit | carry;
                carry = if bit == 0 { 0 } else { q >> (64 - bit) };
                v & s != 0
            })
        })
    }
    fn stamp(&mut self, p: &Bits, x: usize, y: usize) {
        let (word, bit) = (x / 64, x % 64);
        for r in 0..p.h {
            let mut carry = 0;
            for i in 0..p.row {
                let q = p.b[r * p.row + i];
                if let Some(s) = self.b[(y + r) * self.row..(y + r + 1) * self.row].get_mut(word + i) {
                    *s |= q << bit | carry;
                }
                carry = if bit == 0 { 0 } else { q >> (64 - bit) };
            }
        }
    }
}
/// Zellen, die ein Umriss berührt; `lo` ist seine linke untere Ecke.
fn raster(loops: &[Vec<V2>], lo: V2, size: V2, cell: f64) -> Bits {
    let mut m = Bits::new((size[0] / cell).ceil() as usize + 1, (size[1] / cell).ceil() as usize + 1);
    for y in 0..m.h {
        let v = lo[1] + (y as f64 + 0.5) * cell;
        let mut x: Vec<f64> = loops
            .iter()
            .flat_map(|l| (0..l.len()).map(move |i| (l[i], l[(i + 1) % l.len()])))
            .filter(|(a, b)| (a[1] <= v) != (b[1] <= v))
            .map(|(a, b)| a[0] + (b[0] - a[0]) * (v - a[1]) / (b[1] - a[1]))
            .collect();
        x.sort_by(f64::total_cmp);
        for p in x.chunks_exact(2) {
            let i = |x: f64| ((x - lo[0]) / cell).max(0.0) as usize;
            (i(p[0])..=i(p[1])).for_each(|x| m.set(x, y));
        }
    }
    for l in loops {
        for i in 0..l.len() {
            let (a, b) = (l[i], l[(i + 1) % l.len()]);
            let n = (dist2(a, b) / cell * 3.0).ceil().max(1.0) as usize;
            for k in 0..=n {
                let p = lerp2(a, b, k as f64 / n as f64);
                m.set(((p[0] - lo[0]) / cell).max(0.0) as usize, ((p[1] - lo[1]) / cell).max(0.0) as usize);
            }
        }
    }
    m
}
fn lerp2(a: V2, b: V2, t: f64) -> V2 {
    add2(a, mul2(sub2(b, a), t))
}
/// Verbreitert ein Muster ringsum um `r` Zellen, das Ergebnis ist um `r` verschoben.
fn grow(m: &Bits, r: usize) -> Bits {
    let mut o = Bits::new(m.w + 2 * r, m.h + 2 * r);
    for y in 0..=2 * r {
        let d = (y as f64 - r as f64).abs();
        // Zellen berühren sich schon ab einer Zelle Abstand weniger.
        let w = (((r * r) as f64 - (d - 1.0).max(0.0).powi(2)).max(0.0).sqrt().ceil() as usize).min(r);
        // Verbreitern in Zweierschritten
        for x in 0..m.h {
            let mut line = Bits::new(o.w, 1);
            let src = Bits { w: m.w, h: 1, row: m.row, b: m.b[x * m.row..(x + 1) * m.row].to_vec() };
            (r - w..=r + w).for_each(|s| line.stamp(&src, s, 0));
            o.stamp(&line, 0, x + y);
        }
    }
    o
}

/// Verteilt alle Teile. Große zuerst; `stop` bricht ab.
pub fn nest(pieces: &[Piece], stock: &Stock, stop: &dyn Fn() -> bool) -> Result<Plan, Error> {
    let room = sub2(stock.size, [2.0 * stock.margin; 2]);
    let total: usize = pieces.iter().map(|p| p.count).sum();
    if total == 0 {
        return Err(Error::Empty);
    }
    if room[0] <= 0.0 || room[1] <= 0.0 || stock.gap < 0.0 || stock.margin < 0.0 {
        return Err(Error::Size);
    }
    if total > 5000 {
        return Err(Error::Count);
    }
    let cell = (room[0].max(room[1]) / 1000.0).max(0.1);
    let reach = (stock.gap / cell).ceil() as usize;
    // Der Plattenrand liegt genau, verbreiterte Muster dürfen darüber hinausragen.
    let (w, h) = ((room[0] / cell).floor() as usize + 2 * reach, (room[1] / cell).floor() as usize + 2 * reach);
    struct Way {
        angle: f64,
        lo: V2,
        /// Zellen des Teils und die um den Abstand verbreiterten.
        own: Bits,
        wide: Bits,
    }
    let turns = stock.turns.clamp(1, 72);
    let ways: Vec<Vec<Way>> = pieces
        .iter()
        .map(|p| {
            (0..turns)
                .filter_map(|i| {
                    let angle = TAU * f64::from(i) / f64::from(turns);
                    let s = Spot { piece: 0, sheet: 0, angle, at: [0.0; 2] };
                    let loops: Vec<Vec<V2>> = p.flat.region.loops().map(|l| l.pts.iter().map(|q| s.map(*q)).collect()).collect();
                    let b = Bounds::of(loops[0].iter().map(|p| [p[0], p[1], 0.0]));
                    let (lo, size) = ([b.min[0], b.min[1]], [b.size()[0], b.size()[1]]);
                    if size[0] > room[0] + 1e-6 || size[1] > room[1] + 1e-6 {
                        return None;
                    }
                    let mut own = raster(&loops, lo, size, cell);
                    // Passt das Teil genau, darf die angebrochene Zelle am Rand nicht stören.
                    let (cw, ch) = ((size[0] / cell - 1e-6).ceil().max(1.0) as usize, (size[1] / cell - 1e-6).ceil().max(1.0) as usize);
                    own = cropped(&own, cw.min(w - 2 * reach), ch.min(h - 2 * reach));
                    let wide = grow(&own, reach);
                    Some(Way { angle, lo, own, wide })
                })
                .collect()
        })
        .collect();
    if let Some(i) = ways.iter().position(Vec::is_empty) {
        return Err(if pieces[i].count > 0 { Error::NestFit } else { Error::Empty });
    }
    let mut order: Vec<usize> = (0..pieces.len()).collect();
    let area = |i: usize| pieces[i].flat.region.outer.area().abs();
    order.sort_by(|a, b| area(*b).total_cmp(&area(*a)));
    let mut sheets: Vec<Bits> = vec![];
    let mut plan = Plan::default();
    for i in order {
        // Gleiche Teile finden nie weiter unten Platz als ihr Vorgänger.
        let mut from: Vec<Vec<(usize, usize)>> = vec![];
        for _ in 0..pieces[i].count {
            let mut sheet = 0;
            let (k, x, y) = loop {
                if stop() {
                    return Err(Error::Stopped);
                }
                if sheet == sheets.len() {
                    sheets.push(Bits::new(w, h));
                }
                if from.len() <= sheet {
                    from.push(vec![(0, 0); ways[i].len()]);
                }
                let mut best: Option<(usize, usize, usize, usize)> = None;
                for (k, way) in ways[i].iter().enumerate() {
                    let (nx, ny) = (w - 2 * reach - way.own.w, h - 2 * reach - way.own.h);
                    let (y0, x0) = from[sheet][k];
                    let limit = best.map_or(ny, |b| ny.min(b.0.saturating_sub(way.own.h)));
                    'find: for y in y0..=ny {
                        if y > limit {
                            break;
                        }
                        for x in if y == y0 { x0 } else { 0 }..=nx {
                            // Belegt sind die verbreiterten Muster der anderen, geprüft wird das eigene.
                            if !sheets[sheet].hits(&way.own, x + reach, y + reach) {
                                from[sheet][k] = (y, x);
                                let score = (y + way.own.h, x + way.own.w, k, x);
                                if best.is_none_or(|b| (score.0, score.1) < (b.0, b.1)) {
                                    best = Some(score);
                                }
                                break 'find;
                            }
                        }
                        if y == ny {
                            from[sheet][k] = (ny + 1, 0);
                        }
                    }
                }
                if let Some((top, _, k, x)) = best {
                    break (k, x, top - ways[i][k].own.h);
                }
                sheet += 1;
            };
            let way = &ways[i][k];
            sheets[sheet].stamp(&way.wide, x, y);
            let at = sub2(add2([stock.margin; 2], mul2([x as f64, y as f64], cell)), way.lo);
            plan.spots.push(Spot { piece: i, sheet, angle: way.angle, at });
        }
    }
    plan.sheets = sheets.len();
    let cut: f64 = pieces.iter().map(|p| p.flat.region.area() * p.count as f64).sum();
    let last = plan.sheets - 1;
    let long = plan.spots.iter().filter(|s| s.sheet == last).flat_map(|s| pieces[s.piece].flat.region.outer.pts.iter().map(|p| s.map(*p)[1])).fold(0.0, f64::max) + stock.margin;
    plan.used = cut / (stock.size[0] * (stock.size[1] * last as f64 + long.min(stock.size[1])));
    Ok(plan)
}
fn cropped(m: &Bits, w: usize, h: usize) -> Bits {
    let (w, h) = (w.min(m.w), h.min(m.h));
    let mut o = Bits::new(w, h);
    for y in 0..h {
        (0..w).filter(|x| m.b[y * m.row + x / 64] >> (x % 64) & 1 == 1).for_each(|x| o.set(x, y));
    }
    o
}

/// Ebene Zeichnung mit den Ebenen Schnitt, Biegung nach oben, Biegung nach unten und Platte.
#[derive(Clone, Debug, Default)]
pub struct Drawing {
    pub cut: Vec<Loop>,
    pub bends: Vec<Bend>,
    pub frame: Option<V2>,
    pub texts: Vec<(V2, f64, String)>,
}
impl Drawing {
    pub fn of(f: &Flat) -> Drawing {
        Drawing { cut: f.region.loops().cloned().collect(), bends: f.bends.clone(), ..Default::default() }
    }
    /// Eine Platte des Plans.
    pub fn sheet(pieces: &[Piece], plan: &Plan, stock: &Stock, n: usize) -> Drawing {
        let mut d = Drawing { frame: Some(stock.size), ..Default::default() };
        for s in plan.spots.iter().filter(|s| s.sheet == n) {
            let f = &pieces[s.piece].flat;
            d.cut.extend(f.region.loops().map(|l| Loop {
                pts: l.pts.iter().map(|p| s.map(*p)).collect(),
                src: l.src.iter().map(|x| (x.0, if let Trace::Arc { c, r } = x.1 { Trace::Arc { c: s.map(c), r } } else { x.1 })).collect(),
            }));
            d.bends.extend(f.bends.iter().map(|b| Bend { a: s.map(b.a), b: s.map(b.b), ..*b }));
        }
        d
    }
    /// Ist der Rand ein ganzer Kreis?
    fn circle(l: &Loop) -> Option<(V2, f64)> {
        let first = l.src.first()?;
        let Trace::Arc { c, r } = first.1 else { return None };
        l.src.iter().all(|s| s == first).then_some((c, r))
    }
    fn bounds(&self) -> Bounds {
        let mut b = Bounds::of(self.cut.iter().flat_map(|l| l.pts.iter()).map(|p| [p[0], p[1], 0.0]));
        if let Some(s) = self.frame {
            b.join(&Bounds::of([[0.0; 3], [s[0], s[1], 0.0]]));
        }
        b
    }
    pub fn dxf(&self) -> String {
        let mut o = String::from("0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1009\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nTABLES\n0\nTABLE\n2\nLTYPE\n70\n2\n0\nLTYPE\n2\nCONTINUOUS\n70\n0\n3\nSolid\n72\n65\n73\n0\n40\n0\n0\nLTYPE\n2\nDASHED\n70\n0\n3\nDashed\n72\n65\n73\n2\n40\n6\n49\n4\n49\n-2\n0\nENDTAB\n0\nTABLE\n2\nLAYER\n70\n5\n");
        for (n, color, line) in [("CUT", 7, "CONTINUOUS"), ("BEND_UP", 5, "DASHED"), ("BEND_DOWN", 1, "DASHED"), ("SHEET", 8, "CONTINUOUS"), ("TEXT", 3, "CONTINUOUS")] {
            _ = write!(o, "0\nLAYER\n2\n{n}\n70\n0\n62\n{color}\n6\n{line}\n");
        }
        o.push_str("0\nENDTAB\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n");
        let mut line = |layer: &str, a: V2, b: V2| _ = write!(o, "0\nLINE\n8\n{layer}\n10\n{}\n20\n{}\n11\n{}\n21\n{}\n", n(a[0]), n(a[1]), n(b[0]), n(b[1]));
        if let Some([w, h]) = self.frame {
            let c = [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]];
            (0..4).for_each(|i| line("SHEET", c[i], c[(i + 1) % 4]));
        }
        for b in &self.bends {
            line(if b.up { "BEND_UP" } else { "BEND_DOWN" }, b.a, b.b);
        }
        for l in &self.cut {
            if let Some((c, r)) = Self::circle(l) {
                _ = write!(o, "0\nCIRCLE\n8\nCUT\n10\n{}\n20\n{}\n40\n{}\n", n(c[0]), n(c[1]), n(r));
                continue;
            }
            o.push_str("0\nPOLYLINE\n8\nCUT\n66\n1\n70\n1\n10\n0\n20\n0\n");
            l.pts.iter().for_each(|p| _ = write!(o, "0\nVERTEX\n8\nCUT\n10\n{}\n20\n{}\n", n(p[0]), n(p[1])));
            o.push_str("0\nSEQEND\n8\nCUT\n");
        }
        for (p, h, t) in &self.texts {
            _ = write!(o, "0\nTEXT\n8\nTEXT\n10\n{}\n20\n{}\n40\n{}\n1\n{}\n", n(p[0]), n(p[1]), n(*h), t.replace(['\n', '\r'], " "));
        }
        o.push_str("0\nENDSEC\n0\nEOF\n");
        o
    }
    pub fn svg(&self) -> String {
        let b = self.bounds();
        let (w, h) = (b.size()[0] + 2.0, b.size()[1] + 2.0);
        let q = |p: V2| format!("{:.4} {:.4}", p[0] - b.min[0] + 1.0, b.max[1] - p[1] + 1.0);
        let mut o = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w:.3}mm\" height=\"{h:.3}mm\" viewBox=\"0 0 {w:.3} {h:.3}\" fill=\"none\" stroke-width=\"0.2\">\n");
        if let Some([w, h]) = self.frame {
            _ = writeln!(o, "<path stroke=\"#999\" d=\"M{}L{}L{}L{}Z\"/>", q([0.0; 2]), q([w, 0.0]), q([w, h]), q([0.0, h]));
        }
        for l in &self.cut {
            o.push_str("<path stroke=\"#000\" d=\"");
            l.pts.iter().enumerate().for_each(|(i, p)| _ = write!(o, "{}{}", if i == 0 { "M" } else { "L" }, q(*p)));
            o.push_str("Z\"/>\n");
        }
        for b in &self.bends {
            _ = writeln!(o, "<path stroke=\"{}\" stroke-dasharray=\"4 2\" d=\"M{}L{}\"/>", if b.up { "#00f" } else { "#f00" }, q(b.a), q(b.b));
        }
        o.push_str("</svg>\n");
        o
    }
}
/// Zahl ohne unnötige Stellen.
fn n(v: f64) -> String {
    crate::expr::show((v * 1e5).round() / 1e5)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::make::Region;

    #[test]
    fn turned_parts_are_the_same_mirrored_ones_are_not() {
        let l = |m: f64, turn: f64| {
            let r = Spot { piece: 0, sheet: 0, angle: turn, at: [7.0, -3.0] };
            let mut p: Vec<V2> = [[0.0, 0.0], [40.0, 0.0], [40.0, 10.0], [10.0, 10.0], [10.0, 30.0], [0.0, 30.0]].iter().map(|p| r.map([p[0] * m, p[1]])).collect();
            let mut h: Vec<V2> = [[4.0, 4.0], [4.0, 6.0], [8.0, 6.0], [8.0, 4.0]].iter().map(|p| r.map([p[0] * m, p[1]])).collect();
            if m < 0.0 {
                p.reverse();
                h.reverse();
            }
            p.rotate_left(2);
            Flat { region: Region::new(Loop::polygon(p), vec![Loop::polygon(h)]), t: 2.0, ..Default::default() }
        };
        let a = l(1.0, 0.0);
        assert!(same(&a, &a) && same(&a, &l(1.0, 0.7)) && same(&l(1.0, 2.5), &a));
        assert!(!same(&a, &l(-1.0, 0.0)) && !same(&a, &l(-1.0, 1.0)));
        assert!(!same(&a, &Flat { t: 3.0, ..l(1.0, 0.0) }));
    }

    fn piece(w: f64, h: f64, count: usize) -> Piece {
        Piece { name: String::new(), flat: Flat { region: Region::new(Loop::polygon(vec![[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]]), vec![]), t: 1.0, ..Default::default() }, count }
    }
    /// Kleinster Abstand zweier Teile und ob alles auf der Platte liegt.
    fn check(p: &[Piece], plan: &Plan, s: &Stock) {
        let loops: Vec<(usize, Vec<Vec<V2>>)> = plan.spots.iter().map(|x| (x.sheet, p[x.piece].flat.region.loops().map(|l| l.pts.iter().map(|q| x.map(*q)).collect()).collect())).collect();
        for (i, (sheet, a)) in loops.iter().enumerate() {
            for q in &a[0] {
                assert!(q.iter().zip(s.size).all(|(v, m)| *v >= s.margin - 1e-6 && *v <= m - s.margin + 1e-6), "{q:?}");
            }
            for (_, b) in loops[i + 1..].iter().filter(|b| b.0 == *sheet) {
                for l in a {
                    for m in b {
                        for k in 0..l.len() {
                            for j in 0..m.len() {
                                let seg = |p: V2, a: V2, b: V2| {
                                    let t = (dot2(sub2(p, a), sub2(b, a)) / dot2(sub2(b, a), sub2(b, a))).clamp(0.0, 1.0);
                                    dist2(p, lerp2(a, b, t))
                                };
                                let d = seg(l[k], m[j], m[(j + 1) % m.len()]).min(seg(m[j], l[k], l[(k + 1) % l.len()]));
                                assert!(d > s.gap - 1e-3, "{d}");
                            }
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn rectangles_fill_a_plate() {
        let s = Stock { size: [100.0, 100.0], gap: 0.0, margin: 0.0, turns: 1 };
        let p = [piece(50.0, 50.0, 4)];
        let r = nest(&p, &s, &|| false).unwrap();
        assert_eq!(r.sheets, 1);
        assert!(r.used > 0.99, "{}", r.used);
        let s = Stock { size: [500.0, 300.0], gap: 3.0, margin: 5.0, turns: 4 };
        let p = [piece(120.0, 40.0, 12), piece(60.0, 25.0, 20), piece(290.0, 200.0, 1)];
        let r = nest(&p, &s, &|| false).unwrap();
        assert_eq!(r.spots.len(), 33);
        assert!(r.sheets <= 2, "{}", r.sheets);
        check(&p, &r, &s);
        assert_eq!(nest(&[piece(600.0, 20.0, 1)], &s, &|| false).unwrap_err(), Error::NestFit);
    }
    #[test]
    fn small_parts_go_into_holes_and_corners() {
        let l = Loop::polygon(vec![[0.0, 0.0], [200.0, 0.0], [200.0, 40.0], [40.0, 40.0], [40.0, 200.0], [0.0, 200.0]]);
        let hole = Loop::polygon(vec![[30.0, 30.0], [30.0, 170.0], [170.0, 170.0], [170.0, 30.0]]);
        let ring = Region::new(Loop::polygon(vec![[0.0, 0.0], [200.0, 0.0], [200.0, 200.0], [0.0, 200.0]]), vec![hole]);
        let flat = |r: Region| Flat { region: r, t: 1.0, ..Default::default() };
        let p = [Piece { flat: flat(ring), count: 1, ..Default::default() }, Piece { flat: flat(Region::new(l, vec![])), count: 2, ..Default::default() }, piece(100.0, 100.0, 1)];
        let s = Stock { size: [500.0, 260.0], gap: 4.0, margin: 5.0, turns: 8 };
        let r = nest(&p, &s, &|| false).unwrap();
        assert_eq!(r.sheets, 1);
        check(&p, &r, &s);
        let d = Drawing::sheet(&p, &r, &s, 0);
        assert_eq!(d.cut.len(), 5);
        assert_eq!(crate::io::read_lines(d.dxf().as_bytes(), "dxf").unwrap().iter().filter(|l| l.1).count(), 5);
    }
}
