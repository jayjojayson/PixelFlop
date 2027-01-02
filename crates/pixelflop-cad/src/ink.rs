//! Strichzeichnung aus einer beliebigen Ansicht, auch mit Perspektive: Umriss, Kanten und verdeckte Linien.

use crate::error::Error;
use crate::math::*;
use crate::refs::BodyId;
use crate::sheet::lines::{Sort, draw};
use crate::solid::Solid;
use crate::trace::Tree;
use crate::view::Camera;
use rayon::prelude::*;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Line {
    /// Rand eines Körpers vor dem Hintergrund oder vor etwas, das weiter hinten liegt.
    Rim,
    Edge,
    Soft,
    Hidden,
}
/// Linienzug in Bildpunkten, y nach unten.
#[derive(Clone, Debug)]
pub struct Run {
    pub line: Line,
    pub pts: Vec<V2>,
}

/// Alle Linien der Körper, wie die Kamera sie in einem Bild dieser Größe sieht.
pub fn lines(parts: &[Arc<Solid>], cam: &Camera, [w, h]: [f64; 2], hidden: bool, soft: bool) -> Result<Vec<Run>, Error> {
    let [r, u, b] = cam.axes();
    let (k, far) = (h / cam.span, cam.span * crate::view::FAR);
    // Auch mit Perspektive bleiben Geraden gerade und Ebenen eben, wenn die Tiefe im selben Verhältnis mitläuft.
    let eye = |p: V3| {
        let d = sub(p, cam.target);
        let (x, y, z) = (dot(d, r), dot(d, u), dot(d, b));
        let f = if cam.persp { far / (far - z) } else { 1.0 };
        [x * k * f, y * k * f, if cam.persp { far * k * (f - 1.0) } else { z * k }]
    };
    if cam.persp && parts.iter().flat_map(|s| &s.verts).any(|p| far - dot(sub(*p, cam.target), b) < far * 1e-3) {
        return Err(Error::Inside);
    }
    let flat: Vec<Solid> = parts.par_iter().map(|s| s.bent(eye)).collect();
    let list: Vec<(BodyId, &Solid)> = flat.iter().enumerate().map(|(i, s)| (BodyId(i as u32, 0), s)).collect();
    let tree = Tree::new(parts);
    let size = tree.size.max(1e-6);
    let side = |p: V2| {
        let (o, d) = cam.ray([w / 2.0 + p[0], h / 2.0 - p[1]], w, h);
        tree.hit(o, d, 1e12).map(|h| (h.item, f64::from(h.t)))
    };
    // Rand, wenn links und rechts der Linie nicht dasselbe zu sehen ist.
    let rim = |a: V2, b: V2| {
        let (m, n) = (lerp2(a, b, 0.5), mul2(perp(unit2(sub2(b, a))), 1.5));
        match (side(add2(m, n)), side(sub2(m, n))) {
            (None, None) => false,
            (Some((i, s)), Some((j, t))) => i != j && (s - t).abs() > size * 0.01,
            _ => true,
        }
    };
    Ok(draw(&list, &Frame::XY, hidden, soft, &|_, _| false)
        .into_par_iter()
        .flat_map_iter(|s| {
            let pts = s.path.points(0.05);
            let line = match s.sort {
                Sort::Hidden => Line::Hidden,
                Sort::Soft => Line::Soft,
                Sort::Seen => Line::Edge,
            };
            let mut out: Vec<Run> = vec![];
            for e in pts.windows(2) {
                let n = if line == Line::Edge { (dist2(e[0], e[1]) / 3.0).ceil().max(1.0) as usize } else { 1 };
                for i in 0..n {
                    let (a, b) = (lerp2(e[0], e[1], i as f64 / n as f64), lerp2(e[0], e[1], (i + 1) as f64 / n as f64));
                    let line = if line == Line::Edge && rim(a, b) { Line::Rim } else { line };
                    match out.last_mut().filter(|o| o.line == line) {
                        // Innerhalb einer geraden Strecke rückt nur das Ende weiter.
                        Some(o) if i > 0 && o.pts.len() > 1 => _ = o.pts.pop().map(|_| o.pts.push(b)),
                        Some(o) => o.pts.push(b),
                        None => out.push(Run { line, pts: vec![a, b] }),
                    }
                }
            }
            steady(&mut out);
            out.iter_mut().flat_map(|o| &mut o.pts).for_each(|p| *p = [w / 2.0 + p[0], h / 2.0 - p[1]]);
            out
        })
        .collect())
}
/// Kurze Stücke entstehen beim Abtasten, meist dicht an einer Ecke. Sie gehören zum längeren Nachbarn.
fn steady(l: &mut Vec<Run>) {
    let long = |r: &Run| r.pts.windows(2).map(|w| dist2(w[0], w[1])).sum::<f64>();
    while l.len() > 1 {
        let Some((i, _)) = l.iter().enumerate().map(|(i, r)| (i, long(r))).filter(|x| x.1 < 7.0).min_by(|a, b| a.1.total_cmp(&b.1)) else { break };
        let near = |k: Option<usize>| k.and_then(|k| l.get(k)).map_or(-1.0, long);
        let at = if near(i.checked_sub(1)) >= near(Some(i + 1)) { i - 1 } else { i + 1 };
        l[i].line = l[at].line;
        // Danach können bis zu drei gleiche Züge aneinanderstoßen.
        let mut k = i.saturating_sub(1);
        while k + 1 < l.len() && k <= i {
            if l[k].line == l[k + 1].line {
                let b = l.remove(k + 1);
                let (a, pts) = (&mut l[k].pts, b.pts);
                // Eine gerade Strecke braucht ihre Nahtstelle nicht.
                let flat = a.len() > 1 && pts.len() > 1 && crate::sheet::seg_dist(a[a.len() - 2], pts[1], pts[0]) < 1e-3;
                if flat {
                    a.pop();
                }
                a.extend(pts.into_iter().skip(1));
            } else {
                k += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::make::{Prim, primitive};

    fn long(l: &[Run], k: Line) -> f64 {
        l.iter().filter(|r| r.line == k).flat_map(|r| r.pts.windows(2)).map(|w| dist2(w[0], w[1])).sum()
    }
    #[test]
    fn a_box_has_six_rims_three_edges_and_three_hidden_lines() {
        let s = Arc::new(primitive(Prim::Box, [40.0, 40.0, 40.0], &Frame::XY, 1).unwrap());
        for persp in [false, true] {
            let mut c = Camera { persp, yaw: 0.6, pitch: 0.5, ..Default::default() };
            c.fit(&s.bounds(), 1.0);
            let l = lines(std::slice::from_ref(&s), &c, [400.0, 400.0], true, false).unwrap();
            let n = |k| l.iter().filter(|r| r.line == k).count();
            assert_eq!((n(Line::Rim), n(Line::Edge), n(Line::Hidden)), (6, 3, 3), "{persp}");
            // Die Enden liegen dort, wo die Kamera die Ecken sieht.
            let at: Vec<V2> = s.verts.iter().map(|p| c.project(*p, 400.0, 400.0).unwrap().0).collect();
            assert!(l.iter().flat_map(|r| &r.pts).all(|p| at.iter().any(|q| dist2(*p, *q) < 0.2)), "{persp}");
        }
    }
    #[test]
    fn a_body_in_front_hides_the_one_behind() {
        let at = |y: f64| Frame { o: [0.0, y, 0.0], ..Frame::XY };
        let list = [Arc::new(primitive(Prim::Box, [60.0, 5.0, 60.0], &at(-40.0), 1).unwrap()), Arc::new(primitive(Prim::Cylinder, [20.0, 20.0, 0.0], &at(20.0), 2).unwrap())];
        let mut c = Camera { persp: false, yaw: 0.0, pitch: 0.0, ..Default::default() };
        c.fit(&list[0].bounds(), 1.0);
        let l = lines(&list, &c, [300.0, 300.0], true, false).unwrap();
        assert!(long(&l, Line::Hidden) > 100.0);
        assert!(long(&l, Line::Edge) < 1.0, "{l:?}");
        assert!(lines(&list, &c, [300.0, 300.0], false, false).unwrap().iter().all(|r| r.line != Line::Hidden));
        // Ohne das Brett ist vom Zylinder alles zu sehen.
        assert!(long(&lines(&list[1..], &c, [300.0, 300.0], false, false).unwrap(), Line::Rim) > 100.0);
    }
}
