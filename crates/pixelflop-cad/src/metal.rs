//! Blechteile: Grundblech, Laschen, Biegen an einer Linie und die Abwicklung mit ihren Biegelinien.
//!
//! Ein Blech ist kein eigener Körpertyp. Die Abwicklung liest Dicke, Biegungen und Umriss aus dem fertigen Körper.
//! Deshalb lassen sich auch gebohrte, zugeschnittene und eingelesene Teile abwickeln.

use crate::Error;
use crate::make::{self, Loop, Region, Trace};
use crate::math::*;
use crate::offset::rim;
use crate::solid::{Builder, Face, Name, Op, Solid, Surf, boolean, ray_tri, unite};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

/// Wo eine Lasche an der Kante beginnt.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Seat {
    /// Außenmaß bleibt: Die Außenseite der Lasche liegt auf der alten Kante.
    #[default]
    Inside,
    /// Die Innenseite der Lasche liegt auf der alten Kante.
    Outside,
    /// Die Biegung beginnt an der Kante.
    Bend,
}

/// Strecke eines Linienzugs, bei Bögen mit Mitte und Radius.
#[derive(Clone, Debug)]
pub struct Piece {
    pub pts: Vec<V2>,
    pub arc: Option<(V2, f64)>,
}

/// Länge des Blechs in einer Biegung, gemessen an der ungedehnten Faser.
pub fn allowance(angle: f64, r: f64, t: f64, k: f64) -> f64 {
    angle.abs().to_radians() * (r + k * t)
}

/// Bogenpunkte um `c` von Winkel `a` bis `b`.
fn arc(c: V2, r: f64, a: f64, b: f64, out: f64) -> Vec<V2> {
    let n = ((segments(out) as f64 * (b - a).abs() / TAU).ceil() as usize).max(2);
    (0..=n).map(|i| polar(c, r, a + (b - a) * i as f64 / n as f64)).collect()
}

/// Querschnitt eines gebogenen Blechs entlang eines offenen Linienzugs. `side` 1 legt das Material links der Linie an, -1 rechts, 0 mittig.
pub fn strip(path: &[Piece], t: f64, r: f64, side: f64) -> Result<Region, Error> {
    if t <= 0.0 || r < 0.0 || path.is_empty() {
        return Err(Error::Size);
    }
    // Abstände der beiden Seiten von der Linie, nach links gezählt.
    let (left, right) = ((side + 1.0) / 2.0 * t, (side - 1.0) / 2.0 * t);
    let mut list: Vec<Piece> = vec![];
    for p in path {
        let mut p = p.clone();
        if let (Some(l), None) = (list.last_mut().filter(|l| l.arc.is_none()), p.arc) {
            let (a, c, b) = (l.pts[l.pts.len() - 2], p.pts[0], p.pts[1]);
            let (u, v) = (unit2(sub2(c, a)), unit2(sub2(b, c)));
            let w = cross2(u, v).atan2(dot2(u, v));
            if w.abs() > 1e-6 {
                if w.abs() > PI - 0.02 {
                    return Err(Error::PathBend);
                }
                // Der Innenradius gilt auf der Innenseite der Ecke.
                let rad = r + if w > 0.0 { left } else { -right };
                let cut = rad * (w.abs() / 2.0).tan();
                if cut > dist2(a, c) + 1e-9 || cut > dist2(c, b) + 1e-9 {
                    return Err(Error::PathBend);
                }
                let (s, e) = (mad2(c, u, -cut), mad2(c, v, cut));
                let m = mad2(s, perp(u), rad * w.signum());
                let a0 = angle2(sub2(s, m));
                let k = l.pts.len() - 1;
                l.pts[k] = s;
                p.pts[0] = e;
                if rad > 1e-9 {
                    list.push(Piece { pts: arc(m, rad, a0, a0 + w, r + t), arc: Some((m, rad)) });
                }
            }
        }
        list.push(p);
    }
    let shifted = |d: f64| -> Result<Vec<(V2, Trace)>, Error> {
        let mut out: Vec<(V2, Trace)> = vec![];
        for (i, p) in list.iter().enumerate() {
            let n = p.pts.len();
            // An glatten Übergängen teilen sich beide Stücke einen Punkt.
            let trace = match p.arc {
                Some((c, r)) => {
                    let ccw = cross2(sub2(p.pts[0], c), sub2(p.pts[1], c)) > 0.0;
                    let q = if ccw { r - d } else { r + d };
                    if q < -1e-9 {
                        return Err(Error::PathBend);
                    }
                    (Trace::Arc { c, r: q }, Some((c, q)))
                }
                None if n == 2 => (Trace::Line, None),
                None => (Trace::Free, None),
            };
            for k in 0..n {
                let q = match trace.1 {
                    Some((c, r)) => mad2(c, unit2(sub2(p.pts[k], c)), r),
                    None => {
                        let dir = |k: usize| unit2(sub2(p.pts[k + 1], p.pts[k]));
                        let (a, b) = (dir(k.saturating_sub(1).min(n - 2)), dir(k.min(n - 2)));
                        let m = add2(perp(a), perp(b));
                        mad2(p.pts[k], m, d / (1.0 + dot2(a, b)).max(0.05))
                    }
                };
                if let Some(l) = out.last_mut().filter(|l| dist2(l.0, q) < 1e-7) {
                    l.1 = trace.0;
                } else {
                    out.push((q, trace.0));
                }
            }
            _ = i;
        }
        Ok(out)
    };
    let (a, b) = (shifted(right)?, shifted(left)?);
    let mut l = Loop::default();
    let mut id = 0;
    let mut push = |l: &mut Loop, p: V2, t: Trace| {
        if l.src.last().is_none_or(|x| x.1 != t || t == Trace::Line) {
            id += 1;
        }
        l.pts.push(p);
        l.src.push((id, t));
    };
    let (na, nb) = (a.len(), b.len());
    for (i, x) in a.iter().enumerate() {
        push(&mut l, x.0, if i + 1 == na { Trace::Line } else { x.1 });
    }
    for i in (0..nb).rev() {
        push(&mut l, b[i].0, if i == 0 { Trace::Line } else { b[i - 1].1 });
    }
    if crossing(&[&l.pts]) {
        return Err(Error::PathBend);
    }
    Ok(Region::new(l, vec![]))
}
fn mad2(a: V2, b: V2, k: f64) -> V2 {
    add2(a, mul2(b, k))
}
/// Schneiden sich Strecken der Ränder?
fn crossing(loops: &[&Vec<V2>]) -> bool {
    let mut s: Vec<(V2, V2)> = loops.iter().flat_map(|l| (0..l.len()).map(|i| (l[i], l[(i + 1) % l.len()]))).collect();
    s.iter_mut().filter(|s| s.0[0] > s.1[0]).for_each(|s| std::mem::swap(&mut s.0, &mut s.1));
    s.sort_by(|a, b| a.0[0].total_cmp(&b.0[0]));
    let side = |a: V2, b: V2, p: V2| cross2(unit2(sub2(b, a)), sub2(p, a));
    (0..s.len()).any(|i| {
        let (a, b) = s[i];
        s[i + 1..].iter().take_while(|t| t.0[0] < b[0] - 1e-6).any(|(c, d)| {
            let (e, f, g, h) = (side(a, b, *c), side(a, b, *d), side(*c, *d, a), side(*c, *d, b));
            e * f < 0.0 && g * h < 0.0 && [e, f, g, h].iter().all(|v| v.abs() > 1e-5)
        })
    })
}

/// Dicke des Körpers hinter einem Punkt seiner Oberfläche.
fn through(s: &Solid, p: V3, n: V3) -> Option<f64> {
    let o = mad(p, n, -1e-6);
    (0..s.tris.len()).filter(|i| dot(s.tri_normal(*i), n) < -1e-3).filter_map(|i| ray_tri(o, mul(n, -1.0), s.tri(i))).min_by(f64::total_cmp).map(|d| d + 1e-6)
}
/// Blechdicke unter einer ebenen Fläche.
pub fn gauge(s: &Solid, f: u32) -> Result<f64, Error> {
    let Surf::Plane { n, .. } = s.faces[f as usize].surf else { return Err(Error::NotFlat) };
    let area = |i: usize| {
        let [a, b, c] = s.tri(i);
        len(cross(sub(b, a), sub(c, a)))
    };
    let i = (0..s.tris.len()).filter(|i| s.of[*i] == f).max_by(|a, b| area(*a).total_cmp(&area(*b))).ok_or(Error::NoFace)?;
    let [a, b, c] = s.tri(i);
    through(s, mul(add(add(a, b), c), 1.0 / 3.0), n).ok_or(Error::NotSheet)
}
/// Größte ebene Fläche, von der aus sich abwickeln lässt.
pub fn main_face(s: &Solid) -> Option<u32> {
    (0..s.faces.len() as u32).filter(|f| matches!(s.faces[*f as usize].surf, Surf::Plane { .. })).max_by(|a, b| s.face_area(*a).total_cmp(&s.face_area(*b)).then(b.cmp(a)))
}

/// Maße einer Lasche.
#[derive(Clone, Copy, Debug)]
pub struct Flange {
    /// Länge ab der Außenseite des Blechs.
    pub len: f64,
    pub angle: f64,
    pub r: f64,
    /// Abstand an beiden Enden der Kante.
    pub gap: [f64; 2],
    pub seat: Seat,
    /// Breite der Freischnitte neben einer schmaleren Lasche.
    pub relief: f64,
}
/// Eine Kante des Blechs: Rahmen mit x nach außen und y aus der Oberseite, Anfang und Ende entlang der Normalen, Dicke.
struct Rail {
    f: Frame,
    h: [f64; 2],
    t: f64,
    skin: u32,
}
fn rail(s: &Solid, e: usize) -> Result<Rail, Error> {
    let e = &s.edges()[e];
    let p = s.edge_pts(e);
    let (a, b) = (p[0], p[p.len() - 1]);
    let d = unit(sub(b, a));
    if e.closed || p.iter().any(|q| len(cross(sub(*q, a), d)) > 1e-5) {
        return Err(Error::SheetEdge);
    }
    let n = e.faces.map(|f| if let Surf::Plane { n, .. } = s.faces[f as usize].surf { Some(n) } else { None });
    let [Some(n0), Some(n1)] = n else { return Err(Error::SheetEdge) };
    if dot(n0, n1).abs() > 1e-3 || !e.convex {
        return Err(Error::SheetEdge);
    }
    let m = lerp(a, b, 0.5);
    let deep = |n: V3, o: V3| through(s, mad(m, o, -1e-4), n);
    let (t0, t1) = (deep(n0, n1).ok_or(Error::NotSheet)?, deep(n1, n0).ok_or(Error::NotSheet)?);
    let (skin, up, out, t) = if t0 <= t1 { (e.faces[0], n0, n1, t0) } else { (e.faces[1], n1, n0, t1) };
    let f = Frame { o: a, x: out, y: up };
    let l = f.height(b);
    // Die Stirnkante einer Ecke ist nur so lang wie das Blech dick ist.
    if t > l.abs() {
        return Err(Error::SheetEdge);
    }
    Ok(Rail { f, h: [l.min(0.0), l.max(0.0)], t, skin })
}
/// Setzt Laschen an Kanten eines Blechs. Ecken zwischen gewählten Kanten bleiben frei.
pub fn flange(s: &Solid, edges: &[usize], w: &Flange, feat: u32) -> Result<Solid, Error> {
    if w.r < 0.0 || w.relief < 0.0 || w.gap.iter().any(|g| *g < 0.0) || !(1.0..=180.0).contains(&w.angle) {
        return Err(if (1.0..=180.0).contains(&w.angle) { Error::Size } else { Error::Angle });
    }
    // Ganz ohne Radius gäbe es keine Biegung zum Abwickeln.
    let r = w.r.max(0.01);
    let a = w.angle.to_radians();
    let half = (a.min(PI / 2.0) / 2.0).tan();
    let rails = edges.iter().map(|e| rail(s, *e)).collect::<Result<Vec<_>, _>>()?;
    let mut cuts = vec![];
    let mut adds = vec![];
    for (i, x) in rails.iter().enumerate() {
        let t = x.t;
        let back = match w.seat {
            Seat::Inside => (r + t) * half,
            Seat::Outside => r * half,
            Seat::Bend => 0.0,
        };
        let long = w.len - (r + t) * half;
        if long < -1e-9 {
            return Err(Error::FlangeShort);
        }
        // Am Ende einer anderen gewählten Kante treffen sich zwei Laschen.
        let ends = x.h.map(|h| x.f.up([0.0; 2], h));
        let meet = ends.map(|p| {
            rails.iter().enumerate().find(|(j, y)| *j != i && y.skin == x.skin && y.h.iter().any(|h| dist(y.f.up([0.0; 2], *h), p) < 1e-5)).map(|(_, y)| {
                // Innenwinkel der Ecke aus den beiden Außenrichtungen.
                let c = dot(x.f.x, y.f.x).clamp(-1.0, 1.0);
                ((PI - c.acos()) / 2.0).tan().max(0.05)
            })
        });
        let n = x.f.n();
        let mut span = x.h;
        let mut room = x.h;
        for (k, dir) in [(0, 1.0), (1, -1.0)] {
            let g = w.gap[k];
            span[k] += dir * (g + meet[k].map_or(0.0, |m| if g > 0.0 { 0.0 } else { back / m }));
            room[k] += dir * if g > 0.0 { g } else { 0.0 };
        }
        if span[1] - span[0] < 1e-6 {
            return Err(Error::FlangeShort);
        }
        let slab = |x0: f64, h: [f64; 2]| make::prism(&Region::new(Loop::polygon(vec![[x0, -t - 1.0], [0.01, -t - 1.0], [0.01, 1.0], [x0, 1.0]]), vec![]), &x.f, h, 0.0, feat).map(Arc::new);
        if back > 1e-9 {
            cuts.push(slab(-back, room)?);
        }
        if w.relief > 0.0 {
            for (k, dir) in [(0, -1.0), (1, 1.0)] {
                if w.gap[k] > 1e-9 {
                    let far = room[k] + dir * w.relief.min(w.gap[k]);
                    cuts.push(slab(-back - t, [far.min(room[k]), far.max(room[k])])?);
                }
            }
        }
        let c = [-back, r];
        let part = |mut s: Solid, k: u32| {
            s.faces.iter_mut().for_each(|f| f.name.part += k << 16);
            s.faces.iter_mut().for_each(|f| f.name.copy = i as u32);
            Arc::new(s)
        };
        let (mut pts, inner) = (arc(c, r + t, -PI / 2.0, a - PI / 2.0, r + t), arc(c, r, -PI / 2.0, a - PI / 2.0, r + t));
        let k = pts.len();
        let mut src = vec![(1, Trace::Arc { c, r: r + t }); k - 1];
        src.push((2, Trace::Line));
        pts.extend(inner.iter().rev());
        src.extend(vec![(3, Trace::Arc { c, r }); k - 1]);
        src.push((4, Trace::Line));
        adds.push(part(make::prism(&Region::new(Loop { pts, src }, vec![]), &x.f, span, 0.0, feat)?, 1));
        if long > 1e-9 {
            let g = |p: V2| add(mul(x.f.x, p[0]), mul(x.f.y, p[1]));
            let f = Frame { o: x.f.at(inner[k - 1]), x: n, y: g([a.cos(), a.sin()]) };
            // Lehnt sich die Lasche nach innen, muss sie der Nachbarin auf Gehrung ausweichen.
            let lean = (-a.cos()).max(0.0) * long;
            let over = if w.angle > 90.0 { r * (1.0 - a.sin()) } else { 0.0 };
            let cut = meet.map(|m| m.map_or(0.0, |m| (lean - over).max(0.0) / m));
            let poly = vec![[span[0], 0.0], [span[1], 0.0], [span[1] - cut[1], long], [span[0] + cut[0], long]];
            if poly[2][0] - poly[3][0] < 1e-6 {
                return Err(Error::FlangeShort);
            }
            // Die Dicke liegt auf der Außenseite der Biegung.
            let out = g([a.sin(), -a.cos()]);
            let h = if dot(f.n(), out) > 0.0 { [0.0, t] } else { [-t, 0.0] };
            adds.push(part(make::prism(&Region::new(Loop::polygon(poly), vec![]), &f, h, 0.0, feat)?, 2));
        }
    }
    let mut base = s.clone();
    if !cuts.is_empty() {
        base = boolean(&base, &unite(&cuts)?, Op::Cut)?;
    }
    adds.insert(0, Arc::new(base));
    let r = unite(&adds)?;
    if r.parts() > s.parts() { Err(Error::FlangeShort) } else { Ok(r) }
}

/// Biegt das Blech an einer Geraden auf der Fläche `f`: Alles links der Richtung `d` klappt hoch, bei negativem Winkel nach unten.
pub fn fold(s: &Solid, face: u32, o: V3, d: V3, angle: f64, r: f64, k: f64, feat: u32) -> Result<Solid, Error> {
    let Surf::Plane { n, .. } = s.faces[face as usize].surf else { return Err(Error::NotFlat) };
    let t = gauge(s, face)?;
    let r = r.max(0.01);
    if angle.abs() < 0.5 || angle.abs() > 180.0 {
        return Err(Error::Angle);
    }
    let d = unit(sub(d, mul(n, dot(d, n))));
    let m = cross(n, d);
    let o = mad(o, n, -dot(sub(o, s.face_point(face).ok_or(Error::NoFace)?.0), n));
    let up = angle > 0.0;
    let f = Frame { o: if up { o } else { mad(o, n, -t) }, x: m, y: if up { n } else { mul(n, -1.0) } };
    let a = angle.abs().to_radians();
    let ba = allowance(angle, r, t, k);
    let cut = Name { feat, part: u32::MAX, copy: 0 };
    let at = |x: f64| Frame { o: f.at([x, 0.0]), x: f.y, y: cross(f.x, f.y) };
    let [rest, stay] = s.cut_plane(&at(-ba / 2.0), cut)?;
    let [away, band] = rest.cut_plane(&at(ba / 2.0), cut)?;
    if stay.is_empty() || away.is_empty() || band.is_empty() {
        return Err(Error::Nothing);
    }
    // In der Biegung darf nur das flache Blech liegen.
    if band.verts.iter().any(|p| !(-t - 1e-4..=1e-4).contains(&f.to2(*p)[1])) {
        return Err(Error::FoldPlace);
    }
    let c = [-ba / 2.0, r];
    let axis = f.n();
    let turned = Map::shift(mul(f.x, -ba)).then(&Map::turn(f.at(c), axis, a));
    if boolean(&stay, &away.mapped(&turned, |n| n), Op::Intersect)?.mass().volume > 1e-6 {
        return Err(Error::FoldHits);
    }
    // Das Netz bekommt an jedem Knick eine Kante und wird dann als Ganzes verformt, so bleibt es überall dicht.
    let count = ((segments(r + t) as f64 * a / TAU).ceil() as usize).max(2);
    let mut b = Builder::default();
    (b.verts, b.tris, b.of, b.faces) = (s.verts.clone(), s.tris.clone(), s.of.clone(), s.faces.clone());
    let mut x: Vec<f64> = b.verts.iter().map(|p| f.to2(*p)[0]).collect();
    for i in 0..=count {
        split(&mut b, &mut x, ba * (i as f64 / count as f64 - 0.5));
    }
    let mut ids: HashMap<(u32, u8), u32> = HashMap::new();
    for i in 0..b.tris.len() {
        let old = b.of[i];
        let mid = b.tris[i].iter().map(|v| x[*v as usize]).sum::<f64>() / 3.0;
        let zone = if mid < -ba / 2.0 { 0 } else if mid > ba / 2.0 { 2 } else { 1 };
        let face = &b.faces[old as usize];
        let along = matches!(face.surf, Surf::Plane { n, .. } if dot(n, axis).abs() > 0.999_999);
        if zone == 0 || along {
            continue;
        }
        let mut new = face.clone();
        if zone == 2 {
            new.surf = new.surf.map(&turned);
            new.patch = new.patch.map(|p| std::sync::Arc::new(p.mapped(&turned)));
        } else {
            let level = match new.surf {
                Surf::Plane { n, d } if dot(n, f.y).abs() > 0.999_999 => Some((d * dot(n, f.y).signum() - dot(f.o, f.y)).abs() < t / 2.0),
                _ => None,
            };
            (new.surf, new.patch) = (Surf::Free, None);
            if let Some(inner) = level {
                new = Face { name: Name { feat, part: 1 + u32::from(inner), copy: 0 }, surf: Surf::Cylinder { o: f.at(c), a: axis, r: if inner { r } else { r + t } }, tag: 0, patch: None };
            }
        }
        b.of[i] = *ids.entry((old, zone)).or_insert_with(|| {
            b.faces.push(new);
            b.faces.len() as u32 - 1
        });
    }
    for (p, x) in b.verts.iter_mut().zip(&x) {
        if *x >= ba / 2.0 - 1e-9 {
            *p = turned.at(*p);
        } else if *x > -ba / 2.0 {
            let (y, w) = (f.to2(*p)[1], (x + ba / 2.0) / ba * a);
            *p = f.up([c[0] + (r - y) * w.sin(), c[1] - (r - y) * w.cos()], f.height(*p));
        }
    }
    // Unbenutzte Flächen fallen weg.
    let mut to: HashMap<u32, u32> = HashMap::new();
    let mut faces = vec![];
    for i in &mut b.of {
        *i = *to.entry(*i).or_insert_with(|| {
            faces.push(b.faces[*i as usize].clone());
            faces.len() as u32 - 1
        });
    }
    Solid::from_parts(b.verts, b.tris, b.of, faces)
}
/// Zieht in alle Dreiecke, die über `at` hinweggehen, eine Kante ein. `x` ist die Lage jeder Ecke quer zur Biegung.
fn split(b: &mut Builder, x: &mut Vec<f64>, at: f64) {
    x.iter_mut().filter(|x| (**x - at).abs() < 1e-7).for_each(|x| *x = at);
    let mut made: HashMap<(u32, u32), u32> = HashMap::new();
    for i in 0..b.tris.len() {
        let t = b.tris[i];
        let side = t.map(|v| (x[v as usize] - at).partial_cmp(&0.0).map_or(0, |o| o as i32));
        if !(side.contains(&1) && side.contains(&-1)) {
            continue;
        }
        let mut cut = |b: &mut Builder, p: u32, q: u32| {
            *made.entry((p.min(q), p.max(q))).or_insert_with(|| {
                // Immer in derselben Richtung rechnen, damit beide Nachbarn dieselbe Ecke bekommen.
                let (p, q) = (p.min(q) as usize, p.max(q) as usize);
                x.push(at);
                b.vert(lerp(b.verts[p], b.verts[q], (at - x[p]) / (x[q] - x[p])))
            })
        };
        let f = b.of[i];
        // Die Ecke, die allein auf ihrer Seite liegt, kommt nach vorn, sonst die auf der Kante.
        let k = (0..3).find(|k| side[*k] == 0).or_else(|| (0..3).find(|k| side[*k] != side[(k + 1) % 3] && side[*k] != side[(k + 2) % 3])).unwrap_or(0);
        let [p, q, r] = [t[k], t[(k + 1) % 3], t[(k + 2) % 3]];
        if side[k] == 0 {
            let m = cut(b, q, r);
            b.tris[i] = [p, q, m];
            b.tri(f, p, m, r);
        } else {
            let (m, n) = (cut(b, p, q), cut(b, r, p));
            b.tris[i] = [p, m, n];
            b.quad(f, m, q, r, n);
        }
    }
}

/// Eine Biegung in der Abwicklung.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bend {
    /// Mittellinie.
    pub a: V2,
    pub b: V2,
    pub angle: f64,
    /// Innenradius.
    pub r: f64,
    /// Nach oben, gesehen auf die Seite, die in der Zeichnung vorn liegt.
    pub up: bool,
    /// Breite des Streifens, der gebogen wird.
    pub width: f64,
}
/// Flach ausgelegtes Blech.
#[derive(Clone, Debug, Default)]
pub struct Flat {
    pub region: Region,
    pub bends: Vec<Bend>,
    pub t: f64,
    /// Lage im Raum: Die gewählte Fläche bleibt, wo sie ist.
    pub frame: Option<Frame>,
}
impl Flat {
    pub fn size(&self) -> V2 {
        let b = Bounds::of(self.region.outer.pts.iter().map(|p| [p[0], p[1], 0.0]));
        [b.size()[0], b.size()[1]]
    }
    /// Alles, was geschnitten wird, in Millimetern.
    pub fn cut_length(&self) -> f64 {
        self.region.loops().map(|l| (0..l.pts.len()).map(|i| dist2(l.pts[i], l.pts[(i + 1) % l.pts.len()])).sum::<f64>()).sum()
    }
    pub fn solid(&self, feat: u32) -> Result<Solid, Error> {
        make::prism(&self.region, &self.frame.unwrap_or(Frame::XY), [-self.t, 0.0], 0.0, feat)
    }
}

/// Wickelt das Blech von einer ebenen Fläche aus ab. `k` ist die Lage der ungedehnten Faser, von innen gemessen als Anteil der Dicke.
pub fn unfold(s: &Solid, start: u32, k: f64) -> Result<Flat, Error> {
    let Surf::Plane { n, .. } = s.faces[start as usize].surf else { return Err(Error::NotFlat) };
    if !(0.0..=1.0).contains(&k) {
        return Err(Error::Size);
    }
    let t = gauge(s, start)?;
    let home = Frame::on(s.face_point(start).ok_or(Error::NoFace)?.0, n);
    let mut tris: HashMap<u32, Vec<usize>> = HashMap::new();
    (0..s.tris.len()).for_each(|i| tris.entry(s.of[i]).or_default().push(i));
    let mut near: HashMap<u32, Vec<(u32, usize)>> = HashMap::new();
    for (i, e) in s.edges().iter().enumerate().filter(|e| e.1.smooth) {
        near.entry(e.faces[0]).or_default().push((e.faces[1], i));
        near.entry(e.faces[1]).or_default().push((e.faces[0], i));
    }
    let mut seen: HashSet<u32> = HashSet::from([start]);
    let mut flat: HashMap<(u32, u32), V2> = HashMap::new();
    let mut bends = vec![];
    // Fläche, Rahmen ihrer Tangentialebene an der Eintrittsstelle und diese Stelle.
    let mut todo = VecDeque::from([(start, home, home.o)]);
    while let Some((f, g, p0)) = todo.pop_front() {
        let list = &tris[&f];
        let verts: Vec<u32> = {
            let mut v: Vec<u32> = list.iter().flat_map(|i| s.tris[*i]).collect();
            v.sort_unstable();
            v.dedup();
            v
        };
        let mut next: Vec<(u32, Frame, V3)> = vec![];
        match s.faces[f as usize].surf {
            Surf::Plane { .. } => {
                verts.iter().for_each(|v| _ = flat.insert((f, *v), g.to2(s.verts[*v as usize])));
                next.extend(near.get(&f).into_iter().flatten().map(|(o, e)| (*o, g, s.verts[s.edges()[*e].pts[0] as usize])));
            }
            Surf::Cylinder { o, a, r } => {
                let radial = |p: V3| {
                    let v = sub(p, o);
                    sub(v, mul(a, dot(v, a)))
                };
                let u0 = unit(radial(p0));
                let inner = dot(g.n(), u0) < 0.0;
                let ri = if inner { r } else { r - t };
                if ri < -1e-6 {
                    return Err(Error::NotSheet);
                }
                let turn = |p: V3| {
                    let u = radial(p);
                    dot(cross(u0, u), a).atan2(dot(u0, u))
                };
                let mid: f64 = list.iter().map(|i| {
                    let [x, y, z] = s.tri(*i);
                    turn(mul(add(add(x, y), z), 1.0 / 3.0))
                }).sum();
                let sign = if mid < 0.0 { -1.0 } else { 1.0 };
                let bend = |p: V3| {
                    let w = turn(p) * sign;
                    if w < -1e-6 { w + TAU } else { w.max(0.0) }
                };
                let rho = ri + k * t;
                let (q0, da, dw) = (g.to2(p0), [dot(a, g.x), dot(a, g.y)], mul(cross(a, u0), sign));
                let dw = [dot(dw, g.x), dot(dw, g.y)];
                let lay = |p: V3| mad2(mad2(q0, da, dot(sub(p, p0), a)), dw, bend(p) * rho);
                let mut full = 0.0f64;
                let mut h = [f64::INFINITY, f64::NEG_INFINITY];
                for v in &verts {
                    let p = s.verts[*v as usize];
                    flat.insert((f, *v), lay(p));
                    full = full.max(bend(p));
                    let x = dot(sub(p, p0), a);
                    h = [h[0].min(x), h[1].max(x)];
                }
                for (other, e) in near.get(&f).into_iter().flatten() {
                    let p = s.verts[s.edges()[*e].pts[0] as usize];
                    let m = Map::turn(o, a, sign * bend(p));
                    let (x, y, q) = (m.dir(g.x), m.dir(g.y), lay(p));
                    next.push((*other, Frame { o: mad(mad(p, x, -q[0]), y, -q[1]), x, y }, p));
                }
                let c = |h: f64| mad2(mad2(q0, da, h), dw, full * rho / 2.0);
                bends.push(Bend { a: c(h[0]), b: c(h[1]), angle: full.to_degrees(), r: ri.max(0.0), up: inner, width: full * rho });
            }
            _ => return Err(Error::NotSheet),
        }
        for (o, g, p) in next {
            if seen.insert(o) {
                todo.push_back((o, g, p));
            }
        }
    }
    if bends.is_empty() && seen.len() == 1 && s.face_area(start) < s.mass().area * 0.2 {
        return Err(Error::NotSheet);
    }
    // Ecken über innere Kanten hinweg zusammenfassen; was auseinander liegt, ist ein Rand.
    let mut half: HashMap<(u32, u32), u32> = HashMap::new();
    let all: Vec<usize> = (0..s.tris.len()).filter(|i| seen.contains(&s.of[*i])).collect();
    for i in &all {
        (0..3).for_each(|j| _ = half.insert((s.tris[*i][j], s.tris[*i][(j + 1) % 3]), s.of[*i]));
    }
    let ids: HashMap<(u32, u32), usize> = flat.keys().enumerate().map(|(i, k)| (*k, i)).collect();
    let mut up: Vec<usize> = (0..ids.len()).collect();
    fn root(up: &mut [usize], mut i: usize) -> usize {
        while up[i] != i {
            up[i] = up[up[i]];
            i = up[i];
        }
        i
    }
    for ((a, b), f) in &half {
        let Some(g) = half.get(&(*b, *a)).filter(|g| *g != f) else { continue };
        let same = |v: u32| dist2(flat[&(*f, v)], flat[&(*g, v)]) < 1e-3;
        if same(*a) && same(*b) {
            for v in [a, b] {
                let (x, y) = (root(&mut up, ids[&(*f, *v)]), root(&mut up, ids[&(*g, *v)]));
                up[x] = y;
            }
        } else if near.get(f).is_some_and(|l| l.iter().any(|x| x.0 == *g)) {
            return Err(Error::SheetClosed);
        }
    }
    let mut at: HashMap<u32, V2> = HashMap::new();
    let mesh: Vec<[u32; 3]> = all
        .iter()
        .map(|i| {
            let f = s.of[*i];
            s.tris[*i].map(|v| {
                let r = root(&mut up, ids[&(f, v)]) as u32;
                at.insert(r, flat[&(f, v)]);
                r
            })
        })
        .collect();
    let mut loops: Vec<Loop> = rim(&mesh).into_iter().map(|l| smooth(l.iter().map(|v| at[v]).collect())).filter(|l| l.pts.len() > 2).collect();
    if crossing(&loops.iter().map(|l| &l.pts).collect::<Vec<_>>()) {
        return Err(Error::SheetOverlap);
    }
    let i = (0..loops.len()).max_by(|a, b| loops[*a].area().total_cmp(&loops[*b].area())).ok_or(Error::NotSheet)?;
    let outer = loops.swap_remove(i);
    if loops.iter().any(|l| l.area() > 1e-6) {
        return Err(Error::SheetOverlap);
    }
    bends.sort_by(|a, b| a.a[1].total_cmp(&b.a[1]).then(a.a[0].total_cmp(&b.a[0])));
    Ok(Flat { region: Region::new(outer, loops), bends, t, frame: Some(home) })
}
/// Rand ohne überflüssige Punkte. Kreise werden als solche erkannt, glatte Bögen bekommen eine gemeinsame Nummer.
fn smooth(p: Vec<V2>) -> Loop {
    let n = p.len();
    let mut keep: Vec<V2> = vec![];
    for i in 0..n {
        let a = keep.last().copied().unwrap_or(p[(i + n - 1) % n]);
        let (b, c) = (p[i], p[(i + 1) % n]);
        let l = sub2(c, a);
        if dist2(a, b) > 1e-6 && (cross2(l, sub2(b, a)).abs() > 1e-6 * len2(l).max(1e-9) || dot2(sub2(b, a), sub2(c, b)) < 0.0) {
            keep.push(b);
        }
    }
    let n = keep.len();
    if n < 3 {
        return Loop::default();
    }
    if n >= 12 {
        let c = mul2(keep.iter().fold([0.0; 2], |s, p| add2(s, *p)), 1.0 / n as f64);
        let r = keep.iter().map(|p| dist2(*p, c)).sum::<f64>() / n as f64;
        if keep.iter().all(|p| (dist2(*p, c) - r).abs() < 1e-3 * r.clamp(1.0, 10.0)) {
            return Loop { pts: keep, src: vec![(0, Trace::Arc { c, r }); n] };
        }
    }
    let dir = |i: usize| unit2(sub2(keep[(i + 1) % n], keep[i % n]));
    let bent = |i: usize| dot2(dir(i + n - 1), dir(i)) < 0.94;
    let Some(first) = (0..n).find(|i| bent(*i)) else { return Loop { pts: keep, src: vec![(0, Trace::Free); n] } };
    keep.rotate_left(first);
    let dir = |i: usize| unit2(sub2(keep[(i + 1) % n], keep[i % n]));
    let starts: Vec<usize> = (0..n).filter(|i| *i == 0 || dot2(dir(i + n - 1), dir(*i)) < 0.94).collect();
    let mut src = vec![];
    for (k, s) in starts.iter().enumerate() {
        let e = starts.get(k + 1).copied().unwrap_or(n);
        src.extend(vec![(k as u32, if e - s == 1 { Trace::Line } else { Trace::Free }); e - s]);
    }
    Loop { pts: keep, src }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::make::{Prim, primitive};

    fn plate(w: f64, d: f64, t: f64) -> Solid {
        primitive(Prim::Box, [w, d, t], &Frame::XY, 1).unwrap()
    }
    fn edge(s: &Solid, p: V3) -> usize {
        (0..s.edges().len()).min_by(|a, b| s.edge_dist(&s.edges()[*a], p).total_cmp(&s.edge_dist(&s.edges()[*b], p))).unwrap()
    }
    fn face(s: &Solid, p: V3) -> u32 {
        (0..s.faces.len() as u32).min_by(|a, b| s.face_dist(*a, p).total_cmp(&s.face_dist(*b, p))).unwrap()
    }
    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-3 * b.abs().max(1.0), "{a} statt {b}");
    }
    const W: Flange = Flange { len: 20.0, angle: 90.0, r: 2.0, gap: [0.0; 2], seat: Seat::Inside, relief: 0.0 };

    #[test]
    fn a_flange_keeps_the_outer_size_and_unfolds() {
        let s = plate(100.0, 50.0, 1.0);
        let b = flange(&s, &[edge(&s, [50.0, 0.0, 1.0])], &W, 2).unwrap();
        let size = b.bounds().size();
        close(size[0], 100.0);
        close(size[2], 20.0);
        let f = unfold(&b, face(&b, [0.0, 0.0, 1.0]), 0.44).unwrap();
        // 100 - 3 gerade, 20 - 3 gerade, dazu der Bogen.
        close(f.size()[0].max(f.size()[1]), 97.0 + 17.0 + allowance(90.0, 2.0, 1.0, 0.44));
        assert_eq!(f.bends.len(), 1);
        close(f.bends[0].angle, 90.0);
        close(f.bends[0].r, 2.0);
        assert!(f.bends[0].up);
        // Von der Unterseite gesehen ist es derselbe Zuschnitt, die Biegung geht aber weg vom Betrachter.
        let g = unfold(&b, face(&b, [0.0, 0.0, 0.0]), 0.44).unwrap();
        close(g.region.area(), f.region.area());
        assert!(!g.bends[0].up);
        close(f.solid(9).unwrap().mass().volume, f.region.area());
    }
    #[test]
    fn a_tray_with_four_flanges() {
        let s = plate(80.0, 60.0, 1.5);
        let e: Vec<usize> = [[40.0, 0.0, 1.5], [-40.0, 0.0, 1.5], [0.0, 30.0, 1.5], [0.0, -30.0, 1.5]].iter().map(|p| edge(&s, *p)).collect();
        for angle in [90.0, 120.0, 45.0] {
            let b = flange(&s, &e, &Flange { angle, ..W }, 2).unwrap();
            assert_eq!(b.parts(), 1);
            b.check().unwrap();
            let f = unfold(&b, face(&b, [0.0, 0.0, 1.5]), 0.4).unwrap();
            assert_eq!(f.bends.len(), 4, "{angle}");
            assert!(f.region.holes.is_empty());
        }
        let b = flange(&s, &e, &W, 2).unwrap();
        close(b.bounds().size()[0], 80.0);
        close(b.bounds().size()[1], 60.0);
    }
    #[test]
    fn narrow_flanges_get_reliefs() {
        let s = plate(60.0, 60.0, 1.0);
        let b = flange(&s, &[edge(&s, [30.0, 0.0, 1.0])], &Flange { gap: [10.0, 15.0], relief: 2.0, ..W }, 2).unwrap();
        let f = unfold(&b, face(&b, [0.0, 0.0, 1.0]), 0.44).unwrap();
        // Umriss mit zwei Schlitzen
        assert_eq!(f.region.outer.pts.len(), 12, "{:?}", f.region.outer.pts);
        assert!(flange(&s, &[edge(&s, [30.0, 0.0, 1.0])], &Flange { len: 1.0, ..W }, 2).is_err());
    }
    #[test]
    fn folding_and_unfolding_gives_the_same_plate() {
        let s = plate(100.0, 40.0, 2.0);
        let hole = primitive(Prim::Cylinder, [10.0, 9.0, 0.0], &Frame { o: [1.0, 3.0, -2.0], ..Frame::XY }, 5).unwrap();
        let s = boolean(&s, &hole, Op::Cut).unwrap();
        let top = face(&s, [40.0, 0.0, 2.0]);
        for angle in [90.0, -90.0, 30.0, 135.0] {
            let b = fold(&s, top, [0.0, 0.0, 2.0], [0.0, 1.0, 0.0], angle, 3.0, 0.44, 7).unwrap();
            b.check().unwrap();
            assert_eq!(b.parts(), 1);
            let f = unfold(&b, face(&b, [40.0, 0.0, 2.0]), 0.44).unwrap_or_else(|e| panic!("{angle}: {e:?}"));
            close(f.region.area(), 4000.0 - s.face_area(top) * 0.0 - (4000.0 - s.face_area(top)));
            close(f.size()[0], 100.0);
            assert_eq!(f.region.holes.len(), 1);
            close(f.bends[0].angle, angle.abs());
        }
    }
    #[test]
    fn a_bent_profile_from_an_open_line() {
        let l = |a: V2, b: V2| Piece { pts: vec![a, b], arc: None };
        let path = [l([0.0, 0.0], [30.0, 0.0]), l([30.0, 0.0], [30.0, 20.0]), l([30.0, 20.0], [50.0, 20.0])];
        for side in [-1.0, 0.0, 1.0] {
            let r = strip(&path, 1.0, 2.0, side).unwrap();
            let s = make::prism(&r, &Frame::XZ, [0.0, 40.0], 0.0, 3).unwrap();
            let f = unfold(&s, main_face(&s).unwrap(), 0.5).unwrap();
            assert_eq!(f.bends.len(), 2);
            assert_ne!(f.bends[0].up, f.bends[1].up);
            // Die mittlere Faser ist so lang wie der Zuschnitt.
            close(f.region.area() / 40.0, r.area());
        }
        assert!(strip(&path, 1.0, 40.0, 0.0).is_err());
    }
    #[test]
    fn odd_bodies_are_refused() {
        let tube = primitive(Prim::Tube, [30.0, 26.0, 40.0], &Frame::XY, 1).unwrap();
        assert!(unfold(&tube, main_face(&tube).unwrap(), 0.4).is_err());
        let s = plate(100.0, 50.0, 1.0);
        assert_eq!(flange(&s, &[edge(&s, [50.0, 25.0, 0.5])], &W, 2).unwrap_err(), Error::SheetEdge);
    }
}
