//! Belastung, Wärme, Eigenschwingungen und Material sparen: Der Körper wird in ein Raster aus Quadern zerlegt und als elastischer Körper gerechnet.
//!
//! Einheiten: mm, N, MPa, °C, W, Tonnen. Quader am Rand zählen mit dem Anteil, den der Körper füllt.

use crate::Error;
use crate::area::slices;
use crate::math::*;
use crate::refs::FaceRef;
use crate::solid::{Name, Op as Bool, Solid, boolean};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

/// Kennwerte: Elastizitätsmodul und Festigkeit in MPa, Dichte in g/cm³, Dehnung in 10⁻⁶/K, Leitfähigkeit in W/(m·K).
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Stuff {
    pub e: f64,
    pub nu: f64,
    pub density: f64,
    pub strength: f64,
    pub grow: f64,
    pub conduct: f64,
}
impl Default for Stuff {
    fn default() -> Self {
        STUFF[0]
    }
}
const fn stuff(e: f64, nu: f64, density: f64, strength: f64, grow: f64, conduct: f64) -> Stuff {
    Stuff { e, nu, density, strength, grow, conduct }
}
/// Übliche Richtwerte, in der Reihenfolge von `model::MATERIALS`. Gedruckte Teile halten quer zur Schicht deutlich weniger.
pub const STUFF: [Stuff; 18] = [
    stuff(3300.0, 0.36, 1.24, 50.0, 68.0, 0.13),
    stuff(2100.0, 0.38, 1.27, 47.0, 60.0, 0.2),
    stuff(2200.0, 0.37, 1.04, 40.0, 90.0, 0.17),
    stuff(2200.0, 0.37, 1.07, 45.0, 95.0, 0.17),
    stuff(30.0, 0.45, 1.21, 8.0, 150.0, 0.2),
    stuff(1700.0, 0.39, 1.14, 50.0, 85.0, 0.25),
    stuff(2300.0, 0.37, 1.2, 62.0, 68.0, 0.2),
    stuff(2600.0, 0.38, 1.15, 50.0, 80.0, 0.2),
    stuff(69000.0, 0.33, 2.7, 240.0, 23.5, 167.0),
    stuff(210000.0, 0.3, 7.85, 235.0, 12.0, 50.0),
    stuff(100000.0, 0.34, 8.5, 200.0, 19.0, 120.0),
    stuff(120000.0, 0.34, 8.96, 70.0, 16.8, 390.0),
    stuff(114000.0, 0.34, 4.43, 880.0, 8.6, 6.7),
    stuff(11000.0, 0.3, 0.7, 40.0, 5.0, 0.15),
    stuff(70000.0, 0.22, 2.5, 45.0, 9.0, 1.0),
    stuff(5000.0, 0.2, 1.6, 5.0, 6.0, 0.6),
    stuff(30000.0, 0.2, 2.4, 25.0, 10.0, 2.1),
    stuff(22000.0, 0.15, 1.85, 300.0, 15.0, 0.3),
];
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Load,
    Heat,
    Modes,
    /// Sucht die Form, die bei weniger Material am steifsten bleibt.
    Save,
}
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Hold {
    pub faces: Vec<FaceRef>,
    /// Gesperrte Richtungen.
    pub axes: [bool; 3],
}
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Push {
    /// Gesamtkraft in N, verteilt über die Flächen.
    Force(V3),
    /// Druck in MPa auf die Fläche.
    Press(f64),
    /// Drehmoment in N·m um eine Richtung durch die Mitte der Flächen.
    Turn(V3),
}
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Load {
    pub faces: Vec<FaceRef>,
    pub push: Push,
}
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Warm {
    /// Feste Temperatur.
    At(f64),
    /// Leistung in W; ohne Flächen im ganzen Körper verteilt.
    Power(f64),
    /// Luft oder Wasser: Übergang in W/(m²·K) und Temperatur; ohne Flächen rundum.
    Air(f64, f64),
}
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Heat {
    pub faces: Vec<FaceRef>,
    pub warm: Warm,
}
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Study {
    pub kind: Kind,
    /// Ungefähre Anzahl der Quader.
    pub cells: usize,
    pub holds: Vec<Hold>,
    pub loads: Vec<Load>,
    pub heat: Vec<Heat>,
    /// Erdbeschleunigung in m/s²; [0, 0, −9,81] für aufrecht stehende Teile.
    pub gravity: V3,
    /// Wärmedehnung mitrechnen, sobald Wärme angegeben ist; spannungsfrei bei dieser Temperatur.
    pub grow: bool,
    pub rest: f64,
    pub modes: usize,
    /// Anteil des Materials, der bleibt, und kleinste Stegbreite (0 wählt selbst).
    pub keep: f64,
    pub rib: f64,
}
impl Default for Study {
    fn default() -> Self {
        Study { kind: Kind::Load, cells: 40000, holds: vec![], loads: vec![], heat: vec![], gravity: [0.0; 3], grow: true, rest: 20.0, modes: 6, keep: 0.4, rib: 0.0 }
    }
}
/// Nummern der gewählten Flächen am Körper, in der Reihenfolge der Studie.
#[derive(Clone, Default, Debug)]
pub struct Picks {
    pub holds: Vec<Vec<u32>>,
    pub loads: Vec<Vec<u32>>,
    pub heat: Vec<Vec<u32>>,
}
/// Oberfläche mit Werten an den Ecken.
#[derive(Clone, Default, Debug)]
pub struct Skin {
    pub verts: Vec<V3>,
    pub tris: Vec<[u32; 3]>,
}
#[derive(Clone, Default, Debug)]
pub struct Field {
    /// Verschiebung je Ecke der Oberfläche.
    pub shift: Vec<V3>,
    pub value: Vec<f64>,
}
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub skin: Skin,
    /// Verschiebung in mm mit Vergleichsspannung in MPa.
    pub load: Option<Field>,
    /// Temperatur in °C.
    pub heat: Option<Field>,
    /// Frequenz in Hz und Form.
    pub modes: Vec<(f64, Field)>,
    /// Größte Verschiebung, größte Spannung mit Ort und Sicherheit.
    pub most: f64,
    pub stress: f64,
    pub at: V3,
    pub safety: f64,
    /// Kleinste und größte Temperatur.
    pub range: [f64; 2],
    /// Summe der Kräfte, die in die Halterungen gehen.
    pub hold: V3,
    /// Gespartes Material: neuer Körper und Anteil des alten Volumens.
    pub lean: Option<(Solid, f64)>,
    pub cells: usize,
    /// Kantenlängen eines Quaders.
    pub cell: V3,
}

/// So wenige Werte rechnet ein Kern allein schneller, als sie zu verteilen sind.
const SMALL: usize = 8192;
#[derive(Clone)]
struct Grid {
    o: V3,
    h: V3,
    n: [usize; 3],
    /// Gefüllter Anteil je Quader.
    fill: Vec<f64>,
}
impl Grid {
    fn new(s: &Solid, cells: usize) -> Grid {
        let b = s.bounds();
        let size = b.size().map(|v| v.max(1e-6));
        let h = (s.mass().volume.abs() / cells.clamp(100, 2_000_000) as f64).cbrt();
        let n = size.map(|v| ((v / h).round() as usize).clamp(2, 400));
        let h: V3 = std::array::from_fn(|i| size[i] / n[i] as f64);
        // Anteil aus je vier Schnitten und vier Zeilen, entlang x genau.
        const Q: usize = 4;
        let zs: Vec<f64> = (0..n[2] * Q).map(|i| b.min[2] + (i as f64 + 0.5) * h[2] / Q as f64).collect();
        let cuts = slices(s, &zs);
        let mut fill = vec![0.0; n[0] * n[1] * n[2]];
        fill.par_chunks_mut(n[0] * n[1]).enumerate().for_each(|(k, layer)| {
            for a in &cuts[k * Q..(k + 1) * Q] {
                let step = h[1] / Q as f64;
                for row in a.hatch(0.0, step, b.min[1] + step / 2.0) {
                    for [p, q] in row {
                        let j = (((p[1] - b.min[1]) / h[1]).max(0.0) as usize).min(n[1] - 1);
                        let (x0, x1) = ((p[0] - b.min[0]) / h[0], (q[0] - b.min[0]) / h[0]);
                        for i in x0.max(0.0) as usize..(x1.ceil() as usize).min(n[0]) {
                            layer[j * n[0] + i] += (x1.min(i as f64 + 1.0) - x0.max(i as f64)).max(0.0) / (Q * Q) as f64;
                        }
                    }
                }
            }
            layer.iter_mut().for_each(|f| *f = if *f < 0.03 { 0.0 } else { f.min(1.0) });
        });
        Grid { o: b.min, h, n, fill }
    }
    fn nodes(&self) -> usize {
        self.n.iter().map(|n| n + 1).product()
    }
    fn plane(&self) -> usize {
        (self.n[0] + 1) * (self.n[1] + 1)
    }
    fn cell(&self, i: usize, j: usize, k: usize) -> usize {
        i + self.n[0] * (j + self.n[1] * k)
    }
    fn at(&self, e: usize) -> [usize; 3] {
        [e % self.n[0], e / self.n[0] % self.n[1], e / self.n[0] / self.n[1]]
    }
    /// Die acht Ecken eines Quaders.
    fn corners(&self, e: usize) -> [usize; 8] {
        let [i, j, k] = self.at(e);
        let (a, b) = (self.n[0] + 1, self.plane());
        std::array::from_fn(|c| i + (c & 1) + a * (j + (c >> 1 & 1)) + b * (k + (c >> 2)))
    }
    fn point(&self, node: usize) -> V3 {
        let (a, b) = (self.n[0] + 1, self.plane());
        let i = [node % a, node % b / a, node / b];
        std::array::from_fn(|d| self.o[d] + i[d] as f64 * self.h[d])
    }
    /// Gefüllter Quader an oder nahe bei `p` und die Gewichte seiner Ecken.
    fn find(&self, p: V3, n: V3) -> Option<(usize, [f64; 8])> {
        let q: V3 = std::array::from_fn(|d| (p[d] - n[d] * self.h[d] * 0.3 - self.o[d]) / self.h[d]);
        let c = [0, 1, 2].map(|d| (q[d].max(0.0) as usize).min(self.n[d] - 1));
        let mut best: Option<(f64, usize)> = None;
        for r in 0..=2i64 {
            for k in -r..=r {
                for j in -r..=r {
                    for i in -r..=r {
                        if i.abs().max(j.abs()).max(k.abs()) != r {
                            continue;
                        }
                        let x = [c[0] as i64 + i, c[1] as i64 + j, c[2] as i64 + k];
                        if (0..3).any(|d| x[d] < 0 || x[d] >= self.n[d] as i64) {
                            continue;
                        }
                        let e = self.cell(x[0] as usize, x[1] as usize, x[2] as usize);
                        if self.fill[e] > 0.0 {
                            let d: f64 = (0..3).map(|d| (q[d] - x[d] as f64 - 0.5).powi(2)).sum();
                            if best.is_none_or(|b| d < b.0) {
                                best = Some((d, e));
                            }
                        }
                    }
                }
            }
            if best.is_some() {
                break;
            }
        }
        let e = best?.1;
        let x = self.at(e);
        let t: V3 = std::array::from_fn(|d| ((p[d] - self.o[d]) / self.h[d] - x[d] as f64).clamp(0.0, 1.0));
        Some((e, std::array::from_fn(|c| (0..3).map(|d| if c >> d & 1 == 1 { t[d] } else { 1.0 - t[d] }).product())))
    }
    /// Stücke, die über gemeinsame Seiten zusammenhängen: Nummer je Quader und Volumen.
    fn islands(&self) -> (Vec<u32>, Vec<f64>) {
        let mut id = vec![u32::MAX; self.fill.len()];
        let mut size = vec![];
        for s in 0..id.len() {
            if self.fill[s] <= 0.0 || id[s] != u32::MAX {
                continue;
            }
            let (n, mut all, mut todo) = (size.len() as u32, 0.0, vec![s]);
            id[s] = n;
            while let Some(e) = todo.pop() {
                all += self.fill[e];
                let x = self.at(e);
                for d in 0..3 {
                    for up in [false, true] {
                        let mut y = x;
                        if up && x[d] + 1 < self.n[d] { y[d] += 1 } else if !up && x[d] > 0 { y[d] -= 1 } else { continue }
                        let f = self.cell(y[0], y[1], y[2]);
                        if self.fill[f] > 0.0 && id[f] == u32::MAX {
                            id[f] = n;
                            todo.push(f);
                        }
                    }
                }
            }
            size.push(all);
        }
        (id, size)
    }
}
/// Punkte auf gewählten Flächen mit Normale und Flächenanteil.
fn samples(s: &Solid, faces: &[u32], h: V3) -> Vec<(V3, V3, f64)> {
    let step = h[0].min(h[1]).min(h[2]) / 3.0;
    let mut out = vec![];
    for i in (0..s.tris.len()).filter(|i| faces.contains(&s.of[*i])) {
        let [a, b, c] = s.tri(i);
        let n = s.tri_normal(i);
        let area = len(cross(sub(b, a), sub(c, a))) / 2.0;
        // Streifen entlang der längsten Seite, damit schmale Dreiecke nicht zu viele Punkte ergeben.
        let l = [dist(b, c), dist(c, a), dist(a, b)];
        let k = (0..3).max_by(|x, y| l[*x].total_cmp(&l[*y])).unwrap_or(0);
        let (a, b, c) = ([a, b, c][k], [a, b, c][(k + 1) % 3], [a, b, c][(k + 2) % 3]);
        let tall = 2.0 * area / l[k].max(1e-12);
        let rows = (tall / step).ceil().clamp(1.0, 2000.0) as usize;
        for r in 0..rows {
            let (t0, t1) = (r as f64 / rows as f64, (r + 1) as f64 / rows as f64);
            let part = area * (t1 * t1 - t0 * t0);
            let t = (t0 + t1) / 2.0;
            let (p, q) = (lerp(a, b, t), lerp(a, c, t));
            let m = (dist(p, q) / step).ceil().clamp(1.0, 2000.0) as usize;
            out.extend((0..m).map(|j| (lerp(p, q, (j as f64 + 0.5) / m as f64), n, part / m as f64)));
        }
    }
    out
}

/// Gleichungssystem mit einer Steifigkeit für alle Quader, je Quader gewichtet. `D` Werte je Knoten.
struct System<const D: usize> {
    g: Grid,
    ke: Vec<f64>,
    scale: Vec<f64>,
    /// Zusatz auf der Diagonale.
    extra: Vec<f64>,
    fixed: Vec<bool>,
    inv: Vec<f64>,
    /// Dämpfung beim Glätten.
    soft: f64,
    /// Dasselbe mit doppelt so großen Quadern: Weite Verformungen löst das grobe Raster viel schneller.
    coarse: Option<Box<System<D>>>,
}
/// Steifigkeit eines Quaders mit den Kantenlängen `h`.
type Make<'a> = &'a dyn Fn(V3) -> Vec<f64>;
impl<const D: usize> System<D> {
    fn new(g: &Grid, make: Make, scale: Vec<f64>, extra: Vec<f64>, fixed: Vec<bool>) -> Self {
        let mut s = System { g: Grid { fill: vec![], ..g.clone() }, ke: make(g.h), scale, extra, fixed, inv: vec![], soft: 0.0, coarse: None };
        s.prepare();
        if s.g.nodes() > 400 && s.g.n.iter().filter(|n| **n > 2).count() > 0 {
            let g = &s.g;
            let halve = g.n.map(|n| n > 2);
            let n: [usize; 3] = std::array::from_fn(|d| if halve[d] { g.n[d].div_ceil(2) } else { g.n[d] });
            let c = Grid { o: g.o, h: std::array::from_fn(|d| if halve[d] { g.h[d] * 2.0 } else { g.h[d] }), n, fill: vec![] };
            let scale = s.melt(&c);
            let mut extra = vec![0.0; if s.extra.is_empty() { 0 } else { c.nodes() * D }];
            if !extra.is_empty() {
                s.down(&c, &s.extra, &mut extra);
            }
            // Ein grober Knoten sitzt fest, wenn der feine an derselben Stelle festsitzt.
            let mut hold = vec![false; c.nodes() * D];
            let a = g.n[0] + 1;
            for k in 0..=n[2] {
                for j in 0..=n[1] {
                    for i in 0..=n[0] {
                        let x: [usize; 3] = std::array::from_fn(|d| [i, j, k][d] * (1 + usize::from(halve[d])));
                        if (0..3).all(|d| x[d] <= g.n[d]) {
                            let (f, q) = (x[0] + a * (x[1] + (g.n[1] + 1) * x[2]), i + (n[0] + 1) * (j + (n[1] + 1) * k));
                            let empty = s.inv[f * D] == 0.0;
                            (0..D).for_each(|e| hold[q * D + e] = s.fixed[f * D + e] && !empty);
                        }
                    }
                }
            }
            s.coarse = Some(Box::new(System::new(&c, make, scale, extra, hold)));
        }
        s
    }
    /// Gefüllter Anteil der doppelt so großen Quader.
    fn melt(&self, c: &Grid) -> Vec<f64> {
        let g = &self.g;
        let two: [usize; 3] = std::array::from_fn(|d| if c.n[d] < g.n[d] { 2 } else { 1 });
        let part = 1.0 / two.iter().product::<usize>() as f64;
        let mut out = vec![0.0; c.n.iter().product()];
        for e in (0..self.scale.len()).filter(|e| self.scale[*e] > 0.0) {
            let x = g.at(e);
            out[c.cell(x[0] / two[0], x[1] / two[1], x[2] / two[2])] += self.scale[e] * part;
        }
        out
    }
    /// Neue Füllung bei gleichem Raster.
    fn refill(&mut self, scale: Vec<f64>) {
        self.scale = scale;
        self.prepare();
        if let Some(mut c) = self.coarse.take() {
            c.refill(self.melt(&c.g));
            self.coarse = Some(c);
        }
    }
    /// Ruft `f` für jeden feinen Knoten mit den groben Knoten auf, zwischen denen er liegt.
    fn each(&self, c: &Grid, mut f: impl FnMut(usize, usize, f64)) {
        let g = &self.g;
        let axis = |d: usize, i: usize| -> [(usize, f64); 2] {
            if c.n[d] == g.n[d] { [(i, 1.0), (i, 0.0)] } else if i.is_multiple_of(2) { [(i / 2, 1.0), (i / 2, 0.0)] } else { [(i / 2, 0.5), (i / 2 + 1, 0.5)] }
        };
        let (a, b) = (c.n[0] + 1, c.plane());
        let mut n = 0;
        for k in 0..=g.n[2] {
            for j in 0..=g.n[1] {
                for i in 0..=g.n[0] {
                    if self.inv[n * D] != 0.0 {
                        for (z, wz) in axis(2, k).into_iter().filter(|q| q.1 > 0.0) {
                            for (y, wy) in axis(1, j).into_iter().filter(|q| q.1 > 0.0) {
                                for (x, wx) in axis(0, i).into_iter().filter(|q| q.1 > 0.0) {
                                    f(n, x + a * y + b * z, wx * wy * wz);
                                }
                            }
                        }
                    }
                    n += 1;
                }
            }
        }
    }
    fn down(&self, c: &Grid, r: &[f64], out: &mut [f64]) {
        out.fill(0.0);
        self.each(c, |n, m, w| (0..D).for_each(|d| out[m * D + d] += w * r[n * D + d]));
    }
    /// Näherung für K⁻¹ · b: glätten, Rest auf dem groben Raster lösen, wieder glätten.
    fn cycle(&self, b: &[f64], x: &mut [f64]) {
        let mut q = vec![0.0; b.len()];
        let first = |x: &mut [f64]| x.par_iter_mut().with_min_len(SMALL).zip(b).zip(&self.inv).zip(&self.fixed).for_each(|(((x, b), i), f)| *x = if *f { 0.0 } else { self.soft * b * i });
        let smooth = |x: &mut [f64], q: &mut Vec<f64>| {
            self.apply(x, q);
            x.par_iter_mut().with_min_len(SMALL).zip(b).zip(&*q).zip(&self.inv).zip(&self.fixed).for_each(|((((x, b), q), i), f)| if !*f { *x += self.soft * (b - q) * i });
        };
        first(x);
        let Some(c) = &self.coarse else {
            (0..40).for_each(|_| smooth(x, &mut q));
            return;
        };
        smooth(x, &mut q);
        self.apply(x, &mut q);
        let r: Vec<f64> = b.par_iter().with_min_len(SMALL).zip(&q).zip(&self.fixed).map(|((b, q), f)| if *f { 0.0 } else { b - q }).collect();
        let mut rc = vec![0.0; c.g.nodes() * D];
        self.down(&c.g, &r, &mut rc);
        rc.iter_mut().zip(&c.fixed).for_each(|(r, f)| if *f { *r = 0.0 });
        let mut e = vec![0.0; rc.len()];
        c.cycle(&rc, &mut e);
        self.each(&c.g, |n, m, w| (0..D).for_each(|d| if !self.fixed[n * D + d] { x[n * D + d] += w * e[m * D + d] }));
        smooth(x, &mut q);
        smooth(x, &mut q);
    }
    fn prepare(&mut self) {
        // Von vorn, denn beim Neufüllen kann ein Knoten sein Material zurückbekommen.
        let mut d = if self.extra.is_empty() { vec![0.0; self.fixed.len()] } else { self.extra.clone() };
        for e in 0..self.scale.len() {
            if self.scale[e] > 0.0 {
                for (c, n) in self.g.corners(e).iter().enumerate() {
                    (0..D).for_each(|a| d[n * D + a] += self.scale[e] * self.ke[(c * D + a) * (8 * D + 1)]);
                }
            }
        }
        // Knoten ohne Material nehmen nicht teil.
        self.fixed.iter_mut().zip(&d).for_each(|(f, d)| *f |= *d <= 0.0);
        self.inv = d.iter().map(|d| if *d > 0.0 { 1.0 / d } else { 0.0 }).collect();
        // Größter Eigenwert durch wiederholtes Anwenden; darüber wäre das Glätten nicht stabil.
        let mut v: Vec<f64> = (0..d.len()).map(|i| if self.fixed[i] { 0.0 } else { (i as f64 * 0.754_877_666).fract() - 0.5 }).collect();
        let mut q = vec![0.0; v.len()];
        let mut top = 1.0;
        for _ in 0..12 {
            self.apply(&v, &mut q);
            q.iter_mut().zip(&self.inv).for_each(|(q, i)| *q *= i);
            top = sum(&q, &q).sqrt();
            if top <= 0.0 || !top.is_finite() {
                break;
            }
            v.iter_mut().zip(&q).for_each(|(v, q)| *v = q / top);
        }
        self.soft = 1.35 / top.max(1.0);
    }
    fn raw(&self, x: &[f64], y: &mut [f64]) {
        let (nx, ny, nz) = (self.g.n[0], self.g.n[1], self.g.n[2]);
        let (a, m) = (nx + 1, 8 * D);
        y.par_chunks_mut(self.g.plane() * D).with_min_len(1 + SMALL / 8 / self.g.plane()).enumerate().for_each(|(p, y)| {
            y.fill(0.0);
            // Jede Knotenebene sammelt aus der Lage darüber und der darunter.
            for top in [false, true] {
                if (top && p == 0) || (!top && p == nz) {
                    continue;
                }
                let k = if top { p - 1 } else { p };
                let base = k * a * (ny + 1);
                for j in 0..ny {
                    for i in 0..nx {
                        let s = self.scale[i + nx * (j + ny * k)];
                        if s <= 0.0 {
                            continue;
                        }
                        let mut v = [0.0; 24];
                        for c in 0..8 {
                            let n = base + i + (c & 1) + a * (j + (c >> 1 & 1)) + a * (ny + 1) * (c >> 2);
                            v[c * D..(c + 1) * D].copy_from_slice(&x[n * D..(n + 1) * D]);
                        }
                        // Spaltenweise addiert rechnet der Prozessor mehrere Werte auf einmal; die Matrix ist symmetrisch.
                        let mut o = [0.0; 12];
                        let first = if top { 4 * D } else { 0 };
                        for (c, v) in v[..m].iter().enumerate() {
                            let v = v * s;
                            o[..4 * D].iter_mut().zip(&self.ke[c * m + first..]).for_each(|(o, k)| *o += k * v);
                        }
                        for c in 0..4 {
                            let n = (i + (c & 1) + a * (j + (c >> 1))) * D;
                            y[n..n + D].iter_mut().zip(&o[c * D..]).for_each(|(y, o)| *y += o);
                        }
                    }
                }
            }
        });
        if !self.extra.is_empty() {
            y.par_iter_mut().with_min_len(SMALL).zip(x).zip(&self.extra).for_each(|((y, x), e)| *y += x * e);
        }
    }
    fn apply(&self, x: &[f64], y: &mut [f64]) {
        self.raw(x, y);
        y.par_iter_mut().with_min_len(SMALL).zip(&self.fixed).for_each(|(y, f)| if *f { *y = 0.0 });
    }
    /// Verfahren der konjugierten Gradienten; `x` ist Anfang und Ergebnis, feste Werte stehen schon darin.
    fn solve(&self, b: &[f64], x: &mut [f64], tol: f64, stop: &AtomicBool) -> Result<(), Error> {
        let n = b.len();
        let mut q = vec![0.0; n];
        self.raw(x, &mut q);
        let mut r: Vec<f64> = b.par_iter().with_min_len(SMALL).zip(&q).zip(&self.fixed).map(|((b, q), f)| if *f { 0.0 } else { b - q }).collect();
        // Bezug: rechte Seite mit den Kräften aus festen Werten
        let first: Vec<f64> = x.iter().zip(&self.fixed).map(|(x, f)| if *f { *x } else { 0.0 }).collect();
        self.raw(&first, &mut q);
        let want = tol * b.iter().zip(&q).zip(&self.fixed).map(|((b, q), f)| if *f { 0.0 } else { (b - q) * (b - q) }).sum::<f64>().sqrt();
        if want == 0.0 {
            x.iter_mut().zip(&self.fixed).for_each(|(x, f)| if !*f { *x = 0.0 });
            return Ok(());
        }
        let mut z = vec![0.0; n];
        self.cycle(&r, &mut z);
        let mut p = z.clone();
        let mut old = vec![0.0; n];
        let mut rz = sum(&r, &z);
        for i in 0..3000 {
            if sum(&r, &r).sqrt() <= want {
                return Ok(());
            }
            if i % 2 == 0 && stop.load(Ordering::Relaxed) {
                return Err(Error::Stopped);
            }
            self.apply(&p, &mut q);
            let pq = sum(&p, &q);
            if pq.is_nan() || pq <= 0.0 {
                return Err(Error::Loose);
            }
            let a = rz / pq;
            x.par_iter_mut().with_min_len(SMALL).zip(&p).for_each(|(x, p)| *x += a * p);
            old.copy_from_slice(&r);
            r.par_iter_mut().with_min_len(SMALL).zip(&q).for_each(|(r, q)| *r -= a * q);
            self.cycle(&r, &mut z);
            let new = sum(&r, &z);
            // Die flexible Fassung verzeiht kleine Ungenauigkeiten der Näherung.
            let k = ((new - sum(&old, &z)) / rz).max(0.0);
            rz = new;
            p.par_iter_mut().with_min_len(SMALL).zip(&z).for_each(|(p, z)| *p = z + k * *p);
        }
        Err(Error::Loose)
    }
}
fn sum(a: &[f64], b: &[f64]) -> f64 {
    a.par_chunks(4096).zip(b.par_chunks(4096)).map(|(a, b)| a.iter().zip(b).map(|(a, b)| a * b).sum::<f64>()).sum()
}
/// Löst A · X = B mit Zeilentausch; B hat `m` Spalten und wird überschrieben.
fn gauss(a: &mut [f64], b: &mut [f64], n: usize, m: usize) {
    for c in 0..n {
        let p = (c..n).max_by(|x, y| a[x * n + c].abs().total_cmp(&a[y * n + c].abs())).unwrap_or(c);
        (0..n).for_each(|k| a.swap(c * n + k, p * n + k));
        (0..m).for_each(|k| b.swap(c * m + k, p * m + k));
        for r in (0..n).filter(|r| *r != c) {
            let f = a[r * n + c] / a[c * n + c];
            (c..n).for_each(|k| a[r * n + k] -= f * a[c * n + k]);
            (0..m).for_each(|k| b[r * m + k] -= f * b[c * m + k]);
        }
    }
    for r in 0..n {
        (0..m).for_each(|k| b[r * m + k] /= a[r * n + r]);
    }
}
/// Eigenwerte und Vektoren (spaltenweise) einer symmetrischen Matrix, aufsteigend.
fn eigen(mut a: Vec<f64>, n: usize) -> (Vec<f64>, Vec<f64>) {
    let mut v = vec![0.0; n * n];
    (0..n).for_each(|i| v[i * n + i] = 1.0);
    for _ in 0..60 {
        let off: f64 = (0..n).flat_map(|i| (0..i).map(move |j| (i, j))).map(|(i, j)| a[i * n + j].powi(2)).sum();
        if off < 1e-22 * (0..n).map(|i| a[i * n + i].powi(2)).sum::<f64>().max(1e-300) {
            break;
        }
        for p in 0..n {
            for q in p + 1..n {
                if a[p * n + q].abs() < 1e-300 {
                    continue;
                }
                let t = (a[q * n + q] - a[p * n + p]) / (2.0 * a[p * n + q]);
                let t = t.signum() / (t.abs() + (t * t + 1.0).sqrt());
                let c = 1.0 / (t * t + 1.0).sqrt();
                let s = t * c;
                for k in 0..n {
                    let (x, y) = (a[k * n + p], a[k * n + q]);
                    (a[k * n + p], a[k * n + q]) = (c * x - s * y, s * x + c * y);
                }
                for k in 0..n {
                    let (x, y) = (a[p * n + k], a[q * n + k]);
                    (a[p * n + k], a[q * n + k]) = (c * x - s * y, s * x + c * y);
                    let (x, y) = (v[k * n + p], v[k * n + q]);
                    (v[k * n + p], v[k * n + q]) = (c * x - s * y, s * x + c * y);
                }
            }
        }
    }
    let mut o: Vec<usize> = (0..n).collect();
    o.sort_by(|x, y| a[x * n + x].total_cmp(&a[y * n + y]));
    let val = o.iter().map(|i| a[i * n + i]).collect();
    let vec = (0..n).flat_map(|r| o.iter().map(move |c| r * n + c)).map(|i| v[i]).collect();
    (val, vec)
}

/// Quader mit acht Ecken und zusätzlichen Ansätzen, die sich auch bei Biegung richtig verformen.
struct Brick {
    ke: Vec<f64>,
    /// Spannungen an den Ecken aus den Verschiebungen: 8 × 6 × 24.
    stress: Vec<f64>,
    /// Knotenkräfte je Grad Erwärmung.
    grow: [f64; 24],
    /// Spannung je Grad behinderter Dehnung.
    tight: f64,
}
/// Ableitungen der acht Ansätze am Punkt `t` (−1 bis 1).
fn slopes(t: V3, h: V3) -> [V3; 8] {
    std::array::from_fn(|c| {
        let s: V3 = std::array::from_fn(|d| if c >> d & 1 == 1 { 1.0 } else { -1.0 });
        let f: V3 = std::array::from_fn(|d| 1.0 + s[d] * t[d]);
        [s[0] * f[1] * f[2] / 4.0 / h[0], f[0] * s[1] * f[2] / 4.0 / h[1], f[0] * f[1] * s[2] / 4.0 / h[2]]
    })
}
impl Brick {
    fn new(m: &Stuff, h: V3) -> Brick {
        let nu = m.nu.clamp(0.0, 0.49);
        let k = m.e / ((1.0 + nu) * (1.0 - 2.0 * nu));
        let (l, d, g) = (k * nu, k * (1.0 - nu), m.e / (2.0 * (1.0 + nu)));
        // Spannung aus Dehnung: xx yy zz xy yz zx
        let dm = |e: [f64; 6]| [d * e[0] + l * (e[1] + e[2]), d * e[1] + l * (e[0] + e[2]), d * e[2] + l * (e[0] + e[1]), g * e[3], g * e[4], g * e[5]];
        let strain = |n: V3, a: usize| match a {
            0 => [n[0], 0.0, 0.0, n[1], 0.0, n[2]],
            1 => [0.0, n[1], 0.0, n[0], n[2], 0.0],
            _ => [0.0, 0.0, n[2], 0.0, n[1], n[0]],
        };
        // Spalten 0–23 Ecken, 24–32 innere Ansätze 1 − t²
        let col = |t: V3| -> Vec<[f64; 6]> {
            let s = slopes(t, h);
            let mut c: Vec<[f64; 6]> = (0..24).map(|i| strain(s[i / 3], i % 3)).collect();
            for i in 0..9 {
                let mut n = [0.0; 3];
                n[i / 3] = -4.0 * t[i / 3] / h[i / 3];
                c.push(strain(n, i % 3));
            }
            c
        };
        let vol = h[0] * h[1] * h[2] / 8.0;
        let q = 1.0 / 3f64.sqrt();
        let mut full = vec![0.0; 33 * 33];
        let mut grow = [0.0; 24];
        let tight = (d + 2.0 * l) * m.grow * 1e-6;
        for p in 0..8 {
            let c = col(std::array::from_fn(|d| if p >> d & 1 == 1 { q } else { -q }));
            for i in 0..33 {
                let s = dm(c[i]);
                (0..33).for_each(|j| full[i * 33 + j] += vol * (0..6).map(|x| s[x] * c[j][x]).sum::<f64>());
            }
            (0..24).for_each(|i| grow[i] += vol * tight * (c[i][0] + c[i][1] + c[i][2]));
        }
        // Innere Ansätze herausrechnen
        let mut aa: Vec<f64> = (0..81).map(|i| full[(24 + i / 9) * 33 + 24 + i % 9]).collect();
        let mut au: Vec<f64> = (0..9 * 24).map(|i| full[(24 + i / 24) * 33 + i % 24]).collect();
        gauss(&mut aa, &mut au, 9, 24);
        let mut ke = vec![0.0; 576];
        for i in 0..24 {
            (0..24).for_each(|j| ke[i * 24 + j] = full[i * 33 + j] - (0..9).map(|a| full[i * 33 + 24 + a] * au[a * 24 + j]).sum::<f64>());
        }
        let mut stress = vec![0.0; 8 * 6 * 24];
        for p in 0..8 {
            let c = col(std::array::from_fn(|d| if p >> d & 1 == 1 { 1.0 } else { -1.0 }));
            for j in 0..24 {
                let e: [f64; 6] = std::array::from_fn(|x| c[j][x] - (0..9).map(|a| c[24 + a][x] * au[a * 24 + j]).sum::<f64>());
                dm(e).iter().enumerate().for_each(|(x, s)| stress[(p * 6 + x) * 24 + j] = *s);
            }
        }
        Brick { ke, stress, grow, tight }
    }
}
fn mises(s: &[f64]) -> f64 {
    (0.5 * ((s[0] - s[1]).powi(2) + (s[1] - s[2]).powi(2) + (s[2] - s[0]).powi(2)) + 3.0 * (s[3] * s[3] + s[4] * s[4] + s[5] * s[5])).sqrt()
}
fn heat_brick(k: f64, h: V3) -> Vec<f64> {
    let q = 1.0 / 3f64.sqrt();
    let mut m = vec![0.0; 64];
    for p in 0..8 {
        let s = slopes(std::array::from_fn(|d| if p >> d & 1 == 1 { q } else { -q }), h);
        (0..64).for_each(|i| m[i] += k * h[0] * h[1] * h[2] / 8.0 * dot(s[i / 8], s[i % 8]));
    }
    m
}
impl Skin {
    /// Teilt lange Kanten, bis sie dem Raster folgen können. Beide Seiten einer Kante teilen gleich.
    fn new(s: &Solid, max: f64) -> Skin {
        let (mut verts, mut tris) = (s.verts.clone(), s.tris.clone());
        for _ in 0..14 {
            if tris.len() > 400_000 {
                break;
            }
            let mut mid: HashMap<(u32, u32), u32> = HashMap::new();
            let mut out = Vec::with_capacity(tris.len() * 2);
            for t in &tris {
                let l: V3 = std::array::from_fn(|i| dist(verts[t[i] as usize], verts[t[(i + 1) % 3] as usize]));
                let m: [Option<u32>; 3] = std::array::from_fn(|i| {
                    let (a, b) = (t[i], t[(i + 1) % 3]);
                    (l[i] > max).then(|| {
                        *mid.entry((a.min(b), a.max(b))).or_insert_with(|| {
                            verts.push(lerp(verts[a as usize], verts[b as usize], 0.5));
                            verts.len() as u32 - 1
                        })
                    })
                });
                match m.iter().flatten().count() {
                    0 => out.push(*t),
                    3 => {
                        let [x, y, z] = m.map(Option::unwrap_or_default);
                        out.extend([[t[0], x, z], [x, t[1], y], [z, y, t[2]], [x, y, z]]);
                    }
                    1 => {
                        let i = m.iter().position(Option::is_some).unwrap_or(0);
                        let (a, b, c, x) = (t[i], t[(i + 1) % 3], t[(i + 2) % 3], m[i].unwrap_or_default());
                        out.extend([[a, x, c], [x, b, c]]);
                    }
                    _ => {
                        // Die ungeteilte Kante führt von a nach b.
                        let i = m.iter().position(Option::is_none).unwrap_or(0);
                        let (a, b, c) = (t[i], t[(i + 1) % 3], t[(i + 2) % 3]);
                        let (x, y) = (m[(i + 1) % 3].unwrap_or_default(), m[(i + 2) % 3].unwrap_or_default());
                        out.extend([[y, x, c], [a, b, x], [a, x, y]]);
                    }
                }
            }
            tris = out;
            if mid.is_empty() {
                break;
            }
        }
        Skin { verts, tris }
    }
}

impl Study {
    /// Wichtig für die Bedienung: Was fehlt noch?
    pub fn ready(&self) -> Result<(), Error> {
        let warm = self.heat.iter().any(|h| matches!(h.warm, Warm::At(_) | Warm::Air(..)));
        match self.kind {
            Kind::Heat if !warm => Err(Error::NoCool),
            Kind::Load | Kind::Save if self.holds.is_empty() => Err(Error::Loose),
            Kind::Save if self.loads.is_empty() && self.gravity == [0.0; 3] => Err(Error::NoLoad),
            Kind::Load if self.loads.is_empty() && self.gravity == [0.0; 3] && !(self.grow && warm) => Err(Error::NoLoad),
            _ => Ok(()),
        }
    }
    pub fn run(&self, s: &Solid, picks: &Picks, m: &Stuff, stop: &AtomicBool) -> Result<Report, Error> {
        self.ready()?;
        if s.is_open() {
            return Err(Error::OpenSheet);
        }
        if !(m.e > 0.0 && m.density > 0.0 && m.conduct > 0.0) {
            return Err(Error::Size);
        }
        let mut g = Grid::new(s, self.cells);
        let mut out = Report { cell: g.h, ..Default::default() };
        // Halterungen: nächste Knoten auf den Flächen
        let n = g.nodes();
        let mut fixed = vec![false; n * 3];
        let (id, size) = g.islands();
        let mut held = vec![false; size.len()];
        for (h, f) in self.holds.iter().zip(&picks.holds) {
            for (p, nn, _) in samples(s, f, g.h) {
                let Some((e, w)) = g.find(p, nn) else { continue };
                held[id[e] as usize] = true;
                let c = g.corners(e);
                let k = (0..8).max_by(|a, b| w[*a].total_cmp(&w[*b])).unwrap_or(0);
                (0..3).filter(|a| h.axes[*a]).for_each(|a| fixed[c[k] * 3 + a] = true);
            }
        }
        let all: f64 = size.iter().sum();
        // Lose Krümel fallen weg, größere lose Stücke lassen sich nicht rechnen.
        if self.kind != Kind::Heat {
            let need = !(self.kind == Kind::Modes && self.holds.is_empty());
            let big = size.iter().copied().fold(0.0, f64::max);
            for (i, v) in size.iter().enumerate() {
                let drop = if need { !held[i] } else { *v < big };
                if drop && *v > all * 0.01 {
                    return Err(Error::Loose);
                }
                if drop {
                    (0..id.len()).filter(|e| id[*e] == i as u32).for_each(|e| g.fill[e] = 0.0);
                }
            }
        }
        let g = g;
        out.cells = g.fill.iter().filter(|f| **f > 0.0).count();
        let edge = g.h[0].max(g.h[1]).max(g.h[2]) * 1.5;
        out.skin = Skin::new(s, edge);
        let spots: Vec<Option<(usize, [f64; 8])>> = out.skin.verts.par_iter().map(|p| g.find(*p, [0.0; 3])).collect();
        let pick = |v: &(dyn Fn(usize) -> f64 + Sync)| -> Vec<f64> { spots.par_iter().map(|s| s.as_ref().map_or(0.0, |(e, w)| g.corners(*e).iter().zip(w).map(|(n, w)| w * v(*n)).sum())).collect() };
        let shape = |u: &[f64]| -> Vec<V3> {
            let l: [Vec<f64>; 3] = std::array::from_fn(|a| pick(&|n| u[n * 3 + a]));
            (0..spots.len()).map(|i| std::array::from_fn(|a| l[a][i])).collect()
        };
        // Wärme
        let mut warm: Option<Vec<f64>> = None;
        if self.kind == Kind::Heat || (self.kind == Kind::Load && self.grow && self.heat.iter().any(|h| matches!(h.warm, Warm::At(_) | Warm::Air(..)))) {
            let t = self.warm(s, picks, m, &g, stop)?;
            let v = pick(&|n| t[n]);
            out.range = v.iter().fold([f64::INFINITY, f64::NEG_INFINITY], |r, v| [r[0].min(*v), r[1].max(*v)]);
            out.heat = Some(Field { shift: vec![[0.0; 3]; v.len()], value: v });
            warm = Some(t);
        }
        if self.kind == Kind::Heat {
            return Ok(out);
        }
        let brick = Brick::new(m, g.h);
        if self.kind == Kind::Modes {
            for (f, u) in self.swing(&g, m, fixed, stop)? {
                let shift = shape(&u);
                let value: Vec<f64> = shift.iter().map(|v| len(*v)).collect();
                let most = value.iter().copied().fold(1e-300, f64::max);
                out.modes.push((f, Field { shift: shift.iter().map(|v| mul(*v, 1.0 / most)).collect(), value: value.iter().map(|v| v / most).collect() }));
            }
            return Ok(out);
        }
        // Kräfte
        let mut b = vec![0.0; n * 3];
        let mut busy = vec![];
        for (l, f) in self.loads.iter().zip(&picks.loads) {
            let p = samples(s, f, g.h);
            let area: f64 = p.iter().map(|p| p.2).sum();
            if area <= 0.0 {
                continue;
            }
            let mid = mul(p.iter().fold([0.0; 3], |a, p| mad(a, p.0, p.2)), 1.0 / area);
            let (axis, turn) = if let Push::Turn(t) = l.push { (unit(t), len(t) * 1000.0) } else { ([0.0, 0.0, 1.0], 0.0) };
            let lever: f64 = p.iter().map(|p| { let r = cross(axis, sub(p.0, mid)); dot(r, r) * p.2 }).sum();
            for (p, n, a) in p {
                let q = match l.push {
                    Push::Force(v) => mul(v, a / area),
                    Push::Press(v) => mul(n, -v * a),
                    Push::Turn(_) => mul(cross(axis, sub(p, mid)), turn * a / lever.max(1e-12)),
                };
                let Some((e, w)) = g.find(p, n) else { continue };
                busy.push(e);
                g.corners(e).iter().zip(w).for_each(|(k, w)| (0..3).for_each(|d| b[k * 3 + d] += q[d] * w));
            }
        }
        if self.kind == Kind::Save {
            for (h, _) in picks.holds.iter().zip(&self.holds) {
                busy.extend(samples(s, h, g.h).into_iter().filter_map(|(p, n, _)| Some(g.find(p, n)?.0)));
            }
            let lean = self.save(s, &g, &brick, m, fixed, &b, &busy, stop)?;
            out.lean = Some(lean);
            return Ok(out);
        }
        self.weigh(&g, m, &g.fill, &mut b);
        if let Some(t) = &warm {
            for e in (0..g.fill.len()).filter(|e| g.fill[*e] > 0.0) {
                let c = g.corners(e);
                let d = c.iter().map(|n| t[*n]).sum::<f64>() / 8.0 - self.rest;
                (0..24).for_each(|i| b[c[i / 3] * 3 + i % 3] += brick.grow[i] * d * g.fill[e]);
            }
        }
        let sys = System::<3>::new(&g, &|h| Brick::new(m, h).ke, g.fill.clone(), vec![], fixed.clone());
        let mut u = vec![0.0; n * 3];
        sys.solve(&b, &mut u, 1e-6, stop)?;
        // Kraft in den Halterungen
        let mut q = vec![0.0; n * 3];
        sys.raw(&u, &mut q);
        for i in (0..n * 3).filter(|i| fixed[*i]) {
            out.hold[i % 3] += b[i] - q[i];
        }
        // Spannungen an den Knoten gemittelt; kaum gefüllte Quader sagen wenig aus.
        let mut sum = vec![[0.0; 7]; n];
        for low in [0.35, 0.0] {
            let old: Vec<bool> = sum.iter().map(|s| s[6] > 0.0).collect();
            for e in (0..g.fill.len()).filter(|e| g.fill[*e] > low) {
                let c = g.corners(e);
                let v: [f64; 24] = std::array::from_fn(|i| u[c[i / 3] * 3 + i % 3]);
                let hot = warm.as_ref().map_or(0.0, |t| (c.iter().map(|n| t[*n]).sum::<f64>() / 8.0 - self.rest) * brick.tight);
                for (p, k) in c.iter().enumerate().filter(|k| !old[*k.1]) {
                    for x in 0..6 {
                        let s: f64 = brick.stress[(p * 6 + x) * 24..][..24].iter().zip(&v).map(|(a, b)| a * b).sum();
                        sum[*k][x] += (s - if x < 3 { hot } else { 0.0 }) * g.fill[e];
                    }
                    sum[*k][6] += g.fill[e];
                }
            }
        }
        let part: Vec<Vec<f64>> = (0..6).map(|x| pick(&|n| if sum[n][6] > 0.0 { sum[n][x] / sum[n][6] } else { 0.0 })).collect();
        let value: Vec<f64> = (0..spots.len()).map(|i| mises(&[part[0][i], part[1][i], part[2][i], part[3][i], part[4][i], part[5][i]])).collect();
        let shift = shape(&u);
        out.most = shift.iter().map(|v| len(*v)).fold(0.0, f64::max);
        if let Some((i, v)) = value.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)) {
            (out.stress, out.at, out.safety) = (*v, out.skin.verts[i], m.strength / v.max(1e-12));
        }
        // Wer das Teil um mehr als seine Größe verschiebt, hat es nicht festgehalten.
        if !out.most.is_finite() || out.most > 20.0 * len(s.bounds().size()) {
            return Err(Error::Loose);
        }
        out.load = Some(Field { shift, value });
        Ok(out)
    }
    /// Eigengewicht auf die Knoten.
    fn weigh(&self, g: &Grid, m: &Stuff, fill: &[f64], b: &mut [f64]) {
        if self.gravity == [0.0; 3] {
            return;
        }
        let w = mul(self.gravity, m.density * 1e-6 * g.h[0] * g.h[1] * g.h[2] / 8.0);
        for e in (0..fill.len()).filter(|e| fill[*e] > 0.0) {
            g.corners(e).iter().for_each(|n| (0..3).for_each(|d| b[n * 3 + d] += w[d] * fill[e]));
        }
    }
    fn warm(&self, s: &Solid, picks: &Picks, m: &Stuff, g: &Grid, stop: &AtomicBool) -> Result<Vec<f64>, Error> {
        let n = g.nodes();
        let (mut b, mut extra, mut fixed, mut t) = (vec![0.0; n], vec![0.0; n], vec![false; n], vec![self.rest; n]);
        let every: Vec<u32> = (0..s.faces.len() as u32).collect();
        for (h, f) in self.heat.iter().zip(&picks.heat) {
            if let (Warm::Power(w), true) = (h.warm, f.is_empty()) {
                let all: f64 = g.fill.iter().sum();
                (0..g.fill.len()).filter(|e| g.fill[*e] > 0.0).for_each(|e| g.corners(e).iter().for_each(|k| b[*k] += w * g.fill[e] / all / 8.0));
                continue;
            }
            let p = samples(s, if f.is_empty() { &every } else { f }, g.h);
            let area: f64 = p.iter().map(|p| p.2).sum();
            for (p, nn, a) in p {
                let Some((e, w)) = g.find(p, nn) else { continue };
                let c = g.corners(e);
                match h.warm {
                    Warm::At(v) => {
                        let k = (0..8).max_by(|a, b| w[*a].total_cmp(&w[*b])).unwrap_or(0);
                        (fixed[c[k]], t[c[k]]) = (true, v);
                    }
                    Warm::Power(v) => c.iter().zip(w).for_each(|(k, w)| b[*k] += v * a / area * w),
                    Warm::Air(v, at) => c.iter().zip(w).for_each(|(k, w)| {
                        extra[*k] += v * 1e-6 * a * w;
                        b[*k] += v * 1e-6 * a * w * at;
                    }),
                }
            }
        }
        // Lose Stücke ohne Kühlung hätten keine Temperatur; ein Hauch Luft hält sie rechenbar.
        extra.iter_mut().zip(&mut b).for_each(|(e, b)| (*e, *b) = (*e + 1e-12, *b + 1e-12 * self.rest));
        let sys = System::<1>::new(g, &|h| heat_brick(m.conduct * 1e-3, h), g.fill.clone(), extra, fixed);
        sys.solve(&b, &mut t, 1e-7, stop)?;
        Ok(t)
    }
    /// Eigenschwingungen über einen kleinen Unterraum, der sich Schritt für Schritt ausrichtet.
    fn swing(&self, g: &Grid, m: &Stuff, fixed: Vec<bool>, stop: &AtomicBool) -> Result<Vec<(f64, Vec<f64>)>, Error> {
        let n = g.nodes() * 3;
        let mut mass = vec![0.0; n];
        let w = m.density * 1e-9 * g.h[0] * g.h[1] * g.h[2] / 8.0;
        for e in (0..g.fill.len()).filter(|e| g.fill[*e] > 0.0) {
            g.corners(e).iter().for_each(|c| (0..3).for_each(|d| mass[c * 3 + d] += w * g.fill[e]));
        }
        let free = !fixed.iter().any(|f| *f);
        // Ohne Halterung hält eine kleine Verschiebung aller Werte die starren Bewegungen fest.
        let size = g.h.iter().zip(g.n).map(|(h, n)| (h * n as f64).powi(2)).sum::<f64>();
        let shift = if free { 1e-3 * m.e / (m.density * 1e-9 * size) } else { 0.0 };
        let sys = System::<3>::new(g, &|h| Brick::new(m, h).ke, g.fill.clone(), if free { mass.iter().map(|m| m * shift).collect() } else { vec![] }, fixed);
        let want = self.modes.clamp(1, 20) + if free { 6 } else { 0 };
        let p = want + 4;
        // Anfang: starre Bewegungen, Biegungen und Verdrehungen als Vielfache einfacher Wellen
        let mid = add(g.o, mul([g.h[0] * g.n[0] as f64, g.h[1] * g.n[1] as f64, g.h[2] * g.n[2] as f64], 0.5));
        let half: V3 = std::array::from_fn(|d| g.h[d] * g.n[d] as f64 / 2.0);
        let mut x: Vec<Vec<f64>> = (0..p)
            .map(|j| {
                (0..n)
                    .into_par_iter()
                    .map(|i| {
                        if sys.fixed[i] {
                            return 0.0;
                        }
                        let q = g.point(i / 3);
                        let t: V3 = std::array::from_fn(|d| (q[d] - mid[d]) / half[d]);
                        let a = i % 3;
                        // Streuwerte brechen Symmetrien.
                        let r = (((i * 7919 + j * 104_729) as f64 * 0.618_033_988_75).fract() - 0.5) * 0.02;
                        r + match j {
                            0..=2 => f64::from(u8::from(a == j)),
                            3..=5 => cross([f64::from(u8::from(j == 3)), f64::from(u8::from(j == 4)), f64::from(u8::from(j == 5))], sub(q, mid))[a] / len(half),
                            _ => { let f = (j - 6) / 3; let d = (a + 1 + f) % 3; if a == j % 3 { ((f + 2) as f64 * PI / 2.0 * t[d] + f as f64).cos() } else { 0.0 } }
                        }
                    })
                    .collect()
            })
            .collect();
        let mut old: Vec<f64> = vec![0.0; p];
        for round in 0..40 {
            // Kleines Eigenproblem im Unterraum
            let mut kx: Vec<Vec<f64>> = vec![];
            for v in &x {
                let mut y = vec![0.0; n];
                sys.apply(v, &mut y);
                kx.push(y);
            }
            let mx: Vec<Vec<f64>> = x.iter().map(|v| v.par_iter().zip(&mass).map(|(v, m)| v * m).collect()).collect();
            let prod = |a: &[Vec<f64>], b: &[Vec<f64>]| -> Vec<f64> { (0..p * p).map(|i| sum(&a[i / p], &b[i % p])).collect() };
            let (kr, mr) = (prod(&x, &kx), prod(&x, &mx));
            // M entkoppeln: M = V · diag(d) · Vᵀ
            let (d, v) = eigen(mr, p);
            let scale: Vec<f64> = d.iter().map(|q| if *q > d[p - 1] * 1e-14 { 1.0 / q.sqrt() } else { 0.0 }).collect();
            let t: Vec<f64> = (0..p * p).map(|i| v[i] * scale[i % p]).collect();
            let mul = |a: &[f64], b: &[f64], flip: bool| -> Vec<f64> { (0..p * p).map(|i| (0..p).map(|k| if flip { a[k * p + i / p] } else { a[i / p * p + k] } * b[k * p + i % p]).sum()).collect() };
            let small = mul(&t, &mul(&kr, &t, false), true);
            let (val, vec) = eigen(small, p);
            let turn = mul(&t, &vec, false);
            let next: Vec<Vec<f64>> = (0..p).into_par_iter().map(|j| { let mut o = vec![0.0; n]; (0..p).for_each(|k| { let c = turn[k * p + j]; o.iter_mut().zip(&x[k]).for_each(|(o, x)| *o += c * x) }); o }).collect();
            x = next;
            let calm = (0..want).all(|i| (val[i] - old[i]).abs() < 1e-3 * val[i].abs().max(shift));
            old.clone_from(&val);
            if calm && round > 1 {
                break;
            }
            // Ein Schritt der inversen Iteration, von der letzten Näherung aus
            for (v, l) in x.iter_mut().zip(&val) {
                let b: Vec<f64> = v.par_iter().zip(&mass).map(|(v, m)| v * m * l).collect();
                sys.solve(&b, v, 1e-3, stop)?;
            }
        }
        let skip = if free { 6 } else { 0 };
        Ok(x.into_iter().zip(old).skip(skip).take(self.modes.clamp(1, 20)).map(|(v, l)| ((l - shift).max(0.0).sqrt() / TAU, v)).collect())
    }
    /// Verteilt das Material neu: Steife Stellen behalten es, der Rest verschwindet nach und nach.
    #[allow(clippy::too_many_arguments)]
    fn save(&self, s: &Solid, g: &Grid, k: &Brick, m: &Stuff, fixed: Vec<bool>, push: &[f64], busy: &[usize], stop: &AtomicBool) -> Result<(Solid, f64), Error> {
        let ne = g.fill.len();
        let on: Vec<usize> = (0..ne).filter(|e| g.fill[*e] > 0.0).collect();
        // Flächen mit Kräften und Halterungen bleiben, zwei Lagen tief.
        let mut stay = vec![false; ne];
        for e in busy {
            let x = g.at(*e);
            for (dx, dy, dz) in [(0i64, 0i64, 0i64), (1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)] {
                let y = [x[0] as i64 + dx, x[1] as i64 + dy, x[2] as i64 + dz];
                if (0..3).all(|d| y[d] >= 0 && y[d] < g.n[d] as i64) {
                    let f = g.cell(y[0] as usize, y[1] as usize, y[2] as usize);
                    stay[f] = g.fill[f] > 0.0;
                }
            }
        }
        let keep = self.keep.clamp(0.05, 0.95);
        let edge = g.h[0].max(g.h[1]).max(g.h[2]);
        // Der Filter verhindert Schachbrettmuster und bestimmt die Stegbreite.
        let r = (self.rib / 2.0).max(edge * 1.5);
        let reach: [i64; 3] = std::array::from_fn(|d| (r / g.h[d]).floor() as i64);
        let near: Vec<(i64, i64, i64, f64)> = (-reach[2]..=reach[2])
            .flat_map(|z| (-reach[1]..=reach[1]).flat_map(move |y| (-reach[0]..=reach[0]).map(move |x| (x, y, z))))
            .filter_map(|(x, y, z)| { let w = r - len([x as f64 * g.h[0], y as f64 * g.h[1], z as f64 * g.h[2]]); (w > 0.0).then_some((x, y, z, w)) })
            .collect();
        let smooth = |v: &(dyn Fn(usize) -> f64 + Sync)| -> Vec<f64> {
            (0..ne)
                .into_par_iter()
                .map(|e| {
                    if g.fill[e] <= 0.0 {
                        return 0.0;
                    }
                    let c = g.at(e);
                    let (mut a, mut b) = (0.0, 0.0);
                    for (x, y, z, w) in &near {
                        let q = [c[0] as i64 + x, c[1] as i64 + y, c[2] as i64 + z];
                        if (0..3).any(|d| q[d] < 0 || q[d] >= g.n[d] as i64) {
                            continue;
                        }
                        let f = g.cell(q[0] as usize, q[1] as usize, q[2] as usize);
                        let w = w * g.fill[f];
                        a += w * v(f);
                        b += w;
                    }
                    a / b.max(1e-12)
                })
                .collect()
        };
        let mut x = vec![keep; ne];
        (0..ne).filter(|e| stay[*e]).for_each(|e| x[e] = 1.0);
        let full: f64 = on.iter().map(|e| g.fill[*e]).sum();
        let mut sys = System::<3>::new(g, &|h| Brick::new(m, h).ke, g.fill.clone(), vec![], fixed);
        let mut u = vec![0.0; g.nodes() * 3];
        let mut thick = x.clone();
        for round in 0..60 {
            thick = smooth(&|e| x[e]);
            // Erst weich, dann immer strenger zwischen voll und leer
            let p = (1.0 + round as f64 * 0.15).min(3.0);
            sys.refill((0..ne).map(|e| g.fill[e] * (1e-3 + (1.0 - 1e-3) * thick[e].powf(p))).collect());
            let mut b = push.to_vec();
            self.weigh(g, m, &(0..ne).map(|e| g.fill[e] * thick[e]).collect::<Vec<_>>(), &mut b);
            sys.solve(&b, &mut u, if round < 50 { 1e-3 } else { 1e-4 }, stop)?;
            let gain: Vec<f64> = (0..ne)
                .into_par_iter()
                .map(|e| {
                    if g.fill[e] <= 0.0 {
                        return 0.0;
                    }
                    let c = g.corners(e);
                    let v: [f64; 24] = std::array::from_fn(|i| u[c[i / 3] * 3 + i % 3]);
                    let q: f64 = (0..24).map(|i| v[i] * k.ke[i * 24..][..24].iter().zip(&v).map(|(a, b)| a * b).sum::<f64>()).sum();
                    p * thick[e].powf(p - 1.0) * q
                })
                .collect();
            let gain = smooth(&|e| gain[e]);
            // Verteilung zum vorgegebenen Volumen
            let (mut lo, mut hi) = (0.0, on.iter().map(|e| gain[*e]).fold(0.0, f64::max) * 1e3 + 1e-300);
            let step = |l: f64| -> Vec<f64> { (0..ne).into_par_iter().map(|e| if stay[e] { 1.0 } else if g.fill[e] <= 0.0 { 0.0 } else { (x[e] * (gain[e] / l).sqrt()).clamp((x[e] - 0.2).max(1e-3), (x[e] + 0.2).min(1.0)) }).collect() };
            let mut new = x.clone();
            for _ in 0..80 {
                let l = if lo == 0.0 { hi * 0.1 } else { (lo * hi).sqrt() };
                new = step(l);
                if on.iter().map(|e| new[*e] * g.fill[*e]).sum::<f64>() > keep * full { lo = l } else { hi = l }
                if lo > 0.0 && hi / lo < 1.0 + 1e-6 {
                    break;
                }
            }
            let change = on.iter().map(|e| (new[*e] - x[*e]).abs()).fold(0.0, f64::max);
            x = new;
            if change < 0.02 && round > 20 {
                break;
            }
        }
        // Dichte an den Knoten; außerhalb des Teils läuft sie weiter, damit die alte Oberfläche stehen bleibt.
        let nn = g.nodes();
        let mut v = vec![(0.0, 0.0); nn];
        for e in &on {
            let d = if stay[*e] { 1.0 } else { thick[*e] };
            g.corners(*e).iter().for_each(|n| v[*n] = (v[*n].0 + d, v[*n].1 + 1.0));
        }
        let mut dens: Vec<f64> = v.iter().map(|v| if v.1 > 0.0 { v.0 / v.1 } else { f64::NAN }).collect();
        for _ in 0..3 {
            let old = dens.clone();
            let (a, b) = (g.n[0] + 1, g.plane());
            for n in (0..nn).filter(|n| old[*n].is_nan()) {
                let i = [n % a, n % b / a, n / b];
                let (mut s, mut c) = (0.0, 0.0);
                for (d, w) in [1, a, b].into_iter().enumerate() {
                    if i[d] > 0 && !old[n - w].is_nan() {
                        (s, c) = (s + old[n - w], c + 1.0);
                    }
                    if i[d] < g.n[d] && !old[n + w].is_nan() {
                        (s, c) = (s + old[n + w], c + 1.0);
                    }
                }
                if c > 0.0 {
                    dens[n] = s / c;
                }
            }
        }
        dens.iter_mut().filter(|d| d.is_nan()).for_each(|d| *d = 0.0);
        let at = |p: V3| {
            let q: V3 = std::array::from_fn(|d| ((p[d] - g.o[d]) / g.h[d]).clamp(0.0, g.n[d] as f64));
            let i = [0, 1, 2].map(|d| (q[d] as usize).min(g.n[d] - 1));
            let c = g.corners(g.cell(i[0], i[1], i[2]));
            (0..8).map(|k| dens[c[k]] * (0..3).map(|d| { let t = q[d] - i[d] as f64; if k >> d & 1 == 1 { t } else { 1.0 - t } }).product::<f64>()).sum::<f64>()
        };
        // Schwelle so, dass die Menge stimmt
        let mid: Vec<(f64, f64)> = on.iter().map(|e| { let c = g.corners(*e); (c.iter().map(|n| dens[*n]).sum::<f64>() / 8.0, g.fill[*e]) }).collect();
        let (mut lo, mut hi) = (0.05, 0.95);
        for _ in 0..40 {
            let l = (lo + hi) / 2.0;
            if mid.iter().filter(|m| m.0 > l).map(|m| m.1).sum::<f64>() > keep * full { lo = l } else { hi = l }
        }
        let level = (lo + hi) / 2.0;
        if stop.load(Ordering::Relaxed) {
            return Err(Error::Stopped);
        }
        let b = s.bounds();
        let pad = edge * 0.5;
        let form = Solid::level(|p| at(p) - level, &Bounds { min: b.min.map(|v| v - pad), max: b.max.map(|v| v + pad) }, edge * 0.9, Name::default())?;
        let lean = boolean(s, &form, Bool::Intersect)?;
        let lean = crate::scan::crumbs(&lean, edge * 3.0).unwrap_or(lean);
        let part = lean.mass().volume / s.mass().volume;
        Ok((lean, part))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::make::{Prim, primitive};
    static GO: AtomicBool = AtomicBool::new(false);
    fn face(s: &Solid, n: V3) -> u32 {
        (0..s.faces.len() as u32).find(|f| s.tris.iter().enumerate().any(|(i, _)| s.of[i] == *f && dot(s.tri_normal(i), n) > 0.99)).unwrap()
    }
    const STEEL: Stuff = STUFF[9];
    fn hold() -> Hold {
        Hold { faces: vec![], axes: [true; 3] }
    }
    fn bar() -> (Solid, u32, u32) {
        let s = primitive(Prim::Box, [100.0, 10.0, 10.0], &Frame::XY, 1).unwrap();
        let (a, b) = (face(&s, [-1.0, 0.0, 0.0]), face(&s, [1.0, 0.0, 0.0]));
        (s, a, b)
    }
    #[test]
    fn a_cantilever_bends_like_the_formula() {
        let (s, a, b) = bar();
        let st = Study { cells: 8000, holds: vec![hold()], loads: vec![Load { faces: vec![], push: Push::Force([0.0, 0.0, -100.0]) }], ..Default::default() };
        let r = st.run(&s, &Picks { holds: vec![vec![a]], loads: vec![vec![b]], ..Default::default() }, &STEEL, &GO).unwrap();
        // F·l³ / 3EI plus Schub
        let i = 10f64.powi(4) / 12.0;
        let want = 100.0 * 1e6 / (3.0 * STEEL.e * i) + 1.2 * 100.0 * 100.0 / (STEEL.e / 2.6 * 100.0);
        assert!((r.most / want - 1.0).abs() < 0.02, "{} {want}", r.most);
        assert!((r.hold[2] - 100.0).abs() < 0.1 || (r.hold[2] + 100.0).abs() < 0.1, "{:?}", r.hold);
        // Biegespannung in der Mitte: M / W
        let f = r.load.unwrap();
        let mid = r.skin.verts.iter().zip(&f.value).filter(|(p, _)| p[0].abs() < 2.0 && p[2] > 9.99).map(|p| *p.1).fold(0.0, f64::max);
        let want = 100.0 * 50.0 / (1000.0 / 6.0);
        assert!((mid / want - 1.0).abs() < 0.05, "{mid} {want}");
    }
    #[test]
    fn loose_parts_and_missing_input_are_reported() {
        let (s, a, _) = bar();
        let mut st = Study::default();
        assert_eq!(st.ready(), Err(Error::Loose));
        st.holds.push(hold());
        assert_eq!(st.ready(), Err(Error::NoLoad));
        // Nur in z gehalten, seitlich geschoben
        st = Study { cells: 1000, holds: vec![Hold { axes: [false, false, true], ..hold() }], loads: vec![Load { faces: vec![], push: Push::Force([10.0, 0.0, 0.0]) }], ..Default::default() };
        let r = st.run(&s, &Picks { holds: vec![vec![a]], loads: vec![vec![a]], ..Default::default() }, &STEEL, &GO);
        assert_eq!(r.err(), Some(Error::Loose));
        assert_eq!(Study { kind: Kind::Heat, ..Default::default() }.ready(), Err(Error::NoCool));
    }
    #[test]
    fn heat_flows_straight_and_stretches() {
        let (s, a, b) = bar();
        let h = |warm| Heat { faces: vec![], warm };
        // 5 W durch 100 mm² Stahl
        let st = Study { kind: Kind::Heat, cells: 2000, heat: vec![h(Warm::At(20.0)), h(Warm::Power(5.0))], ..Default::default() };
        let p = Picks { heat: vec![vec![a], vec![b]], ..Default::default() };
        let r = st.run(&s, &p, &STEEL, &GO).unwrap();
        let want = 20.0 + 5.0 * 100.0 / (0.05 * 100.0);
        assert!((r.range[1] - want).abs() < 0.2 && (r.range[0] - 20.0).abs() < 0.01, "{:?} {want}", r.range);
        // Rundum Luft: Leistung = h · A · ΔT, bei gutem Leiter überall gleich
        let st = Study { kind: Kind::Heat, cells: 2000, heat: vec![h(Warm::Power(2.0)), h(Warm::Air(25.0, 20.0))], ..Default::default() };
        let r = st.run(&s, &Picks { heat: vec![vec![], vec![]], ..Default::default() }, &STUFF[11], &GO).unwrap();
        let want = 20.0 + 2.0 / (25e-6 * 4200.0);
        assert!((r.range[1] - want).abs() < 0.2, "{:?} {want}", r.range);
        // Gleichmäßig um 80 Grad erwärmt und an einem Ende nur längs gehalten
        let slide = |x: usize| Hold { faces: vec![], axes: std::array::from_fn(|i| i == x) };
        let st = Study { cells: 2000, holds: vec![slide(0), slide(1), slide(2)], heat: vec![h(Warm::At(100.0)), h(Warm::At(100.0))], ..Default::default() };
        let (y, z) = (face(&s, [0.0, -1.0, 0.0]), face(&s, [0.0, 0.0, -1.0]));
        let r = st.run(&s, &Picks { holds: vec![vec![a], vec![y], vec![z]], heat: vec![vec![a], vec![b]], ..Default::default() }, &STEEL, &GO).unwrap();
        let grow = 12e-6 * 80.0 * 100.0;
        let far = r.load.as_ref().unwrap().shift.iter().map(|v| v[0]).fold(0.0, f64::max);
        assert!((far / grow - 1.0).abs() < 0.01 && r.stress < 1.0, "{far} {grow} {}", r.stress);
    }
    #[test]
    #[ignore = "nur zum Messen"]
    fn speed() {
        let (s, a, b) = bar();
        for (kind, cells) in [(Kind::Load, 40000), (Kind::Load, 200_000), (Kind::Modes, 10000), (Kind::Save, 10000)] {
            let st = Study { kind, cells, holds: vec![hold()], loads: vec![Load { faces: vec![], push: Push::Force([0.0, 0.0, -100.0]) }], ..Default::default() };
            let t = std::time::Instant::now();
            st.run(&s, &Picks { holds: vec![vec![a]], loads: vec![vec![b]], ..Default::default() }, &STEEL, &GO).unwrap();
            eprintln!("ZEIT {kind:?} {cells}: {:?}", t.elapsed());
        }
    }
    #[test]
    fn a_bar_rings_at_its_natural_frequency() {
        let (s, a, _) = bar();
        let want = |k: f64, h: f64| k * k / TAU * (STEEL.e * h * h / 12.0 / (STEEL.density * 1e-9)).sqrt() / 1e4;
        let st = Study { kind: Kind::Modes, cells: 3000, modes: 3, holds: vec![hold()], ..Default::default() };
        let r = st.run(&s, &Picks { holds: vec![vec![a]], ..Default::default() }, &STEEL, &GO).unwrap();
        // Zweimal dieselbe Biegung, hoch und quer
        for i in 0..2 {
            assert!((r.modes[i].0 / want(1.8751, 10.0) - 1.0).abs() < 0.02, "{} {}", r.modes[i].0, want(1.8751, 10.0));
        }
        let st = Study { holds: vec![], ..st };
        let r = st.run(&s, &Picks::default(), &STEEL, &GO).unwrap();
        let w = want(4.73, 10.0);
        assert!((r.modes[0].0 / w - 1.0).abs() < 0.05, "{} {w}", r.modes[0].0);
    }
    #[test]
    fn less_material_still_carries() {
        let s = primitive(Prim::Box, [60.0, 6.0, 30.0], &Frame::XY, 1).unwrap();
        let (a, b) = (face(&s, [-1.0, 0.0, 0.0]), face(&s, [1.0, 0.0, 0.0]));
        let st = Study { kind: Kind::Save, cells: 4000, keep: 0.4, holds: vec![hold()], loads: vec![Load { faces: vec![], push: Push::Force([0.0, 0.0, -100.0]) }], ..Default::default() };
        let p = Picks { holds: vec![vec![a]], loads: vec![vec![b]], ..Default::default() };
        let r = st.run(&s, &p, &STEEL, &GO).unwrap();
        let (lean, part) = r.lean.unwrap();
        assert!((0.32..0.48).contains(&part), "{part}");
        assert!(lean.check().is_ok() && lean.parts() == 1);
        // Gleich viel Material als dünner Balken wäre viel weicher.
        let go = |s: &Solid| {
            let (a, b) = (face(s, [-1.0, 0.0, 0.0]), face(s, [1.0, 0.0, 0.0]));
            Study { kind: Kind::Load, cells: 6000, ..st.clone() }.run(s, &Picks { holds: vec![vec![a]], loads: vec![vec![b]], ..Default::default() }, &STEEL, &GO).unwrap().most
        };
        let flat = primitive(Prim::Box, [60.0, 6.0, 30.0 * part], &Frame::XY, 1).unwrap();
        assert!(go(&lean) < go(&flat) * 0.5, "{} {}", go(&lean), go(&flat));
    }
}
