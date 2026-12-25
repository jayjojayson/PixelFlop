//! Einzelne Flächen bearbeiten: löschen, teilen, zur Kuppel wölben und Profile auf gewölbte Flächen prägen.

use crate::Error;
use crate::make::{self, Loop, Region, slab};
use crate::math::*;
use crate::offset::rim;
use crate::model::circle_of;
use crate::solid::{Builder, Name, Op, Solid, Surf, boolean, ray_tri, unite};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

/// Kennung für Flächen, die gerade bearbeitet werden.
const MARK: u32 = u32::MAX - 100_000;

/// Körper auf der Materialseite der gedachten verlängerten Fläche. `big` begrenzt ihn.
fn behind(s: &Solid, f: u32, o: V3, big: f64) -> Option<Solid> {
    let face = &s.faces[f as usize];
    let tris: Vec<usize> = (0..s.tris.len()).filter(|i| s.of[*i] == f).collect();
    let (p, n) = (s.tri(*tris.first()?)[0], s.normal_at(tris[0], s.tri(tris[0])[0]));
    let mut r = match face.surf {
        Surf::Plane { n: m, .. } => {
            let m = if dot(m, n) < 0.0 { mul(m, -1.0) } else { m };
            let q = mad(o, m, dot(sub(p, o), m));
            slab(&Frame::on(q, m), big, [-2.0 * big, 0.0], face.name)
        }
        Surf::Cylinder { o: c, a, .. } | Surf::Cone { o: c, a, .. } => {
            // Dieselben Ecken wie im Netz, sonst blieben hauchdünne Reste stehen.
            let side = if matches!(face.surf, Surf::Cone { .. }) { dot(sub(p, c), a).signum() } else { 1.0 };
            let a = mul(a, side);
            let fr = Frame::on(c, a);
            let mut dirs: Vec<(f64, V2)> = tris
                .iter()
                .flat_map(|i| s.tri(*i))
                .filter_map(|p| {
                    let (q, h) = (fr.to2(p), fr.height(p));
                    let q = if matches!(face.surf, Surf::Cone { .. }) { mul2(q, 1.0 / h) } else { q };
                    (len2(q) > 1e-9 && h.is_finite()).then(|| (angle2(q).rem_euclid(TAU), q))
                })
                .filter(|x| x.1.iter().all(|v| v.is_finite()))
                .collect();
            dirs.sort_by(|a, b| a.0.total_cmp(&b.0));
            dirs.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-6);
            let first = *dirs.first()?;
            if dirs.len() > 1 && first.0 + TAU - dirs[dirs.len() - 1].0 < 1e-6 {
                dirs.pop();
            }
            let r = match face.surf {
                Surf::Cylinder { r, .. } => r,
                Surf::Cone { k, .. } => k,
                _ => return None,
            };
            let mut ring = vec![];
            for i in 0..dirs.len() {
                let (w, q) = dirs[i];
                ring.push(q);
                let gap = if i + 1 < dirs.len() { dirs[i + 1].0 - w } else { first.0 + TAU - w };
                let k = (gap / (TAU / 64.0) - 1e-6).ceil() as usize;
                ring.extend((1..k).map(|j| polar([0.0; 2], r, w + gap * j as f64 / k as f64)));
            }
            if ring.len() < 3 {
                return None;
            }
            let core = if let Surf::Cylinder { .. } = face.surf {
                let mid = fr.height(o);
                make::prism(&Region::new(Loop::polygon(ring), vec![]), &fr, [mid - big, mid + big], 0.0, face.name.feat).ok()?
            } else {
                let mut b = Builder::default();
                let f = b.face(face.name, face.surf);
                let tip = b.vert(c);
                let ids: Vec<u32> = ring.iter().map(|q| b.vert(fr.up(mul2(*q, big), big))).collect();
                let mid = b.vert(fr.up([0.0; 2], big));
                for i in 0..ids.len() {
                    let j = (i + 1) % ids.len();
                    b.tri(f, tip, ids[j], ids[i]);
                    b.tri(f, mid, ids[i], ids[j]);
                }
                b.done().ok()?
            };
            let mut core = core;
            let cone = matches!(face.surf, Surf::Cone { .. });
            core.faces.iter_mut().for_each(|x| (x.surf, x.name) = (if cone || x.name.part >= make::SIDE { face.surf } else { Surf::Free }, face.name));
            let q = fr.to2(p);
            let out = sub(fr.at(q), c);
            if dot(out, n) >= 0.0 {
                core
            } else {
                let all = slab(&Frame::on(o, [0.0, 0.0, 1.0]), big, [-big, big], face.name);
                boolean(&all, &core, Op::Cut).ok()?
            }
        }
        _ => return None,
    };
    r.faces.iter_mut().for_each(|x| x.tag = face.tag);
    Some(r)
}

/// Entfernt Flächen; ihre Nachbarn wachsen, bis die Lücke geschlossen ist.
pub fn delete(s: &Solid, faces: &[u32]) -> Result<Solid, Error> {
    if faces.is_empty() {
        return Err(Error::Pick);
    }
    let mut m = s.clone();
    // Zusammenhängende Flächen gehören zu einer Lücke.
    let mut left: Vec<u32> = faces.to_vec();
    left.sort_unstable();
    left.dedup();
    left.iter().for_each(|f| m.faces[*f as usize].tag = MARK);
    let mut groups: Vec<Vec<u32>> = vec![];
    while let Some(f) = left.pop() {
        let mut g = vec![f];
        let mut i = 0;
        while i < g.len() {
            let at = g[i];
            for e in s.edges().iter().filter(|e| e.faces.contains(&at)) {
                let o = if e.faces[0] == at { e.faces[1] } else { e.faces[0] };
                if let Some(k) = left.iter().position(|x| *x == o) {
                    g.push(left.swap_remove(k));
                }
            }
            i += 1;
        }
        groups.push(g);
    }
    for (i, g) in groups.iter().enumerate() {
        g.iter().for_each(|f| m.faces[*f as usize].tag = MARK + i as u32);
    }
    let big = len(s.bounds().size()) * 4.0 + 10.0;
    let o = s.bounds().center();
    let touches = |p: &Solid, t: u32| p.faces.iter().any(|f| f.tag == t);
    let mut r = m.clone();
    for (i, g) in groups.iter().enumerate() {
        let tag = MARK + i as u32;
        let mut near: Vec<u32> = s.edges().iter().filter(|e| e.faces.iter().filter(|f| g.contains(f)).count() == 1).map(|e| if g.contains(&e.faces[0]) { e.faces[1] } else { e.faces[0] }).collect();
        near.sort_unstable();
        near.dedup();
        let walls: Vec<Solid> = near.iter().filter_map(|f| behind(s, *f, o, big)).collect();
        if walls.is_empty() {
            return Err(Error::NoHeal);
        }
        let fits = |p: &Solid| {
            let b = p.bounds();
            touches(p, tag) && len(b.size()) < big * 0.5
        };
        let fill = || -> Result<Solid, Error> {
            let mut w = walls[0].clone();
            for x in &walls[1..] {
                w = boolean(&w, x, Op::Intersect)?;
            }
            let mut list: Vec<Arc<Solid>> = boolean(&w, &r, Op::Cut)?.split_parts()?.into_iter().filter(|p| touches(p, tag)).map(Arc::new).collect();
            if list.is_empty() || !list.iter().all(|p| fits(p)) {
                return Err(Error::NoHeal);
            }
            list.push(Arc::new(r.clone()));
            unite(&list)
        };
        let carve = || -> Result<Solid, Error> {
            let mut w = r.clone();
            for x in &walls {
                w = boolean(&w, x, Op::Cut)?;
            }
            let list: Vec<Arc<Solid>> = w.split_parts()?.into_iter().filter(|p| touches(p, tag)).map(Arc::new).collect();
            if list.is_empty() {
                return Err(Error::NoHeal);
            }
            boolean(&r, &unite(&list)?, Op::Cut)
        };
        let before = r.mass().volume;
        let mut best: Option<(f64, Solid)> = None;
        for x in [fill(), carve()].into_iter().flatten() {
            let v = (x.mass().volume - before).abs();
            if !touches(&x, tag) && !x.is_empty() && best.as_ref().is_none_or(|b| v < b.0) {
                best = Some((v, x));
            }
        }
        r = best.ok_or(Error::NoHeal)?.1;
    }
    r.tidy()
}

/// Teilt Flächen dort, wo sie in `by` hinein- und wieder herauslaufen.
pub fn split(s: &Solid, faces: &[u32], by: &Solid, feat: u32) -> Result<Solid, Error> {
    let mut m = s.clone();
    let old: Vec<u32> = faces.iter().map(|f| s.faces[*f as usize].tag).collect();
    faces.iter().enumerate().for_each(|(i, f)| m.faces[*f as usize].tag = MARK + i as u32);
    let mut halves = [boolean(&m, by, Op::Intersect)?, boolean(&m, by, Op::Cut)?];
    if halves.iter().any(Solid::is_empty) {
        return Err(Error::Nothing);
    }
    for (inside, h) in halves.iter_mut().enumerate() {
        let inside = inside == 0;
        for f in &mut h.faces {
            if f.tag >= MARK {
                f.tag = old[(f.tag - MARK) as usize];
                if inside {
                    f.tag = f.tag.wrapping_mul(1009).wrapping_add(feat) % MARK;
                    f.name.part = f.name.part.wrapping_add(feat << 22);
                }
            }
        }
    }
    let [a, b] = halves;
    let r = unite(&[Arc::new(b), Arc::new(a)])?;
    if r.faces.len() <= s.faces.len() { Err(Error::Nothing) } else { Ok(r) }
}

/// Wölbt eine ebene Fläche nach außen oder mit negativer Höhe nach innen.
pub fn dome(s: &Solid, f: u32, h: f64, feat: u32) -> Result<Solid, Error> {
    let Surf::Plane { .. } = s.faces[f as usize].surf else { return Err(Error::NotFlat) };
    if h.abs() < 1e-6 {
        return Err(Error::ZeroHeight);
    }
    let (p, n) = s.face_point(f).ok_or(Error::NoFace)?;
    let fr = Frame::on(p, n);
    let list: Vec<[u32; 3]> = (0..s.tris.len()).filter(|i| s.of[*i] == f).map(|i| s.tris[i]).collect();
    let loops = rim(&list);
    if loops.len() != 1 {
        return Err(Error::SectionHoles);
    }
    let p3: Vec<V3> = loops[0].iter().map(|v| s.verts[*v as usize]).collect();
    let round = circle_of(&p3, true).map(|c| (c.0, c.2));
    let q: Vec<V2> = p3.iter().map(|p| fr.to2(*p)).collect();
    // Schwerpunkt der Fläche als Scheitel; von dort muss der ganze Rand sichtbar sein.
    let a = make::area2(&q);
    let c = round.map_or_else(
        || (0..q.len()).fold([0.0; 2], |s, i| add2(s, mul2(add2(q[i], q[(i + 1) % q.len()]), cross2(q[i], q[(i + 1) % q.len()]) / (6.0 * a)))),
        |c| fr.to2(c.0),
    );
    if (0..q.len()).any(|i| cross2(sub2(q[i], c), sub2(q[(i + 1) % q.len()], c)) <= 1e-9) {
        return Err(Error::Pick);
    }
    let r = q.iter().map(|p| dist2(*p, c)).fold(0.0, f64::max);
    let up = h.abs();
    let ball = up <= r;
    let big = (r * r + up * up) / (2.0 * up);
    let name = |part| Name { feat, part, copy: 0 };
    let mut b = Builder::default();
    let surf = match round {
        Some(_) if ball => Surf::Sphere { c: fr.up(c, (up - big) * h.signum()), r: big },
        _ => Surf::Free,
    };
    let (skin, base) = (b.face(name(make::SIDE), surf), b.face(name(make::START), Surf::plane(p, n)));
    let steps = (segments(if ball { big } else { r }) / 4).clamp(12, 48);
    let mut rows: Vec<Vec<u32>> = vec![];
    for i in 0..steps {
        let t = i as f64 / steps as f64;
        // Gleiche Winkelschritte auf der Kugel, sonst auf der Ellipse.
        let (k, z) = if ball {
            let w = (r / big).asin() * (1.0 - t);
            (big * w.sin() / r, big * w.cos() - (big - up))
        } else {
            ((t * PI / 2.0).cos(), up * (t * PI / 2.0).sin())
        };
        let z = if i == 0 { 0.0 } else { z };
        rows.push(q.iter().zip(&p3).map(|(p, e)| b.vert(if i == 0 { *e } else { fr.up(lerp2(c, *p, k), z * h.signum()) })).collect());
    }
    let tip = b.vert(fr.up(c, h));
    let m = q.len();
    for i in 0..steps - 1 {
        for j in 0..m {
            b.quad(skin, rows[i][j], rows[i][(j + 1) % m], rows[i + 1][(j + 1) % m], rows[i + 1][j]);
        }
    }
    (0..m).for_each(|j| b.tri(skin, rows[steps - 1][j], rows[steps - 1][(j + 1) % m], tip));
    for t in Region::new(Loop::polygon(q.clone()), vec![]).fill() {
        b.tri(base, rows[0][t[0] as usize], rows[0][t[2] as usize], rows[0][t[1] as usize]);
    }
    let t = b.done()?;
    boolean(s, &t, if h > 0.0 { Op::Join } else { Op::Cut })
}

/// Zerlegt Dreiecke, bis keine Seite länger als `step` ist.
fn refine(p: &mut Vec<V2>, t: &mut Vec<[u32; 3]>, step: f64) -> Result<(), Error> {
    loop {
        let mut mid: HashMap<(u32, u32), u32> = HashMap::new();
        let mut cut = |a: u32, b: u32, p: &mut Vec<V2>| {
            if dist2(p[a as usize], p[b as usize]) <= step {
                return None;
            }
            Some(*mid.entry((a.min(b), a.max(b))).or_insert_with(|| {
                p.push(lerp2(p[a as usize], p[b as usize], 0.5));
                p.len() as u32 - 1
            }))
        };
        let mut out = vec![];
        let mut any = false;
        for &[a, b, c] in t.iter() {
            let m = [cut(a, b, p), cut(b, c, p), cut(c, a, p)];
            any |= m.iter().any(Option::is_some);
            match m {
                [None, None, None] => out.push([a, b, c]),
                [Some(x), Some(y), Some(z)] => out.extend([[a, x, z], [x, b, y], [z, y, c], [x, y, z]]),
                [Some(x), None, None] => out.extend([[a, x, c], [x, b, c]]),
                [None, Some(y), None] => out.extend([[a, b, y], [a, y, c]]),
                [None, None, Some(z)] => out.extend([[a, b, z], [z, b, c]]),
                [Some(x), Some(y), None] => out.extend([[x, b, y], [a, x, y], [a, y, c]]),
                [None, Some(y), Some(z)] => out.extend([[z, y, c], [a, b, y], [a, y, z]]),
                [Some(x), None, Some(z)] => out.extend([[a, x, z], [x, b, c], [x, c, z]]),
            }
        }
        *t = out;
        if !any {
            return Ok(());
        }
        if t.len() > 400_000 {
            return Err(Error::Size);
        }
    }
}

/// Legt Profile auf eine Fläche und hebt sie um `h` an oder senkt sie ein (negativ).
/// Auf Zylindern werden sie ohne Verzerrung aufgewickelt, sonst in Blickrichtung der Skizze übertragen.
pub fn emboss(s: &Solid, f: u32, list: &[Region], fr: &Frame, h: f64, feat: u32) -> Result<Solid, Error> {
    if h.abs() < 1e-6 {
        return Err(Error::ZeroHeight);
    }
    let surf = s.faces[f as usize].surf;
    let tris: Vec<usize> = (0..s.tris.len()).filter(|i| s.of[*i] == f).collect();
    let size = len(s.bounds().size());
    let far = size * 2.0 + dist(fr.o, s.bounds().center());
    // Wickelachse, falls die Skizze längs des Zylinders liegt.
    let wrap = match surf {
        Surf::Cylinder { o, a, r } if dot(a, fr.n()).abs() < 0.05 => {
            let n = unit(sub(fr.n(), mul(a, dot(fr.n(), a))));
            let side = dot(sub(fr.o, o), n);
            let out = if side.abs() < 1e-6 { 1.0 } else { side.signum() };
            let (p, m) = (s.tri(tris[0])[0], s.tri_normal(tris[0]));
            let hollow = dot(sub(p, mad(o, a, dot(sub(p, o), a))), m) < 0.0;
            Some((o, a, r, mul(n, out), if hollow { -1.0 } else { 1.0 }))
        }
        _ => None,
    };
    let (step, sag) = match surf {
        Surf::Cylinder { r, .. } | Surf::Sphere { r, .. } => (TAU * r / segments(r) as f64, r * (1.0 - (PI / segments(r) as f64).cos())),
        Surf::Plane { .. } => (f64::INFINITY, 0.0),
        _ => (size / 100.0, 0.02),
    };
    let over = 0.02 + sag * 1.5;
    let (lo, hi) = if h > 0.0 { (-over, h) } else { (h, over) };
    // Punkt und Normale der Fläche zu einer Stelle der Skizze.
    let place = |p: V2| -> Option<(V3, V3)> {
        let q = fr.at(p);
        if let Some((o, a, r, n, k)) = wrap {
            let v = sub(q, o);
            let w = dot(v, cross(a, n)) / r;
            let d = spin(n, a, w);
            return Some((mad(mad(o, a, dot(v, a)), d, r), mul(d, k)));
        }
        let n = fr.n();
        let mut hit: Option<(f64, usize, V3)> = None;
        for d in [n, mul(n, -1.0)] {
            let from = mad(q, d, -far);
            for i in &tris {
                // Nur von vorn sichtbare Seiten zählen.
                if dot(s.tri_normal(*i), d) < -1e-6 {
                    if let Some(t) = ray_tri(from, d, s.tri(*i)) {
                        let k = (t - far).abs();
                        if hit.as_ref().is_none_or(|h| k < h.0) {
                            hit = Some((k, *i, mad(from, d, t)));
                        }
                    }
                }
            }
        }
        hit.map(|(_, i, p)| (p, s.normal_at(i, p)))
    };
    let mut parts = vec![];
    for (k, r) in list.iter().enumerate() {
        let mut p: Vec<V2> = r.loops().flat_map(|l| l.pts.iter().copied()).collect();
        let mut t = r.fill();
        refine(&mut p, &mut t, step)?;
        if let Some((.., r, _, _)) = wrap.map(|w| (w.0, w.1, w.2, w.3, w.4)) {
            let u: Vec<f64> = p.iter().filter_map(|p| wrap.map(|w| dot(sub(fr.at(*p), w.0), cross(w.1, w.3)))).collect();
            let (a, b) = u.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |x, v| (x.0.min(*v), x.1.max(*v)));
            if b - a >= TAU * r * 0.999 {
                return Err(Error::Size);
            }
        }
        let at: Vec<(V3, V3)> = p.iter().map(|p| place(*p)).collect::<Option<_>>().ok_or(Error::Outside)?;
        let mut b = Builder::default();
        let name = |part| Name { feat, part: part + k as u32 * 4, copy: 0 };
        let moved = |d: f64| match (surf, wrap.map(|w| w.4)) {
            (Surf::Plane { n, d: e }, _) => Surf::Plane { n, d: e + d * dot(n, at[0].1).signum() },
            (Surf::Cylinder { o, a, r }, Some(k)) => Surf::Cylinder { o, a, r: r + d * k },
            _ => Surf::Free,
        };
        let ids = [b.face(name(make::START), moved(lo)), b.face(name(make::END), moved(hi)), b.face(name(3), Surf::Free)];
        let m = at.len() as u32;
        for d in [lo, hi] {
            at.iter().for_each(|(p, n)| _ = b.vert(mad(*p, *n, d)));
        }
        for [x, y, z] in &t {
            b.tri(ids[0], *x, *z, *y);
            b.tri(ids[1], x + m, y + m, z + m);
        }
        for l in rim(&t) {
            for i in 0..l.len() {
                let (x, y) = (l[i], l[(i + 1) % l.len()]);
                b.quad(ids[2], x, y, y + m, x + m);
            }
        }
        parts.push(Arc::new(b.done().map_err(|_| Error::Outside)?));
    }
    boolean(s, &unite(&parts)?, if h > 0.0 { Op::Join } else { Op::Cut })
}

/// Schneidet eine Ecke im Abstand `a` auf ihren Kanten ab.
pub fn corner(s: &Solid, at: V3, a: f64, feat: u32) -> Result<Solid, Error> {
    if a <= 1e-6 {
        return Err(Error::Size);
    }
    let mut ends: BTreeMap<u32, Vec<Vec<V3>>> = BTreeMap::new();
    for e in s.edges().iter().filter(|e| !e.closed) {
        let p = s.edge_pts(e);
        ends.entry(e.pts[0]).or_default().push(p.clone());
        ends.entry(e.pts[e.pts.len() - 1]).or_default().push(p.into_iter().rev().collect());
    }
    let (v, list) = ends.iter().filter(|x| x.1.len() > 2).min_by(|x, y| dist(s.verts[*x.0 as usize], at).total_cmp(&dist(s.verts[*y.0 as usize], at))).ok_or(Error::Pick)?;
    let p = s.verts[*v as usize];
    let pts: Vec<V3> = list
        .iter()
        .map(|l| {
            let mut left = a;
            for w in l.windows(2) {
                let d = dist(w[0], w[1]);
                if left <= d {
                    return Ok(lerp(w[0], w[1], left / d));
                }
                left -= d;
            }
            Err(Error::FilletSize)
        })
        .collect::<Result<_, _>>()?;
    let mid = mul(pts.iter().fold([0.0; 3], |s, p| add(s, *p)), 1.0 / pts.len() as f64);
    let mut n = [0.0; 3];
    for i in 0..pts.len() {
        for j in 0..i {
            let c = cross(sub(pts[i], mid), sub(pts[j], mid));
            n = add(n, if dot(c, sub(p, mid)) < 0.0 { mul(c, -1.0) } else { c });
        }
    }
    if len(n) < 1e-12 || dot(unit(n), sub(p, mid)) < 1e-6 {
        return Err(Error::Pick);
    }
    let fr = Frame::on(mid, n);
    let r = pts.iter().chain([&p]).map(|q| len2(fr.to2(*q))).fold(0.0, f64::max) * 1.01;
    let name = Name { feat, part: 1, copy: 0 };
    let region = Region::new(Loop::polygon(vec![[-r, -r], [r, -r], [r, r], [-r, r]]), vec![]);
    let mut t = make::prism(&region, &fr, [0.0, fr.height(p) * 1.01], 0.0, feat)?;
    t.faces.iter_mut().for_each(|f| f.name = name);
    let out = boolean(s, &t, Op::Cut)?;
    if out.mass().volume >= s.mass().volume - 1e-9 { Err(Error::Pick) } else { Ok(out) }
}

/// Flächen, die eine Wand der Dicke `t` nach innen nicht überstehen: Rundungen mit kleinerem Radius.
pub fn small_rounds(s: &Solid, t: f64) -> Vec<u32> {
    let seen: HashSet<u32> = s.of.iter().copied().collect();
    seen.into_iter()
        .filter(|f| {
            let (o, r) = match s.faces[*f as usize].surf {
                Surf::Cylinder { r, .. } | Surf::Sphere { r, .. } | Surf::Torus { small: r, .. } => (s.of.iter().position(|x| x == f), r),
                _ => return false,
            };
            // Nur wo das Material auf der Seite der Mitte liegt, wird die Rundung nach innen kleiner.
            let Some(i) = o else { return false };
            let out = s.faces[*f as usize].surf.dist(s.tri(i)[0]).is_some_and(|d| dot(d.1, s.tri_normal(i)) > 0.0);
            if t > 0.0 { out && r <= t + 1e-6 } else { !out && r <= -t + 1e-6 }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blend::{Cut, blend};
    use crate::make::{Prim, primitive};

    fn near(a: f64, b: f64, tol: f64) {
        assert!((a - b).abs() <= tol * b.abs().max(1e-9), "{a} statt {b}");
    }
    fn cube() -> Solid {
        primitive(Prim::Box, [20.0, 20.0, 20.0], &Frame::XY, 1).unwrap()
    }
    fn new(s: &Solid, feat: u32) -> Vec<u32> {
        (0..s.faces.len() as u32).filter(|f| s.faces[*f as usize].name.feat == feat).collect()
    }
    fn top(s: &Solid) -> u32 {
        (0..s.faces.len() as u32).find(|f| matches!(s.faces[*f as usize].surf, Surf::Plane { n, .. } if n[2] > 0.99)).unwrap()
    }

    #[test]
    fn deletes_and_heals() {
        let s = cube();
        let all: Vec<usize> = (0..12).collect();
        for cut in [Cut::Round(3.0), Cut::Flat(2.0, 2.0)] {
            let r = blend(&s, &[0, 5], cut, 2).unwrap();
            let b = delete(&r, &new(&r, 2)).unwrap();
            near(b.mass().volume, 8000.0, 1e-9);
            assert_eq!(b.faces.len(), 6);
        }
        let r = blend(&s, &all, Cut::Round(3.0), 2).unwrap();
        near(delete(&r, &new(&r, 2)).unwrap().mass().volume, 8000.0, 1e-9);
        // Bohrung, Zapfen und gerundeter Zylinderrand.
        let rod = primitive(Prim::Cylinder, [6.0, 30.0, 0.0], &Frame::XY, 3).unwrap();
        for op in [Op::Cut, Op::Join] {
            let h = boolean(&s, &rod, op).unwrap();
            let b = delete(&h, &new(&h, 3)).unwrap();
            near(b.mass().volume, 8000.0, 1e-9);
            assert_eq!(b.faces.len(), 6);
        }
        let c = primitive(Prim::Cylinder, [20.0, 10.0, 0.0], &Frame::XY, 1).unwrap();
        let e = c.edges().iter().position(|e| c.edge_pts(e)[0][2] > 9.0).unwrap();
        let r = blend(&c, &[e], Cut::Round(2.0), 2).unwrap();
        let b = delete(&r, &new(&r, 2)).unwrap();
        near(b.mass().volume, c.mass().volume, 1e-6);
        assert_eq!(b.faces.len(), 3);
    }
    #[test]
    fn splits_faces() {
        let s = cube();
        let by = slab(&Frame::YZ, 100.0, [0.0, 100.0], Name::default());
        let r = split(&s, &[top(&s)], &by, 7).unwrap();
        near(r.mass().volume, 8000.0, 1e-9);
        assert_eq!(r.faces.len(), 7);
        let k = new(&r, 1).into_iter().find(|f| r.faces[*f as usize].tag != 0).unwrap();
        near(r.face_area(k), 200.0, 1e-9);
        // Die Teilfläche lässt sich allein hochziehen und bleibt nach weiteren Schritten eigen.
        let up = prim_up(&r, k);
        near(up.mass().volume, 8000.0 + 1000.0, 1e-9);
        let far = primitive(Prim::Box, [1.0, 1.0, 1.0], &Frame::XY.shifted(-0.5), 9).unwrap();
        assert_eq!(boolean(&r, &far, Op::Cut).unwrap().faces.iter().filter(|f| f.tag != 0).count(), 1);
    }
    fn prim_up(r: &Solid, k: u32) -> Solid {
        crate::offset::pull(r, &[k], 5.0, 8).unwrap()
    }
    #[test]
    fn domes_and_corners() {
        let c = primitive(Prim::Cylinder, [20.0, 10.0, 0.0], &Frame::XY, 1).unwrap();
        let cap = |h: f64| PI * h * h * (3.0 * (100.0 + h * h) / (2.0 * h) - h) / 3.0;
        for h in [4.0, -4.0] {
            let d = dome(&c, top(&c), h, 2).unwrap();
            near((d.mass().volume - c.mass().volume).abs(), cap(4.0), 5e-3);
            assert!(d.faces.iter().any(|f| matches!(f.surf, Surf::Sphere { .. })));
        }
        let s = cube();
        let d = dome(&s, top(&s), 6.0, 2).unwrap();
        near(d.bounds().max[2], 26.0, 1e-9);
        let k = corner(&s, [10.0, 10.0, 20.0], 6.0, 2).unwrap();
        near(k.mass().volume, 8000.0 - 36.0, 1e-9);
        assert_eq!(k.faces.len(), 7);
        assert!(corner(&s, [10.0, 10.0, 20.0], 25.0, 2).is_err());
    }
    #[test]
    fn embosses_round_faces() {
        let c = primitive(Prim::Cylinder, [30.0, 40.0, 0.0], &Frame::XY, 1).unwrap();
        let f = (0..c.faces.len() as u32).find(|f| c.faces[*f as usize].surf.axis().is_some()).unwrap();
        let r = Region::new(Loop::polygon(vec![[-10.0, 10.0], [10.0, 10.0], [10.0, 20.0], [-10.0, 20.0]]), vec![Loop::circle([0.0, 15.0], 3.0, 9)]);
        let area = 200.0 - PI * 9.0;
        for h in [1.0, -1.0] {
            let e = emboss(&c, f, std::slice::from_ref(&r), &Frame::XZ.shifted(20.0), h, 5).unwrap();
            // Aufgewickelte Fläche mal Höhe am mittleren Radius.
            near((e.mass().volume - c.mass().volume).abs(), area * (1.0 + h / 30.0), 2e-2);
        }
        let ball = primitive(Prim::Sphere, [30.0, 0.0, 0.0], &Frame::XY, 1).unwrap();
        let r = Region::new(Loop::circle([0.0; 2], 5.0, 0), vec![]);
        let e = emboss(&ball, 0, std::slice::from_ref(&r), &Frame::XY.shifted(15.0), 1.0, 5).unwrap();
        near(e.bounds().max[2], 16.0, 1e-2);
        let r = Region::new(Loop::circle([0.0; 2], 16.0, 0), vec![]);
        assert_eq!(emboss(&ball, 0, &[r], &Frame::XY, 1.0, 5).unwrap_err(), Error::Outside);
    }
}
