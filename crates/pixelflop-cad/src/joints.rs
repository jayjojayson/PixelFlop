//! Verbindungen und Hilfen für die Fertigung: Gitter, Zellen, Hüllen, Zinken, Zapfen, Fräsecken, Schraubdome, Falze und Schnapphaken.

use crate::Error;
use crate::make::{self, Loop, Region};
use crate::math::*;
use crate::model::circle_of;
use crate::offset::rim;
use crate::parts::{block, holds};
use crate::solid::{Name, Op, Solid, Surf, boolean, hull, ray_tri, unite};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Form der Öffnungen eines Gitters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cell {
    #[default]
    Hex,
    Square,
    Round,
    Triangle,
}
impl Cell {
    pub const ALL: [Cell; 4] = [Cell::Hex, Cell::Square, Cell::Round, Cell::Triangle];
}
fn rect(a: V2, b: V2) -> Region {
    Region::new(Loop::polygon(vec![a, [b[0], a[1]], b, [a[0], b[1]]]), vec![])
}
fn flat(outer: Loop, h: [f64; 2], f: &Frame, feat: u32) -> Result<Solid, Error> {
    make::prism(&Region::new(outer, vec![]), f, h, 0.0, feat)
}

/// Öffnungen eines Gitters in einer Fläche: `size` Schlüsselweite, `wall` Steg, `border` Rand.
#[allow(clippy::too_many_arguments)]
pub fn grid(r: &Region, f: &Frame, h: [f64; 2], cell: Cell, size: f64, wall: f64, border: f64, whole: bool, feat: u32) -> Result<Solid, Error> {
    if size <= 0.05 || wall <= 0.0 || border < 0.0 {
        return Err(Error::Size);
    }
    let inner = Region { outer: r.outer.offset(-border), holes: r.holes.iter().map(|l| l.offset(-border)).collect(), sheet: r.sheet };
    if inner.outer.area() <= 0.0 || inner.area() >= r.area() + 1e-9 {
        return Err(Error::Size);
    }
    let b = Bounds::of(inner.outer.pts.iter().map(|p| [p[0], p[1], 0.0]));
    let p = size + wall;
    // Schrittweiten und Form je Zelle; jede zweite Reihe ist versetzt oder gespiegelt.
    let (dx, dy) = match cell {
        Cell::Hex | Cell::Round => (p, p * 0.75f64.sqrt()),
        Cell::Square => (p, p),
        Cell::Triangle => {
            // Kantenlängen: Öffnung `size` hoch, Stege überall gleich breit.
            let side = (size + 1.5 * wall) * 2.0 / 3f64.sqrt();
            (side / 2.0, size + 1.5 * wall)
        }
    };
    let c = b.center();
    let (nx, ny) = ((b.size()[0] / dx / 2.0).ceil() as i64 + 1, (b.size()[1] / dy / 2.0).ceil() as i64 + 1);
    if (2 * nx + 1) * (2 * ny + 1) > 20_000 {
        return Err(Error::Count);
    }
    let mut list = vec![];
    for j in -ny..=ny {
        for i in -nx..=nx {
            let odd = j.rem_euclid(2) == 1;
            let shift = if odd && matches!(cell, Cell::Hex | Cell::Round) { 0.5 } else { 0.0 };
            let o = [c[0] + (i as f64 + shift) * dx, c[1] + j as f64 * dy];
            let l = match cell {
                Cell::Hex => Loop::polygon((0..6).map(|k| polar(o, size / 3f64.sqrt(), PI / 6.0 + PI / 3.0 * k as f64)).collect()),
                Cell::Square => rect([o[0] - size / 2.0, o[1] - size / 2.0], [o[0] + size / 2.0, o[1] + size / 2.0]).outer,
                Cell::Round => {
                    Loop::circle(o, size / 2.0, 0)
                }
                Cell::Triangle => {
                    let up = (i + j).rem_euclid(2) == 0;
                    // Schwerpunkte liegen abwechselnd ein Drittel und zwei Drittel hoch.
                    let y = o[1] + if up { -dy / 6.0 } else { dy / 6.0 };
                    let r = size * 2.0 / 3.0;
                    Loop::polygon((0..3).map(|k| polar([o[0], y], r, if up { PI / 2.0 } else { -PI / 2.0 } + TAU / 3.0 * k as f64)).collect())
                }
            };
            let hits = |q: &V2| inner.contains(*q);
            let all = l.pts.iter().all(hits) && inner.loops().all(|e| e.pts.iter().all(|q| !make::inside(&l.pts, *q)));
            if all || (!whole && (l.pts.iter().any(hits) || inner.contains(o) || inner.outer.pts.iter().any(|q| make::inside(&l.pts, *q)))) {
                let mut s = flat(l, h, f, feat)?;
                s.faces.iter_mut().for_each(|x| x.name.copy = ((i + nx) + (j + ny) * (2 * nx + 1)) as u32);
                list.push((s, all));
            }
        }
    }
    // Angeschnittene Zellen auf die Fläche beschränken und zu kleine Reste weglassen.
    let field = make::prism(&inner, f, h, 0.0, feat)?;
    let field = block(field, 1);
    let least = size * size * 0.12 * (h[1] - h[0]).abs();
    let (mut out, rest): (Vec<_>, Vec<_>) = list.into_iter().partition(|x| x.1);
    if !rest.is_empty() {
        let rest = boolean(&Solid::gather(rest.iter().map(|x| &x.0)), &field, Op::Intersect)?;
        out.extend(rest.split_parts()?.into_iter().filter(|s| s.mass().volume > least).map(|s| (s, false)));
    }
    if out.is_empty() { Err(Error::Nothing) } else { Ok(Solid::gather(out.iter().map(|x| &x.0))) }
}

/// Ein Punkt sicher im Körper.
pub fn within(s: &Solid) -> Option<V3> {
    let mut big: Vec<(f64, usize)> = (0..s.tris.len()).map(|i| (len(cross(sub(s.tri(i)[1], s.tri(i)[0]), sub(s.tri(i)[2], s.tri(i)[0]))), i)).collect();
    big.sort_by(|a, b| b.0.total_cmp(&a.0));
    big.iter().take(8).find_map(|(_, i)| {
        let [a, b, c] = s.tri(*i);
        let o = add(add(mul(a, 0.4), mul(b, 0.35)), mul(c, 0.25));
        let d = mul(s.tri_normal(*i), -1.0);
        let t = (0..s.tris.len()).filter(|j| j != i).filter_map(|j| ray_tri(o, d, s.tri(j))).filter(|t| *t > 1e-7).fold(f64::INFINITY, f64::min);
        t.is_finite().then(|| mad(o, d, t / 2.0)).filter(|p| holds(s, *p))
    })
}
/// Alle Räume, die sich überschneidende Körper bilden, dazu eingeschlossene Hohlräume. Die größten zuerst.
pub fn cells(list: &[Arc<Solid>]) -> Result<Vec<Solid>, Error> {
    let mut all: Vec<Solid> = vec![];
    let mut sum = Solid::default();
    for s in list {
        let mut next = vec![boolean(s, &sum, Op::Cut)?];
        for c in &all {
            if c.bounds().touches(&s.bounds(), 0.0) {
                next.push(boolean(c, s, Op::Intersect)?);
                next.push(boolean(c, s, Op::Cut)?);
            } else {
                next.push(c.clone());
            }
        }
        all = next.into_iter().filter(|s| !s.is_empty()).collect();
        if all.len() > 300 {
            return Err(Error::Count);
        }
        sum = boolean(&sum, s, Op::Join)?;
    }
    let b = sum.bounds();
    if !b.is_empty() {
        // Was ein größerer Kasten ohne die Körper enthält, ohne nach außen zu reichen, ist eingeschlossen.
        let r = len(b.size()) + 1.0;
        let around = make::slab(&Frame { o: b.center(), ..Frame::XY }, r, [-r, r], Name::default());
        let edge = b.center()[0] + r - 1e-6;
        all.extend(boolean(&around, &sum, Op::Cut)?.split_parts()?.into_iter().filter(|s| s.bounds().max[0] < edge));
    }
    let least = len(b.size()).powi(3) * 1e-9;
    let mut out = vec![];
    for s in all {
        out.extend(s.split_parts()?.into_iter().filter(|s| s.mass().volume > least.max(1e-6)));
    }
    out.sort_by(|a, b| b.mass().volume.total_cmp(&a.mass().volume));
    Ok(out)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Wrap {
    /// Straff gespannte Haut.
    #[default]
    Convex,
    Box,
    Cylinder,
}
/// Hülle um Körper mit Abstand `gap`.
pub fn wrap(list: &[Arc<Solid>], kind: Wrap, gap: f64, feat: u32) -> Result<Solid, Error> {
    let pts: Vec<V3> = list.iter().flat_map(|s| s.verts.iter().copied()).collect();
    if pts.is_empty() {
        return Err(Error::Empty);
    }
    let b = Bounds::of(pts.iter().copied());
    let (lo, hi) = (sub(b.min, [gap; 3]), add(b.max, [gap; 3]));
    match kind {
        Wrap::Convex => {
            let mut p = hull(&pts);
            if gap > 0.0 {
                // Mit einer feinen Kugel aufgeblasen.
                let ball: Vec<V3> = hull(&(0..200).map(|i| {
                    let z = 1.0 - (2 * i + 1) as f64 / 200.0;
                    let [x, y] = polar([0.0; 2], (1.0 - z * z).sqrt(), i as f64 * PI * (3.0 - 5f64.sqrt()));
                    [x * gap, y * gap, z * gap]
                }).collect::<Vec<_>>());
                p = p.iter().flat_map(|q| ball.iter().map(|d| add(*q, *d))).collect();
            } else if gap < 0.0 {
                return Err(Error::Size);
            }
            let m = crate::solid::hull_mesh(&p);
            Solid::from_soup(m.0, m.1, feat)
        }
        Wrap::Box => {
            if (0..3).any(|i| hi[i] - lo[i] < 1e-6) {
                return Err(Error::Size);
            }
            make::prism(&rect([lo[0], lo[1]], [hi[0], hi[1]]), &Frame::XY, [lo[2], hi[2]], 0.0, feat)
        }
        Wrap::Cylinder => {
            let c = b.center();
            let r = pts.iter().map(|p| dist2([p[0], p[1]], [c[0], c[1]])).fold(0.0, f64::max) + gap;
            if r <= 0.0 || hi[2] - lo[2] < 1e-6 {
                return Err(Error::Size);
            }
            // Der eckige Rand soll alles einschließen.
            let r = r / (PI / segments(r) as f64).cos();
            flat(Loop::circle([c[0], c[1]], r, 0), [lo[2], hi[2]], &Frame::XY, feat)
        }
    }
}

/// Verzahnt zwei Körper dort, wo sie sich überschneiden: abwechselnd verliert der eine und der andere ein Stück.
pub fn fingers(a: &Solid, b: &Solid, n: usize, play: f64, feat: u32) -> Result<[Solid; 2], Error> {
    if !(2..=500).contains(&n) {
        return Err(Error::Count);
    }
    let both = boolean(a, b, Op::Intersect)?;
    let mut cut: [Vec<Arc<Solid>>; 2] = Default::default();
    for o in both.split_parts()? {
        if o.mass().volume < 1e-6 {
            continue;
        }
        // Längste gerade Kante der Überschneidung.
        let (d, _) = o
            .edges()
            .iter()
            .map(|e| o.edge_pts(e))
            .filter(|p| p.windows(2).all(|w| len(cross(unit(sub(w[1], w[0])), unit(sub(p[p.len() - 1], p[0])))) < 1e-4))
            .map(|p| (unit(sub(p[p.len() - 1], p[0])), dist(p[p.len() - 1], p[0])))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .ok_or(Error::Nothing)?;
        let (lo, hi) = o.verts.iter().map(|p| dot(*p, d)).fold((f64::INFINITY, f64::NEG_INFINITY), |x, v| (x.0.min(v), x.1.max(v)));
        let step = (hi - lo) / n as f64;
        if play >= step || play < 0.0 {
            return Err(Error::Size);
        }
        let r = len(o.bounds().size()) + 1.0;
        let mid = o.bounds().center();
        let f = Frame::on(mad(mid, d, -dot(mid, d)), d);
        for i in 0..n {
            // Außen reichen die Schnitte über das Ende hinaus, innen kommt je Seite das halbe Spiel dazu.
            let from = if i == 0 { lo - 1.0 } else { lo + step * i as f64 - play / 2.0 };
            let to = if i + 1 == n { hi + 1.0 } else { lo + step * (i + 1) as f64 + play / 2.0 };
            let s = make::slab(&f, r, [from, to], Name { feat, part: 1, copy: i as u32 });
            cut[(i + 1) % 2].push(Arc::new(boolean(&s, &grown(&o, d, play / 2.0), Op::Intersect)?));
        }
    }
    if cut[0].is_empty() {
        return Err(Error::Nothing);
    }
    Ok([boolean(a, &unite(&cut[0])?, Op::Cut)?, boolean(b, &unite(&cut[1])?, Op::Cut)?])
}
/// Quer zu `d` um das Spiel vergrößerter Ausschnitt, damit auch die Stirnseiten Luft bekommen.
fn grown(o: &Solid, d: V3, play: f64) -> Solid {
    if play <= 0.0 {
        return o.clone();
    }
    crate::offset::shift_faces(o, &|f| match o.faces[f as usize].surf {
        Surf::Plane { n, .. } if dot(n, d).abs() > 0.999 => crate::offset::Shift::Stay,
        _ => crate::offset::Shift::By(play),
    })
    .unwrap_or_else(|_| o.clone())
}

/// Rahmen in der Mitte einer rechteckigen Stirnfläche: x längs, z nach außen; dazu Länge und Breite.
fn stand(s: &Solid, f: u32) -> Result<(Frame, f64, f64), Error> {
    let Surf::Plane { .. } = s.faces[f as usize].surf else { return Err(Error::NotFlat) };
    let (p, n) = s.face_point(f).ok_or(Error::NoFace)?;
    let e = s.edges().iter().filter(|e| e.faces.contains(&f)).flat_map(|e| s.edge_pts(e).windows(2).map(|w| sub(w[1], w[0])).collect::<Vec<_>>()).max_by(|a, b| len(*a).total_cmp(&len(*b))).ok_or(Error::NoFace)?;
    let x = unit(e);
    let y = cross(n, x);
    let g = Frame { o: p, x, y };
    let b = Bounds::of((0..s.tris.len()).filter(|i| s.of[*i] == f).flat_map(|i| s.tri(i)).map(|p| [g.to2(p)[0], g.to2(p)[1], 0.0]));
    let (c, d) = (b.center(), b.size());
    Ok(if d[0] >= d[1] { (Frame { o: g.at([c[0], c[1]]), x, y }, d[0], d[1]) } else { (Frame { o: g.at([c[0], c[1]]), x: y, y: mul(x, -1.0) }, d[1], d[0]) })
}
/// Zapfen an der Stirnfläche `f` und passende Schlitze in `into`. `size` ist Breite und Länge der Zapfen; Länge 0 reicht hindurch.
pub fn tabs(a: &Solid, f: u32, into: &Solid, n: usize, size: [f64; 2], play: f64, feat: u32) -> Result<[Solid; 2], Error> {
    let (fr, long, wide) = stand(a, f)?;
    if !(1..=200).contains(&n) {
        return Err(Error::Count);
    }
    if size[0] <= 0.0 || size[0] * n as f64 >= long + 1e-9 || play < 0.0 || size[1] < 0.0 {
        return Err(Error::Size);
    }
    let far = len(into.bounds().size()) + dist(fr.o, into.bounds().center());
    let at: Vec<f64> = (0..n).map(|i| ((i as f64 + 0.5) / n as f64 - 0.5) * long).collect();
    let bar = |x: f64, grow: f64, h: [f64; 2], k: u32| -> Result<Solid, Error> {
        let mut s = make::prism(&rect([x - size[0] / 2.0 - grow, -wide / 2.0 - grow], [x + size[0] / 2.0 + grow, wide / 2.0 + grow]), &fr, h, 0.0, feat)?;
        s.faces.iter_mut().for_each(|f| f.name.copy = k);
        Ok(s)
    };
    // Wie weit das Gegenstück hinter der Stirnfläche reicht.
    let mut end: f64 = 0.0;
    for x in &at {
        let hit = boolean(&bar(*x, 0.0, [-0.01, far], 0)?, into, Op::Intersect)?;
        end = hit.verts.iter().map(|p| fr.height(*p)).fold(end, f64::max);
    }
    if end < 1e-3 {
        return Err(Error::Nothing);
    }
    let through = size[1] == 0.0 || size[1] >= end - 1e-6;
    let deep = if size[1] == 0.0 { end } else { size[1] };
    let mut add = vec![Arc::new(a.clone())];
    let mut cut = vec![];
    for (i, x) in at.iter().enumerate() {
        add.push(Arc::new(bar(*x, 0.0, [0.0, deep], i as u32)?));
        cut.push(Arc::new(block(bar(*x, play / 2.0, [-0.01, if through { end + 0.01 } else { deep + play }], i as u32)?, 1)));
    }
    Ok([unite(&add)?, boolean(into, &unite(&cut)?, Op::Cut)?])
}

/// Freistiche in einspringenden Ecken, damit ein runder Fräser oder Laser scharfkantige Teile aufnimmt.
pub fn reliefs(s: &Solid, edges: &[usize], d: f64, side: bool, feat: u32) -> Result<Solid, Error> {
    if d <= 0.0 {
        return Err(Error::Size);
    }
    let r = d / 2.0;
    let mut cut = vec![];
    for (k, i) in edges.iter().enumerate() {
        let e = &s.edges()[*i];
        let p = s.edge_pts(e);
        if e.convex || e.closed || p.len() < 2 || circle_of(&p, false).is_some() {
            continue;
        }
        let (a, b) = (p[0], p[p.len() - 1]);
        let z = unit(sub(b, a));
        // Beide Wände: von der Kante weg in die Fläche hinein.
        let [u, v] = e.faces.map(|f| {
            let q = s.face_point(f).map_or([0.0; 3], |q| q.0);
            let n = s.face_point(f).map_or([0.0; 3], |q| q.1);
            let w = unit(cross(n, z));
            if dot(w, sub(q, a)) < 0.0 { mul(w, -1.0) } else { w }
        });
        // Der Kreis läuft durch die Ecke: zur Mitte hin oder seitlich in eine Wand.
        let dir = if side { u } else { unit(add(u, v)) };
        if len(dir) < 0.5 {
            continue;
        }
        let f = Frame::on(mad(a, dir, r), z);
        let mut t = flat(Loop::circle([0.0; 2], r * 1.0005, 0), [-1e-3, dist(a, b) + 1e-3], &f, feat)?;
        t.faces.iter_mut().for_each(|f| f.name.copy = k as u32);
        cut.push(Arc::new(t));
    }
    if cut.is_empty() {
        return Err(Error::Pick);
    }
    boolean(s, &unite(&cut)?, Op::Cut)
}

/// Maße eines Schraubdoms.
#[derive(Clone, Copy, Debug)]
pub struct Boss {
    pub d: f64,
    pub h: f64,
    pub hole: f64,
    pub deep: f64,
    pub draft: f64,
    pub ribs: usize,
    pub reach: f64,
}
impl Boss {
    /// Dom mit Loch und Rippen; z zeigt vom Boden weg.
    pub fn solid(&self, f: &Frame, feat: u32) -> Result<Solid, Error> {
        let (r, q) = (self.d / 2.0, self.hole / 2.0);
        let slope = self.draft.to_radians().tan();
        if q < 0.0 || r - q < 0.2 || self.h <= 0.0 || self.deep < 0.0 || !(0.0..20.0).contains(&self.draft) || self.ribs > 12 {
            return Err(Error::Size);
        }
        // Mit Schräge wird der Dom nach unten dicker.
        let foot = r + slope * self.h;
        let mut all = vec![Arc::new(make::prism(&Region::new(Loop::circle([0.0; 2], foot, 1), vec![]), f, [0.0, self.h], -self.draft, feat)?)];
        if self.ribs > 0 {
            if self.reach <= 0.0 {
                return Err(Error::Size);
            }
            let t = ((r - q) * 0.6).max(0.6);
            let top = self.h * 0.8;
            for i in 0..self.ribs {
                let a = TAU * i as f64 / self.ribs as f64;
                let x = add(mul(f.x, a.cos()), mul(f.y, a.sin()));
                let side = Frame { o: f.o, x, y: f.n() };
                let l = Loop::polygon(vec![[q + (r - q) / 2.0, 0.0], [foot + self.reach, 0.0], [r, top], [q + (r - q) / 2.0, top]]);
                let mut s = flat(l, [-t / 2.0, t / 2.0], &side, feat)?;
                s.faces.iter_mut().for_each(|f| f.name.copy = i as u32 + 1);
                all.push(Arc::new(block(s, 1)));
            }
        }
        let body = unite(&all)?;
        if q == 0.0 {
            return Ok(body);
        }
        let deep = if self.deep == 0.0 { self.h } else { self.deep.min(self.h) };
        let hole = flat(Loop::circle([0.0; 2], q, 1), [self.h - deep, self.h + 1.0], f, feat)?;
        boolean(&body, &block(hole, 2), Op::Cut)
    }
}

/// Steg oder Nut entlang eines ringförmigen Rands, damit Gehäusehälften ineinandergreifen.
#[allow(clippy::too_many_arguments)]
pub fn lip(s: &Solid, f: u32, w: f64, h: f64, play: f64, groove: bool, outside: bool, feat: u32) -> Result<Solid, Error> {
    let Surf::Plane { .. } = s.faces[f as usize].surf else { return Err(Error::NotFlat) };
    if w <= 0.0 || h <= 0.0 || play < 0.0 {
        return Err(Error::Size);
    }
    let (p, n) = s.face_point(f).ok_or(Error::NoFace)?;
    let fr = Frame::on(p, n);
    let list: Vec<[u32; 3]> = (0..s.tris.len()).filter(|i| s.of[*i] == f).map(|i| s.tris[i]).collect();
    let mut loops: Vec<Loop> = rim(&list).iter().map(|l| Loop::polygon(l.iter().map(|v| fr.to2(s.verts[*v as usize])).collect())).collect();
    loops.iter_mut().for_each(|l| {
        // Kurze Abschnitte gehören zu einer Rundung und bilden zusammen eine Fläche.
        let n = l.pts.len();
        let turn = |i: usize| {
            let d = |k: usize| unit2(sub2(l.pts[(k + 1) % n], l.pts[k % n]));
            dot2(d(i + n - 1), d(i)) > 0.9
        };
        let mut id = 0;
        let ids: Vec<u32> = (0..n).map(|i| { if !turn(i) { id += 1; } id }).collect();
        l.src.iter_mut().zip(ids).for_each(|(s, i)| *s = (i, if n > 40 { make::Trace::Free } else { s.1 }));
    });
    let k = (0..loops.len()).max_by(|a, b| loops[*a].area().abs().total_cmp(&loops[*b].area().abs())).ok_or(Error::NoFace)?;
    let outer = loops.swap_remove(k);
    if loops.is_empty() {
        return Err(Error::NoRim);
    }
    let w = if groove { w + play } else { w };
    // Positive Werte schieben jeden Rand vom Material weg.
    let ring = if outside {
        let inner = outer.offset(-w);
        vec![(outer.clone(), vec![inner])]
    } else {
        loops.iter().map(|l| (l.offset(-w), vec![l.clone()])).collect()
    };
    let area = |r: &(Loop, Vec<Loop>)| r.0.area().abs() - r.1[0].area().abs();
    if ring.iter().any(|r| area(r) <= 0.0) {
        return Err(Error::Thickness);
    }
    let mut all = vec![];
    for (o, i) in ring {
        let (mut o, mut i) = (o, i);
        // Schnittkörper ragen über den Rand hinaus, damit nichts Hauchdünnes stehen bleibt.
        if groove {
            if outside { o = o.offset(0.05) } else { i = i.iter().map(|l| l.offset(0.05)).collect() }
        }
        all.push(Arc::new(make::prism(&Region::new(o, i), &fr, if groove { [-(h + play), 0.05] } else { [0.0, h] }, 0.0, feat)?));
    }
    boolean(s, &unite(&all)?, if groove { Op::Cut } else { Op::Join })
}

/// Schnapphaken: Breite, Dicke, Länge, Überstand der Nase und Einführwinkel.
#[derive(Clone, Copy, Debug)]
pub struct Snap {
    pub w: f64,
    pub t: f64,
    pub len: f64,
    pub hook: f64,
    pub angle: f64,
}
impl Snap {
    fn nose(&self) -> f64 {
        self.hook / self.angle.to_radians().tan()
    }
    fn side(f: &Frame) -> Frame {
        Frame { o: f.o, x: f.x, y: f.n() }
    }
    /// Federarm mit Nase; er steht auf der Ebene und die Nase zeigt nach x.
    pub fn solid(&self, f: &Frame, feat: u32) -> Result<Solid, Error> {
        let Snap { w, t, len, hook, angle } = *self;
        if w <= 0.0 || t <= 0.0 || len <= t || hook <= 0.0 || !(10.0..=80.0).contains(&angle) {
            return Err(Error::Size);
        }
        let rest = 0.3 * t;
        // Hohlkehle am Fuß, dort bricht ein Haken zuerst.
        let r = (t * 0.6).min(len * 0.2);
        let mut p: Vec<V2> = (0..=8).map(|i| polar([t + r, r], r, -PI / 2.0 - PI / 2.0 * i as f64 / 8.0)).collect();
        let mut id: Vec<u32> = vec![0; 8];
        p.extend([[t, len], [t + hook, len], [t + hook, len + rest], [t, len + rest + self.nose()], [0.0, len + rest + self.nose()], [0.0, 0.0]]);
        id.extend([1, 2, 3, 4, 5, 6, 7]);
        let mut l = Loop::polygon(p);
        l.src.iter_mut().zip(id).for_each(|(s, i)| s.0 = i);
        l.pts.iter_mut().for_each(|p| p[0] -= t / 2.0);
        flat(l, [-w / 2.0, w / 2.0], &Self::side(f), feat)
    }
    /// Raum, den der Haken beim Einrasten im Gegenstück braucht.
    pub fn pocket(&self, f: &Frame, play: f64, feat: u32) -> Result<Solid, Error> {
        let l = rect([-self.t / 2.0 - self.hook - play, 0.0], [self.t / 2.0 + self.hook + play, 0.0]);
        let (a, b) = (l.outer.pts[0][0], l.outer.pts[1][0]);
        let up = self.len + 0.3 * self.t + self.nose() + play;
        let arm = make::prism(&rect([a, -0.01], [self.t / 2.0 + play, up]), &Self::side(f), [-self.w / 2.0 - play, self.w / 2.0 + play], 0.0, feat)?;
        let nose = make::prism(&rect([a, self.len - play / 2.0], [b, up]), &Self::side(f), [-self.w / 2.0 - play, self.w / 2.0 + play], 0.0, feat)?;
        unite(&[Arc::new(block(arm, 1)), Arc::new(block(nose, 2))])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::make::{Prim, primitive};
    use crate::offset::shell;

    fn near(a: f64, b: f64, tol: f64) {
        assert!((a - b).abs() <= tol * b.abs().max(1e-9), "{a} statt {b}");
    }
    fn vol(s: &Solid) -> f64 {
        s.mass().volume
    }
    fn cuboid(w: f64, d: f64, h: f64, at: V3, feat: u32) -> Solid {
        primitive(Prim::Box, [w, d, h], &Frame { o: at, ..Frame::XY }, feat).unwrap()
    }
    fn top(s: &Solid) -> u32 {
        (0..s.faces.len() as u32).filter(|f| matches!(s.faces[*f as usize].surf, Surf::Plane { n, .. } if n[2] > 0.99)).max_by(|a, b| s.face_point(*a).unwrap().0[2].total_cmp(&s.face_point(*b).unwrap().0[2])).unwrap()
    }

    #[test]
    fn grids() {
        let r = rect([0.0, 0.0], [60.0, 40.0]);
        for c in Cell::ALL {
            let g = grid(&r, &Frame::XY, [0.0, 2.0], c, 6.0, 1.5, 3.0, true, 1).unwrap();
            let b = g.bounds();
            assert!(b.min[0] >= 3.0 - 1e-9 && b.max[0] <= 57.0 + 1e-9 && g.parts() > 10, "{c:?}");
            let part = grid(&r, &Frame::XY, [0.0, 2.0], c, 6.0, 1.5, 3.0, false, 1).unwrap();
            assert!(vol(&part) > vol(&g));
            // Anteil der Öffnungen weit innen: Zelle zu Raster.
            let big = grid(&rect([0.0, 0.0], [300.0, 300.0]), &Frame::XY, [0.0, 1.0], c, 6.0, 1.5, 0.0, false, 1).unwrap();
            let share = match c {
                Cell::Hex | Cell::Square => 0.64,
                Cell::Round => 0.64 * PI / 12f64.sqrt(),
                Cell::Triangle => (6.0f64 / 8.25).powi(2),
            };
            near(vol(&big) / 90000.0, share, 3e-2);
        }
    }
    #[test]
    fn cells_and_wraps() {
        let (a, b) = (Arc::new(cuboid(20.0, 20.0, 20.0, [0.0; 3], 1)), Arc::new(cuboid(20.0, 20.0, 20.0, [10.0, 0.0, 0.0], 2)));
        let c = cells(&[a.clone(), b.clone()]).unwrap();
        assert_eq!(c.len(), 3);
        c.iter().for_each(|c| near(vol(c), 4000.0, 1e-9));
        for x in &c {
            assert!(holds(x, within(x).unwrap()));
        }
        // Hohlraum in einer geschlossenen Dose.
        let can = Arc::new(shell(&a, &[], 2.0, 3).unwrap());
        let c = cells(&[can]).unwrap();
        assert_eq!(c.len(), 2);
        assert!(c.iter().any(|c| (vol(c) - 4096.0).abs() < 1e-6));
        near(vol(&wrap(&[a.clone(), b.clone()], Wrap::Box, 1.0, 4).unwrap()), 32.0 * 22.0 * 22.0, 1e-9);
        near(vol(&wrap(&[a.clone(), b.clone()], Wrap::Convex, 0.0, 4).unwrap()), 12000.0, 1e-9);
        let far = Arc::new(cuboid(20.0, 20.0, 20.0, [40.0, 0.0, 20.0], 2));
        assert!(vol(&wrap(&[a.clone(), far], Wrap::Convex, 1.0, 4).unwrap()) > 30000.0);
        assert!(boolean(&a, &wrap(std::slice::from_ref(&a), Wrap::Cylinder, 0.0, 4).unwrap(), Op::Cut).unwrap().is_empty());
    }
    #[test]
    fn plates_interlock() {
        // Zwei Platten über Eck.
        let a = cuboid(100.0, 60.0, 5.0, [0.0; 3], 1);
        let b = cuboid(5.0, 60.0, 50.0, [47.5, 0.0, 0.0], 2);
        let [x, y] = fingers(&a, &b, 5, 0.0, 3).unwrap();
        near(vol(&x) + vol(&y), 30000.0 + 15000.0 - 1500.0, 1e-9);
        near(vol(&x), 30000.0 - 2.0 * 300.0, 1e-9);
        assert!(boolean(&x, &y, Op::Intersect).unwrap().is_empty() || vol(&boolean(&x, &y, Op::Intersect).unwrap()) < 1e-6, "{}", vol(&boolean(&x, &y, Op::Intersect).unwrap()));
        let [u, v] = fingers(&a, &b, 5, 0.2, 3).unwrap();
        assert!(vol(&u) < vol(&x) && vol(&v) < vol(&y));
        // Eine Platte steht auf der anderen.
        let base = cuboid(100.0, 100.0, 5.0, [0.0, 0.0, -5.0], 1);
        let wall = cuboid(80.0, 5.0, 40.0, [0.0; 3], 2);
        let f = (0..wall.faces.len() as u32).find(|f| wall.face_point(*f).unwrap().1[2] < -0.9).unwrap();
        let [w, g] = tabs(&wall, f, &base, 3, [10.0, 0.0], 0.2, 3).unwrap();
        near(vol(&w), 16000.0 + 3.0 * 250.0, 1e-9);
        near(vol(&g), 50000.0 - 3.0 * 10.2 * 5.2 * 5.0, 1e-9);
        let inner: Vec<usize> = (0..g.edges().len()).filter(|i| !g.edges()[*i].convex).collect();
        assert_eq!(inner.len(), 12);
        for side in [false, true] {
            let r = reliefs(&g, &inner, 2.0, side, 4).unwrap();
            assert!(vol(&r) < vol(&g) - 1.0 && r.parts() == 1);
        }
        assert_eq!(reliefs(&base, &[0], 2.0, false, 4).unwrap_err(), Error::Pick);
    }
    #[test]
    fn plastic_details() {
        let b = Boss { d: 8.0, h: 12.0, hole: 3.0, deep: 10.0, draft: 1.0, ribs: 4, reach: 4.0 };
        let s = b.solid(&Frame::XY, 1).unwrap();
        near(s.bounds().max[2], 12.0, 1e-9);
        assert!(vol(&s) > PI * 16.0 * 12.0 - PI * 2.25 * 10.0 && s.parts() == 1);
        let plain = Boss { draft: 0.0, ribs: 0, ..b }.solid(&Frame::XY, 1).unwrap();
        near(vol(&plain), PI * (16.0 * 12.0 - 22.5), 3e-3);
        let cup = cuboid(60.0, 40.0, 20.0, [0.0; 3], 1);
        let cup = shell(&cup, &[top(&cup)], 3.0, 2).unwrap();
        let (f, v) = (top(&cup), vol(&cup));
        let ring = |a: f64, b: f64, w: f64| (a * b) - (a - 2.0 * w) * (b - 2.0 * w);
        near(vol(&lip(&cup, f, 1.5, 2.0, 0.1, false, false, 3).unwrap()) - v, ring(57.0, 37.0, 1.5) * 2.0, 1e-9);
        near(vol(&lip(&cup, f, 1.5, 2.0, 0.1, false, true, 3).unwrap()) - v, ring(60.0, 40.0, 1.5) * 2.0, 1e-9);
        near(v - vol(&lip(&cup, f, 1.5, 2.0, 0.1, true, false, 3).unwrap()), ring(57.2, 37.2, 1.6) * 2.1, 1e-9);
        assert_eq!(lip(&cuboid(9.0, 9.0, 9.0, [0.0; 3], 1), 0, 1.0, 1.0, 0.0, false, false, 3).unwrap_err(), Error::NoRim);
        let h = Snap { w: 6.0, t: 1.5, len: 12.0, hook: 1.0, angle: 30.0 };
        let s = h.solid(&Frame::XY, 1).unwrap();
        near(s.bounds().size()[1], 6.0, 1e-9);
        let gap = boolean(&s, &h.pocket(&Frame::XY, 0.3, 2).unwrap(), Op::Cut).unwrap();
        // Nur die Hohlkehle am Fuß ragt aus der Tasche.
        assert!(vol(&gap) < 2.0, "{}", vol(&gap));
    }
}
