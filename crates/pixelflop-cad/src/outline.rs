//! Schnitt durch Körper und Netze als Skizze: Aus vielen kleinen Ecken werden wieder gerade Linien, Bögen und Kreise.

use crate::area::slices;
use crate::expr::Vars;
use crate::math::*;
use crate::sketch::{Id, Rule, Shape, Sketch};
use crate::solid::Solid;
use rayon::prelude::*;
use std::f64::consts::PI;

/// Ein Bogen darf je Ecke höchstens so weit drehen, sonst sind es einzelne Linien wie bei einem Sechskant.
const STEP: f64 = 25.0 * PI / 180.0;

/// Ränder des Schnitts durch die Ebene von `f`, in deren Koordinaten.
pub fn cut(s: &Solid, f: &Frame) -> Vec<Vec<V2>> {
    let n = f.n();
    let turn = Map { c: std::array::from_fn(|i| [f.x[i], f.y[i], n[i]]), t: [0.0; 3] };
    let m = Map { t: mul(turn.dir(f.o), -1.0), ..turn };
    let flat = s.mapped(&m, |n| n);
    // Liegt die Ebene genau auf einer Deckfläche, zählt der Schnitt knapp daneben.
    let eps = 1e-5 * flat.bounds().size().into_iter().fold(1.0, f64::max);
    slices(&flat, &[0.0, -eps, eps]).into_iter().find(|a| !a.is_empty()).map(|a| a.loops().to_vec()).unwrap_or_default()
}

/// Teil eines Randes.
#[derive(Clone, Copy, Debug)]
enum Part {
    /// Punkt und Richtung.
    Line(V2, V2),
    /// Mitte, Radius und ob es gegen den Uhrzeigersinn geht.
    Arc(V2, f64, bool),
}
impl Part {
    fn off(&self, p: V2) -> f64 {
        match self {
            Part::Line(o, d) => cross2(*d, sub2(p, *o)).abs(),
            Part::Arc(c, r, _) => (dist2(p, *c) - r).abs(),
        }
    }
    fn onto(&self, p: V2) -> V2 {
        match self {
            Part::Line(o, d) => add2(*o, mul2(*d, dot2(*d, sub2(p, *o)))),
            Part::Arc(c, r, _) => add2(*c, mul2(unit2(sub2(p, *c)), *r)),
        }
    }
    /// Laufrichtung an einer Stelle.
    fn along(&self, p: V2) -> V2 {
        match self {
            Part::Line(_, d) => *d,
            Part::Arc(c, _, ccw) => mul2(perp(unit2(sub2(p, *c))), if *ccw { 1.0 } else { -1.0 }),
        }
    }
}

/// Lässt Ecken weg, die auf einer Geraden zwischen ihren Nachbarn liegen.
fn tidy(l: &[V2], eps: f64) -> Vec<V2> {
    let n = l.len();
    // Beginnt an der Ecke mit dem stärksten Knick, die sicher bleibt.
    let bend = |i: usize| {
        let (a, b) = (unit2(sub2(l[i], l[(i + n - 1) % n])), unit2(sub2(l[(i + 1) % n], l[i])));
        dot2(a, b)
    };
    let first = (0..n).min_by(|a, b| bend(*a).total_cmp(&bend(*b))).unwrap_or(0);
    let p = |i: usize| l[(first + i) % n];
    let (mut out, mut a) = (vec![p(0)], 0);
    for j in 2..=n {
        if (a + 1..j).any(|k| crate::sketch::seg_dist(p(a), p(j), p(k)) > eps) {
            a = j - 1;
            out.push(p(a));
        }
    }
    out
}
fn line_ok(p: &[V2], tol: f64) -> bool {
    let (a, b) = (p[0], p[p.len() - 1]);
    p.iter().all(|q| crate::sketch::seg_dist(a, b, *q) <= tol)
}
/// Drehen die Ecken gleichmäßig um die Mitte, ohne Sprung und ohne umzukehren?
fn even(p: &[V2], c: V2, ccw: bool) -> bool {
    p.windows(2).all(|w| {
        let (a, b) = (sub2(w[0], c), sub2(w[1], c));
        let t = cross2(a, b).atan2(dot2(a, b)) * if ccw { 1.0 } else { -1.0 };
        t > -STEP / 5.0 && t <= STEP
    })
}
/// Bester Bogen durch Anfang und Ende.
fn arc_through(p: &[V2]) -> Option<Part> {
    let (a, b) = (p[0], p[p.len() - 1]);
    let h = dist2(a, b) / 2.0;
    if h < 1e-9 {
        return None;
    }
    let (m, u) = (mul2(add2(a, b), 0.5), unit2(sub2(b, a)));
    let v = perp(u);
    let (mut top, mut low, mut side) = (0.0, 0.0, 0.0);
    for q in &p[1..p.len() - 1] {
        let d = sub2(*q, m);
        let (x, y) = (dot2(d, u), dot2(d, v));
        top += y * (x * x + y * y - h * h);
        low += 2.0 * y * y;
        side += y;
    }
    if low < 1e-18 {
        return None;
    }
    let k = top / low;
    // Liegt der Bogen rechts der Sehne, läuft er gegen den Uhrzeigersinn.
    Some(Part::Arc(add2(m, mul2(v, k)), h.hypot(k), side < 0.0))
}
fn arc_ok(p: &[V2], tol: f64) -> bool {
    p.len() > 3 && matches!(arc_through(p), Some(a @ Part::Arc(c, _, ccw)) if p.iter().all(|q| a.off(*q) <= tol) && even(p, c, ccw))
}
/// Kreis mit den kleinsten Abweichungen; gerechnet um den Schwerpunkt, damit es auch weit draußen genau bleibt.
fn circle(p: &[V2]) -> Option<(V2, f64)> {
    let n = p.len() as f64;
    let g = mul2(p.iter().fold([0.0; 2], |s, q| add2(s, *q)), 1.0 / n);
    let (mut xx, mut xy, mut yy, mut xz, mut yz, mut zz) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    for q in p {
        let [x, y] = sub2(*q, g);
        let z = x * x + y * y;
        (xx, xy, yy, xz, yz, zz) = (xx + x * x, xy + x * y, yy + y * y, xz + x * z, yz + y * z, zz + z);
    }
    let det = 2.0 * (xx * yy - xy * xy);
    if det.abs() < 1e-12 * (xx + yy).powi(2) {
        return None;
    }
    let c = [(xz * yy - yz * xy) / det, (yz * xx - xz * xy) / det];
    Some((add2(c, g), (dot2(c, c) + zz / n).sqrt()))
}
/// Passt einen Teil ohne feste Enden an seine Ecken an.
fn fit(p: &[V2], arc: bool, tol: f64) -> Part {
    let through = || Part::Line(p[0], unit2(sub2(p[p.len() - 1], p[0])));
    if arc {
        let Some(a @ Part::Arc(_, _, ccw)) = arc_through(p) else { return through() };
        return circle(p).map(|(c, r)| Part::Arc(c, r, ccw)).filter(|b| p.iter().all(|q| b.off(*q) <= tol)).unwrap_or(a);
    }
    let n = p.len() as f64;
    let g = mul2(p.iter().fold([0.0; 2], |s, q| add2(s, *q)), 1.0 / n);
    let (xx, xy, yy) = p.iter().map(|q| sub2(*q, g)).fold((0.0, 0.0, 0.0), |s, [x, y]| (s.0 + x * x, s.1 + x * y, s.2 + y * y));
    let w = 0.5 * (2.0 * xy).atan2(xx - yy);
    let mut d = [w.cos(), w.sin()];
    if dot2(d, sub2(p[p.len() - 1], p[0])) < 0.0 {
        d = mul2(d, -1.0);
    }
    // Fast waagerecht oder senkrecht ist es meist auch so gemeint.
    for k in 0..2 {
        let mut e = [0.0; 2];
        e[k] = d[k].signum();
        if d[1 - k].abs() < 0.006 && p.iter().all(|q| Part::Line(g, e).off(*q) <= tol) {
            d = e;
        }
    }
    let l = Part::Line(g, d);
    if p.iter().all(|q| l.off(*q) <= tol) { l } else { through() }
}
/// Teilt einen geschlossenen Rand in möglichst wenige Linien und Bögen. Gibt je Teil seine erste Ecke.
fn split(p: &[V2], tol: f64) -> Vec<(usize, bool)> {
    let n = p.len();
    let twice: Vec<V2> = p.iter().chain(p).copied().collect();
    // Wie viele Schritte weit reicht eine Linie oder ein Bogen ab jeder Ecke?
    let far = |i: usize, least: usize, ok: &dyn Fn(&[V2]) -> bool| {
        let good = |k: usize| ok(&twice[i..=i + k]);
        let (mut lo, mut hi, mut k) = (0, n, least);
        while k < n {
            if good(k) {
                (lo, hi) = (k, n);
            } else if hi == n {
                hi = k;
            }
            k = (k * 3 / 2).max(k + 1);
        }
        while lo > 0 && lo + 1 < hi {
            let m = (lo + hi) / 2;
            if good(m) { lo = m } else { hi = m }
        }
        lo
    };
    let reach: Vec<(usize, usize)> = (0..n).into_par_iter().map(|i| (far(i, 1, &|q| line_ok(q, tol)).max(1), far(i, 3, &|q| arc_ok(q, tol)))).collect();
    let run = |s: usize| {
        let mut best = vec![(f64::INFINITY, 0, false); n + 1];
        best[0].0 = 0.0;
        for i in 0..n {
            let (l, a) = reach[(s + i) % n];
            for (len, from, cost, arc) in [(l, 1, 1.0, false), (a, 3, 1.3, true)] {
                for j in i + from..=(i + len).min(n) {
                    if best[i].0 + cost < best[j].0 {
                        best[j] = (best[i].0 + cost, i, arc);
                    }
                }
            }
        }
        let (mut out, mut j) = (vec![], n);
        while j > 0 {
            let (_, i, arc) = best[j];
            out.push(((s + i) % n, arc));
            j = i;
        }
        out.reverse();
        (best[n].0, out)
    };
    // Der beste Anfang ist eine Stelle, an der ohnehin geteilt wird.
    let first = run(0);
    let tries: Vec<usize> = first.1.iter().take(12).map(|x| x.0).filter(|s| *s != 0).collect();
    tries.into_par_iter().map(run).collect::<Vec<_>>().into_iter().fold(first, |a, b| if b.0 < a.0 { b } else { a }).1
}
/// Teile eines Randes und die Stellen, an denen sie zusammenstoßen; Teil `i` läuft von Stelle `i` zur nächsten.
fn shape(p: &[V2], tol: f64) -> (Vec<Part>, Vec<V2>) {
    let n = p.len();
    let mut cuts = split(p, tol);
    let k = cuts.len();
    let span = |a: usize, b: usize| -> Vec<V2> { (0..=(b + n - a - 1) % n + 1).map(|i| p[(a + i) % n]).collect() };
    let fits = |cuts: &[(usize, bool)]| -> Vec<Part> { (0..k).map(|i| fit(&span(cuts[i].0, cuts[(i + 1) % k].0), cuts[i].1, tol)).collect() };
    let mut parts = fits(&cuts);
    // Die Übergänge wandern dorthin, wo beide Teile zusammen am besten passen.
    for _ in 0..4 {
        let mut moved = false;
        for i in (0..k).filter(|_| k > 1) {
            let (h, j) = ((i + k - 1) % k, (i + 1) % k);
            let (a, b) = (cuts[h].0, cuts[j].0);
            let l = span(a, b);
            let least = |arc: bool| if arc { 3 } else { 1 };
            let (lo, hi) = (least(cuts[h].1), l.len() - 1);
            if hi < lo + least(cuts[i].1) || (k == 2 && a == b && l.len() < n) {
                continue;
            }
            let before: Vec<f64> = l.iter().scan(0.0, |s, q| Some(std::mem::replace(s, *s + parts[h].off(*q).powi(2)))).collect();
            let after: Vec<f64> = l.iter().map(|q| parts[i].off(*q).powi(2)).collect();
            let total: f64 = after.iter().sum();
            let sums: Vec<f64> = after.iter().scan(0.0, |s, v| { *s += v; Some(total - *s) }).collect();
            let old = (cuts[i].0 + n - a) % n;
            let cost = |m: usize| before[m] + sums[m] + parts[h].off(l[m]).max(parts[i].off(l[m])).powi(2);
            if let Some(m) = (lo..=hi - least(cuts[i].1)).min_by(|x, y| cost(*x).total_cmp(&cost(*y))).filter(|m| *m != old && cost(*m) < cost(old) * 0.999) {
                cuts[i].0 = (a + m) % n;
                moved = true;
            }
        }
        if !moved {
            break;
        }
        parts = fits(&cuts);
    }
    let at = (0..k)
        .map(|i| {
            let (a, b) = (parts[(i + k - 1) % k], parts[i]);
            let old = p[cuts[i].0];
            if let (Part::Line(o, d), Part::Line(q, e)) = (a, b) {
                let det = cross2(d, e);
                let x = add2(o, mul2(d, cross2(sub2(q, o), e) / det));
                return if det.abs() > 0.02 && dist2(x, old) < tol * 4.0 / det.abs() { x } else { old };
            }
            let x = (0..40).fold(old, |x, _| b.onto(a.onto(x)));
            let x = mul2(add2(a.onto(x), x), 0.5);
            if dist2(x, old) < tol * 20.0 { x } else { old }
        })
        .collect();
    (parts, at)
}

/// Genauigkeit, mit der eine Nachbildung ohne eigene Angabe rechnet.
pub fn fine(size: f64) -> f64 {
    (size * 0.0005).clamp(0.01, 0.2)
}
impl Sketch {
    /// Zeichnet Ränder aus vielen Ecken als Linien, Bögen und Kreise nach, höchstens `tol` daneben.
    pub fn add_outline(&mut self, loops: &[Vec<V2>], tol: f64, v: &Vars) -> Vec<Id> {
        let size = loops.iter().flatten().flatten().fold(1.0, |m: f64, x| m.max(x.abs()));
        let shapes: Vec<_> = loops
            .par_iter()
            .filter_map(|l| {
                let p = tidy(l, (size * 1e-6).max(1e-5).min(tol));
                if p.len() < 3 || crate::make::area2(&p).abs() < tol * tol {
                    return None;
                }
                let ring: Vec<V2> = p.iter().chain(&p[..1]).copied().collect();
                let whole = circle(&p).filter(|(c, r)| p.iter().all(|q| (dist2(*q, *c) - r).abs() <= tol) && even(&ring, *c, crate::make::area2(&p) > 0.0));
                Some(match whole {
                    Some(c) => (Some(c), (vec![], vec![])),
                    None => (None, shape(&p, tol)),
                })
            })
            .collect();
        let (mut out, mut flat, mut soft) = (vec![], vec![], vec![]);
        for (whole, (parts, at)) in shapes {
            if let Some((c, r)) = whole {
                out.push(self.add_circle(c, r));
                continue;
            }
            let ids: Vec<Id> = at.iter().map(|p| self.point(*p)).collect();
            let n = parts.len();
            let mut made = vec![];
            for (i, part) in parts.iter().enumerate() {
                let (a, b, p, q) = (ids[i], ids[(i + 1) % n], at[i], at[(i + 1) % n]);
                made.push(match part {
                    Part::Arc(c, _, ccw) if n > 1 && dist2(p, q) > 1e-6 => {
                        // Die Mitte muss von beiden Enden gleich weit weg sein.
                        let (m, u) = (mul2(add2(p, q), 0.5), unit2(sub2(q, p)));
                        let c = sub2(*c, mul2(u, dot2(sub2(*c, m), u)));
                        let c = self.point(c);
                        self.add(if *ccw { Shape::Arc { c, a, b } } else { Shape::Arc { c, a: b, b: a } })
                    }
                    _ => {
                        let l = self.add(Shape::Line { a, b });
                        let d = unit2(sub2(q, p));
                        match part {
                            Part::Line(_, e) if e[1] == 0.0 && d[1].abs() < 0.01 => flat.push(Rule::Horizontal(l)),
                            Part::Line(_, e) if e[0] == 0.0 && d[0].abs() < 0.01 => flat.push(Rule::Vertical(l)),
                            _ => {}
                        }
                        l
                    }
                });
            }
            for i in 0..n {
                let h = (i + n - 1) % n;
                let round = [h, i].iter().any(|k| matches!(parts[*k], Part::Arc(..)));
                if n > 1 && round && dot2(parts[h].along(at[i]), parts[i].along(at[i])) > 0.997 {
                    soft.push(Rule::Tangent(made[h], made[i]));
                }
            }
            out.extend(made);
        }
        // Bedingungen helfen beim Weiterzeichnen. Lösen sie sich nicht sauber, bleibt es bei weniger; bei sehr vielen Teilen wäre es zäh.
        if out.len() <= 150 {
            let all: Vec<V2> = loops.iter().flatten().copied().collect();
            let some: Vec<V2> = all.iter().step_by(all.len() / 1500 + 1).copied().collect();
            let near = |s: &Sketch| some.par_iter().all(|p| out.iter().any(|c| s.near(*c, *p) <= tol * 1.5));
            for list in [[&flat[..], &soft[..]].concat(), flat.clone()] {
                let mut s = self.clone();
                list.into_iter().for_each(|r| _ = s.rule(r));
                if s.solve(v).is_ok() && near(&s) {
                    *self = s;
                    break;
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::make::{Prim, primitive};
    use crate::refs::PlaneRef;
    use crate::solid::{Op, boolean};
    use std::f64::consts::TAU;

    fn kinds(s: &Sketch) -> [usize; 3] {
        s.curves.values().fold([0; 3], |mut n, c| {
            n[match c.shape {
                Shape::Line { .. } => 0,
                Shape::Arc { .. } => 1,
                _ => 2,
            }] += 1;
            n
        })
    }
    /// Rechteck 60 × 40 mit runden Ecken, `n` Schritten je Ecke und etwas Rauschen.
    fn rounded(r: f64, n: usize, flat: usize, noise: f64) -> Vec<V2> {
        let mut l = vec![];
        for (i, c) in [[30.0 - r, 20.0 - r], [r - 30.0, 20.0 - r], [r - 30.0, r - 20.0], [30.0 - r, r - 20.0]].into_iter().enumerate() {
            for k in 0..=n {
                let a = (i as f64 + k as f64 / n as f64) * PI / 2.0;
                l.push(add2(c, [r * a.cos(), r * a.sin()]));
            }
            let (a, b) = (l[l.len() - 1], if i % 2 == 0 { [-(60.0 - 2.0 * r), 0.0] } else { [0.0, -(40.0 - 2.0 * r)] });
            let b = if i > 1 { mul2(b, -1.0) } else { b };
            (1..flat).for_each(|k| l.push(add2(a, mul2(b, k as f64 / flat as f64))));
        }
        let mut x = 7u64;
        let mut rnd = || {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((x >> 40) as f64 / (1u64 << 24) as f64 - 0.5) * 2.0 * noise
        };
        l.iter().map(|p| [p[0] + rnd(), p[1] + rnd()]).collect()
    }
    #[test]
    fn corners_become_lines_and_arcs() {
        for (n, flat, noise, tol) in [(6, 1, 0.0, 0.02), (40, 30, 0.0, 0.02), (40, 60, 0.02, 0.08)] {
            let mut s = Sketch::new(PlaneRef::Xy);
            s.add_outline(&[rounded(8.0, n, flat, noise)], tol, &Vars::default());
            assert_eq!(kinds(&s), [4, 4, 0], "{n} {flat} {noise}");
            for c in s.curves.values() {
                if let Shape::Arc { c, a, .. } = c.shape {
                    let (m, r) = (s.pt(c), dist2(s.pt(c), s.pt(a)));
                    assert!((r - 8.0).abs() < 0.01 + noise * 15.0, "{r}");
                    assert!((m[0].abs() - 22.0).abs() < 0.01 + noise * 15.0 && (m[1].abs() - 12.0).abs() < 0.01 + noise * 15.0, "{m:?}");
                }
            }
            assert!(s.rules.values().filter(|r| matches!(r, Rule::Tangent(..))).count() == 8);
            assert!(s.rules.values().filter(|r| matches!(r, Rule::Horizontal(_) | Rule::Vertical(_))).count() == 4);
        }
    }
    #[test]
    fn a_cut_through_a_body_keeps_its_size() {
        let b = primitive(Prim::Box, [40.0, 20.0, 10.0], &Frame::XY, 1).unwrap();
        let h = primitive(Prim::Cylinder, [10.0, 30.0, 0.0], &Frame::XY.shifted(-5.0), 2).unwrap();
        let s = boolean(&b, &h, Op::Cut).unwrap();
        // Auch genau auf Boden und Deckel.
        for z in [0.0, 4.0, 10.0] {
            let l = cut(&s, &Frame::XY.shifted(z));
            let mut k = Sketch::new(PlaneRef::Xy);
            k.add_outline(&l, fine(40.0), &Vars::default());
            assert_eq!(kinds(&k), [4, 0, 1], "{z}");
            let r = k.curves.values().find_map(|c| if let Shape::Circle { r, .. } = c.shape { Some(r) } else { None }).unwrap();
            assert!((r - 5.0).abs() < 0.02, "{r}");
        }
        // Quer durch die Bohrung bleiben zwei Rechtecke; die Lage folgt der Ebene.
        let f = Frame { o: [0.0, 0.0, 0.0], x: [1.0, 0.0, 0.0], y: [0.0, 0.0, 1.0] };
        let l = cut(&s, &f);
        let mut k = Sketch::new(PlaneRef::Xz);
        k.add_outline(&l, 0.02, &Vars::default());
        assert_eq!(kinds(&k), [8, 0, 0]);
        assert!(l.iter().flatten().all(|p| p[1] > -1e-4 && p[1] < 10.0001 && p[0].abs() < 20.0001));
        assert!(cut(&s, &Frame::XY.shifted(50.0)).is_empty());
    }
    #[test]
    fn a_hexagon_stays_a_hexagon() {
        let l: Vec<V2> = (0..6).map(|i| (i as f64 * TAU / 6.0).sin_cos()).map(|(y, x)| [x * 10.0, y * 10.0]).collect();
        let mut s = Sketch::new(PlaneRef::Xy);
        s.add_outline(&[l], 0.05, &Vars::default());
        assert_eq!(kinds(&s), [6, 0, 0]);
        // Ein grobes Rad mit 24 Ecken ist dagegen ein Kreis mit vollem Durchmesser.
        let l: Vec<V2> = (0..24).map(|i| (i as f64 * TAU / 24.0).sin_cos()).map(|(y, x)| [x * 10.0 + 3.0, y * 10.0]).collect();
        let mut s = Sketch::new(PlaneRef::Xy);
        s.add_outline(&[l], 0.05, &Vars::default());
        assert_eq!(kinds(&s), [0, 0, 1]);
        assert!(s.curves.values().all(|c| matches!(c.shape, Shape::Circle { r, .. } if (r - 10.0).abs() < 1e-9)));
    }
}
