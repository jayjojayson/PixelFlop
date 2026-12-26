//! Offene Flächen: füllen, versetzen, vernähen, verlängern, verdicken und stutzen.

use crate::Error;
use crate::make::{Loop, SIDE};
use crate::math::*;
use crate::model::circle_of;
use crate::offset::{Shift, rim, slide};
use crate::patch::Patch;
use crate::solid::{Face, Name, Op, Solid, Surf, boolean, near_seg, near_tri};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::Arc;

/// Kennung für Hilfsflächen, die im Ergebnis nicht vorkommen.
const HELP: u32 = u32::MAX;

fn name(feat: u32, part: u32) -> Name {
    Name { feat, part, copy: 0 }
}
/// Gleichmäßiges Gitter als Fläche; Reihen zuerst.
fn grid(g: &[V3], n: [usize; 2], face: Face) -> Result<Solid, Error> {
    let mut t = vec![];
    for i in 0..n[0] - 1 {
        for j in 0..n[1] - 1 {
            let q = [i * n[1] + j, (i + 1) * n[1] + j, (i + 1) * n[1] + j + 1, i * n[1] + j + 1].map(|v| v as u32);
            let p = q.map(|v| g[v as usize]);
            let l = if dist(p[0], p[2]) <= dist(p[1], p[3]) + 1e-9 { [[0, 1, 2], [0, 2, 3]] } else { [[0, 1, 3], [1, 2, 3]] };
            t.extend(l.map(|l| l.map(|k| q[k])));
        }
    }
    let of = vec![0; t.len()];
    Solid::sheet(g.to_vec(), t, of, vec![face])
}

/// Füllt einen geschlossenen Rand. Liegt er in einer Ebene und ist `rise` null, entsteht eine ebene Fläche,
/// sonst eine weiche zwischen seinen vier Seiten. `rise` wölbt die Mitte heraus.
pub fn fill(p: &[V3], rise: f64, feat: u32) -> Result<Solid, Error> {
    let mut p = p.to_vec();
    p.dedup_by(|a, b| dist(*a, *b) < 1e-7);
    while p.len() > 2 && dist(p[0], p[p.len() - 1]) < 1e-7 {
        p.pop();
    }
    let n = p.len();
    if n < 3 {
        return Err(Error::Empty);
    }
    let area = (1..n - 1).fold([0.0; 3], |s, i| add(s, cross(sub(p[i], p[0]), sub(p[i + 1], p[0]))));
    let up = unit(area);
    // Eine Wölbung geht nach oben, bei stehenden Flächen nach hinten oder rechts, egal wie der Rand umläuft.
    let lift = [2, 1, 0].into_iter().find(|i| up[*i].abs() > 0.3).map_or(1.0, |i| up[i].signum());
    let size = len(Bounds::of(p.iter().copied()).size());
    if len(area) > 1e-9 * size * size && rise == 0.0 && p.iter().all(|q| dot(sub(*q, p[0]), up).abs() < 1e-6 * size) {
        let f = Frame::on(p[0], up);
        let l = Loop::polygon(p.iter().map(|q| f.to2(*q)).collect());
        let t = crate::make::Region { outer: l, ..Default::default() }.fill();
        let of = vec![0; t.len()];
        return Solid::sheet(p.clone(), t, of, vec![Face::new(name(feat, SIDE), Surf::plane(p[0], up))]);
    }
    // Vier Ecken: die schärfsten Knicke, sonst teilt die längste Seite sich.
    let way: Vec<f64> = (0..n).map(|i| dist(p[i], p[(i + 1) % n])).collect();
    let turn = |i: usize| dot(unit(sub(p[i], p[(i + n - 1) % n])), unit(sub(p[(i + 1) % n], p[i])));
    let mut c: Vec<usize> = (0..n).filter(|i| turn(*i) < 0.87).collect();
    if c.len() > 4 {
        c.sort_by(|a, b| turn(*a).total_cmp(&turn(*b)));
        c.truncate(4);
        c.sort_unstable();
    }
    if n < 4 {
        // Dreieck: Mitte der längsten Seite als vierte Ecke.
        let i = (0..3).max_by(|a, b| way[*a].total_cmp(&way[*b])).unwrap_or(0);
        p.insert(i + 1, lerp(p[i], p[(i + 1) % 3], 0.5));
        return fill(&p, rise, feat).or(Err(Error::Failed));
    }
    if c.is_empty() {
        c.push(0);
    }
    while c.len() < 4 {
        // Strecke von Ecke zu Ecke am Rand entlang, geteilt nahe ihrer Mitte.
        let m = c.len();
        let side = |k: usize| { let (a, b) = (c[k], c[(k + 1) % m]); let l = if b > a { b - a } else { b + n - a }; (a, l) };
        let long = |k: usize| { let (a, l) = side(k); (0..l).map(|j| way[(a + j) % n]).sum::<f64>() };
        let k = (0..m).filter(|k| side(*k).1 > 1).max_by(|a, b| long(*a).total_cmp(&long(*b))).ok_or(Error::Empty)?;
        let ((a, l), half) = (side(k), long(k) / 2.0);
        let mut s = 0.0;
        let mut at = a + 1;
        for j in 0..l - 1 {
            s += way[(a + j) % n];
            at = a + j + 1;
            if s >= half {
                break;
            }
        }
        c.push(at % n);
        c.sort_unstable();
    }
    let side = |k: usize| -> Vec<V3> {
        let (a, b) = (c[k], c[(k + 1) % 4]);
        let l = if b > a { b - a } else { b + n - a };
        (0..=l).map(|j| p[(a + j) % n]).collect()
    };
    let rev = |mut l: Vec<V3>| { l.reverse(); l };
    // Unten und oben laufen in u, links und rechts in v.
    let (low, right, high, left) = (side(0), side(1), rev(side(2)), rev(side(3)));
    let marks = |l: &[V3]| -> Vec<f64> {
        let mut s = vec![0.0];
        l.windows(2).for_each(|w| s.push(s[s.len() - 1] + dist(w[0], w[1])));
        let t = s[s.len() - 1].max(1e-12);
        s.iter().map(|v| v / t).collect()
    };
    let at = |l: &[V3], s: &[f64], t: f64| {
        let k = s.partition_point(|v| *v <= t + 1e-12).clamp(1, l.len() - 1) - 1;
        lerp(l[k], l[k + 1], ((t - s[k]) / (s[k + 1] - s[k]).max(1e-12)).clamp(0.0, 1.0))
    };
    let both = |a: &[f64], b: &[f64]| {
        let mut t: Vec<f64> = a.iter().chain(b).copied().collect();
        t.sort_by(f64::total_cmp);
        t.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
        *t.last_mut().unwrap_or(&mut 0.0) = 1.0;
        // Große Lücken füllen, damit auch die Mitte rund wird.
        let mut o = vec![0.0];
        for w in t.windows(2) {
            let k = ((w[1] - w[0]) * 24.0).ceil().max(1.0) as usize;
            (1..=k).for_each(|j| o.push(w[0] + (w[1] - w[0]) * j as f64 / k as f64));
        }
        o
    };
    let (ml, mr, mh, me) = (marks(&low), marks(&right), marks(&high), marks(&left));
    let (us, vs) = (both(&ml, &mh), both(&mr, &me));
    let k = [low[0], low[low.len() - 1], high[high.len() - 1], high[0]];
    let mut g = Vec::with_capacity(us.len() * vs.len());
    for u in &us {
        for v in &vs {
            let (a, b, c, d) = (at(&low, &ml, *u), at(&high, &mh, *u), at(&left, &me, *v), at(&right, &mr, *v));
            let q = sub(add(lerp(a, b, *v), lerp(c, d, *u)), lerp(lerp(k[0], k[1], *u), lerp(k[3], k[2], *u), *v));
            // Kuppe mit waagerechtem Scheitel, am Rand null.
            g.push(mad(q, up, lift * rise * 16.0 * u * (1.0 - u) * v * (1.0 - v)));
        }
    }
    let n = [us.len(), vs.len()];
    let patch = Patch::through(&g, n, 1e-3).map(Arc::new);
    grid(&g, n, Face { patch, ..Face::new(name(feat, SIDE), Surf::Free) })
}

/// Ausgewählte Flächen eines Körpers als eigene Fläche, um `d` entlang der Normalen versetzt.
pub fn lift(s: &Solid, faces: &[u32], d: f64, feat: u32) -> Result<Solid, Error> {
    let tris: Vec<usize> = (0..s.tris.len()).filter(|i| faces.contains(&s.of[*i])).collect();
    let part = Solid::sheet(s.verts.clone(), tris.iter().map(|i| s.tris[*i]).collect(), tris.iter().map(|i| s.of[*i]).collect(), s.faces.clone())?;
    let mut r = if d == 0.0 { part } else { slide(&part, &|_| Shift::By(d))? };
    r.faces.iter_mut().for_each(|f| f.name = own(feat, f.name));
    Ok(r)
}
fn own(feat: u32, n: Name) -> Name {
    Name { feat, part: SIDE + n.part, copy: n.copy.wrapping_mul(256).wrapping_add(n.feat) }
}

/// Offene Kanten als Folge von Ecken in Laufrichtung ihrer Dreiecke: `(Fläche, Ecken, geschlossen)`.
type Hem = (u32, Vec<u32>, bool);
fn hems(s: &Solid) -> Vec<Hem> {
    let half: HashSet<(u32, u32)> = s.tris.iter().flat_map(|t| (0..3).map(move |k| (t[k], t[(k + 1) % 3]))).collect();
    s.edges()
        .iter()
        .filter(|e| e.is_rim())
        .map(|e| {
            let mut p = e.pts.clone();
            if !half.contains(&(p[0], p[1])) {
                p.reverse();
            }
            (e.faces[0], p, e.closed)
        })
        .collect()
}

/// Macht aus einer Fläche einen Körper: `up` in Richtung der Normalen, `down` dagegen.
pub fn thicken(s: &Solid, up: f64, down: f64, feat: u32) -> Result<Solid, Error> {
    if !s.is_open() {
        return Err(Error::NotOpen);
    }
    if up + down < 1e-6 {
        return Err(Error::Size);
    }
    let (a, b) = (slide(s, &|_| Shift::By(up))?, slide(s, &|_| Shift::By(-down))?);
    // Dreht sich ein Dreieck um, ist die Fläche dort enger gekrümmt als dick.
    let turned = |o: &Solid| (0..s.tris.len()).any(|i| {
        let n = |x: &Solid| { let [p, q, r] = x.tri(i); cross(sub(q, p), sub(r, p)) };
        let (a, b) = (n(s), n(o));
        dot(a, b) < -1e-6 * dot(a, a)
    });
    if turned(&a) || turned(&b) {
        return Err(Error::Thickness);
    }
    let n = s.verts.len() as u32;
    let mut verts = a.verts;
    verts.extend(&b.verts);
    let (mut tris, mut of) = (a.tris, a.of);
    let mut faces = a.faces;
    let k = faces.len() as u32;
    tris.extend(b.tris.iter().map(|t| [t[0] + n, t[2] + n, t[1] + n]));
    of.extend(b.of.iter().map(|f| f + k));
    faces.extend(b.faces.into_iter().map(|f| Face { name: own(feat, f.name), ..f }));
    // Ebene Randstreifen, die aneinanderstoßen, werden eine Fläche.
    let mut flats: Vec<(V3, f64, u32, HashSet<u32>)> = vec![];
    for (i, (_, p, closed)) in hems(s).into_iter().enumerate() {
        let m = p.len();
        let row = |k: usize| [verts[p[k % m] as usize], verts[(p[k % m] + n) as usize]];
        let g: Vec<V3> = (0..if closed { m + 1 } else { m }).flat_map(row).collect();
        let face = Face::new(name(feat, (1 << 21) + i as u32), flat(&g).unwrap_or(Surf::Free));
        let size = len(s.bounds().size()).max(1.0);
        let old = match face.surf {
            Surf::Plane { n, d } => flats.iter().position(|(m, e, _, on)| ((dist(n, *m) < 1e-6 && (d - e).abs() < 1e-6 * size) || (dist(n, mul(*m, -1.0)) < 1e-6 && (d + e).abs() < 1e-6 * size)) && p.iter().any(|v| on.contains(v))),
            _ => None,
        };
        let f = if let Some(o) = old {
            flats[o].3.extend(&p);
            flats[o].2
        } else {
            let f = faces.len() as u32;
            if let Surf::Plane { n, d } = face.surf {
                flats.push((n, d, f, p.iter().copied().collect()));
            }
            let patch = if face.surf == Surf::Free { Patch::through(&g, [g.len() / 2, 2], 1e-3).map(Arc::new) } else { None };
            faces.push(Face { patch, ..face });
            f
        };
        for j in 0..if closed { m } else { m - 1 } {
            let (u, v) = (p[j], p[(j + 1) % m]);
            tris.extend([[u + n, v + n, v], [u + n, v, u]]);
            of.extend([f; 2]);
        }
    }
    let r = Solid::from_parts(verts, tris, of, faces).map_err(|_| Error::Thickness)?;
    if r.mass().volume <= 0.0 { Err(Error::Thickness) } else { r.tidy() }
}
/// Ebene durch alle Punkte, wenn es sie gibt.
fn flat(p: &[V3]) -> Option<Surf> {
    let size = len(Bounds::of(p.iter().copied()).size());
    let a = p[0];
    let b = *p.iter().max_by(|x, y| dist(**x, a).total_cmp(&dist(**y, a)))?;
    let d = unit(sub(b, a));
    let away = |q: &V3| cross(d, sub(*q, a));
    let c = p.iter().max_by(|x, y| len(away(x)).total_cmp(&len(away(y))))?;
    let n = unit(away(c));
    (len(away(c)) > 1e-9 * size && p.iter().all(|q| dot(sub(*q, a), n).abs() < 1e-7 * size.max(1.0))).then(|| Surf::plane(a, n))
}

/// Verlängert offene Kanten um `d`. Ebene und runde Flächen setzen ihre Form fort, freie laufen gerade weiter.
pub fn extend(s: &Solid, edges: &[usize], d: f64, feat: u32) -> Result<Solid, Error> {
    if !s.is_open() {
        return Err(Error::NotOpen);
    }
    if d <= 1e-6 {
        return Err(Error::ZeroHeight);
    }
    let all = s.edges();
    let picked: Vec<&crate::solid::Edge> = edges.iter().map(|e| &all[*e]).collect();
    if picked.is_empty() || picked.iter().any(|e| !e.is_rim()) {
        return Err(Error::NotOpen);
    }
    let half: HashMap<(u32, u32), u32> = s.tris.iter().enumerate().flat_map(|(i, t)| (0..3).map(move |k| ((t[k], t[(k + 1) % 3]), i as u32))).collect();
    let mut hem: Vec<(usize, Vec<u32>, bool)> = vec![];
    for (i, e) in picked.iter().enumerate() {
        let mut p = e.pts.clone();
        if !half.contains_key(&(p[0], p[1])) {
            p.reverse();
        }
        hem.push((edges[i], p, e.closed));
    }
    // Je Ecke: Richtungen nach außen und die Flächen, denen die Verlängerung folgt.
    let mut out: BTreeMap<u32, (Vec<V3>, Vec<u32>)> = BTreeMap::new();
    for (_, p, closed) in &hem {
        for j in 0..if *closed { p.len() } else { p.len() - 1 } {
            let (a, b) = (p[j], p[(j + 1) % p.len()]);
            let t = half[&(a, b)] as usize;
            for v in [a, b] {
                let n = s.normal_at(t, s.verts[v as usize]);
                let dir = unit(cross(sub(s.verts[b as usize], s.verts[a as usize]), n));
                let l = out.entry(v).or_default();
                l.0.push(dir);
                if !l.1.contains(&s.of[t]) {
                    l.1.push(s.of[t]);
                }
            }
        }
    }
    let round = hem.iter().any(|(e, ..)| !matches!(s.faces[all[*e].faces[0] as usize].surf, Surf::Plane { .. } | Surf::Free));
    let size = len(s.bounds().size());
    let steps = if round { (d / (size * 0.01)).ceil().clamp(6.0, 90.0) as usize } else { 1 };
    let mut verts = s.verts.clone();
    let mut rows: HashMap<u32, Vec<u32>> = HashMap::new();
    for (v, (dirs, on)) in &out {
        // Zwischen zwei Kanten auf Gehrung, sonst gerade hinaus.
        let sum = unit(dirs.iter().fold([0.0; 3], |s, d| add(s, *d)));
        let k = dirs.iter().map(|d| dot(*d, sum)).fold(1.0, f64::min).max(0.3);
        let (mut p, mut t) = (s.verts[*v as usize], sum);
        let mut l = vec![*v];
        for _ in 0..steps {
            p = mad(p, t, d / k / steps as f64);
            for _ in 0..3 {
                for f in on {
                    if let Some((h, n)) = s.faces[*f as usize].surf.dist(p) {
                        p = mad(p, n, -h);
                        t = unit(mad(t, n, -dot(t, n)));
                    }
                }
            }
            verts.push(p);
            l.push(verts.len() as u32 - 1);
        }
        rows.insert(*v, l);
    }
    let (mut tris, mut of, mut faces) = (s.tris.clone(), s.of.clone(), s.faces.clone());
    for (e, p, closed) in &hem {
        let old = all[*e].faces[0];
        let m = p.len();
        let f = if s.faces[old as usize].surf == Surf::Free {
            let g: Vec<V3> = (0..if *closed { m + 1 } else { m }).flat_map(|k| rows[&p[k % m]].iter().map(|v| verts[*v as usize]).collect::<Vec<_>>()).collect();
            let patch = Patch::through(&g, [g.len() / (steps + 1), steps + 1], 1e-3).map(Arc::new);
            faces.push(Face { patch, ..Face::new(name(feat, *e as u32), Surf::Free) });
            faces.len() as u32 - 1
        } else {
            old
        };
        for j in 0..if *closed { m } else { m - 1 } {
            let (a, b) = (&rows[&p[j]], &rows[&p[(j + 1) % m]]);
            for k in 0..steps {
                tris.extend([[b[k], a[k], a[k + 1]], [b[k], a[k + 1], b[k + 1]]]);
                of.extend([f; 2]);
            }
        }
    }
    Solid::sheet(verts, tris, of, faces)
}

/// Fügt Flächen an gemeinsamen Rändern zusammen. Bleibt kein Rand übrig, entsteht ein Körper.
pub fn stitch(list: &[&Solid], tol: f64) -> Result<Solid, Error> {
    let all = Solid::gather(list.iter().copied());
    let (mut verts, mut tris, mut of, faces) = (all.verts, all.tris, all.of, all.faces);
    if tris.is_empty() {
        return Err(Error::Empty);
    }
    let edge = |t: &[[u32; 3]]| -> Vec<(u32, u32)> {
        let mut count: HashMap<(u32, u32), i32> = HashMap::new();
        t.iter().for_each(|t| (0..3).for_each(|k| { let (a, b) = (t[k], t[(k + 1) % 3]); *count.entry((a.min(b), a.max(b))).or_default() += 1 }));
        let mut l: Vec<(u32, u32)> = count.into_iter().filter(|c| c.1 == 1).map(|c| c.0).collect();
        l.sort_unstable();
        l
    };
    let weld = |verts: &[V3], tris: &mut Vec<[u32; 3]>, of: &mut Vec<u32>| {
        let mut on: Vec<u32> = edge(tris).into_iter().flat_map(|e| [e.0, e.1]).collect();
        on.sort_unstable();
        on.dedup();
        let cell = |p: V3| p.map(|v| (v / tol.max(1e-9)).floor() as i64);
        let mut seen: HashMap<[i64; 3], Vec<u32>> = HashMap::new();
        let mut to: HashMap<u32, u32> = HashMap::new();
        for v in on {
            let p = verts[v as usize];
            let c = cell(p);
            let mut best = None;
            for i in 0..27 {
                let k = [c[0] + i % 3 - 1, c[1] + i / 3 % 3 - 1, c[2] + i / 9 - 1];
                for o in seen.get(&k).into_iter().flatten() {
                    let d = dist(verts[*o as usize], p);
                    if d <= tol && best.is_none_or(|b: (f64, u32)| d < b.0) {
                        best = Some((d, *o));
                    }
                }
            }
            match best {
                Some((_, o)) => _ = to.insert(v, o),
                None => seen.entry(c).or_default().push(v),
            }
        }
        tris.iter_mut().flatten().for_each(|v| *v = to.get(v).copied().unwrap_or(*v));
        let keep: Vec<bool> = tris.iter().map(|t| t[0] != t[1] && t[1] != t[2] && t[0] != t[2]).collect();
        let mut i = 0;
        tris.retain(|_| { i += 1; keep[i - 1] });
        i = 0;
        of.retain(|_| { i += 1; keep[i - 1] });
    };
    for _ in 0..2 {
        weld(&verts, &mut tris, &mut of);
        // Liegt eine Ecke mitten auf einer Randkante der anderen Seite, wird diese dort geteilt.
        let rims = edge(&tris);
        let mut on: Vec<u32> = rims.iter().flat_map(|e| [e.0, e.1]).collect();
        on.sort_unstable();
        on.dedup();
        on.sort_by(|a, b| verts[*a as usize][0].total_cmp(&verts[*b as usize][0]));
        let xs: Vec<f64> = on.iter().map(|v| verts[*v as usize][0]).collect();
        let mut cut: HashMap<(u32, u32), Vec<u32>> = HashMap::new();
        for (a, b) in rims {
            let (p, q) = (verts[a as usize], verts[b as usize]);
            let (lo, hi) = (p[0].min(q[0]) - tol, p[0].max(q[0]) + tol);
            let mut l: Vec<(f64, u32)> = vec![];
            for v in &on[xs.partition_point(|x| *x < lo)..xs.partition_point(|x| *x <= hi)] {
                let r = verts[*v as usize];
                if *v != a && *v != b && dist(near_seg(p, q, r), r) <= tol && dist(r, p) > tol && dist(r, q) > tol {
                    l.push((dist(p, r), *v));
                }
            }
            if !l.is_empty() {
                l.sort_by(|a, b| a.0.total_cmp(&b.0));
                cut.insert((a, b), l.into_iter().map(|x| x.1).collect());
            }
        }
        if cut.is_empty() {
            break;
        }
        let (old, was) = (std::mem::take(&mut tris), std::mem::take(&mut of));
        let mut todo: Vec<([u32; 3], u32)> = old.into_iter().zip(was).collect();
        while let Some((t, f)) = todo.pop() {
            let hit = (0..3).find_map(|k| {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                cut.get(&(a.min(b), a.max(b))).filter(|l| !l.contains(&t[(k + 2) % 3])).map(|l| (k, if a < b { l.clone() } else { l.iter().rev().copied().collect() }))
            });
            let Some((k, l)) = hit else {
                tris.push(t);
                of.push(f);
                continue;
            };
            let (b, c) = (t[(k + 1) % 3], t[(k + 2) % 3]);
            let mut at = t[k];
            for v in l.into_iter().chain([b]) {
                todo.push(([at, v, c], f));
                at = v;
            }
        }
    }
    // Alle Dreiecke in dieselbe Richtung drehen.
    let mut near: HashMap<(u32, u32), Vec<u32>> = HashMap::new();
    for (i, t) in tris.iter().enumerate() {
        (0..3).for_each(|k| near.entry((t[k].min(t[(k + 1) % 3]), t[k].max(t[(k + 1) % 3]))).or_default().push(i as u32));
    }
    if near.values().any(|l| l.len() > 2) {
        return Err(Error::Failed);
    }
    let mut seen = vec![false; tris.len()];
    for s in 0..tris.len() {
        if seen[s] {
            continue;
        }
        seen[s] = true;
        let mut todo = VecDeque::from([s]);
        while let Some(i) = todo.pop_front() {
            let t = tris[i];
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                for j in &near[&(a.min(b), a.max(b))] {
                    let j = *j as usize;
                    if !seen[j] {
                        seen[j] = true;
                        if (0..3).any(|m| (tris[j][m], tris[j][(m + 1) % 3]) == (a, b)) {
                            tris[j].swap(1, 2);
                        }
                        todo.push_back(j);
                    }
                }
            }
        }
    }
    // Ecken, die nur leicht auseinanderlagen, zählen jetzt als eine; Flächen ohne Rand werden ein Körper.
    verts.iter_mut().for_each(|p| *p = p.map(|v| (v * 1e9).round() / 1e9));
    let r = Solid::sheet(verts, tris, of, faces)?;
    if r.is_open() {
        return Ok(r);
    }
    let r = if r.mass().volume < 0.0 {
        let t = r.tris.iter().map(|t| [t[0], t[2], t[1]]).collect();
        Solid::sheet(r.verts.clone(), t, r.of.clone(), r.faces.clone())?
    } else {
        r
    };
    r.check()?;
    r.tidy()
}

/// Dünne Haut, deren Vorderseite genau auf der Fläche liegt.
fn thin(s: &Solid, front: bool) -> Result<Solid, Error> {
    let e = (len(s.bounds().size()) * 1e-5).clamp(1e-3, 0.05);
    let mut t = thicken(s, if front { 0.0 } else { e }, if front { e } else { 0.0 }, HELP)?;
    // Nur die Seite, die sich nicht bewegt hat, behält ihren Namen.
    if !front {
        t.faces.iter_mut().for_each(|f| if f.name.feat != HELP { f.name.feat = HELP - 1 });
    }
    Ok(t)
}
/// Offene Fläche und Körper verrechnen: Der Teil außerhalb (`Cut`) oder innerhalb (`Intersect`) bleibt.
pub fn clip(s: &Solid, by: &Solid, op: Op) -> Result<Solid, Error> {
    let mut skin = thin(s, true)?;
    // Eigene Zählung, damit alle Flächen der Haut wiederzufinden sind.
    let names: Vec<Name> = skin.faces.iter().map(|f| f.name).collect();
    skin.faces.iter_mut().enumerate().for_each(|(i, f)| f.name = if f.name.feat == HELP { f.name } else { name(HELP - 2, i as u32) });
    let mut knife = by.clone();
    knife.faces.iter_mut().for_each(|f| f.name.feat = HELP);
    let r = boolean(&skin, &knife, op)?;
    let keep: Vec<usize> = (0..r.tris.len()).filter(|i| r.faces[r.of[*i] as usize].name.feat == HELP - 2).collect();
    if keep.is_empty() {
        return Ok(Solid::default());
    }
    let faces = r.faces.iter().map(|f| if f.name.feat == HELP - 2 { Face { name: names[f.name.part as usize], ..f.clone() } } else { f.clone() }).collect();
    Solid::sheet(r.verts.clone(), keep.iter().map(|i| r.tris[*i]).collect(), keep.iter().map(|i| r.of[*i]).collect(), faces)
}
/// Zerlegt eine Fläche oder einen Körper: erst die Teile auf der Seite der Normalen des Werkzeugs, dann die übrigen.
pub fn divide(s: &Solid, by: &Solid) -> Result<[Vec<Solid>; 2], Error> {
    let area = |s: &Solid| if s.is_open() { s.mass().area } else { s.mass().volume };
    let parts = |s: Solid| -> Result<Vec<Solid>, Error> {
        let mut l = s.split_parts()?;
        l.retain(|p| area(p) > 1e-9);
        l.sort_by(|a, b| area(b).total_cmp(&area(a)));
        Ok(l)
    };
    if !by.is_open() {
        let r = [parts(boolean(s, by, Op::Cut)?)?, parts(boolean(s, by, Op::Intersect)?)?];
        return if r.iter().any(Vec::is_empty) { Err(Error::NoCut) } else { Ok(r) };
    }
    let whole = s.split_parts()?.len();
    let mut r = [vec![], vec![]];
    for (k, front) in [(0, true), (1, false)] {
        let l = parts(boolean(s, &thin(by, front)?, Op::Cut)?)?;
        if l.len() <= whole {
            return Err(Error::NoCut);
        }
        for p in l {
            // Der am weitesten entfernte Punkt entscheidet, auf welcher Seite ein Teil liegt.
            let (d, _) = p.verts.iter().map(|v| side(by, *v)).fold((0.0f64, 0), |m, d| if d.abs() > m.0.abs() { (d, 0) } else { m });
            if (d > 0.0) == (k == 0) {
                r[k].push(p);
            }
        }
    }
    if r.iter().any(Vec::is_empty) { Err(Error::NoCut) } else { Ok(r) }
}
/// Abstand zu einer offenen Fläche mit Vorzeichen ihrer Normalen.
fn side(s: &Solid, p: V3) -> f64 {
    let mut best = (f64::INFINITY, 0.0f64);
    for i in 0..s.tris.len() {
        let q = near_tri(s.tri(i), p);
        let d = dist(q, p);
        let h = dot(sub(p, q), s.tri_normal(i));
        // An Kanten zählt das Dreieck, dem der Punkt am ehesten gegenüberliegt.
        if d < best.0 - 1e-9 || (d < best.0 + 1e-9 && h.abs() > best.1.abs()) {
            best = (d.min(best.0), h);
        }
    }
    if best.1 < 0.0 { -best.0 } else { best.0 }
}
/// Ebene Schneide, groß genug für einen Körper.
pub fn blade(f: &Frame, s: &Solid) -> Result<Solid, Error> {
    let b = s.bounds();
    let r = len(b.size()) + dist(b.center(), f.o) + 1.0;
    fill(&[[-r, -r], [r, -r], [r, r], [-r, r]].map(|p| f.at(p)), 0.0, HELP)
}
/// Ränder einer Kantenauswahl zu geschlossenen Zügen verbinden.
pub fn loops(edges: &[Vec<V3>]) -> Result<Vec<Vec<V3>>, Error> {
    let mut left: Vec<Vec<V3>> = edges.iter().filter(|e| e.len() > 1).cloned().collect();
    let mut out = vec![];
    let near = |a: V3, b: V3| dist(a, b) < 1e-4;
    while let Some(mut l) = left.pop() {
        while !near(l[0], l[l.len() - 1]) || l.len() < 3 {
            let e = l[l.len() - 1];
            let i = left.iter().position(|x| near(x[0], e) || near(x[x.len() - 1], e)).ok_or(Error::OpenRim)?;
            let mut x = left.swap_remove(i);
            if !near(x[0], e) {
                x.reverse();
            }
            l.extend(x.into_iter().skip(1));
        }
        l.pop();
        out.push(l);
    }
    if out.is_empty() { Err(Error::Pick) } else { Ok(out) }
}
/// Alle freien Ränder einer Fläche als geschlossene Züge.
pub fn holes(s: &Solid) -> Vec<Vec<V3>> {
    rim(&s.tris).into_iter().map(|l| l.into_iter().map(|v| s.verts[v as usize]).collect()).collect()
}
/// Mitte und Halbmesser, falls ein Rand rund ist.
pub fn ring(l: &[V3]) -> Option<(V3, V3, f64)> {
    circle_of(l, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::make::{Prim, Region, Trace, loft, primitive, prism, revolve};

    fn near(a: f64, b: f64, tol: f64) {
        assert!((a - b).abs() <= tol * b.abs().max(1e-9), "{a} statt {b}");
    }
    fn line(p: &[V2]) -> Region {
        Region::line(Loop::polygon(p.to_vec()), false)
    }
    fn face(s: &Solid, n: V3) -> u32 {
        (0..s.faces.len() as u32).find(|f| matches!(s.faces[*f as usize].surf, Surf::Plane { n: m, .. } if dist(n, m) < 1e-6)).unwrap()
    }
    fn wave() -> Region {
        let p: Vec<V2> = (0..=40).map(|i| { let x = f64::from(i) - 20.0; [x, 4.0 * (x / 6.0).sin()] }).collect();
        Region::line(Loop { src: vec![(7, Trace::Free); p.len()], pts: p }, false)
    }

    #[test]
    fn sheets_from_lines() {
        let s = prism(&line(&[[0.0, 0.0], [10.0, 0.0], [10.0, 5.0]]), &Frame::XY, [0.0, 4.0], 0.0, 1).unwrap();
        assert!(s.is_open() && s.faces.len() == 2);
        near(s.mass().area, 60.0, 1e-9);
        // Sechs gerade Außenkanten und die Knickkante.
        assert_eq!((s.edges().iter().filter(|e| e.is_rim()).count(), s.edges().len()), (6, 7));
        let arc = Loop::circle([0.0; 2], 5.0, 1);
        let tube = prism(&Region::line(arc, true), &Frame::XY, [0.0, 4.0], 0.0, 1).unwrap();
        assert!(tube.is_open() && tube.edges().iter().filter(|e| e.is_rim() && e.closed).count() == 2);
        let dish = revolve(&line(&[[0.0, 0.0], [10.0, 0.0], [12.0, 6.0]]), &Frame::XZ, [0.0; 2], [0.0, 1.0], 0.0, 360.0, 2).unwrap();
        assert!(dish.is_open());
        near(dish.mass().area, PI * 100.0 + PI * 22.0 * 40f64.sqrt(), 3e-3);
        let l = loft(&[(line(&[[0.0, 0.0], [10.0, 0.0]]), Frame::XY), (line(&[[10.0, 3.0], [0.0, 3.0]]), Frame::XY.shifted(8.0))], false, false, 3).unwrap();
        near(l.mass().area, 10.0 * 73f64.sqrt(), 1e-9);
    }
    #[test]
    fn thickened_and_extended() {
        let s = prism(&line(&[[0.0, 0.0], [10.0, 0.0], [10.0, 5.0]]), &Frame::XY, [0.0, 4.0], 0.0, 1).unwrap();
        let t = thicken(&s, 0.5, 0.5, 2).unwrap();
        assert!(!t.is_open() && t.faces.len() == 8, "{}", t.faces.len());
        near(t.mass().volume, 60.0, 1e-9);
        let w = prism(&wave(), &Frame::XY, [0.0, 10.0], 0.0, 1).unwrap();
        let t = thicken(&w, 1.0, 0.0, 2).unwrap();
        near(t.mass().volume, w.mass().area, 2e-2);
        assert!(t.faces.iter().filter(|f| f.surf == Surf::Free).all(|f| f.patch.is_some()));
        assert!(thicken(&t, 1.0, 0.0, 2).is_err());
        assert!(thicken(&w, 12.0, 12.0, 2).is_err());
        // Rechteck an zwei Seiten verlängern: Die Ecke bleibt rechtwinklig.
        let p = fill(&[[0.0; 3], [10.0, 0.0, 0.0], [10.0, 6.0, 0.0], [0.0, 6.0, 0.0]], 0.0, 1).unwrap();
        let pick = |s: &Solid, f: &dyn Fn(V3) -> bool| -> Vec<usize> { (0..s.edges().len()).filter(|e| s.edge_pts(&s.edges()[*e]).iter().all(|p| f(*p))).collect() };
        let e: Vec<usize> = pick(&p, &|p| p[0] > 9.9).into_iter().chain(pick(&p, &|p| p[1] > 5.9)).collect();
        let g = extend(&p, &e, 2.0, 2).unwrap();
        near(g.mass().area, 96.0, 1e-9);
        assert_eq!(g.faces.len(), 1);
        // Viertelrohr wächst auf seinem Zylinder weiter.
        let q = Loop { pts: (0..=12).map(|i| polar([0.0; 2], 10.0, PI / 24.0 * f64::from(i))).collect(), src: vec![(1, Trace::Arc { c: [0.0; 2], r: 10.0 }); 13] };
        let q = prism(&Region::line(q, false), &Frame::XY, [0.0, 5.0], 0.0, 1).unwrap();
        let g = extend(&q, &pick(&q, &|p| p[0] < 1e-6), 10.0 * PI / 4.0, 2).unwrap();
        near(g.mass().area, 10.0 * PI * 0.75 * 5.0, 3e-3);
        assert!(g.faces.len() == 1 && g.verts.iter().all(|p| (p[0].hypot(p[1]) - 10.0).abs() < 1e-6));
    }
    #[test]
    fn stitched_to_a_body() {
        let b = primitive(Prim::Box, [10.0, 8.0, 6.0], &Frame::XY, 1).unwrap();
        let all: Vec<Solid> = (0..6).map(|f| lift(&b, &[f], 0.0, 2).unwrap()).collect();
        let five = stitch(&all[1..].iter().collect::<Vec<_>>(), 1e-3).unwrap();
        assert!(five.is_open());
        let six = stitch(&[&five, &all[0]], 1e-3).unwrap();
        assert!(!six.is_open());
        near(six.mass().volume, 480.0, 1e-9);
        // Rohr mit zwei Deckeln, deren Rand anders geteilt ist.
        let tube = prism(&Region::line(Loop::circle([0.0; 2], 5.0, 1), true), &Frame::XY, [0.0, 4.0], 0.0, 1).unwrap();
        let lids: Vec<Solid> = holes(&tube).iter().map(|l| { let mut l = l.clone(); let m = lerp(l[3], l[4], 0.4); l.insert(4, m); fill(&l, 0.0, 3).unwrap() }).collect();
        assert!(ring(&holes(&tube)[0]).is_some());
        let s = stitch(&[&tube, &lids[0], &lids[1]], 1e-3).unwrap();
        near(s.mass().volume, primitive(Prim::Cylinder, [10.0, 4.0, 0.0], &Frame::XY, 1).unwrap().mass().volume, 1e-6);
    }
    #[test]
    fn filled_and_trimmed() {
        // Windschiefes Viereck: gewölbte Fläche durch alle vier Kanten.
        let c = [[0.0, 0.0, 0.0], [20.0, 0.0, 6.0], [20.0, 20.0, 0.0], [0.0, 20.0, 6.0]];
        let s = fill(&c, 0.0, 1).unwrap();
        let p = s.faces[0].patch.clone().unwrap();
        assert!(p.dist([10.0, 10.0, 3.0]).0.abs() < 1e-6 && s.verts.iter().all(|v| p.dist(*v).0.abs() < 2e-3));
        let dome = fill(&Loop::circle([0.0; 2], 10.0, 1).pts.iter().map(|p| [p[0], p[1], 0.0]).collect::<Vec<_>>(), 5.0, 1).unwrap();
        near(dome.bounds().max[2], 5.0, 1e-2);
        // Eine Ebene teilt die Fläche in zwei genaue Hälften.
        let [a, b] = divide(&s, &blade(&Frame { o: [10.0, 0.0, 0.0], ..Frame::YZ }, &s).unwrap()).unwrap();
        assert_eq!((a.len(), b.len()), (1, 1));
        assert!((a[0].bounds().min[0] - 10.0).abs() < 1e-6 && (b[0].bounds().max[0] - 10.0).abs() < 1e-6);
        near(a[0].mass().area + b[0].mass().area, s.mass().area, 1e-6);
        assert!(a[0].faces[0].patch.is_some());
        // Körper an einer Wellenfläche trennen.
        let block = primitive(Prim::Box, [30.0, 20.0, 10.0], &Frame::XY, 1).unwrap();
        let w = prism(&wave(), &Frame::XY, [-5.0, 15.0], 0.0, 2).unwrap();
        let [a, b] = divide(&block, &w).unwrap();
        near(a[0].mass().volume + b[0].mass().volume, 6000.0, 1e-6);
        let short = prism(&wave(), &Frame::XY, [-5.0, 5.0], 0.0, 2).unwrap();
        assert_eq!(divide(&block, &short).unwrap_err(), Error::NoCut);
        // Loch in eine Fläche schneiden.
        let hole = primitive(Prim::Cylinder, [6.0, 40.0, 0.0], &Frame { o: [10.0, 10.0, -20.0], ..Frame::XY }, 5).unwrap();
        let cut = boolean(&s, &hole, Op::Cut).unwrap();
        assert!(cut.is_open() && cut.faces.len() == 1 && holes(&cut).len() == 2);
        let l = lift(&block, &[face(&block, [0.0, 0.0, 1.0])], 3.0, 4).unwrap();
        near(l.bounds().min[2], 13.0, 1e-9);
    }
}
