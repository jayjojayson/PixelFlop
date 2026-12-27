//! Punktwolken aus Scannern: lesen, ausrichten und zu einem geschlossenen Körper nachbauen.

use crate::Error;
use crate::math::*;
use crate::scan;
use crate::solid::{Name, Solid};
use rayon::prelude::*;
use std::collections::{BinaryHeap, HashMap};

/// Punkte mit Normalen und Farben, soweit bekannt.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cloud {
    pub p: Vec<[f32; 3]>,
    pub n: Vec<[f32; 3]>,
    pub c: Vec<[u8; 3]>,
}
/// Formate, die nur Punkte enthalten.
pub const EXT: [&str; 4] = ["pcd", "xyz", "pts", "asc"];
/// Mehr Punkte bewahrt ein Modell nicht auf; dichtere Wolken werden gleichmäßig ausgedünnt.
const MOST: usize = 1_000_000;

fn wide(p: [f32; 3]) -> V3 {
    p.map(f64::from)
}
/// Roher Inhalt einer Datei; ohne Dreiecke ist es eine Wolke.
#[derive(Default)]
pub struct Raw {
    pub v: Vec<V3>,
    pub n: Vec<V3>,
    pub c: Vec<[u8; 3]>,
    pub t: Vec<[u32; 3]>,
}
impl Raw {
    /// Wolke um ihren Ursprung, wenn die Datei Landeskoordinaten trägt.
    pub fn cloud(mut self) -> Result<Cloud, Error> {
        let good: Vec<bool> = self.v.iter().map(|p| p.iter().all(|c| c.is_finite())).collect();
        let whole = good.len();
        let sift = |i: usize| good.get(i) == Some(&true);
        if self.n.len() != whole || self.n.iter().any(|n| len(*n) < 0.5) {
            self.n.clear();
        }
        if self.c.len() != whole {
            self.c.clear();
        }
        let v: Vec<V3> = self.v.iter().enumerate().filter(|p| sift(p.0)).map(|p| *p.1).collect();
        if v.len() < 10 {
            return Err(Error::Damaged);
        }
        let b = Bounds::of(v.iter().copied());
        let mid = mul(add(b.min, b.max), 0.5);
        let o = if len(mid) > 100.0 * len(b.size()) { mid.map(f64::round) } else { [0.0; 3] };
        let small = |p: V3| p.map(|c| c as f32);
        let mut c = Cloud {
            p: v.iter().map(|p| small(sub(*p, o))).collect(),
            n: self.n.iter().enumerate().filter(|p| sift(p.0)).map(|p| small(unit(*p.1))).collect(),
            c: self.c.iter().enumerate().filter(|p| sift(p.0)).map(|p| *p.1).collect(),
        };
        let mut cell = c.gap();
        while c.p.len() > MOST {
            cell *= 1.3;
            c = c.thin(cell);
        }
        Ok(c)
    }
}
impl Cloud {
    pub fn bounds(&self) -> Bounds {
        Bounds::of(self.p.iter().map(|p| wide(*p)))
    }
    /// Üblicher Abstand benachbarter Punkte.
    pub fn gap(&self) -> f64 {
        let p: Vec<V3> = self.p.iter().step_by((self.p.len() / 20_000).max(1)).map(|p| wide(*p)).collect();
        let t = Tree::new(p.clone());
        let mut d: Vec<f64> = p.par_iter().map(|q| t.near(*q, 2).last().map_or(0.0, |n| n.0.sqrt())).filter(|d| *d > 0.0).collect();
        if d.is_empty() {
            return 1.0;
        }
        d.sort_by(f64::total_cmp);
        // Die Stichprobe ist dünner als die Wolke; auf einer Fläche wächst der Abstand mit der Wurzel.
        d[d.len() / 2] / (self.p.len() as f64 / p.len() as f64).sqrt()
    }
    /// Bytes für die Modelldatei.
    pub fn pack(&self) -> Vec<u8> {
        let mut d = vec![];
        [self.p.len(), self.n.len(), self.c.len()].iter().for_each(|n| d.extend((*n as u32).to_le_bytes()));
        self.p.iter().chain(&self.n).flatten().for_each(|v| d.extend(v.to_le_bytes()));
        d.extend(self.c.iter().flatten());
        d
    }
    pub fn unpack(d: &[u8]) -> Option<Cloud> {
        let word = |i: usize| d.get(i * 4..i * 4 + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
        let [p, n, c] = [word(0)?, word(1)?, word(2)?];
        if p == 0 || (n != 0 && n != p) || (c != 0 && c != p) || d.len() != 12 + (p + n).checked_mul(12)? + c * 3 {
            return None;
        }
        let (v, rest) = d[12..].split_at((p + n) * 12);
        let v: Vec<[f32; 3]> = v.as_chunks::<12>().0.iter().map(|b| std::array::from_fn(|k| f32::from_le_bytes(std::array::from_fn(|j| b[k * 4 + j])))).collect();
        v.iter().flatten().all(|v| v.is_finite()).then(|| Cloud { p: v[..p].to_vec(), n: v[p..].to_vec(), c: rest.as_chunks::<3>().0.to_vec() })
    }
    /// Feinheit, die zu Größe und Dichte passt.
    pub fn fits(&self) -> f64 {
        let e = (len(self.bounds().size()) / 180.0).max(self.gap() * 1.2);
        // Auf zwei Stellen gerundet liest sich das Maß besser.
        let k = 10f64.powf(e.log10().floor() - 1.0);
        ((e / k).round() * k * 1e6).round() / 1e6
    }
    /// Mittelt alle Punkte je Würfel mit Kante `cell`.
    fn thin(&self, cell: f64) -> Cloud {
        let mut at: HashMap<[i32; 3], usize> = HashMap::new();
        let mut sum: Vec<(V3, V3, V3, f64)> = vec![];
        for (i, p) in self.p.iter().enumerate() {
            let k = p.map(|c| (f64::from(c) / cell).floor() as i32);
            let j = *at.entry(k).or_insert_with(|| {
                sum.push(([0.0; 3], [0.0; 3], [0.0; 3], 0.0));
                sum.len() - 1
            });
            let s = &mut sum[j];
            s.0 = add(s.0, wide(*p));
            s.1 = self.n.get(i).map_or(s.1, |n| add(s.1, wide(*n)));
            s.2 = self.c.get(i).map_or(s.2, |c| add(s.2, c.map(f64::from)));
            s.3 += 1.0;
        }
        let small = |p: V3| p.map(|c| c as f32);
        Cloud {
            p: sum.iter().map(|s| small(mul(s.0, 1.0 / s.3))).collect(),
            n: if self.n.is_empty() { vec![] } else { sum.iter().map(|s| small(unit(s.1))).collect() },
            c: if self.c.is_empty() { vec![] } else { sum.iter().map(|s| mul(s.2, 1.0 / s.3).map(|c| c.round() as u8)).collect() },
        }
    }
    /// Körper aus den Punkten: `k` ist der Maßstab, `edge` die Feinheit in mm, `tol` spart Dreiecke, `smooth` erkennt Flächen mit dieser Abweichung.
    pub fn build(&self, k: f64, edge: f64, tol: f64, smooth: f64, feat: u32) -> Result<Solid, Error> {
        if k <= 0.0 || edge <= 0.0 || tol < 0.0 || smooth < 0.0 {
            return Err(Error::Size);
        }
        let edge = edge / k;
        let size = self.bounds().size();
        if size.iter().map(|s| s / edge + 4.0).product::<f64>() > 6e7 || size.iter().all(|s| s / edge < 3.0) {
            return Err(Error::Size);
        }
        let c = self.thin(edge * 0.7);
        let v: Vec<V3> = c.p.iter().map(|p| wide(*p)).collect();
        const K: usize = 14;
        let t = Tree::new(v.clone());
        let near: Vec<Vec<(f64, u32)>> = v.par_iter().map(|p| t.near(*p, K + 1)).collect();
        // Einzelne Punkte weitab von allen anderen sind Messfehler.
        let far: Vec<f64> = near.iter().map(|n| n[n.len() / 2].0.sqrt()).collect();
        let mut s = far.clone();
        s.sort_by(f64::total_cmp);
        let mid = s.get(s.len() / 2).copied().unwrap_or(0.0);
        let keep: Vec<u32> = (0..v.len() as u32).filter(|i| far[*i as usize] <= mid * 5.0).collect();
        if keep.len() < 10 {
            return Err(Error::AllGone);
        }
        let v: Vec<V3> = keep.iter().map(|i| v[*i as usize]).collect();
        let t = Tree::new(v.clone());
        let near: Vec<Vec<(f64, u32)>> = v.par_iter().map(|p| t.near(*p, K + 1)).collect();
        let n: Vec<V3> = if c.n.is_empty() { toward(&v, &near) } else { keep.iter().map(|i| wide(c.n[*i as usize])).collect() };
        // Anteil an der Oberfläche, für den ein Punkt steht.
        let area: Vec<f64> = near.iter().map(|n| std::f64::consts::PI * n[n.len() - 1].0 / (n.len() - 1).max(1) as f64).collect();
        let wind = Wind::new(&t, &n, &area);
        // Dünne Wolken brauchen einen weiteren Blick als die gewünschte Feinheit.
        let h = (edge * 1.1).max(mid * 0.75);
        let f = |p: V3| {
            let mut l: Vec<(f64, f64, V3)> = vec![];
            t.within(p, h * 2.6, &mut |i, r| l.push(((-r / (h * h)).exp(), dot(n[i as usize], sub(v[i as usize], p)), n[i as usize])));
            let (w, mut d) = l.iter().fold((0.0, 0.0), |s, q| (s.0 + q.0, s.1 + q.0 * q.1));
            // An Kanten zählt nur die Seite, die am besten passt; sonst würden sie rund und wulstig.
            let mut dir = l.iter().fold([0.0; 3], |s, q| mad(s, q.2, q.0));
            for _ in 0..3 {
                let (at, to) = (d / w.max(1e-300), unit(dir));
                let more = |q: &(f64, f64, V3)| { let (e, a) = ((q.1 - at) / (0.5 * h), dist(q.2, to) / 0.6); q.0 * (-e * e - a * a).exp() };
                let s = l.iter().fold((0.0, 0.0, [0.0; 3]), |s, q| { let g = more(q); (s.0 + g, s.1 + g * q.1, mad(s.2, q.2, g)) });
                if s.0 <= 1e-3 * w {
                    break;
                }
                (d, dir) = (s.1 / s.0 * w, s.2);
            }
            // Weitab der Punkte entscheidet, wie weit sie eine Stelle umschließen; das füllt auch Lücken.
            const SOFT: f64 = 0.04;
            if w > 40.0 * SOFT {
                return d / w;
            }
            (d + SOFT * (wind.at(p, &n, &area).clamp(0.0, 1.0) - 0.5) * 2.0 * h) / (w + SOFT)
        };
        let b = Bounds::of(v.iter().copied());
        let b = Bounds { min: b.min.map(|c| c - 2.5 * edge), max: b.max.map(|c| c + 2.5 * edge) };
        let mut s = Solid::level(f, &b, edge, Name { feat, part: 0, copy: 0 })?;
        // Reste aus Rauschen verschwinden, das Hauptteil bleibt.
        s = scan::crumbs(&s, 6.0 * edge).unwrap_or(s);
        if k != 1.0 {
            s = s.mapped(&Map::scale([k; 3], [0.0; 3]), |n| n);
        }
        if smooth > 0.0 {
            s = scan::sharpen(&s, smooth, 1.2 * edge * k, feat)?;
        }
        if tol > 0.0 {
            s = scan::decimate(&s, tol)?;
        }
        Ok(s)
    }
}

/// Normalen aus der Umgebung, alle nach derselben Seite gewendet.
fn toward(v: &[V3], near: &[Vec<(f64, u32)>]) -> Vec<V3> {
    let mut n: Vec<V3> = near.par_iter().map(|l| flat(l.iter().map(|q| v[q.1 as usize]))).collect();
    #[derive(PartialEq)]
    struct Hop(f64, u32, u32);
    impl Eq for Hop {}
    impl PartialOrd for Hop {
        fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
            Some(self.cmp(o))
        }
    }
    impl Ord for Hop {
        fn cmp(&self, o: &Self) -> std::cmp::Ordering {
            o.0.total_cmp(&self.0).then(o.1.cmp(&self.1)).then(o.2.cmp(&self.2))
        }
    }
    // Nachbarschaft gilt in beide Richtungen.
    let mut on: Vec<Vec<u32>> = near.iter().map(|l| l.iter().skip(1).map(|q| q.1).collect()).collect();
    for (i, l) in near.iter().enumerate() {
        l.iter().skip(1).for_each(|q| on[q.1 as usize].push(i as u32));
    }
    let mut order: Vec<u32> = (0..v.len() as u32).collect();
    order.sort_by(|a, b| v[*b as usize][2].total_cmp(&v[*a as usize][2]));
    let mut done = vec![false; v.len()];
    for s in order {
        if done[s as usize] {
            continue;
        }
        // Der höchste Punkt eines Stücks zeigt nach oben; von ihm aus geht es dort weiter, wo sich die Richtung am wenigsten ändert.
        if n[s as usize][2] < 0.0 {
            n[s as usize] = mul(n[s as usize], -1.0);
        }
        let mut heap = BinaryHeap::from([Hop(0.0, s, s)]);
        while let Some(Hop(_, i, from)) = heap.pop() {
            let k = i as usize;
            if std::mem::replace(&mut done[k], true) {
                continue;
            }
            if dot(n[k], n[from as usize]) < 0.0 {
                n[k] = mul(n[k], -1.0);
            }
            for j in &on[k] {
                if !done[*j as usize] {
                    heap.push(Hop(1.0 - dot(n[k], n[*j as usize]).abs(), *j, i));
                }
            }
        }
    }
    n
}
/// Richtung, in der Punkte am wenigsten streuen.
fn flat(p: impl Iterator<Item = V3> + Clone) -> V3 {
    let k = p.clone().count().max(1) as f64;
    let c = mul(p.clone().fold([0.0; 3], add), 1.0 / k);
    let mut m = [[0.0; 3]; 3];
    for q in p {
        let d = sub(q, c);
        (0..3).for_each(|i| (0..3).for_each(|j| m[i][j] += d[i] * d[j]));
    }
    // Jacobi-Drehungen; drei Zeilen brauchen nur wenige Runden.
    let mut e = Map::ONE.c;
    for _ in 0..12 {
        for (i, j) in [(0, 1), (0, 2), (1, 2)] {
            if m[i][j].abs() < 1e-300 {
                continue;
            }
            let t = 0.5 * (2.0 * m[i][j]).atan2(m[j][j] - m[i][i]);
            let (s, c) = t.sin_cos();
            for r in &mut m {
                (r[i], r[j]) = (c * r[i] - s * r[j], s * r[i] + c * r[j]);
            }
            let (x, y) = (m[i], m[j]);
            m[i] = sub(mul(x, c), mul(y, s));
            m[j] = add(mul(x, s), mul(y, c));
            let (x, y) = (e[i], e[j]);
            e[i] = sub(mul(x, c), mul(y, s));
            e[j] = add(mul(x, s), mul(y, c));
        }
    }
    let i = (0..3).min_by(|a, b| m[*a][*a].total_cmp(&m[*b][*b])).unwrap_or(2);
    unit(e[i])
}

/// Suchbaum: Die Mitte jedes Abschnitts teilt ihn an der Achse, die zur Tiefe gehört.
struct Tree {
    p: Vec<V3>,
    i: Vec<u32>,
    /// Teilachse je Mitte.
    axis: Vec<u8>,
}
/// So viele Punkte liegen unsortiert in einem Blatt.
const LEAF: usize = 8;
impl Tree {
    fn new(p: Vec<V3>) -> Tree {
        let mut i: Vec<u32> = (0..p.len() as u32).collect();
        let mut axis = vec![0; p.len()];
        fn cut(p: &[V3], i: &mut [u32], axis: &mut [u8]) {
            if i.len() <= LEAF {
                return;
            }
            let s = Bounds::of(i.iter().map(|k| p[*k as usize])).size();
            let a = (0..3).max_by(|a, b| s[*a].total_cmp(&s[*b])).unwrap_or(0);
            let m = i.len() / 2;
            i.select_nth_unstable_by(m, |x, y| p[*x as usize][a].total_cmp(&p[*y as usize][a]));
            axis[m] = a as u8;
            let (l, r) = i.split_at_mut(m);
            let (x, y) = axis.split_at_mut(m);
            rayon::join(|| cut(p, l, x), || cut(p, &mut r[1..], &mut y[1..]));
        }
        cut(&p, &mut i, &mut axis);
        Tree { p, i, axis }
    }
    /// Die `k` nächsten Punkte mit quadriertem Abstand, der nächste zuerst.
    fn near(&self, q: V3, k: usize) -> Vec<(f64, u32)> {
        let mut out: Vec<(f64, u32)> = Vec::with_capacity(k + 1);
        fn go(t: &Tree, lo: usize, hi: usize, q: V3, k: usize, out: &mut Vec<(f64, u32)>) {
            let mut put = |j: u32| {
                let d = sub(t.p[j as usize], q);
                let d = dot(d, d);
                if out.len() < k || d < out[out.len() - 1].0 {
                    let at = out.partition_point(|o| o.0 <= d);
                    out.insert(at, (d, j));
                    out.truncate(k);
                }
            };
            if hi - lo <= LEAF {
                t.i[lo..hi].iter().for_each(|j| put(*j));
                return;
            }
            let m = lo + (hi - lo) / 2;
            put(t.i[m]);
            let a = t.axis[m] as usize;
            let d = q[a] - t.p[t.i[m] as usize][a];
            let (one, two) = if d < 0.0 { ((lo, m), (m + 1, hi)) } else { ((m + 1, hi), (lo, m)) };
            go(t, one.0, one.1, q, k, out);
            if out.len() < k || d * d < out[out.len() - 1].0 {
                go(t, two.0, two.1, q, k, out);
            }
        }
        go(self, 0, self.i.len(), q, k, &mut out);
        out
    }
    fn within(&self, q: V3, r: f64, f: &mut impl FnMut(u32, f64)) {
        let mut stack = [(0u32, 0u32); 64];
        stack[0] = (0, self.i.len() as u32);
        let mut n = 1;
        let mut test = |j: u32| {
            let d = sub(self.p[j as usize], q);
            let d = dot(d, d);
            if d < r * r {
                f(j, d);
            }
        };
        while n > 0 {
            n -= 1;
            let (lo, hi) = (stack[n].0 as usize, stack[n].1 as usize);
            if hi - lo <= LEAF {
                self.i[lo..hi].iter().for_each(|j| test(*j));
                continue;
            }
            let m = lo + (hi - lo) / 2;
            test(self.i[m]);
            let a = self.axis[m] as usize;
            let d = q[a] - self.p[self.i[m] as usize][a];
            if d < r {
                stack[n] = (lo as u32, m as u32);
                n += 1;
            }
            if d > -r {
                stack[n] = (m as u32 + 1, hi as u32);
                n += 1;
            }
        }
    }
}
/// Umschließung: Wie viel des Blickfelds die Punkte von innen verdecken. Fernes wird je Ast zusammengefasst.
struct Wind<'a> {
    t: &'a Tree,
    /// Je Mitte eines Abschnitts: Schwerpunkt, Summe der gewichteten Normalen, Umkreis.
    sum: Vec<(V3, V3, f64)>,
}
impl<'a> Wind<'a> {
    fn new(t: &'a Tree, n: &[V3], area: &[f64]) -> Wind<'a> {
        let mut sum = vec![([0.0; 3], [0.0; 3], 0.0); t.i.len()];
        fn go(t: &Tree, i: &[u32], n: &[V3], area: &[f64], sum: &mut [(V3, V3, f64)]) {
            if i.is_empty() {
                return;
            }
            let a: f64 = i.iter().map(|k| area[*k as usize]).sum::<f64>().max(1e-300);
            let c = mul(i.iter().fold([0.0; 3], |s, k| mad(s, t.p[*k as usize], area[*k as usize])), 1.0 / a);
            let v = i.iter().fold([0.0; 3], |s, k| mad(s, n[*k as usize], area[*k as usize]));
            let r = i.iter().map(|k| dist(t.p[*k as usize], c)).fold(0.0, f64::max);
            let m = i.len() / 2;
            sum[m] = (c, v, r);
            if i.len() > LEAF {
                let (x, y) = sum.split_at_mut(m);
                rayon::join(|| go(t, &i[..m], n, area, x), || go(t, &i[m + 1..], n, area, &mut y[1..]));
            }
        }
        go(t, &t.i, n, area, &mut sum);
        Wind { t, sum }
    }
    /// 1 im Inneren, 0 außen.
    fn at(&self, q: V3, n: &[V3], area: &[f64]) -> f64 {
        let pull = |p: V3, v: V3| {
            let d = sub(p, q);
            let l = dot(d, d);
            dot(d, v) / (l * l.sqrt()).max(1e-300)
        };
        let mut s = 0.0;
        let mut stack = vec![(0, self.t.i.len())];
        while let Some((lo, hi)) = stack.pop() {
            if lo == hi {
                continue;
            }
            let m = lo + (hi - lo) / 2;
            let (c, v, r) = self.sum[m];
            // Ganz nah zählt ein Punkt als kleine Scheibe, sonst schlüge sein Anteil über alle Maße aus.
            let one = |j: u32| {
                let (d, a) = (sub(self.t.p[j as usize], q), area[j as usize]);
                let l = dot(d, d) + a;
                a * dot(d, n[j as usize]) / (l * l.sqrt()).max(1e-300)
            };
            if dist(c, q) > 2.2 * r && hi - lo > 1 {
                s += pull(c, v);
            } else if hi - lo <= LEAF {
                s += self.t.i[lo..hi].iter().map(|j| one(*j)).sum::<f64>();
            } else {
                s += one(self.t.i[m]);
                stack.extend([(lo, m), (m + 1, hi)]);
            }
        }
        s / (4.0 * std::f64::consts::PI)
    }
}

/// Liest Punkte und bei PLY auch Dreiecke.
pub fn read(d: &[u8], ext: &str) -> Result<Raw, Error> {
    match ext {
        "ply" => ply(d),
        "pcd" => pcd(d),
        "xyz" | "pts" | "asc" => plain(d),
        _ => return Err(Error::Format),
    }
    .filter(|r| !r.v.is_empty() && r.t.iter().flatten().all(|i| (*i as usize) < r.v.len()))
    .ok_or(Error::Damaged)
}
/// Zeilen aus Zahlen: Ort, danach Normale oder Farbe, je nach Werten.
fn plain(d: &[u8]) -> Option<Raw> {
    let s = String::from_utf8_lossy(d);
    let rows: Vec<Vec<f64>> = s
        .lines()
        .filter_map(|l| {
            let v: Option<Vec<f64>> = l.split([' ', '\t', ',', ';']).filter(|w| !w.is_empty()).map(|w| w.trim().parse().ok()).collect();
            v.filter(|v| v.len() >= 3)
        })
        .collect();
    let n = rows.first()?.len();
    let some = |f: &dyn Fn(&[f64]) -> bool| rows.iter().take(200).all(|r| r.len() == n && f(&r[n - 3..]));
    let dir = n >= 6 && some(&|r| (len([r[0], r[1], r[2]]) - 1.0).abs() < 0.02);
    let paint = n >= 6 && !dir && some(&|r| r.iter().all(|c| (0.0..=255.0).contains(c) && c.fract() == 0.0));
    let last = |r: &Vec<f64>| if r.len() == n { [r[n - 3], r[n - 2], r[n - 1]] } else { [0.0; 3] };
    Some(Raw {
        v: rows.iter().map(|r| [r[0], r[1], r[2]]).collect(),
        n: if dir { rows.iter().map(last).collect() } else { vec![] },
        c: if paint { rows.iter().map(|r| last(r).map(|c| c as u8)).collect() } else { vec![] },
        t: vec![],
    })
}
#[derive(Clone, Copy)]
enum Num {
    I(usize),
    U(usize),
    F(usize),
}
impl Num {
    fn size(self) -> usize {
        match self {
            Num::I(n) | Num::U(n) | Num::F(n) => n,
        }
    }
    fn get(self, b: &[u8], big: bool) -> f64 {
        let mut a = [0u8; 8];
        let n = b.len().min(8);
        // Immer mit dem kleinsten Byte zuerst.
        (0..n).for_each(|i| a[i] = if big { b[n - 1 - i] } else { b[i] });
        let v = u64::from_le_bytes(a);
        match self {
            Num::F(4) => f64::from(f32::from_bits(v as u32)),
            Num::F(_) => f64::from_bits(v),
            Num::U(_) => v as f64,
            Num::I(n) => { let k = 64 - 8 * n as u32; ((v << k) as i64 >> k) as f64 }
        }
    }
}
fn ply(d: &[u8]) -> Option<Raw> {
    struct Prop {
        name: String,
        list: Option<Num>,
        kind: Num,
    }
    let end = d.windows(10).take(1 << 20).position(|w| w == b"end_header")?;
    let body = end + 10 + d[end + 10..].iter().position(|b| *b == b'\n')? + 1;
    let head = String::from_utf8_lossy(&d[..end]);
    let kind = |s: &str| {
        Some(match s {
            "char" | "int8" => Num::I(1),
            "uchar" | "uint8" => Num::U(1),
            "short" | "int16" => Num::I(2),
            "ushort" | "uint16" => Num::U(2),
            "int" | "int32" => Num::I(4),
            "uint" | "uint32" => Num::U(4),
            "float" | "float32" => Num::F(4),
            "double" | "float64" => Num::F(8),
            _ => return None,
        })
    };
    let (mut parts, mut form): (Vec<(String, usize, Vec<Prop>)>, _) = (vec![], "");
    for l in head.lines() {
        let w: Vec<&str> = l.split_whitespace().collect();
        match w.as_slice() {
            ["format", f, ..] => form = f,
            ["element", n, c] => parts.push(((*n).into(), c.parse().ok()?, vec![])),
            ["property", "list", c, k, n] => parts.last_mut()?.2.push(Prop { name: (*n).into(), list: Some(kind(c)?), kind: kind(k)? }),
            ["property", k, n] => parts.last_mut()?.2.push(Prop { name: (*n).into(), list: None, kind: kind(k)? }),
            _ => {}
        }
    }
    let (text, big) = (form == "ascii", form == "binary_big_endian");
    let words = if text { String::from_utf8_lossy(&d[body..]).into_owned() } else { String::new() };
    let mut words = words.split_ascii_whitespace();
    let mut at = body;
    let mut next = |k: Num| -> Option<f64> {
        if text {
            return words.next()?.parse().ok();
        }
        let b = d.get(at..at + k.size())?;
        at += k.size();
        Some(k.get(b, big))
    };
    let mut r = Raw::default();
    for (name, n, props) in &parts {
        let find = |l: [&str; 3]| -> Option<[usize; 3]> { Some([props.iter().position(|p| p.name == l[0])?, props.iter().position(|p| p.name == l[1])?, props.iter().position(|p| p.name == l[2])?]) };
        let (p, q, c) = (find(["x", "y", "z"]), find(["nx", "ny", "nz"]), find(["red", "green", "blue"]));
        let whole = c.is_some_and(|c| matches!(props[c[0]].kind, Num::F(_)));
        let mut v = vec![0.0; props.len()];
        for _ in 0..*n {
            let mut ring: Vec<u32> = vec![];
            for (i, p) in props.iter().enumerate() {
                let Some(k) = p.list else { v[i] = next(p.kind)?; continue };
                let mark = p.name.starts_with("vertex_ind");
                for _ in 0..next(k)? as usize {
                    let x = next(p.kind)?;
                    if mark {
                        ring.push(x as u32);
                    }
                }
            }
            if name == "vertex" {
                r.v.push(p?.map(|i| v[i]));
                r.n.extend(q.map(|q| q.map(|i| v[i])));
                r.c.extend(c.map(|c| c.map(|i| if whole { (v[i] * 255.0).round() as u8 } else { v[i] as u8 })));
            } else if ring.len() > 2 {
                r.t.extend((1..ring.len() - 1).map(|i| [ring[0], ring[i], ring[i + 1]]));
            }
        }
    }
    Some(r)
}
fn pcd(d: &[u8]) -> Option<Raw> {
    let mut at = 0;
    let (mut names, mut size, mut kind, mut count, mut n): (Vec<String>, Vec<usize>, Vec<char>, Vec<usize>, usize) = (vec![], vec![], vec![], vec![], 0);
    let form = loop {
        let e = d.get(at..)?.iter().position(|b| *b == b'\n')?;
        let l = String::from_utf8_lossy(&d[at..at + e]).into_owned();
        at += e + 1;
        let (k, v) = l.trim().split_once(' ').unwrap_or((l.trim(), ""));
        let ints = || v.split_whitespace().map(|w| w.parse().ok()).collect::<Option<Vec<usize>>>();
        match k {
            "FIELDS" => names = v.split_whitespace().map(Into::into).collect(),
            "SIZE" => size = ints()?,
            "TYPE" => kind = v.split_whitespace().filter_map(|w| w.chars().next()).collect(),
            "COUNT" => count = ints()?,
            "POINTS" => n = v.trim().parse().ok()?,
            "DATA" => break v.trim().to_string(),
            _ => {}
        }
    };
    if count.is_empty() {
        count = vec![1; names.len()];
    }
    let m = names.len();
    if [size.len(), kind.len(), count.len()] != [m; 3] || size.iter().any(|s| !matches!(s, 1 | 2 | 4 | 8)) {
        return None;
    }
    let find = |s: &str| names.iter().position(|n| n == s);
    let trio = |l: [&str; 3]| Some([find(l[0])?, find(l[1])?, find(l[2])?]);
    let (p, q, rgb) = (trio(["x", "y", "z"])?, trio(["normal_x", "normal_y", "normal_z"]), find("rgb").or_else(|| find("rgba")));
    let num = |i: usize| match kind[i] {
        'F' => Num::F(size[i]),
        'U' => Num::U(size[i]),
        _ => Num::I(size[i]),
    };
    let wide: Vec<usize> = (0..m).map(|i| size[i].checked_mul(count[i])).collect::<Option<_>>()?;
    let row = wide.iter().try_fold(0usize, |s, w| s.checked_add(*w))?;
    let before = |i: usize| wide[..i].iter().sum::<usize>();
    let mut r = Raw::default();
    // Farben stecken in den vier Bytes einer Zahl.
    let paint = |b: u32| [(b >> 16) as u8, (b >> 8) as u8, b as u8];
    if form == "ascii" {
        let s = String::from_utf8_lossy(&d[at..]);
        for l in s.lines() {
            let w: Vec<&str> = l.split_whitespace().collect();
            let col = |i: usize| w.get(count[..i].iter().sum::<usize>()).and_then(|x| x.parse::<f64>().ok());
            let get = |t: [usize; 3]| Some([col(t[0])?, col(t[1])?, col(t[2])?]);
            let Some(v) = get(p) else { continue };
            r.v.push(v);
            r.n.extend(q.and_then(get));
            r.c.extend(rgb.and_then(|i| Some(paint(if kind[i] == 'F' { (col(i)? as f32).to_bits() } else { col(i)? as u32 }))));
        }
        return Some(r);
    }
    let own;
    // Gepackte Dateien legen jede Spalte am Stück ab.
    let (b, packed) = if form == "binary_compressed" {
        let u = |i: usize| Some(u32::from_le_bytes(d.get(at + i..at + i + 4)?.try_into().ok()?) as usize);
        let (a, z) = (u(0)?, u(4)?);
        own = lzf(d.get(at + 8..at + 8 + a)?, z)?;
        (own.as_slice(), true)
    } else {
        (d.get(at..)?, false)
    };
    if n.checked_mul(row)? > b.len() || row == 0 {
        return None;
    }
    for k in 0..n {
        let col = |i: usize| {
            let o = if packed { before(i) * n + k * wide[i] } else { k * row + before(i) };
            &b[o..o + size[i]]
        };
        let get = |t: [usize; 3]| t.map(|i| num(i).get(col(i), false));
        r.v.push(get(p));
        r.n.extend(q.map(get));
        r.c.extend(rgb.and_then(|i| Some(paint(u32::from_le_bytes(col(i).try_into().ok()?)))));
    }
    Some(r)
}
/// Entpackt LZF: kurze Stücke im Klartext und Verweise auf schon Gelesenes.
fn lzf(d: &[u8], size: usize) -> Option<Vec<u8>> {
    let mut out: Vec<u8> = Vec::with_capacity(size.min(d.len().saturating_mul(300)));
    let mut i = 0;
    while i < d.len() {
        let c = d[i] as usize;
        i += 1;
        if c < 32 {
            out.extend(d.get(i..i + c + 1)?);
            i += c + 1;
            continue;
        }
        let mut n = c >> 5;
        if n == 7 {
            n += *d.get(i)? as usize;
            i += 1;
        }
        let back = ((c & 31) << 8) + *d.get(i)? as usize + 1;
        i += 1;
        let from = out.len().checked_sub(back)?;
        (0..n + 2).for_each(|k| out.push(out[from + k]));
        if out.len() > size {
            return None;
        }
    }
    (out.len() == size).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn noise(i: usize) -> f64 {
        ((i as f64 * 12.9898).sin() * 43758.5453).fract()
    }
    /// Punkte auf einem Quader, mit etwas Rauschen.
    fn crate_box(n: usize) -> Vec<V3> {
        (0..n)
            .map(|i| {
                let (a, b) = (noise(3 * i).abs(), noise(3 * i + 1).abs());
                // Flächen nach ihrer Größe besetzt: 40 × 30 × 20
                let s = i % 26;
                let e = 0.02 * noise(3 * i + 2);
                match s {
                    0..12 => [a * 40.0, b * 30.0, if s % 2 == 0 { 20.0 + e } else { e }],
                    12..20 => [a * 40.0, if s % 2 == 0 { 30.0 + e } else { e }, b * 20.0],
                    _ => [if s % 2 == 0 { 40.0 + e } else { e }, a * 30.0, b * 20.0],
                }
            })
            .collect()
    }
    #[test]
    fn a_scanned_box_gets_its_faces_back() {
        let mut v = crate_box(30_000);
        // Ein Loch in der Oberseite und ein verirrter Punkt
        v.retain(|p| !(p[2] > 19.0 && dist2([p[0], p[1]], [20.0, 15.0]) < 3.0));
        v.push([90.0, 90.0, 90.0]);
        let c = Raw { v, ..Raw::default() }.cloud().unwrap();
        let s = c.build(1.0, 1.0, 0.0, 0.0, 7).unwrap();
        let m = s.mass();
        assert!((m.volume - 24_000.0).abs() < 500.0, "{}", m.volume);
        assert!(dist(m.center, [20.0, 15.0, 10.0]) < 0.2, "{:?}", m.center);
        let s = c.build(2.0, 2.0, 0.1, 0.25, 7).unwrap();
        assert!((s.mass().volume - 192_000.0).abs() < 4000.0, "{}", s.mass().volume);
        assert!(s.faces.len() < 40, "{}", s.faces.len());
        assert!(matches!(c.build(1.0, 0.0, 0.0, 0.0, 1), Err(Error::Size)));
    }
    #[test]
    fn formats_agree() {
        let v = [[1.0, 2.0, 3.0], [4.5, -5.0, 6.0], [7.0, 8.0, 9.25]];
        let xyz = "# Kopf\n1 2 3 0 0 1\n4.5 -5 6 0 1 0\n7 8 9.25 1 0 0\n";
        let r = read(xyz.as_bytes(), "xyz").unwrap();
        assert!(r.v == v && r.n[1] == [0.0, 1.0, 0.0] && r.c.is_empty());
        let r = read(b"3\n1 2 3 -50 255 0 10\n4.5 -5 6 1 2 3 4\n7 8 9.25 0 0 0 0\n", "pts").unwrap();
        assert!(r.v == v && r.c[0] == [255, 0, 10] && r.n.is_empty());
        let head = "# .PCD\nVERSION .7\nFIELDS x y z rgb\nSIZE 4 4 4 4\nTYPE F F F U\nCOUNT 1 1 1 1\nWIDTH 3\nHEIGHT 1\nPOINTS 3\nDATA ";
        let r = read(format!("{head}ascii\n1 2 3 16711690\n4.5 -5 6 0\n7 8 9.25 0\n").as_bytes(), "pcd").unwrap();
        assert!(r.v == v && r.c[0] == [255, 0, 10]);
        let f = |x: f64| (x as f32).to_le_bytes();
        let rows: Vec<u8> = v.iter().flat_map(|p| [f(p[0]), f(p[1]), f(p[2]), 0x00ff_000a_u32.to_le_bytes()].concat()).collect();
        let r = read(&[format!("{head}binary\n").as_bytes(), &rows].concat(), "pcd").unwrap();
        assert!(r.v == v && r.c[2] == [255, 0, 10]);
        // Gepackt: Spalten nacheinander, die Farben als Verweis auf sich selbst
        let cols: Vec<u8> = (0..3).flat_map(|a| v.iter().flat_map(move |p| f(p[a]))).collect();
        let mut z: Vec<u8> = vec![31];
        z.extend(&cols[..32]);
        z.push(3);
        z.extend(&cols[32..]);
        z.extend([3, 10, 0, 255, 0, 6 << 5, 3]);
        let mut d = format!("{head}binary_compressed\n").into_bytes();
        d.extend((z.len() as u32).to_le_bytes());
        d.extend(48u32.to_le_bytes());
        d.extend(z);
        let r = read(&d, "pcd").unwrap();
        assert!(r.v == v && r.c == [[255, 0, 10]; 3], "{:?} {:?}", r.v, r.c);
        let big = [b"ply\nformat binary_big_endian 1.0\nelement vertex 3\nproperty double x\nproperty double y\nproperty double z\nelement face 1\nproperty list uchar short vertex_indices\nend_header\n".to_vec(), v.iter().flatten().flat_map(|c: &f64| c.to_be_bytes()).collect(), vec![3, 0, 0, 0, 1, 0, 2]].concat();
        let r = read(&big, "ply").unwrap();
        assert!(r.v == v && r.t == [[0, 1, 2]]);
        for (d, e) in [(&big[..90], "ply"), (&d[..170], "pcd"), (b"nichts", "xyz")] {
            assert!(read(d, e).is_err());
        }
    }
}
