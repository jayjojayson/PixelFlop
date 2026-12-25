//! Rohr- und Kabelwege sowie Schweißnähte: Körper, die einem Linienzug im Raum folgen.

use crate::Error;
use crate::frame::{Member, Stuff};
use crate::make::{END, Loop, Region, SIDE, START, Skin, Trace};
use crate::math::*;
use crate::solid::{Builder, Name, Solid, Surf};

/// Stück eines Wegs.
#[derive(Clone, Debug)]
pub enum Leg {
    Line(V3, V3),
    /// Mitte, Achse, Anfang und Winkel gegen den Uhrzeigersinn um die Achse.
    Arc { c: V3, a: V3, from: V3, w: f64 },
    /// Weiche Kurve als Punktfolge.
    Free(Vec<V3>),
}
impl Leg {
    fn ends(&self) -> [V3; 2] {
        match self {
            Leg::Line(a, b) => [*a, *b],
            Leg::Arc { c, a, from, w } => [*from, Map::turn(*c, *a, *w).at(*from)],
            Leg::Free(p) => [p[0], p[p.len() - 1]],
        }
    }
    fn len(&self) -> f64 {
        match self {
            Leg::Line(a, b) => dist(*a, *b),
            Leg::Arc { c, from, w, .. } => dist(*c, *from) * w.abs(),
            Leg::Free(p) => p.windows(2).map(|w| dist(w[0], w[1])).sum(),
        }
    }
}

/// Rundet die Ecken eines Linienzugs mit dem Radius `r` der Mittellinie.
pub fn bend(p: &[V3], r: f64) -> Result<Vec<Leg>, Error> {
    let mut p = p.to_vec();
    p.dedup_by(|a, b| dist(*a, *b) < 1e-6);
    if p.len() < 2 {
        return Err(Error::Empty);
    }
    // Punkte auf gerader Strecke sind keine Biegung.
    let mut q: Vec<V3> = vec![p[0]];
    for i in 1..p.len() - 1 {
        if len(cross(unit(sub(p[i], q[q.len() - 1])), unit(sub(p[i + 1], p[i])))) > 1e-6 || dot(sub(p[i], q[q.len() - 1]), sub(p[i + 1], p[i])) < 0.0 {
            q.push(p[i]);
        }
    }
    q.push(p[p.len() - 1]);
    let mut out = vec![];
    let mut at = q[0];
    for i in 1..q.len() - 1 {
        let (u, v) = (unit(sub(q[i], q[i - 1])), unit(sub(q[i + 1], q[i])));
        let axis = cross(u, v);
        let w = len(axis).atan2(dot(u, v));
        if w > PI - 0.02 {
            return Err(Error::PathBend);
        }
        let cut = r * (w / 2.0).tan();
        if dot(sub(mad(q[i], u, -cut), at), u) < -1e-6 || cut > dist(q[i], q[i + 1]) + 1e-6 {
            return Err(Error::PathBend);
        }
        let s = mad(q[i], u, -cut);
        if dist(at, s) > 1e-6 {
            out.push(Leg::Line(at, s));
        }
        let a = unit(axis);
        out.push(Leg::Arc { c: mad(s, cross(a, u), r), a, from: s, w });
        at = mad(q[i], v, cut);
    }
    if dist(at, q[q.len() - 1]) > 1e-6 {
        out.push(Leg::Line(at, q[q.len() - 1]));
    }
    Ok(out)
}
/// Weicher Verlauf durch alle Punkte, dazwischen hängt das Kabel um `sag` durch.
pub fn hang(p: &[V3], sag: f64) -> Result<Vec<Leg>, Error> {
    let mut p = p.to_vec();
    p.dedup_by(|a, b| dist(*a, *b) < 1e-6);
    let n = p.len();
    if n < 2 {
        return Err(Error::Empty);
    }
    let slope = |i: usize| if i == 0 { sub(p[1], p[0]) } else if i == n - 1 { sub(p[n - 1], p[n - 2]) } else { mul(sub(p[i + 1], p[i - 1]), 0.5) };
    let mut out = vec![p[0]];
    const N: usize = 32;
    for i in 0..n - 1 {
        // Zwischen ungleich langen Feldern darf die Kurve nicht überschwingen.
        let l = dist(p[i], p[i + 1]);
        let fit = |d: V3| mul(unit(d), len(d).min(l * 1.5));
        let (m0, m1) = (fit(slope(i)), fit(slope(i + 1)));
        for k in 1..=N {
            let t = k as f64 / N as f64;
            let (t2, t3) = (t * t, t * t * t);
            let mut q = add(mul(p[i], 2.0 * t3 - 3.0 * t2 + 1.0), mul(p[i + 1], 3.0 * t2 - 2.0 * t3));
            q = mad(mad(q, m0, t3 - 2.0 * t2 + t), m1, t3 - t2);
            // An den Haltepunkten läuft der Durchhang waagerecht aus, damit kein Knick entsteht.
            q[2] -= sag * (PI * t).sin().powi(2);
            out.push(q);
        }
    }
    Ok(vec![Leg::Free(out)])
}
/// Länge, Biegungen und gerade Stücke für die Biegemaschine.
pub fn table(legs: &[Leg], stuff: Stuff) -> Member {
    let mut m = Member { stuff, len: legs.iter().map(Leg::len).sum(), ..Default::default() };
    let mut run = 0.0;
    let mut last: Option<V3> = None;
    for l in legs {
        if let Leg::Arc { c, a, from, w } = l {
            let axis = mul(*a, w.signum());
            // Verdrehung des Rohrs seit der letzten Biegung, um seine eigene Achse gemessen.
            let d = unit(cross(axis, sub(*from, *c)));
            let turn = last.map_or(0.0, |b| dot(cross(b, axis), d).atan2(dot(b, axis)));
            m.bends.push([run, turn.to_degrees(), w.abs().to_degrees(), dist(*c, *from)]);
            last = Some(axis);
            run = 0.0;
        } else {
            run += l.len();
        }
    }
    m.tail = run;
    m
}
/// Rohr oder, ohne Wandstärke, Vollmaterial entlang des Wegs.
pub fn pipe(legs: &[Leg], d: f64, wall: f64, closed: bool, feat: u32) -> Result<Solid, Error> {
    let r = d / 2.0;
    if r <= 0.0 || wall < 0.0 || wall >= r || legs.is_empty() {
        return Err(Error::Size);
    }
    for w in legs.windows(2) {
        if dist(w[0].ends()[1], w[1].ends()[0]) > 1e-4 {
            return Err(Error::PathStart);
        }
    }
    // Stützstellen mit Richtung und dem Stück, das hinter ihnen beginnt.
    let mut at: Vec<(V3, V3, usize)> = vec![];
    let mut push = |p: V3, t: V3, i: usize| match at.last_mut() {
        Some(l) if dist(l.0, p) < 1e-6 => {
            // Kleine Knicke zwischen Stücken teilen sich die Richtung.
            *l = (p, unit(add(l.1, t)), i);
        }
        _ => at.push((p, t, i)),
    };
    for (i, l) in legs.iter().enumerate() {
        match l {
            Leg::Line(a, b) => {
                let t = unit(sub(*b, *a));
                push(*a, t, i);
                push(*b, t, i);
            }
            Leg::Arc { c, a, from, w } => {
                let big = dist(*c, *from);
                if big < r - 1e-9 {
                    return Err(Error::PathBend);
                }
                let n = ((segments(big + r) as f64 * w.abs() / TAU).ceil() as usize).max(3);
                for k in 0..=n {
                    let m = Map::turn(*c, *a, w * k as f64 / n as f64);
                    let p = m.at(*from);
                    push(p, unit(mul(cross(*a, sub(p, *c)), w.signum())), i);
                }
            }
            Leg::Free(p) => {
                for k in 0..p.len() {
                    push(p[k], unit(sub(p[(k + 1).min(p.len() - 1)], p[k.saturating_sub(1)])), i);
                }
            }
        }
    }
    let ring = closed && at.len() > 3;
    if ring && dist(at[0].0, at[at.len() - 1].0) < 1e-6 {
        at.pop();
    }
    let n = at.len();
    if n < 2 || (1..n).any(|i| dot(at[i - 1].1, at[i].1) < 0.3) {
        return Err(Error::PathBend);
    }
    let round = |r: f64, id: u32| {
        let k = segments(r).min(if n > 200 { 48 } else { 96 });
        Loop { pts: (0..k).map(|i| polar([0.0; 2], r, TAU * i as f64 / k as f64)).collect(), src: vec![(id, Trace::Arc { c: [0.0; 2], r }); k] }
    };
    let region = Region::new(round(r, 0), if wall > 0.0 { vec![round(r - wall, 1)] } else { vec![] });
    // Der Querschnitt wandert ohne Verdrehung mit.
    let mut f = Frame::on(at[0].0, at[0].1);
    let mut frames = vec![f];
    for i in 1..n {
        let (t0, t1) = (at[i - 1].1, at[i].1);
        let c = cross(t0, t1);
        if len(c) > 1e-12 {
            let m = Map::turn([0.0; 3], c, len(c).atan2(dot(t0, t1)));
            f = Frame { x: m.dir(f.x), y: m.dir(f.y), ..f };
        }
        f.o = at[i].0;
        frames.push(f);
    }
    if ring {
        // Restverdrehung über den ganzen Umlauf verteilen.
        let c = cross(at[n - 1].1, at[0].1);
        let m = if len(c) > 1e-12 { Map::turn([0.0; 3], c, len(c).atan2(dot(at[n - 1].1, at[0].1))) } else { Map::ONE };
        let x = m.dir(frames[n - 1].x);
        let rest = dot(cross(x, frames[0].x), at[0].1).atan2(dot(x, frames[0].x));
        for (i, f) in frames.iter_mut().enumerate() {
            let m = Map::turn([0.0; 3], at[i].1, rest * i as f64 / n as f64);
            *f = Frame { x: m.dir(f.x), y: m.dir(f.y), ..*f };
        }
    }
    let rings: Vec<Vec<V3>> = frames.iter().map(|f| region.loops().flat_map(|l| l.pts.iter()).map(|p| f.at(*p)).collect()).collect();
    let face = |i: usize, src: u32, _: Trace, _: [V3; 4]| {
        let k = at[i].2.min(legs.len() - 1);
        let r = if src == 0 { r } else { r - wall };
        let s = match &legs[k] {
            Leg::Line(a, b) => Surf::Cylinder { o: *a, a: unit(sub(*b, *a)), r },
            Leg::Arc { c, a, from, .. } => Surf::Torus { c: *c, a: *a, big: dist(*c, *from), small: r },
            Leg::Free(_) => Surf::Free,
        };
        (SIDE + 2 * k as u32 + src, s)
    };
    let s = Skin { region: &region, rings, ring, feat }.build(&face)?;
    // Wer sich selbst durchdringt, hat ein größeres Volumen als Querschnitt mal Länge; geprüft wird nur auf Dichtheit.
    s.check().map(|()| s)
}

/// Teil einer Naht: Strecke an der Kante und die beiden Richtungen, in denen das Blech liegt.
#[derive(Clone, Copy, Debug)]
pub struct Seam {
    pub a: V3,
    pub b: V3,
    pub t: [V3; 2],
    /// Aus dem Material heraus.
    pub up: V3,
}
/// Schweißraupe mit dem Nahtmaß `a` (Höhe des Dreiecks). `dash` ist Länge und Lücke einer unterbrochenen Naht.
pub fn weld(list: &[Seam], a: f64, dash: Option<[f64; 2]>, feat: u32) -> Result<(Vec<Solid>, f64), Error> {
    if a <= 0.0 || dash.is_some_and(|d| d[0] <= 0.0 || d[1] < 0.0) {
        return Err(Error::Size);
    }
    // Zu Zügen verbinden
    let mut rest: Vec<Seam> = list.iter().filter(|s| dist(s.a, s.b) > 1e-7).copied().collect();
    let mut runs: Vec<(Vec<Seam>, bool)> = vec![];
    while let Some(s) = rest.pop() {
        let mut run = std::collections::VecDeque::from([s]);
        let near = |a: V3, b: V3| dist(a, b) < 1e-4;
        loop {
            let (head, tail) = (run[0].a, run[run.len() - 1].b);
            if run.len() > 2 && near(head, tail) {
                break;
            }
            let flip = |s: Seam| Seam { a: s.b, b: s.a, ..s };
            if let Some(i) = rest.iter().position(|s| near(s.a, tail) || near(s.b, tail)) {
                let s = rest.remove(i);
                run.push_back(if near(s.a, tail) { s } else { flip(s) });
            } else if let Some(i) = rest.iter().position(|s| near(s.a, head) || near(s.b, head)) {
                let s = rest.remove(i);
                run.push_front(if near(s.b, head) { s } else { flip(s) });
            } else {
                break;
            }
        }
        let mut run: Vec<Seam> = run.into();
        // Beide Seiten sollen im ganzen Zug gleich herum heißen.
        for i in 1..run.len() {
            let (p, q) = (run[i - 1].t, run[i].t);
            if dot(p[0], q[0]) + dot(p[1], q[1]) < dot(p[0], q[1]) + dot(p[1], q[0]) {
                run[i].t.swap(0, 1);
            }
        }
        let closed = run.len() > 2 && near(run[0].a, run[run.len() - 1].b);
        runs.push((run, closed));
    }
    if runs.is_empty() {
        return Err(Error::WeldEdge);
    }
    let mut out = vec![];
    let mut total = 0.0;
    for (run, closed) in runs {
        let l: f64 = run.iter().map(|s| dist(s.a, s.b)).sum();
        // Abschnitte als Bereiche auf dem Weg
        let spans = match dash {
            Some([on, off]) if on < l && off > 0.0 => {
                let n = if closed { (l / (on + off)).floor().max(1.0) } else { ((l + off) / (on + off)).floor().max(1.0) } as usize;
                let step = if closed { l / n as f64 } else if n > 1 { (l - on) / (n - 1) as f64 } else { 0.0 };
                let first = if n == 1 && !closed { (l - on) / 2.0 } else { 0.0 };
                (0..n.min(2000)).map(|i| [first + step * i as f64, first + step * i as f64 + on]).collect()
            }
            _ => vec![],
        };
        if spans.is_empty() {
            total += l;
            out.push(bead(&run, closed, a, feat)?);
        }
        for [from, to] in spans {
            let mut part = vec![];
            let mut at = 0.0;
            for s in &run {
                let d = dist(s.a, s.b);
                let (u, v) = (((from - at) / d).max(0.0), ((to - at) / d).min(1.0));
                if v - u > 1e-6 {
                    part.push(Seam { a: lerp(s.a, s.b, u), b: lerp(s.a, s.b, v), ..*s });
                }
                at += d;
            }
            if !part.is_empty() {
                total += to - from;
                out.push(bead(&part, false, a, feat)?);
            }
        }
    }
    out.iter_mut().enumerate().for_each(|(i, s)| s.faces.iter_mut().for_each(|f| f.name.copy = i as u32));
    Ok((out, total))
}
fn bead(run: &[Seam], closed: bool, a: f64, feat: u32) -> Result<Solid, Error> {
    let n = run.len();
    // Zwischen zwei Abschnitten liegt der Fußpunkt auf beiden versetzten Kanten.
    let corner = |p: V3, q: V3| {
        let k = 1.0 + dot(p, q);
        if k < 0.1 { Err(Error::PathBend) } else { Ok(mul(add(p, q), 1.0 / k)) }
    };
    let count = if closed { n } else { n + 1 };
    let mut b = Builder::default();
    for i in 0..count {
        let (p, q) = if closed { (run[(i + n - 1) % n], run[i]) } else { (run[i.saturating_sub(1)], run[i.min(n - 1)]) };
        let o = if i < n { q.a } else { p.b };
        let t = [corner(p.t[0], q.t[0])?, corner(p.t[1], q.t[1])?];
        // Kehlnaht: Schenkel aus der Höhe. Liegen beide Bleche in einer Ebene, wird es eine flache Raupe.
        let half = |s: &Seam| ((1.0 + dot(s.t[0], s.t[1])) / 2.0).max(0.0).sqrt();
        let c = half(&p).min(half(&q));
        let (leg, top) = if c > 0.2 {
            (a / c, o)
        } else {
            (a, mad(o, unit(add(p.up, q.up)), 0.3 * a))
        };
        b.vert(top);
        b.vert(mad(o, t[0], leg));
        b.vert(mad(o, t[1], leg));
    }
    for i in 0..n {
        let (p, q) = (3 * i as u32, 3 * ((i + 1) % count) as u32);
        for k in 0..3u32 {
            let m = (k + 1) % 3;
            let [x, y, z] = [b.verts[(p + k) as usize], b.verts[(p + m) as usize], b.verts[(q + k) as usize]];
            let surf = if n > 8 { Surf::Free } else { Surf::plane(x, cross(sub(z, x), sub(y, x))) };
            let f = b.face(Name { feat, part: if n > 8 { SIDE + k } else { SIDE + 3 * i as u32 + k }, copy: 0 }, surf);
            b.quad(f, p + k, p + m, q + m, q + k);
        }
    }
    if !closed {
        let e = 3 * n as u32;
        let (d0, d1) = (sub(run[0].a, run[0].b), sub(run[n - 1].b, run[n - 1].a));
        let f = b.face(Name { feat, part: START, copy: 0 }, Surf::plane(b.verts[0], d0));
        b.tri(f, 0, 2, 1);
        let f = b.face(Name { feat, part: END, copy: 0 }, Surf::plane(b.verts[e as usize], d1));
        b.tri(f, e, e + 1, e + 2);
    }
    let s = b.done()?;
    // Nach dem Bauen zeigen alle Flächen nach außen, die Ebenen müssen dazu passen.
    let mut s = s;
    for i in 0..s.tris.len() {
        let (n, f) = (s.tri_normal(i), s.of[i] as usize);
        if let Surf::Plane { n: m, .. } = s.faces[f].surf {
            if dot(n, m) < 0.0 {
                s.faces[f].surf = Surf::plane(s.verts[s.tris[i][0] as usize], mul(m, -1.0));
            }
        }
    }
    Ok(s)
}
/// Sucht zu einer Kante eines Körpers die Naht: entweder in der eigenen Kehle oder auf der Fläche eines Nachbarn, der anliegt.
pub fn seams(s: &Solid, e: usize, others: &[&Solid]) -> Result<Vec<Seam>, Error> {
    let edge = &s.edges()[e];
    let n = edge.pts.len();
    let count = if edge.closed { n } else { n - 1 };
    let mut out = vec![];
    // Normale des Dreiecks einer Fläche an diesem Abschnitt
    let mut by: std::collections::HashMap<(u32, u32, u32), V3> = std::collections::HashMap::new();
    for (i, t) in s.tris.iter().enumerate().filter(|(i, _)| edge.faces.contains(&s.of[*i])) {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            by.insert((a.min(b), a.max(b), s.of[i]), s.tri_normal(i));
        }
    }
    for i in 0..count {
        let (a, b) = (edge.pts[i], edge.pts[(i + 1) % n]);
        let (p, q) = (s.verts[a as usize], s.verts[b as usize]);
        let m = lerp(p, q, 0.5);
        let find = |f: u32| by.get(&(a.min(b), a.max(b), f)).copied().ok_or(Error::WeldEdge);
        let nn = [find(edge.faces[0])?, find(edge.faces[1])?];
        let into = |n: V3, away: V3| unit(sub(away, mul(n, dot(away, n))));
        if !edge.convex {
            out.push(Seam { a: p, b: q, t: [into(nn[0], nn[1]), into(nn[1], nn[0])], up: unit(add(nn[0], nn[1])) });
            continue;
        }
        let near = len(sub(q, p)).max(1.0) * 1e-3;
        let mut hit = None;
        for o in others {
            if !o.bounds().touches(&Bounds::of([p, q]), 1e-3) {
                continue;
            }
            for g in 0..o.faces.len() as u32 {
                if o.face_dist(g, m) > 1e-3 {
                    continue;
                }
                let Surf::Plane { n: ng, .. } = o.faces[g as usize].surf else { continue };
                // Eine der beiden Flächen der Kante liegt auf dem Nachbarn auf.
                let Some(vis) = (0..2).find(|k| dot(nn[1 - k], ng) < -0.999) else { continue };
                let out_dir = into(ng, nn[vis]);
                let up = into(nn[vis], ng);
                let free = o.face_dist(g, mad(m, out_dir, near * 5.0)) < 1e-3;
                let seam = if free { [up, out_dir] } else { [up, mul(up, -1.0)] };
                if free || hit.is_none() {
                    hit = Some((seam, nn[vis]));
                }
            }
        }
        let (t, up) = hit.ok_or(Error::WeldEdge)?;
        out.push(Seam { a: p, b: q, t, up });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::make::{Prim, primitive};
    use crate::solid::{Op, boolean};

    fn close(a: f64, b: f64, tol: f64) {
        assert!((a - b).abs() < tol * b.abs().max(1.0), "{a} statt {b}");
    }
    #[test]
    fn a_pipe_with_two_bends() {
        let p = [[0.0, 0.0, 0.0], [200.0, 0.0, 0.0], [200.0, 100.0, 0.0], [200.0, 100.0, 80.0]];
        let l = bend(&p, 30.0).unwrap();
        assert_eq!(l.len(), 5);
        let m = table(&l, Stuff::Pipe(20.0, 2.0));
        close(m.len, 170.0 + 40.0 + 50.0 + 30.0 * PI, 1e-9);
        assert_eq!(m.bends.len(), 2);
        close(m.bends[0][0], 170.0, 1e-9);
        close(m.bends[1][0], 40.0, 1e-9);
        close(m.bends[1][1].abs(), 90.0, 1e-9);
        close(m.bends[1][2], 90.0, 1e-9);
        close(m.tail, 50.0, 1e-9);
        let s = pipe(&l, 20.0, 2.0, false, 1).unwrap();
        close(s.mass().volume, PI * (100.0 - 64.0) * m.len, 3e-3);
        assert_eq!(s.faces.len(), 12);
        assert_eq!(s.parts(), 1);
        assert!(bend(&p, 60.0).is_err());
        assert!(pipe(&bend(&p, 5.0).unwrap(), 20.0, 2.0, false, 1).is_err());
    }
    #[test]
    fn a_cable_hangs_and_a_ring_closes() {
        let l = hang(&[[0.0; 3], [300.0, 0.0, 0.0], [500.0, 100.0, 50.0]], 40.0).unwrap();
        let s = pipe(&l, 8.0, 0.0, false, 1).unwrap();
        assert!(s.bounds().min[2] < -39.0, "{:?}", s.bounds());
        let c: Vec<V3> = (0..=64).map(|i| { let a = TAU * f64::from(i) / 64.0; [100.0 * a.cos(), 100.0 * a.sin(), 20.0 * (2.0 * a).sin()] }).collect();
        let s = pipe(&[Leg::Free(c)], 10.0, 1.0, true, 1).unwrap();
        // Der Hohlraum ist ringsum geschlossen, bleibt aber beim Aufteilen in Teile erhalten.
        let v = s.mass().volume;
        let p = s.split_parts().unwrap();
        assert_eq!(p.len(), 1);
        close(p[0].mass().volume, v, 1e-6);
    }
    #[test]
    fn fillet_welds_around_a_post() {
        let plate = primitive(Prim::Box, [200.0, 200.0, 10.0], &Frame::XY, 1).unwrap();
        for prim in [Prim::Box, Prim::Cylinder] {
            let post = primitive(prim, if prim == Prim::Box { [40.0, 40.0, 100.0] } else { [40.0, 100.0, 0.0] }, &Frame { o: [0.0, 0.0, 10.0], ..Frame::XY }, 2).unwrap();
            let e: Vec<usize> = (0..post.edges().len()).filter(|e| post.edge_pts(&post.edges()[*e]).iter().all(|p| (p[2] - 10.0).abs() < 1e-6)).collect();
            let l: Vec<Seam> = e.iter().flat_map(|e| seams(&post, *e, &[&plate]).unwrap()).collect();
            let (w, total) = weld(&l, 4.0, None, 3).unwrap();
            assert_eq!(w.len(), 1);
            let z = 4.0 * 2f64.sqrt();
            // Dreieck mal Weg des Schwerpunkts
            let mean = if prim == Prim::Box { 160.0 + 8.0 * z / 3.0 } else { TAU * (20.0 + z / 3.0) };
            close(w[0].mass().volume, z * z / 2.0 * mean, 5e-3);
            close(total, if prim == Prim::Box { 160.0 } else { TAU * 20.0 }, 1e-2);
            close(w[0].bounds().size()[0], 40.0 + 2.0 * z, 1e-3);
            for s in [&plate, &post] {
                assert!(boolean(&w[0], s, Op::Intersect).unwrap().mass().volume < 1e-3);
            }
            let (w, total) = weld(&l, 4.0, Some([20.0, 20.0]), 3).unwrap();
            assert!(w.len() >= 3 && total < 100.0);
        }
        // Oberkante berührt nichts
        let post = primitive(Prim::Box, [40.0, 40.0, 100.0], &Frame { o: [0.0, 0.0, 10.0], ..Frame::XY }, 2).unwrap();
        let top = (0..post.edges().len()).find(|e| post.edge_pts(&post.edges()[*e]).iter().all(|p| (p[2] - 110.0).abs() < 1e-6)).unwrap();
        assert_eq!(seams(&post, top, &[&plate]).unwrap_err(), Error::WeldEdge);
    }
    #[test]
    fn butt_and_inner_corner() {
        let a = primitive(Prim::Box, [50.0, 40.0, 5.0], &Frame::XY, 1).unwrap();
        let b = primitive(Prim::Box, [50.0, 40.0, 5.0], &Frame { o: [50.0, 0.0, 0.0], ..Frame::XY }, 2).unwrap();
        let e = (0..a.edges().len()).find(|e| a.edge_pts(&a.edges()[*e]).iter().all(|p| (p[2] - 5.0).abs() < 1e-6 && (p[0] - 25.0).abs() < 1e-6)).unwrap();
        let (w, _) = weld(&seams(&a, e, &[&b]).unwrap(), 4.0, None, 3).unwrap();
        close(w[0].bounds().size()[0], 8.0, 1e-6);
        close(w[0].bounds().size()[2], 1.2, 1e-6);
        close(w[0].bounds().min[2], 5.0, 1e-6);
        let up = primitive(Prim::Box, [10.0, 40.0, 50.0], &Frame { o: [-20.0, 0.0, 0.0], ..Frame::XY }, 2).unwrap();
        let l = boolean(&a, &up, Op::Join).unwrap();
        let e = l.edges().iter().position(|e| !e.convex).unwrap();
        let (w, _) = weld(&seams(&l, e, &[]).unwrap(), 3.0, None, 3).unwrap();
        close(w[0].mass().volume, 9.0 * 40.0, 1e-6);
        assert!(boolean(&w[0], &l, Op::Intersect).unwrap().mass().volume < 1e-3);
    }
}
