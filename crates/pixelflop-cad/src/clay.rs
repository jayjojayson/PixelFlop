//! Modellieren wie mit Ton: Pinselstriche verformen ein Netz, das sich unter dem Pinsel von selbst verfeinert.

use crate::Error;
use crate::math::*;
use crate::solid::{Face, Name, Solid, Surf, near_tri};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::{Arc, Mutex, Weak};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tool {
    /// Ton auftragen, umgekehrt abtragen.
    #[default]
    Pull,
    /// Jede Stelle entlang ihrer eigenen Richtung aufblasen.
    Inflate,
    Smooth,
    Flatten,
    /// Zur Mitte des Strichs zusammenziehen.
    Pinch,
    /// Rille ziehen, umgekehrt einen Grat.
    Crease,
    /// Ton greifen und mitnehmen.
    Grab,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Stroke {
    #[serde(default)]
    pub tool: Tool,
    /// Halbmesser des Pinsels.
    pub r: f64,
    /// Stärke von 0 bis 1.
    pub k: f64,
    /// Umgekehrt wirken.
    #[serde(default)]
    pub flip: bool,
    #[serde(default)]
    pub mirror: [bool; 3],
    /// Stellen auf der Oberfläche; beim Greifen der Weg des Zeigers.
    pub p: Vec<V3>,
}

const NONE: u32 = u32::MAX;

/// Netz mit Nachbarn, das sich verändern lässt.
#[derive(Clone)]
struct Clay {
    verts: Vec<V3>,
    tris: Vec<[u32; 3]>,
    of: Vec<u32>,
    /// Dreiecke je Ecke.
    at: Vec<Vec<u32>>,
    faces: Arc<Vec<Face>>,
    /// Kennung der verformten Fläche in `of`.
    soft: u32,
    fine: f64,
    rim: HashSet<u32>,
}
impl Clay {
    fn new(s: &Solid, fine: f64) -> Clay {
        let mut at = vec![vec![]; s.verts.len()];
        s.tris.iter().enumerate().for_each(|(i, t)| t.iter().for_each(|v| at[*v as usize].push(i as u32)));
        let rim = if s.is_open() { s.edges().iter().filter(|e| e.is_rim()).flat_map(|e| e.pts.iter().copied()).collect() } else { HashSet::new() };
        Clay { verts: s.verts.clone(), tris: s.tris.clone(), of: s.of.clone(), at, faces: Arc::new(s.faces.clone()), soft: s.faces.len() as u32, fine, rim }
    }
    fn tri(&self, i: u32) -> [V3; 3] {
        self.tris[i as usize].map(|v| self.verts[v as usize])
    }
    fn cross(&self, i: u32) -> V3 {
        let [a, b, c] = self.tri(i);
        cross(sub(b, a), sub(c, a))
    }
    fn normal(&self, v: u32) -> V3 {
        unit(self.at[v as usize].iter().fold([0.0; 3], |s, t| add(s, self.cross(*t))))
    }
    /// Dreiecke, die den Pinsel berühren.
    fn touched(&self, c: V3, r: f64) -> Vec<u32> {
        (0..self.tris.len() as u32)
            .into_par_iter()
            .with_min_len(8192)
            .filter(|i| {
                let t = self.tri(*i);
                (0..3).all(|k| t.iter().any(|p| p[k] <= c[k] + r) && t.iter().any(|p| p[k] >= c[k] - r)) && dist(near_tri(t, c), c) <= r
            })
            .collect()
    }
    fn shared(&self, a: u32, b: u32) -> [u32; 2] {
        let mut o = [NONE; 2];
        for t in &self.at[a as usize] {
            if self.tris[*t as usize].contains(&b) {
                o[usize::from(o[0] != NONE)] = *t;
            }
        }
        o
    }
    fn third(&self, t: u32, a: u32, b: u32) -> u32 {
        self.tris[t as usize].into_iter().find(|v| *v != a && *v != b).unwrap_or(a)
    }
    /// Teilt lange Kanten unter dem Pinsel und richtet die Dreiecke danach neu aus.
    fn refine(&mut self, c: V3, r: f64) {
        for _ in 0..24 {
            let near = self.touched(c, r);
            let mut cut: Vec<(f64, u32, u32)> = vec![];
            for t in &near {
                let q = self.tris[*t as usize];
                for k in 0..3 {
                    let (a, b) = (q[k], q[(k + 1) % 3]);
                    let l = dist(self.verts[a as usize], self.verts[b as usize]);
                    if l > self.fine * 1.35 {
                        cut.push((l, a.min(b), a.max(b)));
                    }
                }
            }
            if cut.is_empty() || self.tris.len() > 1_500_000 {
                break;
            }
            cut.sort_by(|a, b| b.0.total_cmp(&a.0).then((a.1, a.2).cmp(&(b.1, b.2))));
            cut.dedup();
            let mut used: HashSet<u32> = HashSet::new();
            for (_, a, b) in cut {
                // Je Runde ein Schnitt pro Dreieck, der längste zuerst.
                let l = self.shared(a, b);
                if l.iter().any(|t| *t != NONE && used.contains(t)) {
                    continue;
                }
                used.extend(l.iter().filter(|t| **t != NONE));
                self.split(a, b, l);
            }
            let near = self.touched(c, r);
            self.turn(&near);
        }
    }
    fn split(&mut self, a: u32, b: u32, l: [u32; 2]) {
        let (p, q) = (self.verts[a as usize], self.verts[b as usize]);
        let mut m = lerp(p, q, 0.5);
        // Auf runden Flächen liegt die neue Ecke auf der Fläche, nicht auf der Sehne.
        let f = self.of[l[0] as usize];
        if (l[1] == NONE || self.of[l[1] as usize] == f) && f != self.soft {
            if let Some((h, n)) = self.faces[f as usize].surf.dist(m).filter(|h| h.0.abs() < dist(p, q) * 0.2) {
                m = mad(m, n, -h);
            }
        }
        let v = self.verts.len() as u32;
        self.verts.push(m);
        self.at.push(vec![]);
        if l[1] == NONE {
            self.rim.insert(v);
        }
        for t in l.into_iter().filter(|t| *t != NONE) {
            let old = self.tris[t as usize];
            let c = self.third(t, a, b);
            let n = self.tris.len() as u32;
            self.tris[t as usize] = old.map(|x| if x == b { v } else { x });
            self.tris.push(old.map(|x| if x == a { v } else { x }));
            self.of.push(self.of[t as usize]);
            self.at[b as usize].iter_mut().for_each(|x| if *x == t { *x = n });
            self.at[c as usize].push(n);
            self.at[v as usize].extend([t, n]);
        }
    }
    /// Dreht Kanten zwischen Dreiecken, wenn das bessere Winkel ergibt und die Form nicht ändert.
    fn turn(&mut self, near: &[u32]) {
        for t in near {
            for k in 0..3 {
                let q = self.tris[*t as usize];
                let (a, b) = (q[k], q[(k + 1) % 3]);
                let l = self.shared(a, b);
                if l[1] == NONE || self.of[l[0] as usize] != self.of[l[1] as usize] {
                    continue;
                }
                let (s, o) = if l[0] == *t { (l[0], l[1]) } else { (l[1], l[0]) };
                let (c, d) = (self.third(s, a, b), self.third(o, a, b));
                let [pa, pb, pc, pd] = [a, b, c, d].map(|v| self.verts[v as usize]);
                let open = |x: V3, y: V3, z: V3| { let (u, v) = (unit(sub(y, x)), unit(sub(z, x))); dot(u, v).clamp(-1.0, 1.0).acos() };
                if open(pc, pa, pb) + open(pd, pa, pb) <= PI + 1e-3 || dot(unit(self.cross(s)), unit(self.cross(o))) < 0.95 {
                    continue;
                }
                // Die neue Kante darf es noch nicht geben und kein Dreieck umklappen.
                let (n1, n2) = (cross(sub(pd, pa), sub(pc, pa)), cross(sub(pb, pd), sub(pc, pd)));
                let n = add(self.cross(s), self.cross(o));
                if self.shared(c, d)[0] != NONE || dot(n1, n) <= 0.0 || dot(n2, n) <= 0.0 {
                    continue;
                }
                self.tris[s as usize] = [a, d, c];
                self.tris[o as usize] = [d, b, c];
                self.at[a as usize].retain(|x| *x != o);
                self.at[b as usize].retain(|x| *x != s);
                self.at[c as usize].push(o);
                self.at[d as usize].push(s);
            }
        }
    }
    /// Ein Abdruck des Pinsels; `by` ist der Weg seit dem vorigen.
    fn dab(&mut self, s: &Stroke, c: V3, by: V3) {
        let r = s.r.max(self.fine);
        self.refine(c, r);
        let mut hit: Vec<u32> = self.touched(c, r).into_iter().flat_map(|t| self.tris[t as usize]).collect();
        hit.sort_unstable();
        hit.dedup();
        hit.retain(|v| dist(self.verts[*v as usize], c) < r);
        if hit.is_empty() {
            return;
        }
        // Weicher Rand; nur die zugewandte Seite zählt, damit dünne Wände nicht beidseitig verformt werden.
        let normals: Vec<V3> = hit.iter().map(|v| self.normal(*v)).collect();
        let near = (0..hit.len()).min_by(|a, b| dist(self.verts[hit[*a] as usize], c).total_cmp(&dist(self.verts[hit[*b] as usize], c))).unwrap_or(0);
        let front = normals[near];
        let soft: Vec<f64> = hit.iter().zip(&normals).map(|(v, n)| {
            let d = dist(self.verts[*v as usize], c) / r;
            let w = (1.0 - d * d).powi(2);
            if s.tool == Tool::Grab { w } else { w * smooth(dot(*n, front) * 2.0 + 0.5) }
        }).collect();
        let total: f64 = soft.iter().sum::<f64>().max(1e-12);
        let up = unit(normals.iter().zip(&soft).fold([0.0; 3], |a, (n, w)| mad(a, *n, *w)));
        let mid = mul(hit.iter().zip(&soft).fold([0.0; 3], |a, (v, w)| mad(a, self.verts[*v as usize], *w)), 1.0 / total);
        let k = s.k.clamp(0.0, 1.0);
        let sign = if s.flip { -1.0 } else { 1.0 };
        let step = r * 0.12 * k * sign;
        let new: Vec<V3> = hit.iter().zip(&normals).zip(&soft).map(|((v, n), w)| {
            let p = self.verts[*v as usize];
            match s.tool {
                Tool::Pull => mad(p, up, step * w),
                Tool::Inflate => mad(p, *n, step * w),
                Tool::Smooth => lerp(p, self.mean(*v), (0.7 * k * w).min(1.0)),
                Tool::Flatten => mad(p, up, -dot(sub(p, mid), up) * 0.5 * k * w),
                Tool::Pinch | Tool::Crease => {
                    let d = sub(c, p);
                    let d = mad(d, up, -dot(d, up));
                    let q = mad(p, d, 0.25 * k * w * if s.tool == Tool::Pinch { sign } else { 1.0 });
                    if s.tool == Tool::Crease { mad(q, up, -step * w * w) } else { q }
                }
                Tool::Grab => mad(p, by, w * k),
            }
        }).collect();
        let mut hot: Vec<u32> = vec![];
        for (v, p) in hit.iter().zip(new) {
            // Offene Ränder bleiben beim Glätten stehen.
            let still = self.rim.contains(v) && matches!(s.tool, Tool::Smooth | Tool::Pinch);
            if !still && p != self.verts[*v as usize] {
                self.verts[*v as usize] = p;
                hot.extend(&self.at[*v as usize]);
            }
        }
        hot.sort_unstable();
        hot.dedup();
        hot.iter().for_each(|t| self.of[*t as usize] = self.soft);
        self.turn(&hot);
    }
    fn mean(&self, v: u32) -> V3 {
        let mut n = 0.0;
        let s = self.at[v as usize].iter().flat_map(|t| self.tris[*t as usize]).filter(|x| *x != v).fold([0.0; 3], |s, x| { n += 1.0; add(s, self.verts[x as usize]) });
        if n > 0.0 { mul(s, 1.0 / n) } else { self.verts[v as usize] }
    }
    /// Wendet die Stellen eines Strichs ab der `from`-ten an, samt Spiegelbildern.
    fn stroke(&mut self, s: &Stroke, from: usize) {
        for i in from..s.p.len() {
            let by = if i == 0 { [0.0; 3] } else { sub(s.p[i], s.p[i - 1]) };
            let c = if s.tool == Tool::Grab { s.p[i.max(1) - 1] } else { s.p[i] };
            if s.tool == Tool::Grab && i == 0 {
                continue;
            }
            let mut seen: Vec<V3> = vec![];
            for m in 0..8u8 {
                if (0..3).any(|d| m >> d & 1 == 1 && !s.mirror[d]) {
                    continue;
                }
                let f = |p: V3| -> V3 { std::array::from_fn(|d| if m >> d & 1 == 1 { -p[d] } else { p[d] }) };
                // Auf der Spiegelebene wirkt der Strich nur einmal.
                if seen.iter().all(|q| dist(*q, f(c)) > 1e-6) {
                    self.dab(s, f(c), f(by));
                    seen.push(f(c));
                }
            }
        }
    }
    fn solid(&self, feat: u32) -> Result<Solid, Error> {
        let mut faces = (*self.faces).clone();
        faces.push(Face::new(Name { feat, part: crate::make::SIDE, copy: 0 }, Surf::Free));
        let s = Solid::sheet(self.verts.clone(), self.tris.clone(), self.of.clone(), faces)?;
        if s.is_open() {
            return Ok(s);
        }
        if s.mass().volume <= 1e-9 { Err(Error::Failed) } else { Ok(s) }
    }
}
fn smooth(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Zuletzt gerechnete Stände, damit ein wachsender Strich nur seine neuen Stellen kostet.
struct Kept {
    base: Weak<Solid>,
    fine: f64,
    done: Vec<Stroke>,
    clay: Clay,
}
static KEPT: Mutex<Vec<Kept>> = Mutex::new(vec![]);

/// Ist `a` ein Anfang von `b`? Der letzte Strich darf in `b` weitergehen. Gibt den Strich und die Stelle, wo es weitergeht.
fn onward(a: &[Stroke], b: &[Stroke]) -> Option<(usize, usize)> {
    let Some((last, first)) = a.split_last() else { return Some((0, 0)) };
    if a.len() > b.len() || first != &b[..first.len()] {
        return None;
    }
    let x = &b[first.len()];
    let same = Stroke { p: vec![], ..last.clone() } == Stroke { p: vec![], ..x.clone() } && x.p.starts_with(&last.p);
    same.then_some((first.len(), last.p.len()))
}
/// Feinheit, wenn keine angegeben ist.
pub fn default_fine(s: &Solid) -> f64 {
    let v = len(s.bounds().size()) / 90.0;
    let e = 10f64.powf(v.max(1e-9).log10().floor());
    (v / e).round().max(1.0) * e
}
/// Verformt einen Körper mit allen Strichen. `fine` ist die Kantenlänge der Dreiecke unter dem Pinsel.
pub fn sculpt(s: &Arc<Solid>, strokes: &[Stroke], fine: f64, feat: u32) -> Result<Solid, Error> {
    if fine <= 0.0 || strokes.iter().any(|s| s.r <= 0.0 || !s.r.is_finite()) {
        return Err(Error::Size);
    }
    if strokes.is_empty() {
        return Ok((**s).clone());
    }
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    kept.retain(|k| k.base.strong_count() > 0);
    let best = kept.iter().enumerate().filter(|(_, k)| k.fine == fine && std::ptr::eq(k.base.as_ptr(), Arc::as_ptr(s))).filter_map(|(i, k)| onward(&k.done, strokes).map(|o| (o, i))).max();
    let ((from, mut p), mut clay) = match best {
        Some((o, i)) => (o, kept[i].clay.clone()),
        None => ((0, 0), Clay::new(s, fine)),
    };
    for x in &strokes[from..] {
        clay.stroke(x, p);
        p = 0;
    }
    let out = clay.solid(feat);
    // Zwischenstände desselben Strichs ersetzen sich, fertige Striche bleiben fürs Zurücknehmen.
    kept.retain(|k| !(std::ptr::eq(k.base.as_ptr(), Arc::as_ptr(s)) && k.fine == fine && k.done.len() == strokes.len()));
    kept.push(Kept { base: Arc::downgrade(s), fine, done: strokes.to_vec(), clay });
    if kept.len() > 5 {
        kept.remove(0);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::make::{Prim, primitive};

    fn cube() -> Arc<Solid> {
        Arc::new(primitive(Prim::Box, [40.0, 40.0, 20.0], &Frame::XY, 1).unwrap())
    }
    fn stroke(tool: Tool, p: Vec<V3>) -> Stroke {
        Stroke { tool, r: 8.0, k: 0.8, flip: false, mirror: [false; 3], p }
    }
    fn row() -> Vec<V3> {
        (0..=10).map(|i| [f64::from(i) * 2.0 - 10.0, 0.0, 20.0]).collect()
    }

    #[test]
    fn every_tool_keeps_it_closed() {
        let b = cube();
        let v0 = b.mass().volume;
        let bump = stroke(Tool::Pull, row());
        let a = sculpt(&b, std::slice::from_ref(&bump), 1.0, 5).unwrap();
        a.check().unwrap();
        assert!(a.mass().volume > v0 + 100.0 && a.bounds().max[2] > 23.0);
        // Boden und Seiten sind noch exakte Ebenen.
        assert_eq!(a.faces.iter().filter(|f| matches!(f.surf, Surf::Plane { .. })).count(), 6);
        let down = sculpt(&b, &[Stroke { flip: true, ..bump.clone() }], 1.0, 5).unwrap();
        assert!(down.mass().volume < v0 - 100.0);
        for t in [Tool::Inflate, Tool::Smooth, Tool::Flatten, Tool::Pinch, Tool::Crease, Tool::Grab] {
            let p = if t == Tool::Grab { (0..=10).map(|i| [0.0, 0.0, 20.0 + f64::from(i)]).collect() } else { row() };
            let s = sculpt(&b, &[bump.clone(), stroke(t, p)], 1.0, 5).unwrap();
            s.check().unwrap_or_else(|e| panic!("{t:?} {e:?}"));
            assert!(s.verts.iter().zip(&a.verts).any(|(p, q)| p != q), "{t:?}");
            match t {
                Tool::Smooth => assert!(s.bounds().max[2] < a.bounds().max[2]),
                Tool::Grab => assert!(s.bounds().max[2] > a.bounds().max[2] + 5.0),
                _ => {}
            }
        }
    }
    #[test]
    fn growing_strokes_match_a_fresh_run() {
        let b = cube();
        let whole = stroke(Tool::Pull, row());
        for n in 1..=row().len() {
            sculpt(&b, &[Stroke { p: row()[..n].to_vec(), ..whole.clone() }], 1.5, 5).unwrap();
        }
        let a = sculpt(&b, std::slice::from_ref(&whole), 1.5, 5).unwrap();
        let c = sculpt(&cube(), &[whole], 1.5, 5).unwrap();
        assert_eq!(a.verts, c.verts);
        assert_eq!(a.tris, c.tris);
    }
    #[test]
    fn mirrored_and_round() {
        let ball = Arc::new(primitive(Prim::Sphere, [30.0, 0.0, 0.0], &Frame::XY, 1).unwrap());
        let c = ball.bounds().center();
        let s = sculpt(&ball, &[Stroke { mirror: [true, false, false], ..stroke(Tool::Inflate, vec![add(c, [15.0, 0.0, 0.0])]) }], 1.0, 5).unwrap();
        let b = s.bounds();
        assert!((b.min[0] + b.max[0]).abs() < 1e-3 && b.max[0] > 15.5, "{b:?}");
        // Unberührte Stellen sitzen genau auf der Kugel.
        let far = s.verts.iter().filter(|p| p[0].abs() < 5.0).map(|p| (dist(*p, c) - 15.0).abs()).fold(0.0, f64::max);
        assert!(far < 1e-6, "{far}");
    }
}
