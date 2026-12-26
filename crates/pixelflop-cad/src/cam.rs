//! Fräsen mit drei Achsen: Rohteil, Werkzeugtabelle, Bahnen, Vorschau des Abtrags und Programm für die Maschine.
//!
//! Gerechnet wird in der Lage auf der Maschine: z zeigt nach oben, der Nullpunkt ist der der Aufspannung.

use crate::Error;
use crate::area::{Area, round_len, start_near};
use crate::math::*;
use crate::solid::{Builder, Name, Solid, Surf};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Flat,
    Ball,
    /// Gravierstichel mit Spitzenwinkel.
    Vee,
    Drill,
}
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Tool {
    pub num: u32,
    pub kind: Kind,
    pub d: f64,
    /// Spitzenwinkel in Grad bei Stichel und Bohrer.
    pub angle: f64,
    /// Nutzbare Länge.
    pub len: f64,
    pub rpm: f64,
    /// Vorschub in der Ebene und beim Eintauchen in mm/min.
    pub feed: f64,
    pub plunge: f64,
    /// Zustellung in der Tiefe und seitlich als Anteil des Durchmessers.
    pub step: f64,
    pub over: f64,
}
impl Default for Tool {
    fn default() -> Self {
        Tool { num: 1, kind: Kind::Flat, d: 6.0, angle: 60.0, len: 25.0, rpm: 18000.0, feed: 1200.0, plunge: 300.0, step: 2.0, over: 0.4 }
    }
}
impl Tool {
    /// Höhe der Schneide über der Spitze im Abstand `r` von der Achse; `None` außerhalb.
    fn lift(&self, r: f64) -> Option<f64> {
        let q = self.d / 2.0;
        if r > q + 1e-9 {
            return None;
        }
        Some(match self.kind {
            Kind::Flat => 0.0,
            Kind::Ball => q - (q * q - r * r).max(0.0).sqrt(),
            Kind::Vee | Kind::Drill => r / (self.angle.clamp(5.0, 179.0).to_radians() / 2.0).tan(),
        })
    }
    /// Länge der Bohrerspitze.
    pub fn tip(&self) -> f64 {
        if self.kind == Kind::Drill { self.lift(self.d / 2.0).unwrap_or(0.0) } else { 0.0 }
    }
    pub fn starters() -> Vec<Tool> {
        let t = |num, kind, d: f64, angle, rpm, feed, step, over| Tool { num, kind, d, angle, len: (d * 4.0).clamp(12.0, 40.0), rpm, feed, plunge: feed / 4.0, step, over };
        vec![
            t(1, Kind::Flat, 6.0, 60.0, 18000.0, 1200.0, 2.0, 0.4),
            t(2, Kind::Flat, 3.0, 60.0, 20000.0, 800.0, 1.0, 0.4),
            t(3, Kind::Ball, 6.0, 60.0, 18000.0, 1500.0, 1.5, 0.08),
            t(4, Kind::Vee, 6.0, 60.0, 18000.0, 800.0, 0.5, 0.05),
            t(5, Kind::Drill, 3.0, 118.0, 6000.0, 600.0, 3.0, 0.5),
            t(6, Kind::Drill, 5.0, 118.0, 4000.0, 500.0, 5.0, 0.5),
        ]
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Work {
    /// Die Oberseite des Rohteils eben fräsen.
    Face,
    /// Alles Überflüssige Schicht für Schicht abtragen.
    #[default]
    Rough,
    /// Ebene Böden mit ihren Wänden.
    Pocket,
    /// Außen um das Teil herum.
    Outside,
    /// Durchbrüche innen entlang.
    Inside,
    /// Runde Löcher bohren oder mit dem Fräser spiralförmig öffnen.
    Drill,
    /// Gewölbte Flächen in engen Zeilen.
    Finish,
}
impl Work {
    pub const ALL: [Work; 7] = [Work::Face, Work::Rough, Work::Pocket, Work::Outside, Work::Inside, Work::Drill, Work::Finish];
}
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Op {
    pub work: Work,
    pub on: bool,
    pub tool: u32,
    /// Aufmaß, das stehen bleibt.
    pub leave: f64,
    /// Haltestege: Anzahl, Breite, Höhe.
    pub tabs: u32,
    pub tab: V2,
    /// Richtung der Zeilen in Grad.
    pub angle: f64,
    /// Beim Bohren zwischendurch ausspanen, alle so viele Millimeter; 0 in einem Zug.
    pub peck: f64,
    /// Gewählte Flächen; leer heißt alle passenden.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub faces: Vec<crate::refs::FaceRef>,
}
impl Default for Op {
    fn default() -> Self {
        Op { work: Work::Rough, on: true, tool: 1, leave: 0.0, tabs: 0, tab: [5.0, 1.5], angle: 0.0, peck: 3.0, faces: vec![] }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Zero {
    /// Vordere linke Ecke des Rohteils.
    #[default]
    Corner,
    Center,
    /// Nullpunkt des Modells.
    Model,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Post {
    #[default]
    Grbl,
    LinuxCnc,
    /// Industriesteuerungen nach ISO 6983.
    Iso,
    Marlin,
}
impl Post {
    pub const ALL: [(Post, &'static str, &'static str); 4] = [(Post::Grbl, "GRBL", "nc"), (Post::LinuxCnc, "LinuxCNC, Mach3", "ngc"), (Post::Iso, "ISO (Fanuc, Haas)", "nc"), (Post::Marlin, "Marlin", "gcode")];
    pub fn ext(self) -> &'static str {
        Post::ALL.iter().find(|p| p.0 == self).map_or("nc", |p| p.2)
    }
}
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Job {
    /// Zugabe des Rohteils an den Seiten, oben und unten.
    pub stock: V3,
    pub zero: Zero,
    /// z = 0 auf der Unterseite des Rohteils statt oben.
    pub bed: bool,
    /// Seite des Modells, die auf der Maschine nach oben zeigt: +x −x +y −y +z −z.
    pub up: u8,
    /// Höhe über dem Rohteil für Eilgänge.
    pub safe: f64,
    /// Gleichlauf statt Gegenlauf.
    pub climb: bool,
    pub coolant: bool,
    pub post: Post,
    pub tools: Vec<Tool>,
    pub ops: Vec<Op>,
}
impl Default for Job {
    fn default() -> Self {
        Job { stock: [3.0, 1.0, 0.0], zero: Zero::Corner, bed: false, up: 4, safe: 5.0, climb: true, coolant: false, post: Post::Grbl, tools: Tool::starters(), ops: vec![] }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Go {
    Rapid,
    /// Eintauchen, auch schräg.
    Plunge,
    Cut,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Move {
    pub to: V3,
    pub go: Go,
}
/// Bahnen eines Arbeitsgangs.
#[derive(Clone, Debug, Default)]
pub struct Path {
    pub op: usize,
    pub tool: Tool,
    pub moves: Vec<Move>,
}
impl Path {
    pub fn minutes(&self) -> f64 {
        self.moves.windows(2).map(|m| dist(m[0].to, m[1].to) / match m[1].go { Go::Rapid => 3000.0, Go::Plunge => self.tool.plunge.max(1.0), Go::Cut => self.tool.feed.max(1.0) }).sum()
    }
}
/// Fertig gerechnete Aufspannung.
#[derive(Clone, Debug, Default)]
pub struct Plan {
    /// Lage des Modells auf der Maschine.
    pub map: Map,
    pub stock: Bounds,
    pub paths: Vec<Path>,
    /// Arbeitsgänge, die nichts zu tun fanden oder deren Werkzeug nicht passt.
    pub notes: Vec<(usize, Note)>,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Note {
    /// Nichts zu fräsen gefunden.
    Nothing,
    /// Das Werkzeug ist zu dick für mindestens eine Stelle.
    Thick,
    /// Die Schneide ist kürzer als die Tiefe.
    Short,
    /// Das Werkzeug passt nicht zu diesem Arbeitsgang.
    Tool,
}

/// Loch mit senkrechter Achse.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Bore {
    pub c: V2,
    pub d: f64,
    pub top: f64,
    pub low: f64,
}
/// Senkrechte runde Löcher; mit `only` nur die der gewählten Flächen.
pub fn bores(s: &Solid, only: &[u32]) -> Vec<Bore> {
    let mut out: Vec<Bore> = vec![];
    for (i, f) in s.faces.iter().enumerate() {
        let Surf::Cylinder { o, a, r } = f.surf else { continue };
        if a[2].abs() < 1.0 - 1e-6 || !(only.is_empty() || only.contains(&(i as u32))) {
            continue;
        }
        let (mut lo, mut hi, mut turn, mut inward) = (f64::INFINITY, f64::NEG_INFINITY, 0.0, true);
        for (t, _) in s.tris.iter().zip(&s.of).filter(|t| *t.1 as usize == i) {
            let p = t.map(|v| s.verts[v as usize]);
            p.iter().for_each(|p| (lo, hi) = (lo.min(p[2]), hi.max(p[2])));
            let n = cross(sub(p[1], p[0]), sub(p[2], p[0]));
            let m = mul(add(add(p[0], p[1]), p[2]), 1.0 / 3.0);
            inward &= n[0] * (m[0] - o[0]) + n[1] * (m[1] - o[1]) < 0.0;
            // Anteil am Umfang mal Höhe
            turn += len(n) / 2.0 / r;
        }
        if !inward || hi <= lo || turn < 0.97 * TAU * (hi - lo) * 0.5 {
            continue;
        }
        let c = [o[0], o[1]];
        match out.iter_mut().find(|b| dist2(b.c, c) < 1e-3 && (b.d - 2.0 * r).abs() < 1e-3 && b.low <= hi + 1e-3 && lo <= b.top + 1e-3) {
            Some(b) => (b.low, b.top) = (b.low.min(lo), b.top.max(hi)),
            None => out.push(Bore { c, d: 2.0 * r, top: hi, low: lo }),
        }
    }
    out.sort_by(|a, b| a.d.total_cmp(&b.d).then(a.c[0].total_cmp(&b.c[0])).then(a.c[1].total_cmp(&b.c[1])));
    out
}
/// Alles, was von oben gesehen über der Höhe `z` im Weg steht.
fn shadow(s: &Solid, z: f64) -> Area {
    let mut l: Vec<Vec<V2>> = vec![];
    for i in 0..s.tris.len() {
        if s.tri_normal(i)[2] <= 1e-9 {
            continue;
        }
        let t = s.tri(i);
        let mut p: Vec<V2> = vec![];
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            let (x, y) = (a[2] - z, b[2] - z);
            if x > 0.0 {
                p.push([a[0], a[1]]);
            }
            if (x > 0.0) != (y > 0.0) {
                let q = lerp(a, b, x / (x - y));
                p.push([q[0], q[1]]);
            }
        }
        if p.len() > 2 {
            l.push(p);
        }
    }
    // Haarfeine Spalten zwischen Dreiecken schließen.
    Area::new(l.iter().map(|l| &l[..])).offset(1e-4).simplify(1e-4)
}
/// Ebene Flächen, die nach oben zeigen: Höhe und Umriss.
fn floors(s: &Solid, only: &[u32]) -> Vec<(f64, Area)> {
    let mut out: Vec<(f64, Vec<Vec<V2>>)> = vec![];
    for (i, f) in s.faces.iter().enumerate() {
        let Surf::Plane { n, d } = f.surf else { continue };
        // Bei abgezogenen Körpern kann die Normale der Fläche nach innen zeigen, deshalb zählt die der Dreiecke.
        let up = s.of.iter().position(|o| *o as usize == i).is_some_and(|t| s.tri_normal(t)[2] > 0.0);
        let d = d * n[2].signum();
        if !up || n[2].abs() < 1.0 - 1e-9 || !(only.is_empty() || only.contains(&(i as u32))) {
            continue;
        }
        let l = s.tris.iter().zip(&s.of).filter(|t| *t.1 as usize == i).map(|t| t.0.map(|v| [s.verts[v as usize][0], s.verts[v as usize][1]]).to_vec());
        match out.iter_mut().find(|o| (o.0 - d).abs() < 1e-6) {
            Some(o) => o.1.extend(l),
            None => out.push((d, l.collect())),
        }
    }
    out.sort_by(|a, b| b.0.total_cmp(&a.0));
    out.into_iter().map(|(z, l)| (z, Area::new(l.iter().map(|l| &l[..])).offset(1e-4).simplify(1e-4))).collect()
}
/// Höhen von `top` bis `low`, höchstens `step` auseinander und mit allen `stops` dabei.
fn levels(top: f64, low: f64, step: f64, stops: &[f64]) -> Vec<f64> {
    let mut s: Vec<f64> = stops.iter().copied().filter(|z| *z < top - 1e-6 && *z > low + 1e-6).chain([low]).collect();
    s.sort_by(|a, b| b.total_cmp(a));
    s.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    let (mut out, mut at) = (vec![], top);
    for z in s {
        let n = ((at - z) / step.max(0.05) - 1e-6).ceil().max(1.0);
        (1..=n as usize).for_each(|i| out.push(at + (z - at) * i as f64 / n));
        at = z;
    }
    out
}

/// Sammelt die Bewegungen eines Arbeitsgangs.
struct Pen {
    moves: Vec<Move>,
    safe: f64,
    /// Bis hierher darf im Eilgang eingetaucht werden.
    near: f64,
}
impl Pen {
    fn at(&self) -> Option<V3> {
        self.moves.last().map(|m| m.to)
    }
    fn go(&mut self, to: V3, go: Go) {
        if self.at().is_none_or(|p| dist(p, to) > 1e-7) {
            self.moves.push(Move { to, go });
        }
    }
    fn up(&mut self) {
        if let Some(p) = self.at() {
            self.go([p[0], p[1], self.safe], Go::Rapid);
        }
    }
    /// Im Eilgang über eine Stelle und bis knapp über das Material.
    fn over(&mut self, p: V2, z: f64) {
        self.up();
        self.go([p[0], p[1], self.safe], Go::Rapid);
        self.go([p[0], p[1], z.max(self.near).min(self.safe)], Go::Rapid);
    }
    /// Von der jetzigen Stelle schräg am Rand entlang auf die Tiefe `z`, dann einmal ganz herum. Stege heben die Bahn an.
    fn ring(&mut self, l: &[V2], z: f64, tabs: &[(f64, f64, f64)]) {
        let (n, all) = (l.len(), round_len(l));
        if n < 2 || all < 1e-6 {
            return;
        }
        let mut mark = vec![0.0];
        (0..n).for_each(|k| mark.push(mark[k] + dist2(l[k], l[(k + 1) % n])));
        let here = self.at().unwrap_or([l[0][0], l[0][1], z]);
        // Die letzte Runde kann mitten auf dem Rand geendet haben.
        let me = [here[0], here[1]];
        let on = |k: usize| {
            let (a, d) = (l[k], sub2(l[(k + 1) % n], l[k]));
            let t = (dot2(sub2(me, a), d) / dot2(d, d).max(1e-18)).clamp(0.0, 1.0);
            (dist2(me, add2(a, mul2(d, t))), mark[k] + t * (mark[k + 1] - mark[k]))
        };
        let start = (0..n).map(on).min_by(|a, b| a.0.total_cmp(&b.0)).map_or(0.0, |x| x.1);
        let spot = |s: f64| {
            let s = s.rem_euclid(all);
            let k = mark.partition_point(|m| *m <= s).clamp(1, n) - 1;
            lerp2(l[k], l[(k + 1) % n], ((s - mark[k]) / (mark[k + 1] - mark[k]).max(1e-12)).min(1.0))
        };
        // Etwa drei Grad; auf kurzen Rändern mehrere Runden.
        let slope = 0.055;
        let ramp = (here[2] - z).max(0.0) / slope;
        let end = start + ramp + all;
        let deep = |s: f64| (here[2] - slope * (s - start)).max(z);
        let laps = (end / all).ceil() as i64;
        let mut cuts = vec![start, start + ramp, end];
        for k in -1..=laps {
            cuts.extend(mark[..n].iter().copied().chain(tabs.iter().flat_map(|t| [t.0, t.1])).map(|m| m + k as f64 * all).filter(|m| *m > start && *m < end));
        }
        cuts.sort_by(f64::total_cmp);
        cuts.dedup_by(|a, b| *a - *b < 1e-9);
        for c in cuts.windows(2) {
            let m = ((c[0] + c[1]) / 2.0).rem_euclid(all);
            let tab = tabs.iter().filter(|t| [m - all, m, m + all].iter().any(|m| *m >= t.0 && *m <= t.1)).map(|t| t.2).fold(z, f64::max);
            let (p, q) = (spot(c[0]), spot(c[1]));
            let (a, b) = (deep(c[0]).max(tab), deep(c[1]).max(tab));
            let now = self.at().map_or(z, |p| p[2]);
            self.go([p[0], p[1], a], if a < now { Go::Plunge } else { Go::Cut });
            self.go([q[0], q[1], b], if c[1] <= start + ramp + 1e-9 { Go::Plunge } else { Go::Cut });
        }
    }
}
/// Räumt eine Fläche, in der sich die Werkzeugmitte bewegen darf, mit Rändern im Abstand `step` von innen nach außen.
fn clear(pen: &mut Pen, free: &Area, z: f64, step: f64, climb: bool, stop: &AtomicBool) {
    let mut parts = free.parts();
    while !parts.is_empty() {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        // Das nächste Stück zuerst.
        let here = pen.at().map_or([0.0; 2], |p| [p[0], p[1]]);
        let near = |a: &Area| a.loops().iter().flatten().map(|p| dist2(*p, here)).fold(f64::INFINITY, f64::min);
        let i = (0..parts.len()).min_by(|a, b| near(&parts[*a]).total_cmp(&near(&parts[*b]))).unwrap_or(0);
        let part = parts.swap_remove(i);
        let mut rings: Vec<Vec<Vec<V2>>> = vec![];
        let mut a = part.clone();
        while !a.is_empty() && rings.len() < 4000 {
            rings.push(a.loops());
            a = part.offset(-step * rings.len() as f64);
        }
        // Verbindungen dürfen nur durch die freie Fläche führen.
        let wide = part.offset(1e-3).loops();
        let ok = |a: V2, b: V2| {
            let d = sub2(b, a);
            !wide.iter().any(|l| l.iter().zip(l.iter().cycle().skip(1)).any(|(p, q)| {
                let e = sub2(*q, *p);
                let k = cross2(d, e);
                if k.abs() < 1e-15 {
                    return false;
                }
                let w = sub2(*p, a);
                let (t, u) = (cross2(w, e) / k, cross2(w, d) / k);
                (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)
            }))
        };
        let mut left: Vec<(usize, Vec<V2>)> = rings.into_iter().enumerate().flat_map(|(i, r)| r.into_iter().map(move |l| (i, l))).collect();
        let mut first = true;
        while !left.is_empty() {
            let here = pen.at().map_or([0.0; 2], |p| [p[0], p[1]]);
            let deep = left.iter().map(|l| l.0).max().unwrap_or(0);
            // Möglichst mit dem Nachbarn des letzten Rands weitermachen, sonst mit dem innersten.
            let pick = |any: bool| {
                (0..left.len())
                    .filter(|i| any || left[*i].0 == deep)
                    .filter_map(|i| { let p = left[i].1.iter().copied().min_by(|a, b| dist2(*a, here).total_cmp(&dist2(*b, here)))?; Some((i, dist2(p, here), p)) })
                    .min_by(|a, b| a.1.total_cmp(&b.1))
            };
            let inner_done = |i: usize| !left.iter().any(|l| l.0 > left[i].0 && Area::new([&l.1[..]]).loops().iter().flatten().next().is_some_and(|p| crate::make::inside(&left[i].1, *p)));
            let next = pick(true).filter(|n| !first && n.1 < step * 2.5 && ok(here, n.2) && inner_done(n.0));
            let Some((i, _, p)) = next.or_else(|| pick(false)) else { return };
            let (_, mut l) = left.swap_remove(i);
            // Ränder mit Material außen laufen beim Gleichlauf gegen den Uhrzeiger, um Inseln herum im Uhrzeiger.
            if !climb {
                l.reverse();
            }
            start_near(&mut l, p);
            if !first && next.is_some() {
                pen.go([l[0][0], l[0][1], z], Go::Cut);
            } else {
                pen.over(l[0], pen.near);
            }
            pen.ring(&l, z, &[]);
            first = false;
        }
        pen.up();
    }
}

impl Job {
    pub fn tool(&self, num: u32) -> Option<&Tool> {
        self.tools.iter().find(|t| t.num == num)
    }
    /// Lage des Modells auf der Maschine und das Rohteil dazu.
    pub fn place(&self, s: &Solid) -> (Map, Bounds) {
        let up: V3 = { let mut v = [0.0; 3]; v[(self.up / 2 % 3) as usize] = if self.up.is_multiple_of(2) { 1.0 } else { -1.0 }; v };
        let z = [0.0, 0.0, 1.0];
        let turn = if up[2] > 0.5 { Map::ONE } else if up[2] < -0.5 { Map::turn([0.0; 3], [1.0, 0.0, 0.0], PI) } else { Map::turn([0.0; 3], cross(up, z), PI / 2.0) };
        let b = Bounds::of(s.verts.iter().map(|p| turn.at(*p)));
        let mut k = Bounds { min: [b.min[0] - self.stock[0], b.min[1] - self.stock[0], b.min[2] - self.stock[2]], max: [b.max[0] + self.stock[0], b.max[1] + self.stock[0], b.max[2] + self.stock[1]] };
        let mut o = match self.zero {
            Zero::Corner => k.min,
            Zero::Center => k.center(),
            Zero::Model => [0.0; 3],
        };
        o[2] = if self.bed { k.min[2] } else { k.max[2] };
        let m = turn.then(&Map::shift(mul(o, -1.0)));
        (k.min, k.max) = (sub(k.min, o), sub(k.max, o));
        (m, k)
    }
    /// Rechnet alle Bahnen. `faces` nennt je Arbeitsgang die gewählten Flächen.
    pub fn plan(&self, s: &Solid, faces: &[Vec<u32>], stop: &AtomicBool) -> Result<Plan, Error> {
        if s.is_open() {
            return Err(Error::OpenSheet);
        }
        let (map, stock) = self.place(s);
        let s = s.moved(&map);
        let mut out = Plan { map, stock, ..Default::default() };
        for (i, op) in self.ops.iter().enumerate().filter(|o| o.1.on) {
            if stop.load(Ordering::Relaxed) {
                return Err(Error::Stopped);
            }
            let Some(tool) = self.tool(op.tool).filter(|t| t.d > 0.01 && t.feed > 0.0 && t.plunge > 0.0) else {
                out.notes.push((i, Note::Tool));
                continue;
            };
            let mut pen = Pen { moves: vec![], safe: stock.max[2] + self.safe.max(0.5), near: stock.max[2] + 0.5 };
            let note = self.run(op, tool, &s, &stock, faces.get(i).map_or(&[], |f| &f[..]), &mut pen, stop);
            pen.up();
            if let Some(n) = note.or(pen.moves.is_empty().then_some(Note::Nothing)) {
                out.notes.push((i, n));
            }
            let low = pen.moves.iter().map(|m| m.to[2]).fold(f64::INFINITY, f64::min);
            if stock.max[2] - low > tool.len + 1e-6 && !pen.moves.is_empty() {
                out.notes.push((i, Note::Short));
            }
            if !pen.moves.is_empty() {
                out.paths.push(Path { op: i, tool: tool.clone(), moves: pen.moves });
            }
        }
        if stop.load(Ordering::Relaxed) { Err(Error::Stopped) } else { Ok(out) }
    }
    #[allow(clippy::too_many_arguments)]
    fn run(&self, op: &Op, tool: &Tool, s: &Solid, stock: &Bounds, faces: &[u32], pen: &mut Pen, stop: &AtomicBool) -> Option<Note> {
        let r = tool.d / 2.0;
        let side = (tool.over.clamp(0.02, 0.95) * tool.d).max(0.02);
        let b = s.bounds();
        let top = stock.max[2];
        let xy = |p: V3| [p[0], p[1]];
        let room = Area::rect(xy(stock.min), xy(stock.max));
        if tool.kind == Kind::Drill && op.work != Work::Drill {
            return Some(Note::Tool);
        }
        match op.work {
            Work::Face => {
                if top - b.max[2] < 1e-6 {
                    return Some(Note::Nothing);
                }
                let free = room.offset(r * 0.2);
                let mut left = false;
                for z in levels(top, b.max[2] + op.leave, tool.step, &[]) {
                    pen.near = z + 0.5;
                    // Zeilen quer über das Teil, abwechselnd hin und her; der Eintritt liegt außerhalb.
                    let mut first = true;
                    for row in free.hatch(op.angle.to_radians(), side, 0.0) {
                        for [p, q] in row {
                            let d = mul2(unit2(sub2(q, p)), r + 1.0);
                            let (mut p, mut q) = (sub2(p, d), add2(q, d));
                            if left {
                                std::mem::swap(&mut p, &mut q);
                            }
                            left = !left;
                            if first {
                                pen.over(p, z);
                                pen.go([p[0], p[1], z], Go::Plunge);
                                first = false;
                            }
                            pen.go([p[0], p[1], z], Go::Cut);
                            pen.go([q[0], q[1], z], Go::Cut);
                        }
                    }
                }
            }
            Work::Rough => {
                let stops: Vec<f64> = floors(s, &[]).iter().map(|f| f.0 + op.leave).collect();
                let zs = levels(top, b.min[2], tool.step, &stops);
                let wide = room.offset(r + 0.5);
                let free: Vec<Area> = zs.par_iter().map(|z| wide.minus(&shadow(s, *z - op.leave + 1e-6).offset(r + op.leave))).collect();
                for (z, f) in zs.iter().zip(free) {
                    // Reste, die schmaler sind als ein hundertstel Millimeter, lohnen keinen Weg.
                    clear(pen, &f.open(0.01), *z, side, self.climb, stop);
                    pen.near = z + 0.5;
                }
            }
            Work::Pocket => {
                let mut thick = false;
                let list: Vec<(f64, Area)> = floors(s, faces).into_iter().filter(|f| !faces.is_empty() || f.0 < b.max[2] - 1e-6).collect();
                for (z, floor) in list {
                    let wall = shadow(s, z + 1e-6);
                    let free = room.offset(r + 0.5).minus(&wall.offset(r + op.leave)).and(&floor.offset(0.05));
                    thick |= floor.parts().iter().any(|p| p.and(&free.offset(0.01)).is_empty());
                    pen.near = top + 0.5;
                    for l in levels(top, z + op.leave, tool.step, &[]) {
                        clear(pen, &free, l, side, self.climb, stop);
                        pen.near = l + 0.5;
                    }
                }
                return thick.then_some(Note::Thick);
            }
            Work::Outside | Work::Inside => {
                let out = op.work == Work::Outside;
                let shapes: Vec<(f64, Area)> = if faces.is_empty() { vec![(b.min[2], shadow(s, b.min[2] - 1.0))] } else { floors(s, faces) };
                let mut thick = false;
                for (low, a) in shapes {
                    let a = if out { a.solid() } else { a.solid().minus(&a) };
                    for p in a.parts() {
                        let line = p.offset(if out { r + op.leave } else { -(r + op.leave) });
                        if line.is_empty() {
                            thick = true;
                            continue;
                        }
                        for mut l in line.loops() {
                            // Außen herum heißt Gleichlauf im Uhrzeigersinn, in Durchbrüchen dagegen.
                            if (crate::make::area2(&l) > 0.0) == (out == self.climb) {
                                l.reverse();
                            }
                            // Auf der Mitte der längsten Strecke beginnen, nicht an einer Ecke.
                            let n = l.len();
                            if let Some(i) = (0..n).max_by(|x, y| dist2(l[*x], l[(*x + 1) % n]).total_cmp(&dist2(l[*y], l[(*y + 1) % n]))) {
                                let m = lerp2(l[i], l[(i + 1) % n], 0.5);
                                l.rotate_left((i + 1) % n);
                                l.insert(0, m);
                            }
                            let all = round_len(&l);
                            // Bei einem Steg muss der Fräser um seine Breite früher heraus.
                            let w = op.tab[0] + tool.d;
                            let n = if op.tabs as f64 * w < all * 0.8 { op.tabs } else { 0 };
                            let tabs: Vec<(f64, f64, f64)> = (0..n).map(|i| { let c = all * (i as f64 + 0.5) / n as f64; (c - w / 2.0, c + w / 2.0, low + op.tab[1]) }).collect();
                            pen.near = top + 0.5;
                            pen.over(l[0], pen.near);
                            for z in levels(top, low, tool.step, &[]) {
                                let tabs: Vec<(f64, f64, f64)> = tabs.iter().copied().filter(|t| t.2 > z + 1e-9).collect();
                                pen.ring(&l, z, &tabs);
                            }
                            pen.up();
                        }
                    }
                }
                return thick.then_some(Note::Thick);
            }
            Work::Drill => {
                let mut list = bores(s, faces);
                let near = |d: f64| (d - tool.d).abs() <= 0.1 + 0.03 * tool.d;
                if tool.kind == Kind::Drill {
                    if !faces.is_empty() && !list.iter().any(|h| near(h.d)) {
                        return Some(Note::Tool);
                    }
                    list.retain(|h| near(h.d));
                } else {
                    let n = list.len();
                    list.retain(|h| h.d >= tool.d - 1e-6);
                    if list.is_empty() && n > 0 {
                        return Some(Note::Thick);
                    }
                }
                let mut at = [stock.min[0], stock.min[1]];
                while let Some(i) = (0..list.len()).min_by(|a, b| dist2(list[*a].c, at).total_cmp(&dist2(list[*b].c, at))) {
                    let h = list.swap_remove(i);
                    at = h.c;
                    let through = h.low < b.min[2] + 1e-3;
                    let low = if through { h.low - tool.tip() - if tool.kind == Kind::Drill { 0.3 } else { 0.0 } } else { h.low };
                    let ring = h.d / 2.0 - r - op.leave;
                    if tool.kind == Kind::Drill || ring < 0.02 {
                        pen.over(h.c, pen.near);
                        let mut z = top;
                        loop {
                            let next = if op.peck > 0.05 { (z - op.peck).max(low) } else { low };
                            pen.go([h.c[0], h.c[1], next], Go::Plunge);
                            z = next;
                            if z <= low + 1e-9 {
                                break;
                            }
                            // Späne nach oben holen und bis kurz über den Grund zurück.
                            pen.go([h.c[0], h.c[1], top + 0.5], Go::Rapid);
                            pen.go([h.c[0], h.c[1], z + 0.3], Go::Rapid);
                        }
                        pen.up();
                        continue;
                    }
                    // Von der Mitte nach außen, jede Bahn als Spirale nach unten.
                    let n = (ring / side).ceil().max(1.0);
                    for k in 1..=n as usize {
                        let q = ring * k as f64 / n;
                        let m = segments(q).max(16);
                        let pitch = (tool.step * 0.5).min(TAU * q * 0.08).max(0.05);
                        let turns = ((top - low) / pitch).ceil().max(1.0);
                        pen.over(polar(h.c, q, 0.0), pen.near);
                        pen.go({ let p = polar(h.c, q, 0.0); [p[0], p[1], top] }, Go::Plunge);
                        let dir = if self.climb { 1.0 } else { -1.0 };
                        let all = turns as usize * m;
                        for j in 1..=all + m {
                            let p = polar(h.c, q, dir * TAU * (j % m) as f64 / m as f64);
                            pen.go([p[0], p[1], top + (low - top) * (j as f64 / all as f64).min(1.0)], Go::Cut);
                        }
                        pen.go([h.c[0], h.c[1], low + 0.2], Go::Cut);
                        pen.up();
                    }
                }
            }
            Work::Finish => {
                if !matches!(tool.kind, Kind::Flat | Kind::Ball) {
                    return Some(Note::Tool);
                }
                let area = if faces.is_empty() {
                    shadow(s, b.min[2] - 1.0)
                } else {
                    let l: Vec<Vec<V2>> = s.tris.iter().zip(&s.of).enumerate().filter(|(i, t)| faces.contains(t.1) && s.tri_normal(*i)[2] > 1e-6).map(|(_, t)| t.0.map(|v| xy(s.verts[v as usize])).to_vec()).collect();
                    Area::new(l.iter().map(|l| &l[..])).offset(1e-4)
                };
                let drop = Drop::new(s, tool, b.min[2] - op.leave);
                let rows = area.offset(if faces.is_empty() { r * 0.5 } else { 0.0 }).hatch(op.angle.to_radians(), side, 0.0);
                let fine = (tool.d * 0.05).clamp(0.05, 0.5);
                let rows: Vec<Vec<Vec<V3>>> = rows
                    .into_par_iter()
                    .map(|row| {
                        row.into_iter()
                            .map(|[a, b]| {
                                let n = (dist2(a, b) / fine).ceil().max(1.0) as usize;
                                let p: Vec<V3> = (0..=n).map(|i| { let p = lerp2(a, b, i as f64 / n as f64); [p[0], p[1], drop.z(p) + op.leave] }).collect();
                                thin(&p, 0.004)
                            })
                            .collect()
                    })
                    .collect();
                let mut left = false;
                for mut row in rows {
                    if stop.load(Ordering::Relaxed) {
                        return None;
                    }
                    if left {
                        row.reverse();
                        row.iter_mut().for_each(|l| l.reverse());
                    }
                    left = !left;
                    for l in row {
                        let a = l[0];
                        let link = pen.at().filter(|p| dist2(xy(*p), xy(a)) < side * 2.5 && p[2] < pen.safe - 1e-6);
                        if let Some(p) = link {
                            // Kurzer Weg zur Nachbarzeile, ohne das Teil zu berühren.
                            let n = (dist2(xy(p), xy(a)) / fine).ceil().max(1.0) as usize;
                            for i in 1..n {
                                let q = lerp2(xy(p), xy(a), i as f64 / n as f64);
                                pen.go([q[0], q[1], drop.z(q) + op.leave], Go::Cut);
                            }
                            pen.go(a, Go::Cut);
                        } else {
                            pen.over(xy(a), pen.near);
                            pen.go(a, Go::Plunge);
                        }
                        l[1..].iter().for_each(|p| pen.go(*p, Go::Cut));
                    }
                }
            }
        }
        None
    }
}
/// Lässt Punkte weg, die weniger als `tol` von der Verbindung ihrer Nachbarn abweichen.
pub fn thin(p: &[V3], tol: f64) -> Vec<V3> {
    if p.len() < 3 {
        return p.to_vec();
    }
    let mut keep = vec![false; p.len()];
    (keep[0], keep[p.len() - 1]) = (true, true);
    let mut todo = vec![(0, p.len() - 1)];
    while let Some((a, b)) = todo.pop() {
        let far = (a + 1..b).map(|i| (i, dist(p[i], crate::solid::near_seg(p[a], p[b], p[i])))).max_by(|x, y| x.1.total_cmp(&y.1));
        if let Some((i, _)) = far.filter(|f| f.1 > tol) {
            keep[i] = true;
            todo.extend([(a, i), (i, b)]);
        }
    }
    p.iter().zip(keep).filter(|k| k.1).map(|k| *k.0).collect()
}

/// Senkt ein Werkzeug ab, bis es das Teil berührt. Genau gerechnet gegen Flächen, Kanten und Ecken.
struct Drop<'a> {
    s: &'a Solid,
    r: f64,
    ball: bool,
    floor: f64,
    o: V2,
    cell: f64,
    n: [usize; 2],
    bins: Vec<Vec<u32>>,
}
impl<'a> Drop<'a> {
    fn new(s: &'a Solid, tool: &Tool, floor: f64) -> Drop<'a> {
        let b = s.bounds();
        let r = tool.d / 2.0;
        let size = b.size();
        let cell = (size[0].max(size[1]) / 200.0).max(r / 4.0).max(0.05);
        let o = [b.min[0] - r, b.min[1] - r];
        let n = [0, 1].map(|i| ((size[i] + 2.0 * r) / cell).ceil() as usize + 1);
        let mut bins = vec![vec![]; n[0] * n[1]];
        for i in 0..s.tris.len() {
            let t = s.tri(i);
            // Senkrechte Wände zählen mit: Ihre oberen Kanten können berühren.
            if s.tri_normal(i)[2] < -1e-9 {
                continue;
            }
            let at = |k: usize, v: f64| (((v - o[k]) / cell).floor().max(0.0) as usize).min(n[k] - 1);
            let span = |k: usize| { let v = t.map(|p| p[k]); (at(k, v[0].min(v[1]).min(v[2]) - r), at(k, v[0].max(v[1]).max(v[2]) + r)) };
            let ((x0, x1), (y0, y1)) = (span(0), span(1));
            for y in y0..=y1 {
                (x0..=x1).for_each(|x| bins[y * n[0] + x].push(i as u32));
            }
        }
        Drop { s, r, ball: tool.kind == Kind::Ball, floor, o, cell, n, bins }
    }
    /// Höhe der Werkzeugspitze über einem Punkt.
    fn z(&self, p: V2) -> f64 {
        let i = [0, 1].map(|k| ((p[k] - self.o[k]) / self.cell).floor());
        if i[0] < 0.0 || i[1] < 0.0 || i[0] as usize >= self.n[0] || i[1] as usize >= self.n[1] {
            return self.floor;
        }
        let r = self.r;
        let mut best = self.floor;
        for t in &self.bins[i[1] as usize * self.n[0] + i[0] as usize] {
            let q = self.s.tri(*t as usize);
            if q.iter().all(|v| v[2] <= best) {
                continue;
            }
            for k in 0..3 {
                let (a, b) = (q[k], q[(k + 1) % 3]);
                let (ax, bx) = ([a[0] - p[0], a[1] - p[1]], [b[0] - p[0], b[1] - p[1]]);
                let d = len2(ax);
                if d <= r {
                    best = best.max(if self.ball { a[2] + (r * r - d * d).sqrt() - r } else { a[2] });
                }
                let e = sub2(bx, ax);
                let l = len2(e);
                if l < 1e-9 {
                    continue;
                }
                let e = mul2(e, 1.0 / l);
                // Abstand zur Kante und Fußpunkt darauf
                let (h, s0) = (cross2(e, ax).abs(), -dot2(ax, e));
                if h >= r {
                    continue;
                }
                let w = (r * r - h * h).sqrt();
                let m = (b[2] - a[2]) / l;
                if self.ball {
                    let k = (1.0 + m * m).sqrt();
                    let c = s0 + w * m / k;
                    if c > 0.0 && c < l {
                        best = best.max(a[2] + s0 * m + w * k - r);
                    }
                } else {
                    let (lo, hi) = ((s0 - w).max(0.0), (s0 + w).min(l));
                    if lo < hi {
                        best = best.max(a[2] + m * if m > 0.0 { hi } else { lo });
                    }
                }
            }
            let n = self.s.tri_normal(*t as usize);
            if n[2] < 1e-9 {
                continue;
            }
            let side = n[0].hypot(n[1]);
            // Berührpunkt, vom Werkzeugmittelpunkt aus gesehen
            let c = if self.ball { [p[0] - r * n[0], p[1] - r * n[1]] } else if side < 1e-9 { p } else { [p[0] - r * n[0] / side, p[1] - r * n[1] / side] };
            let inside = (0..3).all(|k| { let (a, b) = (q[k], q[(k + 1) % 3]); (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]) >= -1e-9 });
            if inside {
                let z = q[0][2] - (n[0] * (c[0] - q[0][0]) + n[1] * (c[1] - q[0][1])) / n[2];
                best = best.max(if self.ball { z + r * n[2] - r } else { z });
            }
        }
        best
    }
}

/// Material nach dem Fräsen als Höhen über einem Raster.
#[derive(Clone, Debug, Default)]
pub struct Carved {
    pub o: V2,
    pub cell: f64,
    pub n: [usize; 2],
    pub h: Vec<f32>,
    /// Höhe des fertigen Teils an derselben Stelle; −∞ daneben.
    goal: Vec<f32>,
    /// Höchster Nachbar: Neben einer Wand darf bis dorthin Material stehen.
    high: Vec<f32>,
    low: f64,
    top: f64,
    /// Eilgänge, die durch Material führen.
    pub crash: Vec<V3>,
    /// Fläche in mm², an der zu tief gefräst wurde, und an der noch Material steht.
    pub gouge: f64,
    pub rest: f64,
    /// Abgetragenes Volumen in mm³.
    pub gone: f64,
}
impl Plan {
    /// Trägt das Material entlang der Bahnen ab. `upto` begrenzt auf den Anteil der Wege, 0 bis 1.
    pub fn carve(&self, s: &Solid, fine: usize, upto: f64, stop: &AtomicBool) -> Carved {
        let s = s.moved(&self.map);
        let size = self.stock.size();
        let cell = (size[0].max(size[1]) / fine.max(10) as f64).max(0.02);
        let n = [0, 1].map(|i| (size[i] / cell).ceil().max(2.0) as usize + 1);
        let cell = size[0] / (n[0] - 1) as f64;
        let o = [self.stock.min[0], self.stock.min[1]];
        let n = [n[0], (size[1] / cell).ceil() as usize + 1];
        let top = self.stock.max[2];
        let mut c = Carved { o, cell, n, h: vec![top as f32; n[0] * n[1]], goal: vec![f32::NEG_INFINITY; n[0] * n[1]], high: vec![f32::NEG_INFINITY; n[0] * n[1]], low: self.stock.min[2], top, ..Default::default() };
        c.look(&s);
        let all: f64 = self.paths.iter().flat_map(|p| p.moves.windows(2).map(|m| dist(m[0].to, m[1].to))).sum();
        let mut left = all * upto.clamp(0.0, 1.0) + 1e-9;
        for p in &self.paths {
            // Form des Werkzeugs einmal auf das Raster gebracht
            let r = p.tool.d / 2.0;
            let k = (r / cell).ceil() as i32;
            let foot: Vec<(i32, i32, f32)> = (-k..=k).flat_map(|y| (-k..=k).map(move |x| (x, y))).filter_map(|(x, y)| Some((x, y, p.tool.lift(f64::from(x).hypot(f64::from(y)) * cell)? as f32))).collect();
            for m in p.moves.windows(2) {
                if left <= 0.0 || stop.load(Ordering::Relaxed) {
                    break;
                }
                let (a, b) = (m[0].to, m[1].to);
                let d = dist(a, b);
                let t = (left / d.max(1e-12)).min(1.0);
                left -= d;
                let steps = (dist2([a[0], a[1]], [b[0], b[1]]) * t / cell).ceil().max(1.0) as usize;
                let mut hit = false;
                for i in 0..=steps {
                    let q = lerp(a, b, t * i as f64 / steps as f64);
                    let (x, y) = (((q[0] - o[0]) / cell).round() as i32, ((q[1] - o[1]) / cell).round() as i32);
                    for (dx, dy, l) in &foot {
                        let (x, y) = (x + dx, y + dy);
                        if x < 0 || y < 0 || x as usize >= n[0] || y as usize >= n[1] {
                            continue;
                        }
                        let h = &mut c.h[y as usize * n[0] + x as usize];
                        let z = q[2] as f32 + l;
                        if z < *h {
                            hit |= m[1].go == Go::Rapid && z < *h - 0.05;
                            *h = z;
                        }
                    }
                }
                if hit {
                    c.crash.push(b);
                }
            }
        }
        let a = cell * cell;
        for ((h, g), t) in c.h.iter().zip(&c.goal).zip(&c.high) {
            let low = c.low as f32;
            c.gone += f64::from(top as f32 - h.max(low)) * a;
            // Unter dem Rohteil liegt die Opferplatte.
            let (h, g, t) = (h.max(low), g.max(low), t.max(low));
            c.gouge += if h < g - 0.06 { a } else { 0.0 };
            c.rest += if h > t + 0.15 { a } else { 0.0 };
        }
        c
    }
}
impl Carved {
    /// Höhen des fertigen Teils. Neben Wänden zählt der niedrigste Nachbar, sonst gälte jede Kante als verletzt.
    fn look(&mut self, s: &Solid) {
        let n = self.n;
        for i in 0..s.tris.len() {
            let m = s.tri_normal(i);
            if m[2] <= 1e-9 {
                continue;
            }
            let t = s.tri(i);
            let at = |k: usize, v: f64| (v - self.o[k]) / self.cell;
            let lo = |k: usize| at(k, t.iter().map(|p| p[k]).fold(f64::INFINITY, f64::min)).ceil().max(0.0) as usize;
            let hi = |k: usize| (at(k, t.iter().map(|p| p[k]).fold(f64::NEG_INFINITY, f64::max)).floor().max(-1.0) + 1.0).min(n[k] as f64) as usize;
            for y in lo(1)..hi(1) {
                for x in lo(0)..hi(0) {
                    let c = [self.o[0] + x as f64 * self.cell, self.o[1] + y as f64 * self.cell];
                    if (0..3).all(|k| { let (a, b) = (t[k], t[(k + 1) % 3]); (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]) >= -1e-9 }) {
                        let z = (t[0][2] - (m[0] * (c[0] - t[0][0]) + m[1] * (c[1] - t[0][1])) / m[2]) as f32;
                        let g = &mut self.goal[y * n[0] + x];
                        *g = g.max(z);
                    }
                }
            }
        }
        let old = self.goal.clone();
        for y in 0..n[1] {
            for x in 0..n[0] {
                let (mut v, mut top) = (f32::INFINITY, f32::NEG_INFINITY);
                for (j, i) in [(0i32, 0i32), (0, 1), (0, -1), (1, 0), (-1, 0), (1, 1), (1, -1), (-1, 1), (-1, -1)] {
                    let (x, y) = (x as i32 + i, y as i32 + j);
                    if x >= 0 && y >= 0 && (x as usize) < n[0] && (y as usize) < n[1] {
                        let z = old[y as usize * n[0] + x as usize];
                        (v, top) = (v.min(z), top.max(z));
                    }
                }
                self.high[y * n[0] + x] = top;
                self.goal[y * n[0] + x] = v;
            }
        }
    }
    /// Körper zum Ansehen und eine Farbe je Dreieck: gefräst, unberührt, zu tief, Rest.
    pub fn solid(&self) -> Result<(Solid, Vec<u8>), Error> {
        let n = self.n;
        let mut b = Builder::default();
        let f = b.face(Name::default(), Surf::Free);
        let low = self.low;
        let h: Vec<f64> = self.h.iter().map(|h| f64::from(*h).max(low)).collect();
        for y in 0..n[1] {
            (0..n[0]).for_each(|x| _ = b.vert([self.o[0] + x as f64 * self.cell, self.o[1] + y as f64 * self.cell, h[y * n[0] + x]]));
        }
        let mut kind = vec![];
        let id = |x: usize, y: usize| (y * n[0] + x) as u32;
        for y in 0..n[1] - 1 {
            for x in 0..n[0] - 1 {
                let q = [id(x, y), id(x + 1, y), id(x + 1, y + 1), id(x, y + 1)];
                // Durchgefräste Stellen bleiben offen.
                if q.iter().all(|i| h[*i as usize] <= low + 1e-6) {
                    continue;
                }
                let k = q.iter().map(|i| {
                    let [v, g, t] = [&self.h, &self.goal, &self.high].map(|l| l[*i as usize].max(low as f32));
                    if v < g - 0.06 { 2 } else if f64::from(v) >= self.top - 1e-6 { 1 } else if v > t + 0.15 { 3 } else { 0 }
                });
                let k = k.fold(0u8, |a, b| if a == 2 || b == 2 { 2 } else { a.max(b) });
                // Die Diagonale folgt der flacheren Seite.
                let z = q.map(|i| h[i as usize]);
                let t = if (z[0] - z[2]).abs() <= (z[1] - z[3]).abs() { [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] } else { [[q[0], q[1], q[3]], [q[1], q[2], q[3]]] };
                for [a, c, d] in t {
                    b.tri(f, a, c, d);
                    kind.push(k);
                }
            }
        }
        // Seitenwände des Rohteils
        let mut wall = |b: &mut Builder, p: Vec<usize>| {
            for w in p.windows(2) {
                let (z0, z1) = (h[w[0]], h[w[1]]);
                if z0 <= low + 1e-6 && z1 <= low + 1e-6 {
                    continue;
                }
                let (u, v) = (b.verts[w[0]], b.verts[w[1]]);
                let (x, y) = (b.vert([u[0], u[1], low]), b.vert([v[0], v[1], low]));
                b.tri(f, x, y, w[1] as u32);
                b.tri(f, x, w[1] as u32, w[0] as u32);
                kind.extend([1, 1]);
            }
        };
        wall(&mut b, (0..n[0]).collect());
        wall(&mut b, (0..n[1]).map(|y| y * n[0] + n[0] - 1).collect());
        wall(&mut b, (0..n[0]).rev().map(|x| (n[1] - 1) * n[0] + x).collect());
        wall(&mut b, (0..n[1]).rev().map(|y| y * n[0]).collect());
        if b.tris.is_empty() {
            return Err(Error::AllGone);
        }
        let s = Solid::sheet(b.verts, b.tris, b.of, b.faces)?;
        Ok((s, kind))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::make::{Prim, primitive};
    use crate::solid::{Op as Bool, boolean};

    /// Klotz mit Tasche, Stufe, Durchbruch, großem und kleinem Loch.
    fn part() -> Solid {
        let bx = |c: V3, z: f64| primitive(Prim::Box, c, &Frame { o: [0.0, 0.0, z], ..Frame::XY }, 1).unwrap();
        let mut s = bx([80.0, 60.0, 20.0], 0.0);
        let cut = |s: &Solid, k: [f64; 3], o: V3, id: u32| boolean(s, &primitive(Prim::Box, k, &Frame { o, ..Frame::XY }, id).unwrap(), Bool::Cut).unwrap();
        s = cut(&s, [30.0, 24.0, 20.0], [-18.0, 10.0, 12.0], 2);
        s = cut(&s, [30.0, 80.0, 20.0], [40.0, 0.0, 14.0], 3);
        s = cut(&s, [16.0, 12.0, 60.0], [-20.0, -18.0, -5.0], 4);
        for (d, x, y, id) in [(5.0, 10.0, -20.0, 5), (14.0, 10.0, 5.0, 6)] {
            s = boolean(&s, &primitive(Prim::Cylinder, [d, 60.0, 0.0], &Frame { o: [x, y, -5.0], ..Frame::XY }, id).unwrap(), Bool::Cut).unwrap();
        }
        s
    }
    static GO: AtomicBool = AtomicBool::new(false);
    #[test]
    fn a_whole_job_leaves_the_part_and_nothing_else() {
        let s = part();
        let op = |work, tool| Op { work, tool, ..Default::default() };
        let job = Job { ops: vec![op(Work::Face, 1), op(Work::Pocket, 2), op(Work::Drill, 6), op(Work::Drill, 2), op(Work::Inside, 2), Op { tabs: 4, ..op(Work::Outside, 1) }], ..Default::default() };
        assert_eq!(bores(&s, &[]).iter().map(|b| b.d.round()).collect::<Vec<_>>(), [5.0, 14.0]);
        let p = job.plan(&s, &[], &GO).unwrap();
        assert_eq!(p.paths.iter().map(|p| p.op).collect::<Vec<_>>(), [0, 1, 2, 3, 4, 5], "{:?}", p.notes);
        assert!(p.stock.min[0].abs() < 1e-9 && p.stock.max[2].abs() < 1e-9);
        let c = p.carve(&s, 300, 1.0, &GO);
        assert!(c.crash.is_empty(), "{:?}", c.crash);
        assert!(c.gouge < 0.01, "zu tief: {}", c.gouge);
        // Vier Stege und die Ecken der Tasche bleiben stehen; dazu der Rand des Rohteils außerhalb der Fräserbreite.
        assert!(c.rest < 420.0, "Rest: {}", c.rest);
        let (v, k) = c.solid().unwrap();
        assert_eq!(v.tris.len(), k.len());
        assert!(!k.contains(&2) || k.iter().filter(|k| **k == 2).count() < 30);
        for post in Post::ALL {
            let g = crate::gcode::mill(&Job { post: post.0, ..job.clone() }, &p, "Prüfteil", &|i| format!("{:?}", job.ops[i].work));
            assert!(g.is_ascii() && g.contains("G2") && g.contains("M3 S") && g.contains("M5"));
        }
    }
    #[test]
    fn roughing_and_finishing_reach_a_dome() {
        let ball = primitive(Prim::Sphere, [40.0, 0.0, 0.0], &Frame::XY, 1).unwrap();
        let s = boolean(&ball, &crate::make::slab(&Frame::XY, 60.0, [0.0, 60.0], Name::default()), Bool::Intersect).unwrap();
        let job = Job { ops: vec![Op { leave: 0.3, ..Default::default() }, Op { work: Work::Finish, tool: 3, ..Default::default() }], ..Default::default() };
        let p = job.plan(&s, &[], &GO).unwrap();
        let a = p.carve(&s, 200, 0.0, &GO);
        assert_eq!(a.gone, 0.0);
        let c = p.carve(&s, 200, 1.0, &GO);
        assert!(c.crash.is_empty() && c.gouge < 3.0, "{:?} {}", c.crash.len(), c.gouge);
        // Vom Rohteil bleibt die halbe Kugel, unten herum eine Kehle vom Kugelfräser.
        let left = p.stock.size().iter().product::<f64>() - c.gone;
        let dome = 2.0 / 3.0 * PI * 8000.0;
        assert!(left > dome * 0.975 && left < dome * 1.06, "{left} statt {dome}");
        // Die Bahn der Kugel liegt genau auf der Fläche.
        let up = p.map.back();
        for m in p.paths[1].moves.iter().filter(|m| m.go == Go::Cut) {
            let q = up.at(add(m.to, [0.0, 0.0, 3.0]));
            if len([q[0], q[1], 0.0]) < 20.0 {
                assert!((len(q) - 23.0).abs() < 0.02, "{q:?}");
            }
        }
    }
    #[test]
    fn the_part_can_be_turned() {
        let s = primitive(Prim::Box, [30.0, 20.0, 10.0], &Frame::XY, 1).unwrap();
        for up in 0..6 {
            let (m, b) = Job { up, stock: [0.0; 3], zero: Zero::Corner, ..Default::default() }.place(&s);
            let want = [30.0, 20.0, 10.0][up as usize / 2];
            assert!((b.size()[2] - want).abs() < 1e-9, "{up}");
            let mut v = [0.0; 3];
            v[up as usize / 2] = if up % 2 == 0 { 1.0 } else { -1.0 };
            assert!((m.dir(v)[2] - 1.0).abs() < 1e-9 && m.det() > 0.99);
        }
    }
}
