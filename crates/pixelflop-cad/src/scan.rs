//! Fremde Netze verbessern: Krümel weglassen, Dreiecke sparen und ebene oder runde Flächen wiedererkennen.

use crate::Error;
use crate::math::*;
use crate::solid::{Face, Name, Solid, Surf};
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap};

/// Lässt lose Stücke weg, die kleiner als `size` sind.
pub fn crumbs(s: &Solid, size: f64) -> Result<Solid, Error> {
    let keep: Vec<Solid> = s.split_parts()?.into_iter().filter(|p| p.mass().volume < 0.0 || len(p.bounds().size()) >= size).collect();
    if keep.is_empty() { Err(Error::AllGone) } else { Ok(Solid::gather(&keep)) }
}

/// Summe quadrierter Abstände zu Ebenen, gewichtet mit ihrer Fläche.
#[derive(Clone, Copy, Default)]
struct Quad {
    a: [f64; 6],
    b: V3,
    c: f64,
    w: f64,
}
impl Quad {
    fn plane(n: V3, d: f64, w: f64) -> Quad {
        Quad { a: [n[0] * n[0], n[0] * n[1], n[0] * n[2], n[1] * n[1], n[1] * n[2], n[2] * n[2]].map(|v| v * w), b: mul(n, -d * w), c: d * d * w, w }
    }
    fn plus(&self, o: &Quad) -> Quad {
        Quad { a: std::array::from_fn(|i| self.a[i] + o.a[i]), b: add(self.b, o.b), c: self.c + o.c, w: self.w + o.w }
    }
    fn rows(&self) -> [V3; 3] {
        let a = self.a;
        [[a[0], a[1], a[2]], [a[1], a[3], a[4]], [a[2], a[4], a[5]]]
    }
    /// Mittlerer quadrierter Abstand.
    fn cost(&self, p: V3) -> f64 {
        let r = self.rows().map(|r| dot(r, p));
        ((dot(r, p) + 2.0 * dot(self.b, p) + self.c) / self.w.max(1e-300)).max(0.0)
    }
    fn best(&self) -> Option<V3> {
        let [x, y, z] = self.rows();
        let d = dot(x, cross(y, z));
        (d.abs() > 1e-6 * self.w.powi(3)).then(|| {
            let (r, k) = (mul(self.b, -1.0), 1.0 / d);
            [dot(r, cross(y, z)) * k, dot(x, cross(r, z)) * k, dot(x, cross(y, r)) * k]
        })
    }
}
#[derive(PartialEq)]
struct Job(f64, u32, u32, u32, V3);
impl Eq for Job {}
impl PartialOrd for Job {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Job {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        o.0.total_cmp(&self.0).then(o.1.cmp(&self.1)).then(o.2.cmp(&self.2))
    }
}
/// Fasst Dreiecke zusammen, solange die Form höchstens etwa `tol` abweicht. Kanten zwischen Flächen bleiben stehen.
pub fn decimate(s: &Solid, tol: f64) -> Result<Solid, Error> {
    if tol <= 0.0 {
        return Err(Error::Size);
    }
    let (mut verts, mut tris) = (s.verts.clone(), s.tris.clone());
    let mut live = vec![true; tris.len()];
    let mut at: Vec<Vec<u32>> = vec![vec![]; verts.len()];
    let mut q = vec![Quad::default(); verts.len()];
    let mut age = vec![0u32; verts.len()];
    let mut half: HashMap<(u32, u32), u32> = HashMap::with_capacity(tris.len() * 3);
    for (i, t) in tris.iter().enumerate() {
        let c = cross(sub(verts[t[1] as usize], verts[t[0] as usize]), sub(verts[t[2] as usize], verts[t[0] as usize]));
        let k = Quad::plane(unit(c), dot(unit(c), verts[t[0] as usize]), len(c) / 2.0);
        for j in 0..3 {
            at[t[j] as usize].push(i as u32);
            q[t[j] as usize] = q[t[j] as usize].plus(&k);
            half.insert((t[j], t[(j + 1) % 3]), i as u32);
        }
    }
    // Ränder zwischen Flächen durch dazu senkrechte Ebenen festhalten.
    for (&(a, b), &i) in &half {
        if half.get(&(b, a)).is_some_and(|j| s.of[*j as usize] != s.of[i as usize]) {
            let (p, d) = (verts[a as usize], sub(verts[b as usize], verts[a as usize]));
            let n = unit(cross(d, s.tri_normal(i as usize)));
            let k = Quad::plane(n, dot(n, p), dot(d, d));
            q[a as usize] = q[a as usize].plus(&k);
            q[b as usize] = q[b as usize].plus(&k);
        }
    }
    let job = |a: u32, b: u32, verts: &[V3], q: &[Quad], age: &[u32]| {
        let k = q[a as usize].plus(&q[b as usize]);
        let (u, v) = (verts[a as usize], verts[b as usize]);
        let near = dist(u, v) * 2.0;
        let p = k.best().filter(|p| dist(*p, u) < near && dist(*p, v) < near).unwrap_or_else(|| [u, v, lerp(u, v, 0.5)].into_iter().min_by(|x, y| k.cost(*x).total_cmp(&k.cost(*y))).unwrap_or(u));
        Job(k.cost(p) + 1e-12 * dist(u, v), a, b, age[a as usize] + age[b as usize], p)
    };
    let mut heap: std::collections::BinaryHeap<Job> = half.keys().filter(|e| e.0 < e.1).map(|e| job(e.0, e.1, &verts, &q, &age)).collect();
    while let Some(Job(cost, a, b, stamp, p)) = heap.pop() {
        if cost > tol * tol * 0.25 {
            break;
        }
        if stamp != age[a as usize] + age[b as usize] || at[a as usize].is_empty() || at[b as usize].is_empty() {
            continue;
        }
        let ring = |v: u32| {
            let mut r: Vec<u32> = at[v as usize].iter().flat_map(|t| tris[*t as usize]).filter(|x| *x != v).collect();
            r.sort_unstable();
            r.dedup();
            r
        };
        let (ra, rb) = (ring(a), ring(b));
        // Genau zwei gemeinsame Nachbarn, sonst entstünde eine Falte oder ein Loch.
        if ra.iter().filter(|x| rb.binary_search(x).is_ok()).count() != 2 || ra.binary_search(&b).is_err() {
            continue;
        }
        let flips = |v: u32, w: u32| {
            at[v as usize].iter().any(|t| {
                let t = tris[*t as usize];
                if t.contains(&w) {
                    return false;
                }
                let o = t.map(|i| verts[i as usize]);
                let n = t.map(|i| if i == v { p } else { verts[i as usize] });
                let (m, k) = (cross(sub(o[1], o[0]), sub(o[2], o[0])), cross(sub(n[1], n[0]), sub(n[2], n[0])));
                let longest = (0..3).map(|i| dist(n[i], n[(i + 1) % 3])).fold(0.0, f64::max);
                dot(unit(m), unit(k)) < 0.7 || len(k) < 1e-3 * longest * longest
            })
        };
        if flips(a, b) || flips(b, a) {
            continue;
        }
        verts[a as usize] = p;
        q[a as usize] = q[a as usize].plus(&q[b as usize]);
        let moved = std::mem::take(&mut at[b as usize]);
        for t in moved {
            if tris[t as usize].contains(&a) {
                live[t as usize] = false;
                for v in tris[t as usize] {
                    if v != b {
                        at[v as usize].retain(|x| *x != t);
                    }
                }
            } else {
                tris[t as usize].iter_mut().filter(|v| **v == b).for_each(|v| *v = a);
                at[a as usize].push(t);
            }
        }
        age[a as usize] += 1;
        age[b as usize] += 1;
        let mut r: Vec<u32> = at[a as usize].iter().flat_map(|t| tris[*t as usize]).filter(|x| *x != a).collect();
        r.sort_unstable();
        r.dedup();
        for v in r {
            heap.push(job(a.min(v), a.max(v), &verts, &q, &age));
        }
    }
    let of = s.of.iter().zip(&live).filter(|x| *x.1).map(|x| *x.0).collect();
    let tris = tris.into_iter().zip(&live).filter(|x| *x.1).map(|x| x.0).collect();
    Solid::from_parts(verts, tris, of, s.faces.clone())?.tidy()
}

/// Eigenwerte und -vektoren einer symmetrischen Matrix, der kleinste zuerst.
fn eigen(mut m: [[f64; 3]; 3]) -> [(f64, V3); 3] {
    let mut v = Map::ONE.c;
    for _ in 0..24 {
        for (p, q) in [(0, 1), (0, 2), (1, 2)] {
            if m[p][q].abs() < 1e-18 {
                continue;
            }
            let t = (m[q][q] - m[p][p]) / (2.0 * m[p][q]);
            let t = t.signum() / (t.abs() + (t * t + 1.0).sqrt());
            let c = 1.0 / (t * t + 1.0).sqrt();
            let s = t * c;
            for k in 0..3 {
                let (a, b) = (m[k][p], m[k][q]);
                (m[k][p], m[k][q]) = (c * a - s * b, s * a + c * b);
            }
            for k in 0..3 {
                let (a, b) = (m[p][k], m[q][k]);
                (m[p][k], m[q][k]) = (c * a - s * b, s * a + c * b);
            }
            for k in 0..3 {
                let (a, b) = (v[p][k], v[q][k]);
                (v[p][k], v[q][k]) = (c * a - s * b, s * a + c * b);
            }
        }
    }
    let mut r = [(m[0][0], v[0]), (m[1][1], v[1]), (m[2][2], v[2])];
    r.sort_by(|a, b| a.0.total_cmp(&b.0));
    r
}
/// Kleinste Quadrate für wenige Unbekannte.
fn solve<const N: usize>(rows: impl Iterator<Item = ([f64; N], f64)>) -> Option<[f64; N]> {
    let (mut a, mut b) = ([[0.0; N]; N], [0.0; N]);
    for (r, y) in rows {
        for i in 0..N {
            (0..N).for_each(|j| a[i][j] += r[i] * r[j]);
            b[i] += r[i] * y;
        }
    }
    let top = (0..N).map(|i| a[i][i]).fold(0.0, f64::max);
    for i in 0..N {
        let p = (i..N).max_by(|x, y| a[*x][i].abs().total_cmp(&a[*y][i].abs()))?;
        if a[p][i].abs() < top * 1e-12 {
            return None;
        }
        a.swap(i, p);
        b.swap(i, p);
        for k in 0..N {
            if k != i {
                let f = a[k][i] / a[i][i];
                (i..N).for_each(|j| a[k][j] -= f * a[i][j]);
                b[k] -= f * b[i];
            }
        }
    }
    Some(std::array::from_fn(|i| b[i] / a[i][i]))
}

struct Net<'a> {
    s: &'a Solid,
    n: Vec<V3>,
    area: Vec<f64>,
    /// Nachbar über jede Kante.
    next: Vec<[u32; 3]>,
    tol: f64,
}
impl Net<'_> {
    fn verts(&self, t: &[u32]) -> Vec<V3> {
        let mut v: Vec<u32> = t.iter().flat_map(|i| self.s.tris[*i as usize]).collect();
        v.sort_unstable();
        v.dedup();
        v.iter().map(|i| self.s.verts[*i as usize]).collect()
    }
    fn fits(&self, f: &Surf, t: u32) -> bool {
        let p = self.s.tri(t as usize);
        let c = mul(add(add(p[0], p[1]), p[2]), 1.0 / 3.0);
        let d = p.map(|p| f.dist(p));
        // Eine Kante, die einen großen Bogen überspringt, liegt nur mit den Enden auf der Fläche.
        let bend = |i: usize| matches!((d[i], d[(i + 1) % 3]), (Some(a), Some(b)) if dot(a.1, b.1) > 0.85);
        d.iter().all(|d| d.is_some_and(|d| d.0.abs() <= self.tol)) && (0..3).all(bend) && f.dist(c).is_some_and(|d| dot(d.1, self.n[t as usize]).abs() > 0.93)
    }
    /// Wächst von `seed` aus über alle passenden Nachbarn, die noch frei sind.
    fn grow(&self, f: &Surf, seed: u32, free: &[bool]) -> Vec<u32> {
        let mut out = vec![seed];
        let mut seen: HashMap<u32, ()> = HashMap::from([(seed, ())]);
        let mut i = 0;
        while i < out.len() {
            for t in self.next[out[i] as usize] {
                if t != u32::MAX && free[t as usize] && dot(self.n[t as usize], self.n[out[i] as usize]) > 0.5 && !seen.contains_key(&t) && self.fits(f, t) {
                    seen.insert(t, ());
                    out.push(t);
                }
            }
            i += 1;
        }
        out
    }
    /// Umgebung ohne scharfe Kanten.
    fn near(&self, seed: u32, free: &[bool], most: usize) -> Vec<u32> {
        let mut out = vec![seed];
        let mut i = 0;
        while i < out.len() && out.len() < most {
            for t in self.next[out[i] as usize] {
                if t != u32::MAX && free[t as usize] && dot(self.n[t as usize], self.n[out[i] as usize]) > 0.88 && !out.contains(&t) {
                    out.push(t);
                }
            }
            i += 1;
        }
        out
    }
    fn round(&self, t: &[u32]) -> Vec<Surf> {
        let p = self.verts(t);
        let mut out = vec![];
        if p.len() < 5 {
            return out;
        }
        let o = mul(p.iter().fold([0.0; 3], |s, p| add(s, *p)), 1.0 / p.len() as f64);
        if let Some([x, y, z, w]) = solve(p.iter().map(|p| { let q = sub(*p, o); ([q[0], q[1], q[2], 1.0], dot(q, q) / 2.0) })) {
            let r = 2.0 * w + x * x + y * y + z * z;
            if r > 0.0 {
                out.push(Surf::Sphere { c: add(o, [x, y, z]), r: r.sqrt() });
            }
        }
        // Normalen eines Zylinders liegen in einer Ebene durch den Nullpunkt, die eines Kegels daneben.
        let sum: f64 = t.iter().map(|i| self.area[*i as usize]).sum();
        let mid = mul(t.iter().fold([0.0; 3], |s, i| mad(s, self.n[*i as usize], self.area[*i as usize])), 1.0 / sum);
        for cone in [false, true] {
            let mut m = [[0.0; 3]; 3];
            for i in t {
                let (n, w) = (self.n[*i as usize], self.area[*i as usize]);
                let n = if cone { sub(n, mid) } else { n };
                (0..3).for_each(|a| (0..3).for_each(|b| m[a][b] += n[a] * n[b] * w));
            }
            let e = eigen(m);
            // Ohne zwei klare Richtungen ist die Achse unbestimmt.
            if e[1].0 < 1e-5 * sum {
                continue;
            }
            let a = e[0].1;
            if cone {
                let k = dot(mid, a);
                if k.abs() < 0.02 || k.abs() > 0.98 {
                    continue;
                }
                let Some(c) = solve(t.iter().map(|i| { let n = self.n[*i as usize]; (n, dot(n, sub(self.s.tri(*i as usize)[0], o))) })) else { continue };
                let c = add(o, c);
                // Die Achse zeigt von der Spitze in den Kegel.
                let a = if dot(sub(o, c), a) < 0.0 { mul(a, -1.0) } else { a };
                let k = p.iter().map(|p| { let q = sub(*p, c); let h = dot(q, a); len(sub(q, mul(a, h))) / h }).sum::<f64>() / p.len() as f64;
                if k.is_finite() && k > 0.0 {
                    out.push(Surf::Cone { o: c, a, k });
                }
            } else {
                let f = Frame::on(o, a);
                if let Some([x, y, w]) = solve(p.iter().map(|p| { let q = f.to2(*p); ([q[0], q[1], 1.0], dot2(q, q) / 2.0) })) {
                    let r = 2.0 * w + x * x + y * y;
                    if r > 0.0 {
                        out.push(Surf::Cylinder { o: f.at([x, y]), a: f.n(), r: r.sqrt() });
                    }
                }
            }
        }
        out
    }
    fn best(&self, seed: u32, free: &[bool]) -> (Surf, Vec<u32>) {
        let size = |t: &[u32]| t.iter().map(|i| self.area[*i as usize]).sum::<f64>();
        let mut f = Surf::plane(self.s.tri(seed as usize)[0], self.n[seed as usize]);
        let mut t = self.grow(&f, seed, free);
        // Über alle gefundenen Dreiecke gemittelt trifft die Ebene besser; bei unruhigen Netzen wächst sie so Runde um Runde.
        for _ in 0..12 {
            let n = t.iter().fold([0.0; 3], |s, i| mad(s, self.n[*i as usize], self.area[*i as usize]));
            let v = self.verts(&t);
            let g = Surf::plane(mul(v.iter().fold([0.0; 3], |s, p| add(s, *p)), 1.0 / v.len() as f64), n);
            let u = self.grow(&g, seed, free);
            let (old, new) = (size(&t), size(&u));
            if new >= old * 0.999 {
                (f, t) = (g, u);
            }
            if new <= old * 1.001 {
                break;
            }
        }
        let mut best = size(&t);
        let most = size(&t);
        for reach in [12, 40, 160] {
            let near = self.near(seed, free, reach);
            for c in self.round(&near) {
                let mut u = self.grow(&c, seed, free);
                let mut c = c;
                for _ in 0..3 {
                    // Mit mehr Fläche neu anpassen, solange die Art dieselbe bleibt.
                    let Some(d) = self.round(&u).into_iter().find(|d| std::mem::discriminant(d) == std::mem::discriminant(&c)) else { break };
                    let w = self.grow(&d, seed, free);
                    if w.len() <= u.len() {
                        if w.len() == u.len() {
                            c = d;
                        }
                        break;
                    }
                    (c, u) = (d, w);
                }
                // Mindestens vier verschieden geneigte Streifen, sonst ist es keine Rundung.
                let mut kinds: Vec<V3> = vec![];
                for i in &u {
                    let n = self.n[*i as usize];
                    if kinds.len() < 4 && kinds.iter().all(|k| dot(*k, n) < 0.9999) {
                        kinds.push(n);
                    }
                }
                if kinds.len() >= 4 && size(&u) > best * 1.02 && size(&u) > most * 1.5 {
                    (best, f, t) = (size(&u), c, u);
                }
            }
        }
        (f, t)
    }
}

/// Erkennt Ebenen, Zylinder, Kegel und Kugeln mit höchstens `tol` Abweichung und legt die Ecken genau darauf.
pub fn recognize(s: &Solid, tol: f64, feat: u32) -> Result<Solid, Error> {
    sharpen(s, tol, 0.0, feat)
}
/// Wie `recognize`; schmale Reste, die höchstens `reach` neben einer erkannten Fläche liegen, gehen in ihr auf. Verwaschene Kanten werden dadurch wieder scharf.
pub fn sharpen(s: &Solid, tol: f64, reach: f64, feat: u32) -> Result<Solid, Error> {
    if tol <= 0.0 {
        return Err(Error::Size);
    }
    let count = s.tris.len();
    let mut half: HashMap<(u32, u32), u32> = HashMap::with_capacity(count * 3);
    for (i, t) in s.tris.iter().enumerate() {
        (0..3).for_each(|k| _ = half.insert((t[k], t[(k + 1) % 3]), i as u32));
    }
    let next = s.tris.par_iter().map(|t| [0, 1, 2].map(|k| half.get(&(t[(k + 1) % 3], t[k])).copied().unwrap_or(u32::MAX))).collect();
    let cross_of = |i: usize| { let t = s.tri(i); cross(sub(t[1], t[0]), sub(t[2], t[0])) };
    let net = Net { s, n: (0..count).map(|i| unit(cross_of(i))).collect(), area: (0..count).map(|i| len(cross_of(i)) / 2.0).collect(), next, tol };
    let mut order: Vec<u32> = (0..count as u32).collect();
    order.sort_by(|a, b| net.area[*b as usize].total_cmp(&net.area[*a as usize]));
    let mut free = vec![true; count];
    let mut of = vec![u32::MAX; count];
    let mut faces: Vec<Face> = vec![];
    fn add_face(faces: &mut Vec<Face>, feat: u32, surf: Surf) -> u32 {
        faces.push(Face::new(Name { feat, part: faces.len() as u32, copy: 0 }, surf));
        faces.len() as u32 - 1
    }
    let total: f64 = net.area.iter().sum();
    for seed in order {
        if !free[seed as usize] {
            continue;
        }
        let (f, t) = net.best(seed, &free);
        // Winzige Einzelstücke bleiben Teil einer freien Fläche.
        let share = t.iter().map(|i| net.area[*i as usize]).sum::<f64>() / total;
        if t.len() < 2 && share < 0.002 || t.len() < 6 && share < 0.0002 {
            continue;
        }
        let k = add_face(&mut faces, feat, f);
        for i in t {
            free[i as usize] = false;
            of[i as usize] = k;
        }
    }
    if reach > 0.0 {
        for _ in 0..4 {
            let mut more = vec![];
            for i in (0..count).filter(|i| of[*i] == u32::MAX) {
                let p = s.tri(i);
                let far = |f: u32| p.iter().map(|p| faces[f as usize].surf.dist(*p).map_or(f64::INFINITY, |d| d.0.abs())).fold(0.0, f64::max);
                let near = net.next[i].iter().filter(|t| **t != u32::MAX && of[**t as usize] != u32::MAX).map(|t| of[*t as usize]).map(|f| (far(f), f)).filter(|n| n.0 <= reach);
                more.extend(near.min_by(|a, b| a.0.total_cmp(&b.0)).map(|n| (i, n.1)));
            }
            if more.is_empty() {
                break;
            }
            more.into_iter().for_each(|(i, f)| of[i] = f);
        }
        // Kleine Flächen, die ganz an einer größeren Nachbarin anliegen, sind ein Teil von ihr.
        for _ in 0..6 {
            let mut parts: BTreeMap<u32, (f64, Vec<u32>)> = BTreeMap::new();
            for (i, f) in of.iter().enumerate().filter(|f| *f.1 != u32::MAX) {
                let p = parts.entry(*f).or_default();
                p.0 += net.area[i];
                p.1.push(i as u32);
            }
            let mut list: Vec<(f64, u32)> = parts.iter().map(|p| (p.1.0, *p.0)).collect();
            list.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut moved: HashMap<u32, ()> = HashMap::new();
            for (a, f) in list {
                let t = &parts[&f].1;
                let v = net.verts(t);
                let mut to: Vec<u32> = t.iter().flat_map(|i| net.next[*i as usize]).filter(|n| *n != u32::MAX).map(|n| of[n as usize]).filter(|g| *g != u32::MAX && *g != f).collect();
                to.sort_unstable();
                to.dedup();
                let good = |g: u32| parts.get(&g).is_some_and(|p| p.0 > a) && !moved.contains_key(&g) && v.iter().all(|p| faces[g as usize].surf.dist(*p).is_some_and(|d| d.0.abs() <= reach * 0.7));
                if let Some(g) = to.into_iter().filter(|g| good(*g)).max_by(|x, y| parts[x].0.total_cmp(&parts[y].0)) {
                    t.iter().for_each(|i| of[*i as usize] = g);
                    moved.insert(f, ());
                }
            }
            if moved.is_empty() {
                break;
            }
        }
    }
    // Reste nach glattem Zusammenhang ordnen.
    for seed in 0..count as u32 {
        if of[seed as usize] == u32::MAX {
            let k = add_face(&mut faces, feat, Surf::Free);
            let mut list = vec![seed];
            of[seed as usize] = k;
            while let Some(i) = list.pop() {
                for t in net.next[i as usize] {
                    if t != u32::MAX && of[t as usize] == u32::MAX && dot(net.n[t as usize], net.n[i as usize]) > 0.8 {
                        of[t as usize] = k;
                        list.push(t);
                    }
                }
            }
        }
    }
    // Ecken auf alle Flächen ziehen, an denen sie liegen.
    let mut on: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for (t, f) in s.tris.iter().zip(&of) {
        for v in t {
            let l = on.entry(*v).or_default();
            if faces[*f as usize].surf != Surf::Free && !l.contains(f) {
                l.push(*f);
            }
        }
    }
    let mut verts = s.verts.clone();
    for (v, l) in on {
        let old = verts[v as usize];
        let p = onto(old, l.iter().map(|f| faces[*f as usize].surf));
        if dist(p, old) <= (tol * 4.0).max(reach * 2.0) {
            verts[v as usize] = p;
        }
    }
    Solid::from_parts(verts, s.tris.clone(), of.clone(), faces.clone()).or_else(|_| Solid::from_parts(s.verts.clone(), s.tris.clone(), of, faces))?.tidy()
}
/// Nächster Punkt, der auf allen Flächen zugleich liegt.
pub fn onto(p: V3, on: impl Iterator<Item = Surf> + Clone) -> V3 {
    let mut q = p;
    for _ in 0..12 {
        let rows: Vec<(V3, f64)> = on.clone().filter_map(|f| f.dist(q)).map(|(d, n)| (n, -d)).collect();
        let d = meet(&rows);
        q = add(q, d);
        if len(d) < 1e-12 {
            break;
        }
    }
    if q.iter().all(|v| v.is_finite()) { q } else { p }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blend::{Cut, blend};
    use crate::make::{Prim, primitive};
    use crate::solid::{Op, boolean};

    /// Nur die Dreiecke, wie aus einer STL-Datei.
    fn raw(s: &Solid) -> Solid {
        let v: Vec<V3> = (0..s.tris.len()).flat_map(|i| s.tri(i)).map(|p| p.map(|c| f64::from(c as f32))).collect();
        let t = (0..s.tris.len() as u32).map(|i| [3 * i, 3 * i + 1, 3 * i + 2]).collect();
        Solid::from_soup(v, t, 1).unwrap()
    }
    fn kinds(s: &Solid) -> [usize; 5] {
        s.faces.iter().fold([0; 5], |mut k, f| {
            k[match f.surf {
                Surf::Plane { .. } => 0,
                Surf::Cylinder { .. } => 1,
                Surf::Cone { .. } => 2,
                Surf::Sphere { .. } => 3,
                _ => 4,
            }] += 1;
            k
        })
    }

    #[test]
    fn finds_flat_and_round_faces() {
        let b = primitive(Prim::Box, [40.0, 30.0, 10.0], &Frame::XY, 1).unwrap();
        let h = primitive(Prim::Cylinder, [12.0, 30.0, 0.0], &Frame::XY.shifted(-5.0), 2).unwrap();
        let c = primitive(Prim::Cone, [8.0, 2.0, 10.0], &Frame { o: [14.0, 0.0, 10.0], ..Frame::XY }, 3).unwrap();
        let s = boolean(&boolean(&b, &h, Op::Cut).unwrap(), &c, Op::Join).unwrap();
        let up: Vec<usize> = (0..s.edges().len()).filter(|i| { let p = s.edge_pts(&s.edges()[*i]); p.len() == 2 && (p[0][2] - p[1][2]).abs() > 9.0 }).collect();
        let s = blend(&s, &up, Cut::Round(4.0), 4).unwrap();
        let r = recognize(&raw(&s), 0.01, 9).unwrap();
        assert_eq!(kinds(&r), [7, 5, 1, 0, 0], "{:?}", r.faces);
        assert!((r.mass().volume - s.mass().volume).abs() < 1e-2);
        assert!(r.faces.iter().any(|f| matches!(f.surf, Surf::Cylinder { r, .. } if (r - 6.0).abs() < 1e-4)));
        let ball = primitive(Prim::Sphere, [20.0, 0.0, 0.0], &Frame::XY, 1).unwrap();
        assert_eq!(kinds(&recognize(&raw(&ball), 0.01, 9).unwrap()), [0, 0, 0, 1, 0]);
    }
    #[test]
    fn fewer_triangles_and_no_crumbs() {
        let ball = primitive(Prim::Sphere, [20.0, 0.0, 0.0], &Frame::XY, 1).unwrap();
        let less = decimate(&raw(&ball), 0.1).unwrap();
        assert!(less.tris.len() * 3 < ball.tris.len(), "{} von {}", less.tris.len(), ball.tris.len());
        assert!((less.mass().volume / ball.mass().volume - 1.0).abs() < 0.02);
        let dot = primitive(Prim::Box, [0.2; 3], &Frame::XY.shifted(30.0), 2).unwrap();
        assert_eq!(crumbs(&Solid::gather([&ball, &dot]), 1.0).unwrap().parts(), 1);
    }
}
