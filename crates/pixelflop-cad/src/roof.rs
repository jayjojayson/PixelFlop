//! Decken und Dächer über Wänden.

use crate::error::Error;
use crate::make::{Loop, Region, area2, inside, prism};
use crate::math::*;
use crate::sheet::lines::join;
use crate::solid::{Op, Solid, Surf, boolean, unite};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    /// Satteldach.
    #[default]
    Gable,
    /// Walmdach.
    Hip,
    /// Pultdach.
    Shed,
}
pub struct Roof {
    pub shape: Shape,
    /// Neigung in Grad.
    pub pitch: f64,
    /// Überstand über die Wand, waagerecht gemessen.
    pub over: f64,
    /// Dicke senkrecht zur Dachfläche.
    pub t: f64,
    /// Satteldach: First quer zur längeren Seite; Pultdach: Vierteldrehungen.
    pub turn: u8,
}
/// Ränder einer waagerechten Fläche in der Höhe `h` über `f`: außen positiv, Räume negativ umlaufend.
pub fn rims(s: &Solid, f: &Frame, h: f64) -> Vec<Vec<V2>> {
    let n = f.n();
    let top = |i: u32| matches!(s.faces[i as usize].surf, Surf::Plane { n: m, d } if dot(m, n).abs() > 0.999 && (dot(m, f.up([0.0; 2], h)) - d).abs() < 1e-3);
    let mut half: std::collections::HashSet<(u32, u32)> = Default::default();
    for (t, _) in s.tris.iter().zip(&s.of).filter(|x| top(*x.1)) {
        for k in 0..3 {
            let (p, q) = (t[k], t[(k + 1) % 3]);
            if !half.remove(&(q, p)) {
                half.insert((p, q));
            }
        }
    }
    let mut segs: Vec<_> = half.into_iter().collect();
    segs.sort_unstable();
    let turn = h < 0.0;
    join(&segs)
        .into_iter()
        .map(|l| {
            let mut p: Vec<V2> = l.iter().map(|i| f.to2(s.verts[*i as usize])).collect();
            if p.first() == p.last() {
                p.pop();
            }
            if turn {
                p.reverse();
            }
            p
        })
        .collect()
}
/// Nimmt Punkte heraus, die auf einer geraden Kante liegen.
fn plain(p: &[V2]) -> Vec<V2> {
    let n = p.len();
    (0..n)
        .filter(|i| {
            let (a, b) = (unit2(sub2(p[*i], p[(i + n - 1) % n])), unit2(sub2(p[(i + 1) % n], p[*i])));
            cross2(a, b).abs() > 1e-4 || dot2(a, b) < 0.0
        })
        .map(|i| p[i])
        .collect()
}
/// Außenränder der Wände an ihrer Oberkante und deren Höhe.
pub fn outlines(walls: &[Arc<Solid>]) -> Result<(Vec<Vec<V2>>, f64), Error> {
    let top = walls.iter().map(|s| s.bounds().max[2]).fold(f64::NEG_INFINITY, f64::max);
    // Wände, die nur aneinanderstoßen, tragen ein gemeinsames Dach.
    let high: Vec<Arc<Solid>> = walls.iter().filter(|s| (s.bounds().max[2] - top).abs() < 1.0).cloned().collect();
    let all = if let [one] = &high[..] { one.clone() } else { Arc::new(unite(&high)?) };
    let list: Vec<Vec<V2>> = rims(&all, &Frame::XY, top).iter().filter(|p| area2(p) > 1.0).map(|p| plain(p)).collect();
    // Was innerhalb eines anderen Randes steht, braucht keine eigene Fläche.
    let own = |i: usize| !(0..list.len()).any(|j| j != i && area2(&list[j]) > area2(&list[i]) && inside(&list[j], list[i][0]));
    let out: Vec<Vec<V2>> = (0..list.len()).filter(|i| own(*i)).map(|i| list[i].clone()).collect();
    if out.is_empty() { Err(Error::NoOutline) } else { Ok((out, top)) }
}
/// Decke auf den Wänden oder Bodenplatte darunter.
pub fn slab(walls: &[Arc<Solid>], t: f64, over: f64, below: bool, feat: u32) -> Result<Solid, Error> {
    if t <= 0.0 {
        return Err(Error::Size);
    }
    let (rims, top) = outlines(walls)?;
    let foot = walls.iter().map(|s| s.bounds().min[2]).fold(f64::INFINITY, f64::min);
    let h = if below { [foot - t, foot] } else { [top, top + t] };
    merge(rims.into_iter().map(|p| prism(&Region::new(Loop::polygon(p).offset(over), vec![]), &Frame::XY, h, 0.0, feat)).collect::<Result<_, _>>()?)
}
/// Vereinigt Teile; jedes behält eigene Flächen.
pub(crate) fn merge(mut l: Vec<Solid>) -> Result<Solid, Error> {
    l.iter_mut().enumerate().for_each(|(i, s)| s.faces.iter_mut().for_each(|f| f.name.copy = i as u32));
    if l.len() == 1 { Ok(l.remove(0)) } else { unite(&l.into_iter().map(Arc::new).collect::<Vec<_>>()) }
}
/// Größte Rechtecke, die zusammen ein rechtwinkliges Vieleck ergeben.
fn rects(p: &[V2]) -> Result<Vec<[V2; 2]>, Error> {
    let axis = |k: usize| {
        let mut v: Vec<f64> = p.iter().map(|q| q[k]).collect();
        v.sort_by(f64::total_cmp);
        v.dedup_by(|a, b| (*a - *b).abs() < 0.5);
        v
    };
    let (xs, ys) = (axis(0), axis(1));
    let (w, h) = (xs.len() - 1, ys.len() - 1);
    if w * h == 0 || w > 32 || h > 32 {
        return Err(Error::Outline);
    }
    let full: Vec<Vec<bool>> = (0..h).map(|j| (0..w).map(|i| inside(p, [(xs[i] + xs[i + 1]) / 2.0, (ys[j] + ys[j + 1]) / 2.0])).collect()).collect();
    let all = |a: usize, b: usize, c: usize, d: usize| (c..d).all(|j| full[j][a..b].iter().all(|v| *v));
    let mut out = vec![];
    for a in 0..w {
        for b in a + 1..=w {
            for c in 0..h {
                for d in c + 1..=h {
                    let more = (a > 0 && all(a - 1, b, c, d)) || (b < w && all(a, b + 1, c, d)) || (c > 0 && all(a, b, c - 1, d)) || (d < h && all(a, b, c, d + 1));
                    if !more && all(a, b, c, d) {
                        out.push([[xs[a], ys[c]], [xs[b], ys[d]]]);
                    }
                }
            }
        }
    }
    Ok(out)
}
impl Roof {
    /// Dachhaut und, soweit vorhanden, die Wandstücke bis unter das Dach. `wall` ist die Wandstärke.
    pub fn build(&self, walls: &[Arc<Solid>], wall: Option<f64>, feat: u32) -> Result<(Solid, Option<Solid>), Error> {
        if !(3.0..=75.0).contains(&self.pitch) || self.t <= 0.0 || self.over < 0.0 {
            return Err(Error::Pitch);
        }
        let (rims, top) = outlines(walls)?;
        let (mut skins, mut ends) = (vec![], vec![]);
        for p in rims {
            let (outer, inner) = self.hull(&p, top, feat)?;
            skins.push(boolean(&outer, &inner, Op::Cut)?);
            if let Some(w) = wall.filter(|w| *w > 0.0) {
                let l = Loop::polygon(p);
                let hole = l.offset(-w);
                let b = inner.bounds();
                let holes = if hole.area() > 1.0 { vec![hole] } else { vec![] };
                let ring = prism(&Region::new(l, holes), &Frame::XY, [top, b.max[2] + 1.0], 0.0, feat)?;
                ends.push(boolean(&ring, &inner, Op::Intersect)?);
            }
        }
        ends.retain(|s| !s.is_empty());
        Ok((merge(skins)?, if ends.is_empty() { None } else { Some(merge(ends)?) }))
    }
    /// Alles unter der Oberseite und alles unter der Unterseite der Dachhaut.
    fn hull(&self, p: &[V2], top: f64, feat: u32) -> Result<(Solid, Solid), Error> {
        let k = self.pitch.to_radians().tan();
        let drop = self.t / self.pitch.to_radians().cos();
        // Die Unterseite trifft die Oberkante der Wand außen.
        let base = top - self.over * k;
        let n = p.len();
        let side = |i: usize| sub2(p[(i + 1) % n], p[i]);
        let long = (0..n).max_by(|a, b| len2(side(*a)).total_cmp(&len2(side(*b)))).ok_or(Error::NoOutline)?;
        let u = unit2(side(long));
        let square = (0..n).all(|i| { let d = unit2(side(i)); cross2(d, u).abs() < 2e-3 || dot2(d, u).abs() < 2e-3 });
        let f = Frame { o: [0.0; 3], x: [u[0], u[1], 0.0], y: [-u[1], u[0], 0.0] };
        let q = Loop::polygon(p.iter().map(|v| f.to2([v[0], v[1], 0.0])).collect()).offset(self.over);
        let b = Bounds::of(q.pts.iter().map(|v| [v[0], v[1], 0.0]));
        let (lo, hi) = ([b.min[0], b.min[1]], [b.max[0], b.max[1]]);
        // Querschnitt entlang einer Achse, über die andere gezogen.
        let pull = |x: bool, l: Vec<V2>, a: f64, z: f64, copy: u32| -> Result<Solid, Error> {
            let g = if x { Frame { o: [0.0; 3], x: f.y, y: [0.0, 0.0, 1.0] } } else { Frame { o: [0.0; 3], x: f.x, y: [0.0, 0.0, 1.0] } };
            // Die Normale zeigt entlang x oder gegen y.
            let h = if x { [a, z] } else { [-z, -a] };
            let mut s = prism(&Region::new(Loop::polygon(l), vec![]), &g, h, 0.0, feat)?;
            s.faces.iter_mut().for_each(|f| f.name.copy = copy);
            Ok(s)
        };
        let tent = |x: bool, a: f64, z: f64, up: f64| {
            let m = (a + z) / 2.0;
            let mut l = vec![[a, base], [z, base], [z, base + up], [m, base + up + (z - a) / 2.0 * k], [a, base + up]];
            if up == 0.0 {
                l.remove(4);
                l.remove(2);
            }
            (x, l)
        };
        let build = |up: f64, e: f64| -> Result<Solid, Error> {
            let mut list = vec![];
            match self.shape {
                Shape::Shed => {
                    let along = self.turn % 2 == 1;
                    let i = usize::from(!along);
                    let (a, z) = (lo[i], hi[i]);
                    let (za, zz) = if self.turn % 4 < 2 { (0.0, (z - a) * k) } else { ((z - a) * k, 0.0) };
                    // Die hohe Seite läuft etwas weiter, damit dort keine Haut stehen bleibt.
                    let (a, z, za, zz) = if zz > za { (a, z + e, za, zz + e * k) } else { (a - e, z, za + e * k, zz) };
                    let mut l = vec![[a, base], [z, base], [z, base + up + zz], [a, base + up + za]];
                    if up == 0.0 {
                        l.remove(if zz > za { 3 } else { 2 });
                    }
                    let s = pull(!along, l, lo[1 - i] - e, hi[1 - i] + e, 0)?;
                    list.push(if square && p.len() == 4 { s } else { boolean(&s, &prism(&Region::new(q.clone(), vec![]), &f, [base - 1.0, b.size()[0].max(b.size()[1]) * k + base + up + 1.0], 0.0, feat)?, Op::Intersect)? });
                }
                _ if square => {
                    for (i, [a, z]) in rects(&q.pts)?.into_iter().enumerate() {
                        let c = 2 * i as u32;
                        let size = sub2(z, a);
                        if self.shape == Shape::Hip {
                            let (x, l) = tent(true, a[1], z[1], up);
                            let one = pull(x, l, a[0], z[0], c)?;
                            let (x, l) = tent(false, a[0], z[0], up);
                            list.push(boolean(&one, &pull(x, l, a[1], z[1], c + 1)?, Op::Intersect)?);
                        } else {
                            // Der First läuft über die längere Seite.
                            let x = (size[0] >= size[1]) != (self.turn % 2 == 1);
                            let i = usize::from(x);
                            let (x, l) = tent(x, a[i], z[i], up);
                            list.push(pull(x, l, a[1 - i] - e, z[1 - i] + e, c)?);
                        }
                    }
                }
                Shape::Hip => {
                    let n = q.pts.len();
                    if (0..n).any(|i| cross2(sub2(q.pts[(i + 1) % n], q.pts[i]), sub2(q.pts[(i + 2) % n], q.pts[(i + 1) % n])) < 0.0) {
                        return Err(Error::Outline);
                    }
                    let far = len(b.size()) * 2.0;
                    let mut s = prism(&Region::new(q.clone(), vec![]), &f, [base, base + up + far * k], 0.0, feat)?;
                    for i in 0..n {
                        let d = unit2(sub2(q.pts[(i + 1) % n], q.pts[i]));
                        let flat = |v: V2| [f.x[0] * v[0] + f.y[0] * v[1], f.x[1] * v[0] + f.y[1] * v[1], 0.0];
                        let g = Frame { o: f.at(q.pts[i]), x: flat([-d[1], d[0]]), y: [0.0, 0.0, 1.0] };
                        let mut l = vec![[0.0, base], [far, base], [far, base + up + far * k], [0.0, base + up]];
                        if up == 0.0 {
                            l.pop();
                        }
                        let mut w = prism(&Region::new(Loop::polygon(l), vec![]), &g, [-far, far], 0.0, feat)?;
                        w.faces.iter_mut().for_each(|x| x.name.copy = i as u32 + 1);
                        s = boolean(&s, &w, Op::Intersect)?;
                    }
                    return Ok(s);
                }
                Shape::Gable => return Err(Error::Outline),
            }
            if list.len() == 1 { Ok(list.remove(0)) } else { unite(&list.into_iter().map(Arc::new).collect::<Vec<_>>()) }
        };
        Ok((build(drop, 0.0)?, build(0.0, 0.01)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn walls(p: &[V2]) -> Arc<Solid> {
        let l = Loop::polygon(p.to_vec());
        let hole = l.offset(-240.0);
        Arc::new(prism(&Region::new(l, vec![hole]), &Frame::XY, [0.0, 2500.0], 0.0, 1).unwrap())
    }
    const BOX: [V2; 4] = [[0.0, 0.0], [10000.0, 0.0], [10000.0, 8000.0], [0.0, 8000.0]];
    const ELL: [V2; 6] = [[0.0, 0.0], [12000.0, 0.0], [12000.0, 6000.0], [5000.0, 6000.0], [5000.0, 11000.0], [0.0, 11000.0]];

    #[test]
    fn slabs_sit_on_or_below_the_walls() {
        let w = [walls(&BOX)];
        let s = slab(&w, 200.0, 0.0, false, 2).unwrap();
        assert_eq!((s.bounds().min[2], s.bounds().max[2]), (2500.0, 2700.0));
        assert!((s.mass().volume - 10e3 * 8e3 * 200.0).abs() < 1e3);
        let s = slab(&w, 250.0, 300.0, true, 2).unwrap();
        assert_eq!((s.bounds().min, s.bounds().max[2]), ([-300.0, -300.0, -250.0], 0.0));
    }
    #[test]
    fn roofs_have_the_right_height_and_cover_the_walls() {
        let roof = |shape, turn| Roof { shape, pitch: 45.0, over: 500.0, t: 200.0, turn };
        let drop = 200.0 * 2f64.sqrt();
        for (shape, turn, top) in [(Shape::Gable, 0, 2500.0 + 4000.0), (Shape::Gable, 1, 2500.0 + 5000.0), (Shape::Hip, 0, 2500.0 + 4000.0), (Shape::Shed, 0, 2500.0 + 8500.0), (Shape::Shed, 1, 2500.0 + 10500.0)] {
            let (skin, ends) = roof(shape, turn).build(&[walls(&BOX)], Some(240.0), 2).unwrap();
            let b = skin.bounds();
            assert!((b.max[2] - top - drop).abs() < 0.1, "{shape:?} {turn} {}", b.max[2]);
            assert!((b.min[2] - 2000.0).abs() < 0.1 && (b.min[0] + 500.0).abs() < 0.1 && (b.max[1] - 8500.0).abs() < 0.1);
            // Die Haut ist überall gleich dick: Grundfläche mal senkrechte Dicke.
            let want = 11000.0 * 9000.0 * drop;
            assert!((skin.mass().volume / want - 1.0).abs() < 1e-3, "{shape:?} {}", skin.mass().volume / want);
            let e = ends.unwrap().bounds();
            assert!(e.min[2] >= 2500.0 - 1e-6 && e.max[2] <= top + 0.1);
        }
    }
    #[test]
    fn corner_and_slanted_houses_get_a_roof() {
        let r = Roof { shape: Shape::Hip, pitch: 30.0, over: 400.0, t: 180.0, turn: 0 };
        let area = |p: &[V2]| Loop::polygon(p.to_vec()).offset(400.0).area();
        let drop = 180.0 / 30f64.to_radians().cos();
        let five = [[0.0, 0.0], [9000.0, 0.0], [11000.0, 5000.0], [5000.0, 9000.0], [0.0, 7000.0]];
        for (p, shape) in [(&ELL[..], Shape::Hip), (&ELL[..], Shape::Gable), (&five[..], Shape::Hip), (&five[..], Shape::Shed)] {
            let (s, _) = Roof { shape, ..r }.build(&[walls(p)], None, 2).unwrap();
            assert!((s.mass().volume / area(p) / drop - 1.0).abs() < 2e-3, "{shape:?} {}", s.mass().volume / area(p) / drop);
        }
        assert_eq!(Roof { shape: Shape::Gable, ..r }.build(&[walls(&five)], None, 2).err(), Some(Error::Outline));
        assert_eq!(Roof { pitch: 89.0, ..r }.build(&[walls(&BOX)], None, 2).err(), Some(Error::Pitch));
    }
}
