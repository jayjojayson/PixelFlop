//! Vektoren, Koordinatenrahmen und Abbildungen im Raum.

use serde::{Deserialize, Serialize};

pub type V2 = [f64; 2];
pub type V3 = [f64; 3];
pub const TAU: f64 = std::f64::consts::TAU;
pub const PI: f64 = std::f64::consts::PI;

pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn mul(a: V3, k: f64) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}
/// `a + b·k`
pub fn mad(a: V3, b: V3, k: f64) -> V3 {
    [a[0] + b[0] * k, a[1] + b[1] * k, a[2] + b[2] * k]
}
pub fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
pub fn len(a: V3) -> f64 {
    dot(a, a).sqrt()
}
pub fn dist(a: V3, b: V3) -> f64 {
    len(sub(a, b))
}
pub fn lerp(a: V3, b: V3, t: f64) -> V3 {
    mad(a, sub(b, a), t)
}
/// Länge 1; der Nullvektor bleibt null.
pub fn unit(a: V3) -> V3 {
    let l = len(a);
    if l > 1e-300 { mul(a, 1.0 / l) } else { [0.0; 3] }
}
/// Irgendeine Richtung quer zu `n`.
pub fn across(n: V3) -> V3 {
    let a = if n[0].abs() < 0.7 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    unit(sub(a, mul(n, dot(a, n))))
}
/// Dreht `v` um die Achse `k` (Länge 1).
pub fn spin(v: V3, k: V3, a: f64) -> V3 {
    let (s, c) = a.sin_cos();
    add(add(mul(v, c), mul(cross(k, v), s)), mul(k, dot(k, v) * (1.0 - c)))
}

pub fn add2(a: V2, b: V2) -> V2 {
    [a[0] + b[0], a[1] + b[1]]
}
pub fn sub2(a: V2, b: V2) -> V2 {
    [a[0] - b[0], a[1] - b[1]]
}
pub fn mul2(a: V2, k: f64) -> V2 {
    [a[0] * k, a[1] * k]
}
pub fn dot2(a: V2, b: V2) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
pub fn cross2(a: V2, b: V2) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}
pub fn len2(a: V2) -> f64 {
    a[0].hypot(a[1])
}
pub fn dist2(a: V2, b: V2) -> f64 {
    len2(sub2(a, b))
}
pub fn unit2(a: V2) -> V2 {
    let l = len2(a);
    if l > 1e-300 { mul2(a, 1.0 / l) } else { [0.0; 2] }
}
pub fn perp(a: V2) -> V2 {
    [-a[1], a[0]]
}
pub fn lerp2(a: V2, b: V2, t: f64) -> V2 {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}
pub fn angle2(a: V2) -> f64 {
    a[1].atan2(a[0])
}
pub fn polar(c: V2, r: f64, a: f64) -> V2 {
    // Viertelkreise genau treffen, damit gerade Teile auf runde passen.
    let q = a / (PI / 2.0);
    let (s, k) = if (q - q.round()).abs() < 1e-12 { [(0.0, 1.0), (1.0, 0.0), (0.0, -1.0), (-1.0, 0.0)][q.round().rem_euclid(4.0) as usize] } else { a.sin_cos() };
    [c[0] + r * k, c[1] + r * s]
}
/// Winkel von `a` bis `b` gegen den Uhrzeigersinn, größer als 0 und höchstens ein voller Kreis.
pub fn sweep(a: f64, b: f64) -> f64 {
    let d = (b - a).rem_euclid(TAU);
    if d < 1e-9 { TAU } else { d }
}

/// Ebene im Raum mit eigenen Richtungen für x und y.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    pub o: V3,
    pub x: V3,
    pub y: V3,
}
impl Frame {
    pub const XY: Frame = Frame { o: [0.0; 3], x: [1.0, 0.0, 0.0], y: [0.0, 1.0, 0.0] };
    /// Vorderansicht: x nach rechts, z nach oben.
    pub const XZ: Frame = Frame { o: [0.0; 3], x: [1.0, 0.0, 0.0], y: [0.0, 0.0, 1.0] };
    pub const YZ: Frame = Frame { o: [0.0; 3], x: [0.0, 1.0, 0.0], y: [0.0, 0.0, 1.0] };

    /// Rahmen auf einer Fläche. x liegt waagerecht, y zeigt so weit wie möglich nach oben.
    pub fn on(o: V3, n: V3) -> Frame {
        let n = unit(n);
        let x = if n[2].abs() > 0.999 { [1.0, 0.0, 0.0] } else { unit(cross([0.0, 0.0, 1.0], n)) };
        let x = unit(sub(x, mul(n, dot(x, n))));
        Frame { o, x, y: cross(n, x) }
    }
    pub fn n(&self) -> V3 {
        unit(cross(self.x, self.y))
    }
    pub fn at(&self, p: V2) -> V3 {
        self.up(p, 0.0)
    }
    pub fn up(&self, p: V2, h: f64) -> V3 {
        let q = mad(mad(self.o, self.x, p[0]), self.y, p[1]);
        if h == 0.0 { q } else { mad(q, self.n(), h) }
    }
    pub fn to2(&self, p: V3) -> V2 {
        let d = sub(p, self.o);
        [dot(d, self.x), dot(d, self.y)]
    }
    pub fn height(&self, p: V3) -> f64 {
        dot(sub(p, self.o), self.n())
    }
    pub fn shifted(&self, h: f64) -> Frame {
        Frame { o: mad(self.o, self.n(), h), ..*self }
    }
}

/// Affine Abbildung: Spalten der Matrix und Verschiebung.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Map {
    pub c: [V3; 3],
    pub t: V3,
}
impl Default for Map {
    fn default() -> Self {
        Map::ONE
    }
}
impl Map {
    pub const ONE: Map = Map { c: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], t: [0.0; 3] };
    pub fn shift(t: V3) -> Map {
        Map { t, ..Self::ONE }
    }
    pub fn scale(k: V3, o: V3) -> Map {
        let c = [[k[0], 0.0, 0.0], [0.0, k[1], 0.0], [0.0, 0.0, k[2]]];
        Map { c, t: [o[0] * (1.0 - k[0]), o[1] * (1.0 - k[1]), o[2] * (1.0 - k[2])] }
    }
    /// Drehung um die Gerade durch `o` mit Richtung `k`.
    pub fn turn(o: V3, k: V3, a: f64) -> Map {
        let k = unit(k);
        let c = Self::ONE.c.map(|e| spin(e, k, a));
        let m = Map { c, t: [0.0; 3] };
        Map { t: sub(o, m.dir(o)), ..m }
    }
    /// Spiegelung an der Ebene durch `o` mit Normale `n`.
    pub fn mirror(o: V3, n: V3) -> Map {
        let n = unit(n);
        let c = Self::ONE.c.map(|e| mad(e, n, -2.0 * dot(e, n)));
        Map { c, t: mul(n, 2.0 * dot(o, n)) }
    }
    pub fn dir(&self, v: V3) -> V3 {
        add(add(mul(self.c[0], v[0]), mul(self.c[1], v[1])), mul(self.c[2], v[2]))
    }
    pub fn at(&self, p: V3) -> V3 {
        add(self.dir(p), self.t)
    }
    /// Erst `self`, dann `b`.
    pub fn then(&self, b: &Map) -> Map {
        Map { c: self.c.map(|v| b.dir(v)), t: b.at(self.t) }
    }
    /// Umkehrung einer starren Abbildung.
    pub fn back(&self) -> Map {
        let c = std::array::from_fn(|i| std::array::from_fn(|j| self.c[j][i]));
        let m = Map { c, t: [0.0; 3] };
        Map { t: mul(m.dir(self.t), -1.0), ..m }
    }
    pub fn det(&self) -> f64 {
        dot(self.c[0], cross(self.c[1], self.c[2]))
    }
    /// Faktor einer Abbildung, die Formen erhält; sonst nichts.
    pub fn uniform(&self) -> Option<f64> {
        let k = len(self.c[0]);
        let ok = |v: f64, w: f64| (v - w).abs() < 1e-9 * k.max(1e-9);
        (ok(len(self.c[1]), k) && ok(len(self.c[2]), k) && dot(self.c[0], self.c[1]).abs() < 1e-9 * k * k && dot(self.c[0], self.c[2]).abs() < 1e-9 * k * k && dot(self.c[1], self.c[2]).abs() < 1e-9 * k * k).then_some(k)
    }
    /// Normale einer abgebildeten Fläche.
    pub fn normal(&self, n: V3) -> V3 {
        let c = [cross(self.c[1], self.c[2]), cross(self.c[2], self.c[0]), cross(self.c[0], self.c[1])];
        unit(mul(add(add(mul(c[0], n[0]), mul(c[1], n[1])), mul(c[2], n[2])), self.det().signum()))
    }
}

/// Löst 3×3 im Sinne der kleinsten Quadrate mit der kürzesten Lösung: `n_i · x = b_i`.
pub fn meet(rows: &[(V3, f64)]) -> V3 {
    // Gram-Schmidt: jede neue Bedingung nur in der Richtung, die noch frei ist.
    let mut x = [0.0; 3];
    let mut base: Vec<V3> = vec![];
    for (n, b) in rows {
        let mut r = *n;
        for q in &base {
            r = sub(r, mul(*q, dot(*q, r)));
        }
        let l = len(r);
        if l < 0.02 || base.len() == 3 {
            continue;
        }
        let q = mul(r, 1.0 / l);
        x = mad(x, q, (b - dot(*n, x)) / l);
        base.push(q);
    }
    x
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub min: V3,
    pub max: V3,
}
impl Default for Bounds {
    fn default() -> Self {
        Self { min: [f64::INFINITY; 3], max: [f64::NEG_INFINITY; 3] }
    }
}
impl Bounds {
    pub fn add(&mut self, p: V3) {
        for i in 0..3 {
            self.min[i] = self.min[i].min(p[i]);
            self.max[i] = self.max[i].max(p[i]);
        }
    }
    pub fn of(p: impl IntoIterator<Item = V3>) -> Self {
        let mut b = Self::default();
        p.into_iter().for_each(|p| b.add(p));
        b
    }
    pub fn join(&mut self, o: &Bounds) {
        if !o.is_empty() {
            self.add(o.min);
            self.add(o.max);
        }
    }
    pub fn is_empty(&self) -> bool {
        self.min[0] > self.max[0]
    }
    pub fn size(&self) -> V3 {
        if self.is_empty() { [0.0; 3] } else { sub(self.max, self.min) }
    }
    pub fn center(&self) -> V3 {
        if self.is_empty() { [0.0; 3] } else { lerp(self.min, self.max, 0.5) }
    }
    pub fn touches(&self, o: &Bounds, gap: f64) -> bool {
        (0..3).all(|i| self.min[i] <= o.max[i] + gap && o.min[i] <= self.max[i] + gap)
    }
}

/// Zahl der Abschnitte eines vollen Kreises, durch 4 teilbar, mit höchstens 0,01 mm Abweichung bis zur Obergrenze.
pub fn segments(r: f64) -> usize {
    let r = r.abs().max(1e-6);
    let a = (1.0 - (0.01 / r).min(0.5)).acos() * 2.0;
    ((TAU / a / 4.0).ceil() as usize * 4).clamp(48, 256)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_and_frames() {
        let near = |a: V3, b: V3| assert!(dist(a, b) < 1e-9, "{a:?} {b:?}");
        near(Map::turn([1.0, 0.0, 0.0], [0.0, 0.0, 1.0], PI / 2.0).at([2.0, 0.0, 5.0]), [1.0, 1.0, 5.0]);
        near(Map::mirror([0.0, 3.0, 0.0], [0.0, 1.0, 0.0]).at([1.0, 1.0, 1.0]), [1.0, 5.0, 1.0]);
        let a = Map::shift([1.0, 0.0, 0.0]).then(&Map::scale([2.0; 3], [0.0; 3]));
        near(a.at([1.0, 1.0, 1.0]), [4.0, 2.0, 2.0]);
        assert_eq!(a.uniform(), Some(2.0));
        assert!(Map::scale([1.0, 2.0, 1.0], [0.0; 3]).uniform().is_none());
        near(Frame::XZ.n(), [0.0, -1.0, 0.0]);
        for n in [[0.0, 0.0, 1.0], [0.0, 0.0, -1.0], [1.0, 0.0, 0.0], [0.3, 0.4, 0.5]] {
            let f = Frame::on([1.0, 2.0, 3.0], n);
            near(f.n(), unit(n));
            let p = f.up([4.0, 5.0], 6.0);
            assert!(dist2(f.to2(p), [4.0, 5.0]) < 1e-9 && (f.height(p) - 6.0).abs() < 1e-9);
        }
        near(meet(&[([1.0, 0.0, 0.0], 2.0), ([0.0, 1.0, 0.0], 3.0)]), [2.0, 3.0, 0.0]);
        assert_eq!(segments(1.0) % 4, 0);
    }
}
