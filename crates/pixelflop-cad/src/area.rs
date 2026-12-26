//! Ebene Flächen aus beliebig vielen Rändern: verbinden, abziehen, versetzen, schraffieren, und Schnitte durch Körper.
//!
//! Äußere Ränder laufen gegen den Uhrzeigersinn, Löcher im Uhrzeigersinn.

use crate::make::{Region, area2, inside};
use crate::math::*;
use crate::solid::Solid;
use manifold_rust::cross_section::CrossSection;
use manifold_rust::linalg::Vec2;
use manifold_rust::types::OpType;
use rayon::prelude::*;
use std::collections::HashMap;

#[derive(Clone, Default)]
pub struct Area(CrossSection);
impl std::fmt::Debug for Area {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Area({:.3} mm²)", self.size())
    }
}
impl Area {
    /// Überlappende Ränder verschmelzen.
    pub fn new<'a>(loops: impl IntoIterator<Item = &'a [V2]>) -> Area {
        Area(CrossSection::new(loops.into_iter().map(|l| l.iter().map(|p| Vec2::new(p[0], p[1])).collect()).collect()))
    }
    pub fn of(r: &Region) -> Area {
        Area::new(r.loops().map(|l| &l.pts[..]))
    }
    pub fn rect(a: V2, b: V2) -> Area {
        Area::new([&[a, [b[0], a[1]], b, [a[0], b[1]]][..]])
    }
    pub fn circle(c: V2, r: f64) -> Area {
        let n = segments(r);
        Area::new([&(0..n).map(|i| polar(c, r, TAU * i as f64 / n as f64)).collect::<Vec<_>>()[..]])
    }
    pub fn loops(&self) -> Vec<Vec<V2>> {
        self.0.to_polygons().into_iter().map(|l| l.into_iter().map(|p| [p.x, p.y]).collect()).collect()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn size(&self) -> f64 {
        self.0.area()
    }
    pub fn bounds(&self) -> [V2; 2] {
        let b = self.0.bounds();
        [[b.min.x, b.min.y], [b.max.x, b.max.y]]
    }
    pub fn and(&self, o: &Area) -> Area {
        Area(self.0.intersection(&o.0))
    }
    pub fn or(&self, o: &Area) -> Area {
        Area(self.0.union(&o.0))
    }
    pub fn minus(&self, o: &Area) -> Area {
        if o.is_empty() { self.clone() } else { Area(self.0.difference(&o.0)) }
    }
    pub fn join<'a>(l: impl IntoIterator<Item = &'a Area>) -> Area {
        let l: Vec<CrossSection> = l.into_iter().filter(|a| !a.is_empty()).map(|a| a.0.clone()).collect();
        if l.is_empty() { Area::default() } else { Area(CrossSection::batch_boolean(&l, OpType::Add)) }
    }
    /// Nach außen (positiv) oder innen versetzt, Ecken werden rund.
    pub fn offset(&self, d: f64) -> Area {
        if d == 0.0 || self.is_empty() {
            return self.clone();
        }
        // Der Bogen weicht höchstens ein hundertstel Millimeter ab.
        let n = (PI / (1.0 - (0.01 / d.abs()).min(0.5)).acos()).ceil().clamp(8.0, 256.0) as i32;
        Area(self.0.offset_with_params(d, 1, 2.0, n))
    }
    /// Wie `offset`, Ecken bleiben spitz.
    pub fn sharp(&self, d: f64) -> Area {
        if d == 0.0 || self.is_empty() { self.clone() } else { Area(self.0.offset_with_params(d, 2, 3.0, 0)) }
    }
    /// Was ein runder Strich mit Radius `r` innen ausfüllen kann.
    pub fn open(&self, r: f64) -> Area {
        self.offset(-r).offset(r)
    }
    pub fn simplify(&self, tol: f64) -> Area {
        Area(self.0.simplify(tol))
    }
    /// Zusammenhängende Stücke, jedes mit seinen Löchern.
    pub fn parts(&self) -> Vec<Area> {
        self.0.decompose().into_iter().map(Area).collect()
    }
    /// Dieselbe Fläche mit gefüllten Löchern.
    pub fn solid(&self) -> Area {
        let l = self.loops();
        Area::new(l.iter().filter(|l| area2(l) > 0.0).map(|l| &l[..]))
    }
    pub fn contains(&self, p: V2) -> bool {
        self.loops().iter().filter(|l| inside(l, p)).count() % 2 == 1
    }
    /// Parallele Strecken im Inneren, zeilenweise geordnet. `at` verschiebt das Raster.
    pub fn hatch(&self, angle: f64, step: f64, at: f64) -> Vec<Vec<[V2; 2]>> {
        let (s, c) = angle.sin_cos();
        let to = |p: V2| [p[0] * c + p[1] * s, p[1] * c - p[0] * s];
        let back = |p: V2| [p[0] * c - p[1] * s, p[0] * s + p[1] * c];
        let mut rows: HashMap<i64, Vec<f64>> = HashMap::new();
        for l in self.loops() {
            let l: Vec<V2> = l.into_iter().map(to).collect();
            for (a, b) in l.iter().zip(l.iter().cycle().skip(1)) {
                let (lo, hi) = if a[1] < b[1] { (a, b) } else { (b, a) };
                // Zeile n liegt auf at + n·step; das untere Ende zählt mit, das obere nicht.
                let (i, j) = (((lo[1] - at) / step).ceil() as i64, ((hi[1] - at) / step).ceil() as i64);
                for n in i..j {
                    let y = at + n as f64 * step;
                    rows.entry(n).or_default().push(lo[0] + (hi[0] - lo[0]) * (y - lo[1]) / (hi[1] - lo[1]));
                }
            }
        }
        let mut rows: Vec<(i64, Vec<f64>)> = rows.into_iter().collect();
        rows.sort_unstable_by_key(|r| r.0);
        rows.into_iter()
            .map(|(n, mut x)| {
                x.sort_by(f64::total_cmp);
                let y = at + n as f64 * step;
                x.chunks_exact(2).filter(|q| q[1] - q[0] > 1e-6).map(|q| [back([q[0], y]), back([q[1], y])]).collect()
            })
            .collect()
    }
}
/// Länge eines geschlossenen Rands.
pub fn round_len(l: &[V2]) -> f64 {
    l.iter().zip(l.iter().cycle().skip(1)).map(|(a, b)| dist2(*a, *b)).sum()
}
/// Dreht einen Rand so, dass er bei der Ecke am nächsten zu `p` beginnt.
pub fn start_near(l: &mut [V2], p: V2) {
    if let Some(i) = (0..l.len()).min_by(|a, b| dist2(l[*a], p).total_cmp(&dist2(l[*b], p))) {
        l.rotate_left(i);
    }
}
/// Schnitte eines Körpers in den Höhen `zs`. Ecken genau auf einer Höhe zählen als darüber.
pub fn slices(s: &Solid, zs: &[f64]) -> Vec<Area> {
    // Welche Höhen trifft jedes Dreieck?
    let mut order: Vec<usize> = (0..zs.len()).collect();
    order.sort_by(|a, b| zs[*a].total_cmp(&zs[*b]));
    let sorted: Vec<f64> = order.iter().map(|i| zs[*i]).collect();
    let mut hits: Vec<Vec<u32>> = vec![vec![]; zs.len()];
    for (i, t) in s.tris.iter().enumerate() {
        let z = t.map(|v| s.verts[v as usize][2]);
        let (lo, hi) = (z[0].min(z[1]).min(z[2]), z[0].max(z[1]).max(z[2]));
        let from = sorted.partition_point(|h| *h <= lo);
        for k in from..sorted.len() {
            if sorted[k] > hi {
                break;
            }
            hits[order[k]].push(i as u32);
        }
    }
    zs.par_iter().zip(&hits).map(|(z, l)| slice(s, *z, l)).collect()
}
fn slice(s: &Solid, z: f64, tris: &[u32]) -> Area {
    // Jeder Schnittpunkt gehört zu einer Kante des Netzes; daran hängen die Strecken aneinander.
    type End = (u32, u32);
    let mut next: HashMap<End, Vec<End>> = HashMap::with_capacity(tris.len());
    for t in tris {
        let t = s.tris[*t as usize];
        let up = t.map(|v| s.verts[v as usize][2] >= z);
        let n = up.iter().filter(|u| **u).count();
        if n == 0 || n == 3 {
            continue;
        }
        // Die einzelne Ecke und die beiden Kanten, die von ihr ausgehen.
        let k = (0..3).find(|i| up[*i] == (n == 1)).unwrap_or(0);
        let key = |a: u32, b: u32| (a.min(b), a.max(b));
        let (a, b) = (key(t[k], t[(k + 1) % 3]), key(t[k], t[(k + 2) % 3]));
        // Das Innere liegt links der Laufrichtung.
        let (from, to) = if n == 1 { (a, b) } else { (b, a) };
        next.entry(from).or_default().push(to);
    }
    let at = |e: End| {
        let (a, b) = (s.verts[e.0 as usize], s.verts[e.1 as usize]);
        let k = (z - a[2]) / (b[2] - a[2]);
        [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k]
    };
    let mut loops: Vec<Vec<V2>> = vec![];
    let mut keys: Vec<End> = next.keys().copied().collect();
    keys.sort_unstable();
    for k in keys {
        while let Some(mut e) = next.get_mut(&k).and_then(Vec::pop) {
            let mut l = vec![at(k)];
            while e != k {
                l.push(at(e));
                match next.get_mut(&e).and_then(Vec::pop) {
                    Some(n) => e = n,
                    None => break,
                }
            }
            l.dedup_by(|a, b| dist2(*a, *b) < 1e-7);
            if l.len() > 2 {
                loops.push(l);
            }
        }
    }
    Area::new(loops.iter().map(|l| &l[..]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::make::{Prim, primitive};
    use crate::solid::{Op, boolean};

    #[test]
    fn slices_and_hatches_keep_the_area() {
        let b = primitive(Prim::Box, [40.0, 20.0, 10.0], &Frame::XY, 1).unwrap();
        let h = primitive(Prim::Cylinder, [10.0, 30.0, 0.0], &Frame::XY.shifted(-5.0), 2).unwrap();
        let s = boolean(&b, &h, Op::Cut).unwrap();
        let a = slices(&s, &[0.0, 5.0, 9.99, 10.0, 11.0, -1.0]);
        let want = 800.0 - PI * 25.0;
        for i in [1, 2, 3] {
            assert!((a[i].size() - want).abs() < 0.5 && a[i].loops().len() == 2, "{i}: {:?}", a[i]);
        }
        assert!(a[4].is_empty() && a[5].is_empty());
        assert!(!a[1].contains([0.0, 0.0]) && a[1].contains([15.0, 5.0]) && !a[1].contains([25.0, 0.0]));
        assert!((a[1].solid().size() - 800.0).abs() < 1e-6);
        assert!((a[1].offset(1.0).size() - (42.0 * 22.0 - 4.0 + PI - PI * 16.0)).abs() < 0.5);
        for w in [0.0, 0.7, PI / 4.0] {
            let sum: f64 = a[1].hatch(w, 0.1, 0.03).iter().flatten().map(|l| dist2(l[0], l[1]) * 0.1).sum();
            assert!((sum - want).abs() < want * 0.01, "{w}: {sum}");
        }
        assert_eq!(Area::join(&[Area::rect([0.0; 2], [1.0; 2]), Area::rect([3.0; 2], [4.0; 2])]).parts().len(), 2);
    }
}
