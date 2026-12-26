//! Freie Formen: Ein grobes Netz aus Vierecken zieht eine weiche Fläche hinter sich her.

use crate::Error;
use crate::math::*;
use crate::patch::Patch;
use crate::solid::{Face, Name, Solid, Surf};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

/// Kante als sortiertes Eckenpaar.
pub type Rib = [u32; 2];
pub fn rib(a: u32, b: u32) -> Rib {
    [a.min(b), a.max(b)]
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Cage {
    pub verts: Vec<V3>,
    pub faces: Vec<Vec<u32>>,
    /// Kanten, die scharf bleiben.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub sharp: BTreeSet<Rib>,
    /// Spiegelbildlich bearbeiten, je Achse durch den Nullpunkt.
    #[serde(default)]
    pub mirror: [bool; 3],
}
/// Ausgangsform.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Start {
    #[default]
    Box,
    Ball,
    Cylinder,
    Ring,
    Sheet,
}
/// Auswahl im Netz.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Grip {
    pub verts: BTreeSet<u32>,
    pub edges: BTreeSet<Rib>,
    pub faces: BTreeSet<u32>,
}
impl Grip {
    pub fn is_empty(&self) -> bool {
        self.verts.is_empty() && self.edges.is_empty() && self.faces.is_empty()
    }
    pub fn face(f: impl IntoIterator<Item = u32>) -> Grip {
        Grip { faces: f.into_iter().collect(), ..Grip::default() }
    }
    pub fn edge(e: impl IntoIterator<Item = Rib>) -> Grip {
        Grip { edges: e.into_iter().collect(), ..Grip::default() }
    }
    pub fn vert(v: impl IntoIterator<Item = u32>) -> Grip {
        Grip { verts: v.into_iter().collect(), ..Grip::default() }
    }
}

fn sides(f: &[u32]) -> impl Iterator<Item = (u32, u32)> + '_ {
    (0..f.len()).map(|i| (f[i], f[(i + 1) % f.len()]))
}

impl Cage {
    /// Ausgangsform mit Größe und Teilung je Richtung.
    pub fn start(s: Start, size: V3, n: [usize; 3]) -> Cage {
        let n = n.map(|v| v.clamp(1, 32));
        let mut c = Cage::default();
        let h = mul(size, 0.5);
        match s {
            Start::Box | Start::Ball => {
                let mut seen: BTreeMap<[usize; 3], u32> = BTreeMap::new();
                let mut at = |c: &mut Cage, i: [usize; 3]| {
                    *seen.entry(i).or_insert_with(|| {
                        let u: V3 = std::array::from_fn(|k| 2.0 * i[k] as f64 / n[k] as f64 - 1.0);
                        c.verts.push(if s == Start::Ball { unit(u) } else { u });
                        c.verts.len() as u32 - 1
                    })
                };
                for d in 0..3 {
                    let (u, v) = ((d + 1) % 3, (d + 2) % 3);
                    for (top, i, j) in (0..2).flat_map(|t| (0..n[u]).flat_map(move |i| (0..n[v]).map(move |j| (t == 1, i, j)))) {
                        let mut q = [[i, j], [i + 1, j], [i + 1, j + 1], [i, j + 1]].map(|p| {
                            let mut k = [0; 3];
                            (k[d], k[u], k[v]) = (if top { n[d] } else { 0 }, p[0], p[1]);
                            at(&mut c, k)
                        });
                        if !top {
                            q.reverse();
                        }
                        c.faces.push(q.to_vec());
                    }
                }
                if s == Start::Ball {
                    // Die Fläche läuft innen am Netz vorbei; das Netz rückt nach, bis sie auf der Kugel liegt.
                    let on: Vec<V3> = c.verts.clone();
                    for _ in 0..12 {
                        let l = Mesh { verts: c.verts.clone(), faces: c.faces.clone(), sharp: BTreeSet::new() }.limit();
                        c.verts.iter_mut().zip(&on).zip(l).for_each(|((v, o), l)| *v = add(*v, sub(*o, l)));
                    }
                }
                c.verts.iter_mut().for_each(|v| *v = [h[0] * v[0], h[1] * v[1], h[2] * v[2]]);
            }
            Start::Cylinder => {
                let (m, r) = (n[0].max(3), n[2]);
                for z in 0..=r {
                    for i in 0..m {
                        let a = TAU * i as f64 / m as f64;
                        c.verts.push([h[0] * a.cos(), h[1] * a.sin(), size[2] * (z as f64 / r as f64 - 0.5)]);
                    }
                }
                let at = |z: usize, i: usize| (z * m + i % m) as u32;
                for z in 0..r {
                    (0..m).for_each(|i| c.faces.push(vec![at(z, i), at(z, i + 1), at(z + 1, i + 1), at(z + 1, i)]));
                }
                c.faces.push((0..m).rev().map(|i| at(0, i)).collect());
                c.faces.push((0..m).map(|i| at(r, i)).collect());
                for z in [0, r] {
                    (0..m).for_each(|i| _ = c.sharp.insert(rib(at(z, i), at(z, i + 1))));
                }
            }
            Start::Ring => {
                let (m, r) = (n[0].max(3), n[2].max(3));
                let t = h[2];
                for i in 0..m {
                    let a = TAU * i as f64 / m as f64;
                    for j in 0..r {
                        let b = TAU * (j as f64 + 0.5) / r as f64;
                        let k = |h: f64| (h - t).max(t) + t * b.cos();
                        c.verts.push([k(h[0]) * a.cos(), k(h[1]) * a.sin(), t * b.sin()]);
                    }
                }
                let at = |i: usize, j: usize| ((i % m) * r + j % r) as u32;
                for i in 0..m {
                    (0..r).for_each(|j| c.faces.push(vec![at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)]));
                }
            }
            Start::Sheet => {
                for i in 0..=n[0] {
                    (0..=n[1]).for_each(|j| c.verts.push([size[0] * (i as f64 / n[0] as f64 - 0.5), size[1] * (j as f64 / n[1] as f64 - 0.5), 0.0]));
                }
                let at = |i: usize, j: usize| (i * (n[1] + 1) + j) as u32;
                for i in 0..n[0] {
                    (0..n[1]).for_each(|j| c.faces.push(vec![at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)]));
                }
            }
        }
        c
    }
    /// Taugt das Netz für eine Fläche?
    pub fn check(&self) -> Result<(), Error> {
        let n = self.verts.len() as u32;
        if self.faces.is_empty() {
            return Err(Error::Empty);
        }
        let mut seen: BTreeSet<(u32, u32)> = BTreeSet::new();
        for f in &self.faces {
            let own: BTreeSet<&u32> = f.iter().collect();
            if f.len() < 3 || own.len() != f.len() || f.iter().any(|v| *v >= n) || !sides(f).all(|s| seen.insert(s)) {
                return Err(Error::Failed);
            }
        }
        if self.faces.len() > 20_000 || self.verts.iter().flatten().any(|v| !v.is_finite()) { Err(Error::Failed) } else { Ok(()) }
    }
    /// Kante und ihre ein oder zwei Flächen.
    pub fn edges(&self) -> BTreeMap<Rib, Vec<u32>> {
        let mut m: BTreeMap<Rib, Vec<u32>> = BTreeMap::new();
        self.faces.iter().enumerate().for_each(|(i, f)| sides(f).for_each(|(a, b)| m.entry(rib(a, b)).or_default().push(i as u32)));
        m
    }
    pub fn normal(&self, f: u32) -> V3 {
        let f = &self.faces[f as usize];
        unit(sides(f).fold([0.0; 3], |s, (a, b)| add(s, cross(sub(self.verts[a as usize], self.verts[f[0] as usize]), sub(self.verts[b as usize], self.verts[f[0] as usize])))))
    }
    pub fn middle(&self, f: u32) -> V3 {
        let f = &self.faces[f as usize];
        mul(f.iter().fold([0.0; 3], |s, v| add(s, self.verts[*v as usize])), 1.0 / f.len() as f64)
    }
    /// Alle Ecken einer Auswahl.
    pub fn verts_of(&self, g: &Grip) -> BTreeSet<u32> {
        let n = self.verts.len() as u32;
        g.verts.iter().copied().chain(g.edges.iter().flatten().copied()).chain(g.faces.iter().filter_map(|f| self.faces.get(*f as usize)).flatten().copied()).filter(|v| *v < n).collect()
    }
    /// Mitte und mittlere Richtung nach außen.
    pub fn pivot(&self, g: &Grip) -> Option<(V3, V3)> {
        let v = self.verts_of(g);
        if v.is_empty() {
            return None;
        }
        let o = mul(v.iter().fold([0.0; 3], |s, i| add(s, self.verts[*i as usize])), 1.0 / v.len() as f64);
        let near = |f: &Vec<u32>| f.iter().any(|i| v.contains(i));
        let n = (0..self.faces.len() as u32).filter(|f| if g.faces.is_empty() { near(&self.faces[*f as usize]) } else { g.faces.contains(f) }).fold([0.0; 3], |s, f| add(s, self.normal(f)));
        let n = unit(n);
        Some((o, if len(n) < 0.5 { [0.0, 0.0, 1.0] } else { n }))
    }
    /// Ergänzt die Spiegelbilder einer Auswahl; dazu gehört je Bild seine Spiegelung.
    fn twins(&self, g: &Grip) -> Vec<(Grip, V3)> {
        let mut out = vec![(g.clone(), [1.0; 3])];
        let tol = 1e-4 * len(Bounds::of(self.verts.iter().copied()).size()).max(1e-6);
        for d in (0..3).filter(|d| self.mirror[*d]) {
            let to: Vec<Option<u32>> = self.verts.iter().map(|p| {
                let mut q = *p;
                q[d] = -q[d];
                self.verts.iter().position(|r| dist(*r, q) < tol).map(|i| i as u32)
            }).collect();
            let faces: HashMap<Vec<u32>, u32> = self.faces.iter().enumerate().map(|(i, f)| { let mut f = f.clone(); f.sort_unstable(); (f, i as u32) }).collect();
            for (g, k) in out.clone() {
                let v = |i: &u32| to.get(*i as usize).copied().flatten();
                let mut k = k;
                k[d] = -k[d];
                let t = Grip {
                    verts: g.verts.iter().filter_map(v).collect(),
                    edges: g.edges.iter().filter_map(|e| Some(rib(v(&e[0])?, v(&e[1])?))).collect(),
                    faces: g.faces.iter().filter_map(|f| { let mut l = self.faces.get(*f as usize)?.iter().map(v).collect::<Option<Vec<u32>>>()?; l.sort_unstable(); faces.get(&l).copied() }).collect(),
                };
                out.push((t, k));
            }
        }
        out
    }
    fn both(&self, g: &Grip) -> Grip {
        self.twins(g).into_iter().fold(Grip::default(), |mut s, (g, _)| {
            s.verts.extend(g.verts);
            s.edges.extend(g.edges);
            s.faces.extend(g.faces);
            s
        })
    }
    /// Bewegt die Auswahl. Spiegelbilder folgen spiegelverkehrt, Ecken auf der Spiegelebene bleiben darauf.
    pub fn shift(&mut self, g: &Grip, m: &dyn Fn(V3) -> V3) {
        let old = self.verts.clone();
        let mut sum: BTreeMap<u32, (V3, f64)> = BTreeMap::new();
        for (t, k) in self.twins(g) {
            let flip = |p: V3| [p[0] * k[0], p[1] * k[1], p[2] * k[2]];
            for v in self.verts_of(&t) {
                let p = old[v as usize];
                let e = sum.entry(v).or_insert(([0.0; 3], 0.0));
                *e = (add(e.0, flip(m(flip(p)))), e.1 + 1.0);
            }
        }
        for (v, (p, n)) in sum {
            self.verts[v as usize] = mul(p, 1.0 / n);
        }
    }
    /// Zieht Flächen als Ganzes heraus. Offene Kanten bekommen einen neuen Streifen. Gibt die neue Auswahl.
    pub fn extrude(&mut self, g: &Grip, d: f64) -> Result<Grip, Error> {
        let all = self.both(g);
        if !all.faces.is_empty() {
            let n: BTreeMap<u32, V3> = self.verts_of(&Grip::face(all.faces.iter().copied())).into_iter().map(|v| {
                let l: Vec<V3> = all.faces.iter().filter(|f| self.faces[**f as usize].contains(&v)).map(|f| self.normal(*f)).collect();
                let s = unit(l.iter().fold([0.0; 3], |s, n| add(s, *n)));
                let k = l.iter().map(|n| dot(*n, s)).fold(1.0, f64::min).max(0.3);
                (v, mul(s, 1.0 / k))
            }).collect();
            let on = |s: &Cage, v: u32, e: usize| s.mirror[e] && s.verts[v as usize][e].abs() < 1e-6;
            let mut to: BTreeMap<u32, u32> = BTreeMap::new();
            for (v, n) in &n {
                let mut p = mad(self.verts[*v as usize], *n, d);
                (0..3).filter(|e| on(self, *v, *e)).for_each(|e| p[e] = 0.0);
                self.verts.push(p);
                to.insert(*v, self.verts.len() as u32 - 1);
            }
            let half: BTreeSet<(u32, u32)> = all.faces.iter().flat_map(|f| sides(&self.faces[*f as usize]).collect::<Vec<_>>()).collect();
            let mut walls: Vec<Vec<u32>> = half.iter().filter(|(a, b)| !half.contains(&(*b, *a)))
                // Auf der Spiegelebene stoßen beide Hälften aneinander, dort braucht es keine Wand.
                .map(|(a, b)| vec![*a, *b, to[b], to[a]]).collect();
            for f in &all.faces {
                self.faces[*f as usize].iter_mut().for_each(|v| *v = to[v]);
            }
            let moved: Vec<Rib> = self.sharp.iter().filter(|e| to.contains_key(&e[0]) && to.contains_key(&e[1])).copied().collect();
            moved.iter().for_each(|e| _ = self.sharp.insert(rib(to[&e[0]], to[&e[1]])));
            self.faces.append(&mut walls);
            self.compact();
            // Nach dem Aufräumen heißen die Flächen noch gleich, nur Ecken zählen neu.
            return Ok(Grip::face(g.faces.iter().copied()));
        }
        let edges = self.edges();
        let rims: Vec<Rib> = all.edges.iter().filter(|e| edges.get(*e).is_some_and(|l| l.len() == 1)).copied().collect();
        if rims.is_empty() {
            return Err(Error::Pick);
        }
        let mut dirs: BTreeMap<u32, V3> = BTreeMap::new();
        let mut half = vec![];
        for e in &rims {
            let f = edges[e][0];
            let (a, b) = sides(&self.faces[f as usize]).find(|(a, b)| rib(*a, *b) == *e).ok_or(Error::Failed)?;
            let out = unit(cross(sub(self.verts[b as usize], self.verts[a as usize]), self.normal(f)));
            for v in [a, b] {
                let s = dirs.entry(v).or_default();
                *s = add(*s, out);
            }
            half.push((a, b));
        }
        let to: BTreeMap<u32, u32> = dirs.into_iter().map(|(v, n)| {
            self.verts.push(mad(self.verts[v as usize], unit(n), d));
            (v, self.verts.len() as u32 - 1)
        }).collect();
        self.faces.extend(half.iter().map(|(a, b)| vec![*b, *a, to[a], to[b]]));
        Ok(Grip::edge(g.edges.iter().filter(|e| rims.contains(e)).map(|e| rib(to[&e[0]], to[&e[1]]))))
    }
    /// Kleinere Fläche in jeder gewählten; `k` von 0 bis 1 ist der Anteil zur Mitte hin.
    pub fn inset(&mut self, g: &Grip, k: f64) -> Result<Grip, Error> {
        let all = self.both(g).faces;
        if all.is_empty() {
            return Err(Error::Pick);
        }
        for f in all {
            let (m, old) = (self.middle(f), self.faces[f as usize].clone());
            let n = self.verts.len() as u32;
            for v in &old {
                self.verts.push(lerp(self.verts[*v as usize], m, k.clamp(0.02, 0.98)));
            }
            let l = old.len() as u32;
            self.faces[f as usize] = (n..n + l).collect();
            for (i, (a, b)) in sides(&old).enumerate() {
                let i = i as u32;
                self.faces.push(vec![a, b, n + (i + 1) % l, n + i]);
            }
        }
        Ok(g.clone())
    }
    /// Kanten, die einer Kante quer durch die Vierecke gegenüberliegen, mit gleicher Laufrichtung.
    pub fn ring(&self, e: Rib) -> Vec<(u32, u32)> {
        let edges = self.edges();
        if !edges.contains_key(&e) {
            return vec![];
        }
        let mut seen: BTreeMap<Rib, (u32, u32)> = BTreeMap::from([(e, (e[0], e[1]))]);
        let mut todo = vec![(e[0], e[1])];
        while let Some((a, b)) = todo.pop() {
            for f in &edges[&rib(a, b)] {
                let f = &self.faces[*f as usize];
                if f.len() != 4 {
                    continue;
                }
                let Some(i) = (0..4).find(|i| rib(f[*i], f[(i + 1) % 4]) == rib(a, b)) else { continue };
                let (p, q) = (f[(i + 2) % 4], f[(i + 3) % 4]);
                let o = if f[i] == a { (q, p) } else { (p, q) };
                if let std::collections::btree_map::Entry::Vacant(s) = seen.entry(rib(p, q)) {
                    s.insert(o);
                    todo.push(o);
                }
            }
        }
        seen.into_values().collect()
    }
    /// Kanten, die eine Kante über Kreuzungen hinweg geradeaus fortsetzen.
    pub fn run(&self, e: Rib) -> Vec<Rib> {
        let edges = self.edges();
        let mut out = BTreeSet::from([e]);
        for (mut a, mut b) in [(e[0], e[1]), (e[1], e[0])] {
            loop {
                let at: Vec<&Rib> = edges.keys().filter(|x| x.contains(&b)).collect();
                let here = &edges[&rib(a, b)];
                let next = at.iter().filter(|x| edges[**x].iter().all(|f| !here.contains(f))).collect::<Vec<_>>();
                let rim = here.len() == 1;
                let go = if rim { at.iter().find(|x| ***x != rib(a, b) && edges[**x].len() == 1) } else if at.len() == 4 { next.first().copied() } else { None };
                let Some(n) = go.filter(|n| out.insert(***n)) else { break };
                (a, b) = (b, if n[0] == b { n[1] } else { n[0] });
            }
        }
        out.into_iter().collect()
    }
    /// Neuer Kantenzug quer zu einer Kante an der Stelle `t`.
    pub fn slice(&mut self, e: Rib, t: f64) -> Result<Grip, Error> {
        let mut new = BTreeSet::new();
        let list: Vec<Rib> = self.both(&Grip::edge([e])).edges.into_iter().collect();
        let mut done: BTreeSet<Rib> = BTreeSet::new();
        let twins: Vec<(Rib, V3)> = self.twins(&Grip::edge([e])).into_iter().filter_map(|(g, k)| Some((*g.edges.first()?, k))).collect();
        for e in list {
            if done.contains(&e) {
                continue;
            }
            let ring = self.ring(e);
            if ring.len() < 2 {
                return Err(Error::Pick);
            }
            done.extend(ring.iter().map(|(a, b)| rib(*a, *b)));
            // Liegt das Spiegelbild im selben Ring, muss die Mitte es bleiben.
            let same = twins.len() > 1 && twins.iter().skip(1).any(|(x, _)| ring.iter().any(|r| rib(r.0, r.1) == *x));
            let t = if same { 0.5 } else { t.clamp(0.05, 0.95) };
            let mid: BTreeMap<Rib, u32> = ring.iter().map(|(a, b)| {
                let p = lerp(self.verts[*a as usize], self.verts[*b as usize], t);
                self.verts.push(p);
                (rib(*a, *b), self.verts.len() as u32 - 1)
            }).collect();
            for (e, m) in &mid {
                if self.sharp.remove(e) {
                    self.sharp.extend([rib(e[0], *m), rib(*m, e[1])]);
                }
            }
            for i in 0..self.faces.len() {
                let f = self.faces[i].clone();
                let cut: Vec<usize> = (0..f.len()).filter(|k| mid.contains_key(&rib(f[*k], f[(k + 1) % f.len()]))).collect();
                match (f.len(), cut.as_slice()) {
                    (_, []) => {}
                    (4, [p, q]) if q - p == 2 => {
                        let m = |k: usize| mid[&rib(f[k], f[(k + 1) % 4])];
                        let (x, y) = (m(*p), m(*q));
                        self.faces[i] = vec![f[*p], x, y, f[(q + 1) % 4]];
                        self.faces.push(vec![x, f[p + 1], f[*q], y]);
                        new.insert(rib(x, y));
                    }
                    (4, [_, _, _, _]) => {
                        // Der Zug kreuzt sich selbst.
                        let m: Vec<u32> = (0..4).map(|k| mid[&rib(f[k], f[(k + 1) % 4])]).collect();
                        self.verts.push(mul(f.iter().fold([0.0; 3], |s, v| add(s, self.verts[*v as usize])), 0.25));
                        let c = self.verts.len() as u32 - 1;
                        self.faces[i] = vec![f[0], m[0], c, m[3]];
                        self.faces.extend([vec![m[0], f[1], m[1], c], vec![c, m[1], f[2], m[2]], vec![m[3], c, m[2], f[3]]]);
                        new.extend(m.iter().map(|m| rib(*m, c)));
                    }
                    _ => {
                        let mut l = vec![];
                        for (a, b) in sides(&f) {
                            l.push(a);
                            l.extend(mid.get(&rib(a, b)));
                        }
                        self.faces[i] = l;
                    }
                }
            }
        }
        Ok(Grip::edge(new))
    }
    /// Macht Kanten scharf oder wieder weich.
    pub fn crease(&mut self, g: &Grip, on: bool) {
        let g = self.both(g);
        let round: Vec<Rib> = g.faces.iter().filter_map(|f| self.faces.get(*f as usize)).flat_map(|f| sides(f).map(|(a, b)| rib(a, b)).collect::<Vec<_>>()).collect();
        for e in g.edges.into_iter().chain(round) {
            if on { self.sharp.insert(e) } else { self.sharp.remove(&e) };
        }
    }
    /// Entfernt Flächen; gewählte Kanten verbinden stattdessen ihre beiden Nachbarn.
    pub fn delete(&mut self, g: &Grip) -> Result<(), Error> {
        let g = self.both(g);
        let old = self.clone();
        if !g.faces.is_empty() {
            let mut i = 0;
            self.faces.retain(|_| { i += 1; !g.faces.contains(&(i - 1)) });
        } else if !g.edges.is_empty() {
            for e in &g.edges {
                let Some([p, q]) = self.edges().get(e).and_then(|l| <[u32; 2]>::try_from(l.as_slice()).ok()) else { continue };
                let (f, h) = (self.faces[p as usize].clone(), self.faces[q as usize].clone());
                let Some(i) = (0..f.len()).find(|i| rib(f[*i], f[(i + 1) % f.len()]) == *e) else { continue };
                let (a, b) = (f[i], f[(i + 1) % f.len()]);
                let Some(j) = h.iter().position(|v| *v == a) else { continue };
                // Rund um die erste Fläche ab b bis a, dann um die zweite von a bis b.
                let mut l: Vec<u32> = (0..f.len()).map(|k| f[(i + 1 + k) % f.len()]).collect();
                l.extend((1..h.len() - 1).map(|k| h[(j + k) % h.len()]));
                let own: BTreeSet<&u32> = l.iter().collect();
                if own.len() != l.len() || b == a {
                    continue;
                }
                self.faces[p as usize] = l;
                self.faces.remove(q as usize);
            }
            // Ecken, an denen nur noch zwei Kanten hängen, sind überflüssig.
            let mut deg: BTreeMap<u32, usize> = BTreeMap::new();
            let edges = self.edges();
            edges.keys().flatten().for_each(|v| *deg.entry(*v).or_default() += 1);
            let on: BTreeSet<u32> = g.edges.iter().flatten().copied().filter(|v| deg.get(v) == Some(&2) && edges.iter().filter(|e| e.0.contains(v)).all(|e| e.1.len() == 2)).collect();
            if self.faces.iter().all(|f| f.iter().filter(|v| !on.contains(v)).count() >= 3) {
                self.faces.iter_mut().for_each(|f| f.retain(|v| !on.contains(v)));
            }
        } else {
            // Ecken nehmen ihre Flächen mit.
            self.faces.retain(|f| !f.iter().any(|v| g.verts.contains(v)));
        }
        self.compact();
        if self.check().is_err() {
            *self = old;
            return Err(Error::AllGone);
        }
        Ok(())
    }
    /// Offene Ränder als Eckenzüge in Laufrichtung ihrer Flächen.
    pub fn rims(&self) -> Vec<Vec<u32>> {
        let half: BTreeSet<(u32, u32)> = self.faces.iter().flat_map(|f| sides(f).collect::<Vec<_>>()).collect();
        let mut next: BTreeMap<u32, u32> = half.iter().filter(|(a, b)| !half.contains(&(*b, *a))).copied().collect();
        let mut out = vec![];
        while let Some((a, mut b)) = next.pop_first() {
            let mut l = vec![a];
            while b != a {
                l.push(b);
                let Some(n) = next.remove(&b) else { break };
                b = n;
            }
            if b == a {
                out.push(l);
            }
        }
        out
    }
    /// Verbindet zwei Flächen durch einen Kanal oder zwei offene Ränder durch einen Streifen.
    pub fn bridge(&mut self, g: &Grip) -> Result<(), Error> {
        let faces: Vec<u32> = g.faces.iter().copied().collect();
        let (a, b, gone) = if let [p, q] = faces.as_slice() {
            let (f, h) = (self.faces[*p as usize].clone(), self.faces[*q as usize].clone());
            (f, h, vec![*p, *q])
        } else {
            let rims = self.rims();
            let l: Vec<Vec<u32>> = rims.into_iter().filter(|r| g.edges.iter().any(|e| sides(r).any(|(a, b)| rib(a, b) == *e))).collect();
            let [f, h] = <[Vec<u32>; 2]>::try_from(l).map_err(|_| Error::Pick)?;
            // Ränder laufen gegen den Umlauf der fehlenden Fläche.
            (f.into_iter().rev().collect(), h.into_iter().rev().collect(), vec![])
        };
        let n = a.len();
        if n != b.len() || a.iter().any(|v| b.contains(v)) {
            return Err(Error::Pick);
        }
        // Gegenüberliegende Flächen laufen gegenläufig um.
        let c: Vec<u32> = b.into_iter().rev().collect();
        let far = |k: usize| (0..n).map(|i| dist(self.verts[a[i] as usize], self.verts[c[(i + k) % n] as usize])).sum::<f64>();
        let k = (0..n).min_by(|x, y| far(*x).total_cmp(&far(*y))).unwrap_or(0);
        let c: Vec<u32> = (0..n).map(|i| c[(i + k) % n]).collect();
        let mut i = 0;
        self.faces.retain(|_| { i += 1; !gone.contains(&(i - 1)) });
        self.faces.extend((0..n).map(|i| { let j = (i + 1) % n; vec![a[i], a[j], c[j], c[i]] }));
        self.compact();
        self.check()
    }
    /// Schließt offene Ränder; ohne gewählte Kanten alle.
    pub fn fill(&mut self, g: &Grip) -> Result<(), Error> {
        let l: Vec<Vec<u32>> = self.rims().into_iter().filter(|r| g.edges.is_empty() || g.edges.iter().any(|e| sides(r).any(|(a, b)| rib(a, b) == *e))).collect();
        if l.is_empty() {
            return Err(Error::NoRim);
        }
        for r in l {
            let mut f: Vec<u32> = r.into_iter().rev().collect();
            // Gerade Ränder mit mehr als vier Ecken werden zu einem Streifen aus Vierecken.
            while f.len() > 4 && f.len() % 2 == 0 {
                let n = f.len();
                self.faces.push(vec![f[n - 1], f[0], f[1], f[n - 2]]);
                f = [&f[1..n - 1]].concat();
            }
            self.faces.push(f);
        }
        self.check()
    }
    /// Drückt eine Auswahl in die Ebene, die am besten durch sie passt.
    pub fn flatten(&mut self, g: &Grip) -> Result<(), Error> {
        let (o, n) = self.pivot(g).ok_or(Error::Pick)?;
        self.shift(g, &|p| mad(p, n, -dot(sub(p, o), n)));
        Ok(())
    }
    /// Teilt jedes Viereck in vier; die Form bleibt.
    pub fn refine(&mut self) {
        let m = Mesh { verts: self.verts.clone(), faces: self.faces.clone(), sharp: self.sharp.clone() }.step();
        (self.verts, self.faces, self.sharp) = (m.verts, m.faces, m.sharp);
    }
    /// Wirft Ecken ohne Fläche weg.
    fn compact(&mut self) {
        let mut to: BTreeMap<u32, u32> = BTreeMap::new();
        for v in self.faces.iter().flatten() {
            let n = to.len() as u32;
            to.entry(*v).or_insert(n);
        }
        let mut verts = vec![[0.0; 3]; to.len()];
        to.iter().for_each(|(a, b)| verts[*b as usize] = self.verts[*a as usize]);
        self.verts = verts;
        self.faces.iter_mut().flatten().for_each(|v| *v = to[v]);
        let edges = self.edges();
        self.sharp = self.sharp.iter().filter_map(|e| Some(rib(*to.get(&e[0])?, *to.get(&e[1])?))).filter(|e| edges.contains_key(e)).collect();
    }

    /// Die weiche Fläche. Jedes Feld des Netzes trägt seine exakte Form; `fine` sind die Teilungsschritte.
    pub fn solid(&self, fine: u8, feat: u32) -> Result<Solid, Error> {
        self.check()?;
        let fine = usize::from(fine.clamp(1, 5));
        // Der erste Schritt macht aus jeder Fläche Vierecke, danach wächst jedes als Gitter.
        let mut m = Mesh { verts: self.verts.clone(), faces: self.faces.clone(), sharp: self.sharp.clone() };
        let quads = self.faces.iter().all(|f| f.len() == 4);
        let mut n = 1;
        let mut grids: Vec<Vec<u32>> = if quads {
            self.faces.iter().map(|f| vec![f[0], f[3], f[1], f[2]]).collect()
        } else {
            m = m.step();
            m.faces.iter().map(|f| vec![f[0], f[3], f[1], f[2]]).collect()
        };
        for _ in 0..fine - usize::from(!quads) {
            m.faces = grids.iter().flat_map(|g| (0..n * n).map(move |k| { let (i, j) = (k / n, k % n); let w = n + 1; vec![g[i * w + j], g[(i + 1) * w + j], g[(i + 1) * w + j + 1], g[i * w + j + 1]] })).collect();
            let (nv, edges) = (m.verts.len() as u32, m.index());
            let ne = edges.len() as u32;
            let w = n + 1;
            grids = grids.iter().enumerate().map(|(q, g)| {
                let k = 2 * n + 1;
                (0..k * k).map(|x| {
                    let (i, j) = (x / k, x % k);
                    let (a, b) = (i / 2, j / 2);
                    match (i % 2, j % 2) {
                        (0, 0) => g[a * w + b],
                        (1, 0) => nv + edges[&rib(g[a * w + b], g[(a + 1) * w + b])],
                        (0, 1) => nv + edges[&rib(g[a * w + b], g[a * w + b + 1])],
                        _ => nv + ne + (q * n * n + a * n + b) as u32,
                    }
                }).collect()
            }).collect();
            m = m.step();
            n *= 2;
        }
        // Auf die Grenzfläche setzen, der die Teilung zustrebt.
        m.faces = grids.iter().flat_map(|g| (0..n * n).map(move |k| { let (i, j) = (k / n, k % n); let w = n + 1; vec![g[i * w + j], g[(i + 1) * w + j], g[(i + 1) * w + j + 1], g[i * w + j + 1]] })).collect();
        let verts = m.limit();
        let (mut tris, mut of, mut faces) = (vec![], vec![], vec![]);
        for (q, g) in grids.iter().enumerate() {
            let p: Vec<V3> = g.iter().map(|v| verts[*v as usize]).collect();
            let size = len(Bounds::of(p.iter().copied()).size());
            let patch = Patch::through(&p, [n + 1, n + 1], (size * 1e-4).max(1e-4)).map(Arc::new);
            faces.push(Face { patch, ..Face::new(Name { feat, part: crate::make::SIDE + q as u32, copy: 0 }, Surf::Free) });
            for k in 0..n * n {
                let (i, j, w) = (k / n, k % n, n + 1);
                let v = [g[i * w + j], g[(i + 1) * w + j], g[(i + 1) * w + j + 1], g[i * w + j + 1]];
                let r = v.map(|v| verts[v as usize]);
                let t = if dist(r[0], r[2]) <= dist(r[1], r[3]) + 1e-9 { [[0, 1, 2], [0, 2, 3]] } else { [[0, 1, 3], [1, 2, 3]] };
                tris.extend(t.map(|t| t.map(|k| v[k])));
                of.extend([q as u32; 2]);
            }
        }
        let s = Solid::sheet(verts, tris, of, faces)?;
        if s.is_open() {
            return Ok(s);
        }
        s.check()?;
        if s.mass().volume <= 1e-9 { Err(Error::Failed) } else { Ok(s) }
    }
}

/// Netz in Worten statt in Ecken: eine Ausgangsform und Handgriffe, die ihre Stellen durch Punkte benennen.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    pub shape: Start,
    pub size: V3,
    #[serde(default = "two")]
    pub n: [usize; 3],
    #[serde(default)]
    pub mirror: [bool; 3],
    #[serde(default)]
    pub edits: Vec<Turn>,
}
fn two() -> [usize; 3] {
    [2; 3]
}
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    Move,
    Scale,
    Extrude,
    Inset,
    Slice,
    Sharp,
    Soft,
    Bridge,
    Fill,
    Flatten,
    Delete,
    Refine,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Turn {
    #[serde(rename = "do")]
    pub what: What,
    #[serde(default)]
    pub faces: Vec<V3>,
    #[serde(default)]
    pub edges: Vec<V3>,
    #[serde(default)]
    pub verts: Vec<V3>,
    /// Weg beim Bewegen oder Faktoren beim Skalieren.
    #[serde(default)]
    pub by: Option<V3>,
    /// Strecke beim Herausziehen, Anteil beim Einrücken und Teilen.
    #[serde(default)]
    pub d: Option<f64>,
}
impl Recipe {
    pub fn build(&self) -> Result<Cage, Error> {
        if self.size.iter().any(|s| !s.is_finite() || *s < 0.0) {
            return Err(Error::Size);
        }
        let mut c = Cage { mirror: self.mirror, ..Cage::start(self.shape, self.size, self.n) };
        for t in &self.edits {
            let best = |l: &mut dyn Iterator<Item = (V3, u32)>, p: V3| l.min_by(|a, b| dist(a.0, p).total_cmp(&dist(b.0, p))).map(|x| x.1);
            let edges: Vec<Rib> = c.edges().into_keys().collect();
            let mid = |e: &Rib| lerp(c.verts[e[0] as usize], c.verts[e[1] as usize], 0.5);
            let g = Grip {
                faces: t.faces.iter().filter_map(|p| best(&mut (0..c.faces.len() as u32).map(|f| (c.middle(f), f)), *p)).collect(),
                edges: t.edges.iter().filter_map(|p| best(&mut edges.iter().enumerate().map(|(i, e)| (mid(e), i as u32)), *p)).map(|i| edges[i as usize]).collect(),
                verts: t.verts.iter().filter_map(|p| best(&mut c.verts.iter().enumerate().map(|(i, v)| (*v, i as u32)), *p)).collect(),
            };
            if g.is_empty() && !matches!(t.what, What::Fill | What::Refine) {
                return Err(Error::Pick);
            }
            match t.what {
                What::Move => {
                    let by = t.by.ok_or(Error::Size)?;
                    c.shift(&g, &|p| add(p, by));
                }
                What::Scale => {
                    let (k, o) = (t.by.ok_or(Error::Size)?, c.pivot(&g).ok_or(Error::Pick)?.0);
                    c.shift(&g, &|p| std::array::from_fn(|i| o[i] + (p[i] - o[i]) * k[i]));
                }
                What::Extrude => _ = c.extrude(&g, t.d.ok_or(Error::Size)?)?,
                What::Inset => _ = c.inset(&g, t.d.unwrap_or(0.3))?,
                What::Slice => {
                    for e in &g.edges {
                        c.slice(*e, t.d.unwrap_or(0.5))?;
                    }
                }
                What::Sharp => c.crease(&g, true),
                What::Soft => c.crease(&g, false),
                What::Bridge => c.bridge(&g)?,
                What::Fill => c.fill(&g)?,
                What::Flatten => c.flatten(&g)?,
                What::Delete => c.delete(&g)?,
                What::Refine if c.faces.len() < 3000 => c.refine(),
                What::Refine => return Err(Error::Size),
            }
        }
        Ok(c)
    }
}

/// Netz während der Teilung.
struct Mesh {
    verts: Vec<V3>,
    faces: Vec<Vec<u32>>,
    sharp: BTreeSet<Rib>,
}
impl Mesh {
    /// Laufende Nummer je Kante in der Reihenfolge ihres Auftretens.
    fn index(&self) -> HashMap<Rib, u32> {
        let mut m = HashMap::with_capacity(self.faces.len() * 2);
        for f in &self.faces {
            for (a, b) in sides(f) {
                let n = m.len() as u32;
                m.entry(rib(a, b)).or_insert(n);
            }
        }
        m
    }
    /// Je Ecke die Nachbarn an harten Kanten (scharf oder offen) und die Zahl ihrer Flächen.
    fn hard(&self, edges: &HashMap<Rib, u32>) -> (Vec<Vec<u32>>, Vec<u32>, Vec<u8>) {
        let mut count = vec![0u8; edges.len()];
        let mut on = vec![0u32; self.verts.len()];
        for f in &self.faces {
            for (a, b) in sides(f) {
                let c = &mut count[edges[&rib(a, b)] as usize];
                *c = c.saturating_add(1);
                on[a as usize] += 1;
            }
        }
        let mut hard = vec![vec![]; self.verts.len()];
        for (e, i) in edges {
            if count[*i as usize] == 1 || self.sharp.contains(e) {
                hard[e[0] as usize].push(e[1]);
                hard[e[1] as usize].push(e[0]);
            }
        }
        (hard, on, count)
    }
    /// Bleibt die Ecke fest stehen?
    fn corner(hard: &[u32], on: u32) -> bool {
        hard.len() > 2 || (hard.len() == 2 && on == 1)
    }
    /// Ein Schritt nach Catmull und Clark. Alte Ecken behalten ihre Nummer, dann folgen Kanten und Flächen.
    fn step(&self) -> Mesh {
        let edges = self.index();
        let (hard, on, count) = self.hard(&edges);
        let (nv, ne) = (self.verts.len(), edges.len());
        let mid: Vec<V3> = self.faces.iter().map(|f| mul(f.iter().fold([0.0; 3], |s, v| add(s, self.verts[*v as usize])), 1.0 / f.len() as f64)).collect();
        let mut e_sum = vec![[0.0; 3]; ne];
        let (mut f_sum, mut r_sum) = (vec![[0.0; 3]; nv], vec![[0.0; 3]; nv]);
        for (i, f) in self.faces.iter().enumerate() {
            for (a, b) in sides(f) {
                let e = edges[&rib(a, b)] as usize;
                e_sum[e] = add(e_sum[e], mid[i]);
                f_sum[a as usize] = add(f_sum[a as usize], mid[i]);
            }
        }
        for (e, i) in &edges {
            let m = lerp(self.verts[e[0] as usize], self.verts[e[1] as usize], 0.5);
            // Innere Kanten zählen an jeder Ecke genau einmal.
            e.iter().for_each(|v| r_sum[*v as usize] = add(r_sum[*v as usize], m));
            let i = *i as usize;
            e_sum[i] = if count[i] == 2 && !self.sharp.contains(e) { lerp(m, mul(e_sum[i], 0.5), 0.5) } else { m };
        }
        let mut verts: Vec<V3> = (0..nv).map(|v| {
            let (p, h) = (self.verts[v], &hard[v]);
            let n = f64::from(on[v]);
            if on[v] == 0 || Mesh::corner(h, on[v]) {
                p
            } else if let [a, b] = h.as_slice() {
                add(mul(p, 0.75), mul(add(self.verts[*a as usize], self.verts[*b as usize]), 0.125))
            } else {
                let (q, r) = (mul(f_sum[v], 1.0 / n), mul(r_sum[v], 1.0 / n));
                mul(add(add(q, mul(r, 2.0)), mul(p, n - 3.0)), 1.0 / n)
            }
        }).collect();
        verts.extend(e_sum);
        verts.extend(&mid);
        let (nv, ne) = (nv as u32, ne as u32);
        let faces = self.faces.iter().enumerate().flat_map(|(i, f)| {
            let n = f.len();
            let e = |k: usize| nv + edges[&rib(f[k % n], f[(k + 1) % n])];
            (0..n).map(|k| vec![f[k], e(k), nv + ne + i as u32, e(k + n - 1)]).collect::<Vec<_>>()
        }).collect();
        let sharp = self.sharp.iter().filter_map(|e| { let m = nv + edges.get(e)?; Some([rib(e[0], m), rib(m, e[1])]) }).flatten().collect();
        Mesh { verts, faces, sharp }
    }
    /// Lage der Ecken auf der Grenzfläche.
    fn limit(&self) -> Vec<V3> {
        let edges = self.index();
        let (hard, on, _) = self.hard(&edges);
        let mut far = vec![[0.0; 3]; self.verts.len()];
        let mut near = far.clone();
        for f in &self.faces {
            for k in 0..4 {
                far[f[k] as usize] = add(far[f[k] as usize], self.verts[f[(k + 2) % 4] as usize]);
            }
        }
        for e in edges.keys() {
            near[e[0] as usize] = add(near[e[0] as usize], self.verts[e[1] as usize]);
            near[e[1] as usize] = add(near[e[1] as usize], self.verts[e[0] as usize]);
        }
        (0..self.verts.len()).map(|v| {
            let (p, h, n) = (self.verts[v], &hard[v], f64::from(on[v]));
            if on[v] == 0 || Mesh::corner(h, on[v]) {
                p
            } else if let [a, b] = h.as_slice() {
                mul(add(add(self.verts[*a as usize], self.verts[*b as usize]), mul(p, 4.0)), 1.0 / 6.0)
            } else {
                mul(add(add(mul(p, n * n), mul(near[v], 4.0)), far[v]), 1.0 / (n * (n + 5.0)))
            }
        }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube() -> Cage {
        Cage::start(Start::Box, [20.0; 3], [1; 3])
    }
    fn top(c: &Cage) -> u32 {
        (0..c.faces.len() as u32).max_by(|a, b| c.middle(*a)[2].total_cmp(&c.middle(*b)[2])).unwrap()
    }

    #[test]
    fn shapes_are_closed_and_exact() {
        for (s, n) in [(Start::Box, [2, 3, 1]), (Start::Ball, [2; 3]), (Start::Cylinder, [8, 1, 2]), (Start::Ring, [8, 1, 4])] {
            let b = Cage::start(s, [40.0, 40.0, 20.0], n).solid(3, 1).unwrap();
            assert!(!b.is_open() && b.mass().volume > 0.0, "{s:?}");
            assert!(b.faces.iter().all(|f| f.patch.is_some()));
            for (t, f) in b.tris.iter().zip(&b.of) {
                assert!(b.faces[*f as usize].patch.as_ref().unwrap().dist(b.verts[t[0] as usize]).0.abs() < 5e-3);
            }
        }
        let ball = Cage::start(Start::Ball, [40.0; 3], [2; 3]).solid(3, 1).unwrap();
        for v in &ball.verts {
            assert!((len(*v) - 20.0).abs() < 0.6, "{}", len(*v));
        }
        assert!(Cage::start(Start::Sheet, [40.0; 3], [2; 3]).solid(2, 1).unwrap().is_open());
    }
    #[test]
    fn sharp_edges_and_refining_keep_the_shape() {
        let mut c = cube();
        let all: Vec<Rib> = c.edges().into_keys().collect();
        c.crease(&Grip::edge(all.clone()), true);
        assert!((c.solid(3, 1).unwrap().mass().volume - 8000.0).abs() < 1e-6);
        c.crease(&Grip::edge(all), false);
        let a = c.solid(4, 1).unwrap().mass().volume;
        c.refine();
        assert_eq!(c.faces.len(), 24);
        assert!((c.solid(3, 1).unwrap().mass().volume - a).abs() < 1e-6 * a);
    }
    #[test]
    fn editing_keeps_it_closed() {
        let mut c = cube();
        let g = c.extrude(&Grip::face([top(&c)]), 10.0).unwrap();
        assert_eq!((c.faces.len(), c.verts.len()), (10, 12));
        assert!((c.pivot(&g).unwrap().0[2] - 20.0).abs() < 1e-9);
        c.inset(&g, 0.3).unwrap();
        c.solid(2, 1).unwrap();
        // Ein Schnitt quer durch den oberen Teil teilt vier Felder.
        let v = c.faces.iter().position(|f| f.len() == 4 && c.edges().contains_key(&rib(f[0], f[1]))).unwrap();
        let e = rib(c.faces[v][0], c.faces[v][1]);
        let n = c.faces.len();
        let new = c.slice(e, 0.5).unwrap();
        assert!(c.faces.len() > n && !new.edges.is_empty());
        c.solid(2, 1).unwrap();
        c.delete(&new).unwrap();
        assert_eq!(c.faces.len(), n);
        // Zwei gegenüberliegende Flächen verbinden: Es entsteht ein Loch.
        let mut c = Cage::start(Start::Box, [30.0; 3], [3; 3]);
        let at = |c: &Cage, z: f64| (0..c.faces.len() as u32).find(|f| dist(c.middle(*f), [0.0, 0.0, z]) < 1e-9).unwrap();
        c.bridge(&Grip::face([at(&c, 15.0), at(&c, -15.0)])).unwrap();
        let s = c.solid(2, 1).unwrap();
        assert!(!s.is_open());
        assert_eq!(s.verts.len() as i64 - s.tris.len() as i64 / 2, 0);
        // Fläche löschen und wieder schließen.
        let mut c = cube();
        c.delete(&Grip::face([top(&c)])).unwrap();
        assert!(c.solid(2, 1).unwrap().is_open() && c.rims().len() == 1);
        c.fill(&Grip::default()).unwrap();
        assert!(!c.solid(2, 1).unwrap().is_open());
        assert_eq!(c.run(rib(c.faces[5][0], c.faces[5][1])).len(), 1);
    }
    #[test]
    fn mirrored_editing() {
        let mut c = Cage::start(Start::Box, [20.0; 3], [2, 1, 1]);
        c.mirror[0] = true;
        let right = (0..c.faces.len() as u32).find(|f| c.middle(*f)[0] > 9.0).unwrap();
        c.shift(&Grip::face([right]), &|p| add(p, [5.0, 1.0, 0.0]));
        let b = Bounds::of(c.verts.iter().copied());
        assert_eq!((b.min[0], b.max[0], b.max[1]), (-15.0, 15.0, 11.0));
        c.extrude(&Grip::face([right]), 5.0).unwrap();
        let b = Bounds::of(c.verts.iter().copied());
        assert!((b.min[0] + b.max[0]).abs() < 1e-9 && b.max[0] > 19.0);
        // Beide oberen Hälften wachsen zusammen, ohne Wand in der Mitte.
        let up = (0..c.faces.len() as u32).find(|f| c.normal(*f)[2] > 0.9 && c.middle(*f)[0] > 1.0 && c.middle(*f)[0] < 9.0).unwrap();
        let n = c.faces.len();
        c.extrude(&Grip::face([up]), 5.0).unwrap();
        assert_eq!(c.faces.len(), n + 6);
        assert!(!c.solid(2, 1).unwrap().is_open());
        // Rand einer Fläche verlängern.
        let mut c = Cage::start(Start::Sheet, [20.0; 3], [1; 3]);
        let e = *c.edges().keys().next().unwrap();
        let g = c.extrude(&Grip::edge([e]), 10.0).unwrap();
        assert!(c.faces.len() == 2 && g.edges.len() == 1);
        assert!((len(Bounds::of(c.verts.iter().copied()).size()) - 1300f64.sqrt()).abs() < 1e-9);
    }
}
