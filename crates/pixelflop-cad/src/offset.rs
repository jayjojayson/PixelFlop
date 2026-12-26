//! Aushöhlen, Flächen verschieben und Formschräge: Die Ecken wandern, bis sie wieder auf allen Flächen liegen.

use crate::Error;
use crate::math::*;
use crate::solid::{Face, Name, Op, Solid, Surf, boolean};
use manifold_rust::linalg::Vec2;
use std::collections::HashMap;
use std::sync::Arc;

/// Neue Lage einer Fläche: `(n + k·a) · x` steigt um `d`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shift {
    Stay,
    By(f64),
    /// Um den Winkel (als Tangens) gegen die Richtung `a` geneigt, fest auf Höhe von `o`.
    Tilt { o: V3, a: V3, k: f64 },
    /// Auf eine andere Ebene `n · p = d`.
    Onto { n: V3, d: f64 },
}

/// Verschiebt Flächen. Die Form der übrigen bleibt, sie werden nur länger oder kürzer.
pub fn shift_faces(s: &Solid, shift: &dyn Fn(u32) -> Shift) -> Result<Solid, Error> {
    let o = slide(s, shift)?;
    o.check().map_err(|_| Error::Thickness)?;
    let v = o.mass().volume;
    if v <= 1e-9 {
        return Err(Error::Thickness);
    }
    Ok(o)
}
/// Dasselbe für offene Flächen, ohne Prüfung auf ein geschlossenes Netz.
pub fn slide(s: &Solid, shift: &dyn Fn(u32) -> Shift) -> Result<Solid, Error> {
    // Je Ecke die beteiligten Flächen mit ihrer Normale.
    let mut at: Vec<Vec<(u32, V3)>> = vec![vec![]; s.verts.len()];
    for (i, t) in s.tris.iter().enumerate() {
        let [a, b, c] = s.tri(i);
        let n = cross(sub(b, a), sub(c, a));
        for v in t {
            let l = &mut at[*v as usize];
            match l.iter_mut().find(|x| x.0 == s.of[i]) {
                Some(x) => x.1 = add(x.1, n),
                None => l.push((s.of[i], n)),
            }
        }
    }
    let mut o = s.clone();
    for (v, list) in at.iter().enumerate() {
        let p = s.verts[v];
        let mut rows: Vec<(V3, f64, bool)> = list
            .iter()
            .map(|(f, n)| {
                let n = match s.faces[*f as usize].dist(p) {
                    Some((_, g)) if len(g) > 0.5 => mul(g, if dot(g, *n) < 0.0 { -1.0 } else { 1.0 }),
                    _ => unit(*n),
                };
                match shift(*f) {
                    Shift::Stay => (n, dot(n, p), false),
                    Shift::By(d) => (n, dot(n, p) + d, true),
                    Shift::Tilt { o, a, k } => (mad(n, a, k), dot(n, p) + k * dot(a, o), true),
                    Shift::Onto { n, d } => (n, d, true),
                }
            })
            .collect();
        // Bewegte Flächen zuerst: Glatt anschließende Nachbarn ziehen mit.
        rows.sort_by_key(|r| !r.2);
        // Kleinste Bewegung: vom alten Ort aus lösen.
        let rel: Vec<(V3, f64)> = rows.iter().map(|(n, d, _)| (*n, d - dot(*n, p))).collect();
        o.verts[v] = add(p, meet(&rel));
    }
    for (f, face) in o.faces.iter_mut().enumerate() {
        let by = shift(f as u32);
        face.patch = match (by, face.patch.take()) {
            (Shift::Stay, p) => p,
            (Shift::By(d), Some(p)) => s.of.iter().position(|x| *x == f as u32).and_then(|i| {
                let [a, b, c] = s.tri(i);
                let sign = if dot(p.dist(mul(add(add(a, b), c), 1.0 / 3.0)).1, s.tri_normal(i)) < 0.0 { -1.0 } else { 1.0 };
                p.offset(d * sign).map(Arc::new)
            }),
            _ => None,
        };
        face.surf = moved(s, f as u32, face, by);
    }
    refill(s, &mut o)?;
    Ok(o)
}
fn moved(s: &Solid, f: u32, face: &Face, by: Shift) -> Surf {
    let Some(i) = s.of.iter().position(|x| *x == f) else { return face.surf };
    let p = s.tri(i)[0];
    let sign = face.surf.dist(p).map_or(1.0, |(_, g)| if dot(g, s.tri_normal(i)) < 0.0 { -1.0 } else { 1.0 });
    match (by, face.surf) {
        (Shift::Stay, x) => x,
        (Shift::By(d), Surf::Plane { n, d: e }) => Surf::Plane { n, d: e + d * sign },
        (Shift::By(d), Surf::Cylinder { o, a, r }) => Surf::Cylinder { o, a, r: r + d * sign },
        (Shift::By(d), Surf::Sphere { c, r }) => Surf::Sphere { c, r: r + d * sign },
        (Shift::By(d), Surf::Torus { c, a, big, small }) => Surf::Torus { c, a, big, small: small + d * sign },
        (Shift::By(d), Surf::Cone { o, a, k }) => {
            // Der Mantel liegt auf einer Seite der Spitze.
            let up = dot(sub(p, o), a).signum();
            Surf::Cone { o: mad(o, a, -up * d * sign * (1.0 + k * k).sqrt() / k), a, k }
        }
        (Shift::Tilt { o, a, k }, Surf::Plane { n, d }) => {
            let m = mad(mul(n, sign), a, k);
            let l = len(m);
            Surf::Plane { n: mul(m, 1.0 / l), d: (d * sign + k * dot(a, o)) / l }
        }
        (Shift::Tilt { o, a, k }, Surf::Cylinder { o: c, a: b, r }) if len(cross(a, b)) < 1e-9 && k != 0.0 => {
            // Radius r − sign·k·h wird bei h = r/(sign·k) null.
            let base = mad(c, a, dot(sub(o, c), a));
            Surf::Cone { o: mad(base, a, r / (sign * k)), a, k: k.abs() }
        }
        (Shift::Onto { n, d }, _) => Surf::Plane { n, d },
        _ => Surf::Free,
    }
}
/// Füllt ebene Flächen neu aus und prüft, dass sich keine umgestülpt hat.
fn refill(old: &Solid, s: &mut Solid) -> Result<(), Error> {
    let mut tris: Vec<Vec<[u32; 3]>> = vec![vec![]; s.faces.len()];
    s.tris.iter().zip(&s.of).for_each(|(t, f)| tris[*f as usize].push(*t));
    let normal = |v: &[V3], t: &[u32; 3]| {
        let [a, b, c] = t.map(|i| v[i as usize]);
        cross(sub(b, a), sub(c, a))
    };
    let (mut out, mut of) = (vec![], vec![]);
    for (f, list) in tris.iter().enumerate() {
        let Surf::Plane { n, .. } = s.faces[f].surf else {
            for t in list {
                let (a, b) = (normal(&old.verts, t), normal(&s.verts, t));
                if dot(unit(a), unit(b)) < 0.2 && len(a) > 1e-9 && len(b) > 1e-9 {
                    return Err(Error::Thickness);
                }
            }
            out.extend(list);
            of.extend(vec![f as u32; list.len()]);
            continue;
        };
        let n = if dot(n, list.iter().fold([0.0; 3], |v, t| add(v, normal(&old.verts, t)))) < 0.0 { mul(n, -1.0) } else { n };
        let frame = Frame::on([0.0; 3], n);
        let loops = rim(list);
        let flat: Vec<Vec<Vec2>> = loops.iter().map(|l| l.iter().map(|v| frame.to2(s.verts[*v as usize])).map(|p| Vec2::new(p[0], p[1])).collect()).collect();
        let area = |v: &[V3], l: &[u32]| crate::make::area2(&l.iter().map(|i| frame.to2(v[*i as usize])).collect::<Vec<_>>());
        for l in &loops {
            let (a, b) = (area(&old.verts, l), area(&s.verts, l));
            if a * b <= 0.0 && a.abs() > 1e-9 {
                return Err(Error::Thickness);
            }
        }
        // Dreht eine Randstrecke um, hat sich der Rand überschlagen.
        for l in &loops {
            for i in 0..l.len() {
                let (a, b) = (l[i] as usize, l[(i + 1) % l.len()] as usize);
                if dot(unit(sub(old.verts[b], old.verts[a])), unit(sub(s.verts[b], s.verts[a]))) < -0.5 {
                    return Err(Error::Thickness);
                }
            }
        }
        let ids: Vec<u32> = loops.concat();
        let new = manifold_rust::polygon::triangulate(&flat, -1.0, true);
        let want: f64 = loops.iter().map(|l| area(&s.verts, l)).sum();
        let new: Vec<[u32; 3]> = new.into_iter().map(|t| [ids[t.x as usize], ids[t.y as usize], ids[t.z as usize]]).collect();
        let got: f64 = new.iter().map(|t| area(&s.verts, t).abs()).sum();
        if (got - want).abs() > 1e-4 * want.abs().max(1e-3) {
            return Err(Error::Thickness);
        }
        of.extend(vec![f as u32; new.len()]);
        out.extend(new);
    }
    (s.tris, s.of) = (out, of);
    Ok(())
}
/// Ränder einer Fläche als Eckenfolgen.
pub fn rim(list: &[[u32; 3]]) -> Vec<Vec<u32>> {
    let mut half: HashMap<(u32, u32), ()> = HashMap::new();
    for t in list {
        (0..3).for_each(|k| _ = half.insert((t[k], t[(k + 1) % 3]), ()));
    }
    let mut next: HashMap<u32, Vec<u32>> = HashMap::new();
    let mut order = vec![];
    for t in list {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            if !half.contains_key(&(b, a)) {
                next.entry(a).or_default().push(b);
                order.push(a);
            }
        }
    }
    let mut out = vec![];
    for s in order {
        let mut l = vec![];
        let mut at = s;
        while let Some(n) = next.get_mut(&at).and_then(Vec::pop) {
            l.push(at);
            at = n;
            if at == s {
                break;
            }
        }
        if l.len() > 2 {
            out.push(l);
        }
    }
    out
}

/// Zieht ebene Flächen gerade heraus oder drückt sie hinein, auch wenn ihre Nachbarn in derselben Ebene liegen.
pub fn pull(s: &Solid, faces: &[u32], d: f64, feat: u32) -> Result<Solid, Error> {
    let mut b = crate::solid::Builder::default();
    for f in faces {
        let Surf::Plane { .. } = s.faces[*f as usize].surf else { return Err(Error::NotFlat) };
        let (_, n) = s.face_point(*f).ok_or(Error::NoFace)?;
        let list: Vec<[u32; 3]> = (0..s.tris.len()).filter(|i| s.of[*i] == *f).map(|i| s.tris[i]).collect();
        let name = |part| Name { feat, part, copy: *f };
        let at = |v: u32, h: f64| mad(s.verts[v as usize], n, h);
        let mut ids: HashMap<u32, [u32; 2]> = HashMap::new();
        for v in list.iter().flatten() {
            if !ids.contains_key(v) {
                ids.insert(*v, [b.vert(at(*v, 0.0)), b.vert(at(*v, d))]);
            }
        }
        let p = s.verts[list[0][0] as usize];
        let (low, up) = (b.face(name(crate::make::START), Surf::plane(p, mul(n, -d.signum()))), b.face(name(crate::make::END), Surf::plane(mad(p, n, d), mul(n, d.signum()))));
        for t in &list {
            let [x, y, z] = t.map(|v| ids[&v]);
            b.tri(low, x[0], z[0], y[0]);
            b.tri(up, x[1], y[1], z[1]);
        }
        let mut k = 0;
        for l in rim(&list) {
            for i in 0..l.len() {
                let (u, v) = (l[i], l[(i + 1) % l.len()]);
                let side = b.face(name(crate::make::SIDE + k), Surf::plane(at(u, 0.0), cross(sub(at(v, 0.0), at(u, 0.0)), n)));
                k += 1;
                let (u, v) = (ids[&u], ids[&v]);
                b.quad(side, u[0], v[0], v[1], u[1]);
            }
        }
    }
    let mut t = b.done()?;
    // Ebenen der Seiten zeigen nach außen, auch beim Hineindrücken.
    for f in 0..t.faces.len() {
        if let (Surf::Plane { n, d }, Some(i)) = (t.faces[f].surf, t.of.iter().position(|x| *x == f as u32)) {
            if dot(n, t.tri_normal(i)) < 0.0 {
                t.faces[f].surf = Surf::Plane { n: mul(n, -1.0), d: -d };
            }
        }
    }
    boolean(s, &t, if d > 0.0 { Op::Join } else { Op::Cut })
}

/// Höhlt aus. `open` bleiben offen, positive Dicke liegt innen, negative außen.
pub fn shell(s: &Solid, open: &[u32], t: f64, feat: u32) -> Result<Solid, Error> {
    if t.abs() < 1e-4 {
        return Err(Error::Size);
    }
    let name = |s: &mut Solid| s.faces.iter_mut().for_each(|f| f.name = Name { feat, part: crate::make::SIDE + f.name.part, copy: f.name.copy.wrapping_mul(256).wrapping_add(f.name.feat) });
    let lid = t.abs().max(1.0);
    if t > 0.0 {
        // Offene Seiten des Hohlraums ragen heraus, damit der Schnitt sauber wird.
        // Rundungen, die kleiner sind als die Wand, verschwinden innen: Dort bleibt eine scharfe Kante.
        let (core, open) = sharp(s, open, t)?;
        let mut hole = shift_faces(&core, &|f| Shift::By(if open.contains(&f) { lid } else { -t })).or_else(|e| inner(&core, &open, t, lid, feat).ok_or(e))?;
        name(&mut hole);
        if hole.mass().volume >= s.mass().volume + 1e-9 && open.is_empty() {
            return Err(Error::Thickness);
        }
        return boolean(s, &hole, Op::Cut);
    }
    let (core, there) = sharp(s, open, t)?;
    let mut out = shift_faces(&core, &|f| if there.contains(&f) { Shift::Stay } else { Shift::By(-t) })?;
    name(&mut out);
    let hole = if open.is_empty() { s.clone() } else { shift_faces(s, &|f| if open.contains(&f) { Shift::By(lid) } else { Shift::Stay })? };
    boolean(&out, &hole, Op::Cut)
}

/// Hohlraum für Körper mit freien Seiten: Deren Punkte liegen oft dichter an Boden und Deckel, als die Wand dick ist.
/// Deshalb bleiben ebene Flächen am äußeren Ende erst stehen und werden danach gerade abgeschnitten.
fn inner(s: &Solid, open: &[u32], t: f64, lid: f64, feat: u32) -> Option<Solid> {
    let size = len(s.bounds().size());
    let mut cut: HashMap<u32, (V3, V3)> = HashMap::new();
    for f in 0..s.faces.len() as u32 {
        if let (Surf::Plane { .. }, false) = (s.faces[f as usize].surf, open.contains(&f)) {
            let (p, n) = s.face_point(f)?;
            if s.verts.iter().all(|v| dot(sub(*v, p), n) < size * 1e-6) {
                cut.insert(f, (p, n));
            }
        }
    }
    if cut.is_empty() {
        return None;
    }
    let mut r = shift_faces(s, &|f| if cut.contains_key(&f) { Shift::Stay } else { Shift::By(if open.contains(&f) { lid } else { -t }) }).ok()?;
    let mut order: Vec<&u32> = cut.keys().collect();
    order.sort_unstable();
    for f in order {
        let (p, n) = cut[f];
        let keep = crate::make::slab(&Frame::on(mad(p, n, -t), n), size * 2.0 + lid, [-size * 2.0 - lid, 0.0], Name { feat, part: *f, copy: 0 });
        r = boolean(&r, &keep, Op::Intersect).ok()?;
    }
    (!r.is_empty()).then_some(r)
}

/// Körper ohne die Rundungen, die eine Wand der Dicke `t` nicht überstehen, und die offenen Flächen darin.
fn sharp(s: &Solid, open: &[u32], t: f64) -> Result<(Solid, Vec<u32>), Error> {
    let small: Vec<u32> = crate::faces::small_rounds(s, t).into_iter().filter(|f| !open.contains(f)).collect();
    if small.is_empty() {
        return Ok((s.clone(), open.to_vec()));
    }
    let core = crate::faces::delete(s, &small).map_err(|_| Error::ShellRound)?;
    let open = open.iter().filter_map(|f| crate::refs::FaceRef::to(Default::default(), s, *f)).map(|r| r.find(&core)).collect::<Result<_, _>>()?;
    Ok((core, open))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blend::{Cut, blend};
    use crate::make::*;

    fn near(a: f64, b: f64, tol: f64) {
        assert!((a - b).abs() <= tol * b.abs(), "{a} statt {b}");
    }
    fn face(s: &Solid, n: V3) -> u32 {
        (0..s.faces.len() as u32).find(|f| matches!(s.faces[*f as usize].surf, Surf::Plane { n: m, .. } if dist(n, m) < 1e-6)).unwrap()
    }
    #[test]
    fn shells() {
        let s = primitive(Prim::Box, [20.0, 30.0, 10.0], &Frame::XY, 1).unwrap();
        let top = face(&s, [0.0, 0.0, 1.0]);
        near(shell(&s, &[top], 2.0, 2).unwrap().mass().volume, 6000.0 - 16.0 * 26.0 * 8.0, 1e-9);
        near(shell(&s, &[], 2.0, 2).unwrap().mass().volume, 6000.0 - 16.0 * 26.0 * 6.0, 1e-9);
        near(shell(&s, &[top], -2.0, 2).unwrap().mass().volume, 24.0 * 34.0 * 12.0 - 6000.0, 1e-9);
        assert_eq!(shell(&s, &[top], 11.0, 2).unwrap_err(), Error::Thickness);
        // Gerundete Dose mit Loch im Boden.
        let up: Vec<usize> = (0..12).filter(|e| { let p = s.edge_pts(&s.edges()[*e]); (p[0][2] - p[1][2]).abs() > 1.0 }).collect();
        let r = blend(&s, &up, Cut::Round(5.0), 3).unwrap();
        let v = shell(&r, &[face(&r, [0.0, 0.0, 1.0])], 2.0, 4).unwrap();
        let area = |a: f64, b: f64, r: f64| a * b - (4.0 - PI) * r * r;
        near(v.mass().volume, area(20.0, 30.0, 5.0) * 10.0 - area(16.0, 26.0, 3.0) * 8.0, 2e-3);
        // Wand dicker als die Rundung: innen scharfe Ecken.
        let v = shell(&r, &[face(&r, [0.0, 0.0, 1.0])], 6.0, 4).unwrap();
        near(v.mass().volume, area(20.0, 30.0, 5.0) * 10.0 - 8.0 * 18.0 * 4.0, 2e-3);
        let all = blend(&s, &(0..12).collect::<Vec<_>>(), Cut::Round(1.5), 3).unwrap();
        near(all.mass().volume - shell(&all, &[], 2.0, 4).unwrap().mass().volume, 16.0 * 26.0 * 6.0, 1e-6);
    }
    #[test]
    fn push_pull_and_draft() {
        let s = primitive(Prim::Box, [20.0, 20.0, 10.0], &Frame::XY, 1).unwrap();
        let hole = primitive(Prim::Cylinder, [6.0, 30.0, 0.0], &Frame::XY.shifted(-5.0), 2).unwrap();
        let s = boolean(&s, &hole, Op::Cut).unwrap();
        let top = face(&s, [0.0, 0.0, 1.0]);
        let a = shift_faces(&s, &|f| if f == top { Shift::By(5.0) } else { Shift::Stay }).unwrap();
        near(a.mass().volume, s.mass().volume * 1.5, 1e-9);
        let h = (0..s.faces.len() as u32).find(|f| s.faces[*f as usize].surf.axis().is_some()).unwrap();
        let a = shift_faces(&s, &|f| if f == h { Shift::By(1.0) } else { Shift::Stay }).unwrap();
        near(a.mass().volume, 4000.0 - PI * 4.0 * 10.0, 1e-3);
        assert!(matches!(a.faces[h as usize].surf, Surf::Cylinder { r, .. } if (r - 2.0).abs() < 1e-9));
        let k = 5f64.to_radians().tan();
        let flat = |f: u32| matches!(s.faces[f as usize].surf, Surf::Plane { n, .. } if n[2].abs() < 0.1);
        let d = shift_faces(&s, &|f| if flat(f) { Shift::Tilt { o: [0.0; 3], a: [0.0, 0.0, 1.0], k } } else { Shift::Stay }).unwrap();
        let w = 20.0 - 20.0 * k;
        near(d.mass().volume, 10.0 / 3.0 * (400.0 + w * w + 20.0 * w) - PI * 90.0, 1e-3);
        assert!(d.check().is_ok());
    }
}
