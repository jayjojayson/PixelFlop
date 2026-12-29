//! Gerendertes Bild: verfolgt Licht vom Betrachter zurück bis zu Himmel, Sonne und Lampen. Dazu schnelle Strahltreffer für Prüfungen.

use crate::light::{Bulb, Lamp, Lens, Pano};
use crate::math::*;
use crate::scene::{Scene, Set};
use crate::skin::Finish;
use crate::solid::Solid;
use crate::view::{Camera, Item};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

pub(crate) type F3 = [f32; 3];
fn f3(v: V3) -> F3 {
    v.map(|x| x as f32)
}
fn a3(a: F3, b: F3) -> F3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn s3(a: F3, b: F3) -> F3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub(crate) fn k3(a: F3, k: f32) -> F3 {
    [a[0] * k, a[1] * k, a[2] * k]
}
fn m3(a: F3, b: F3) -> F3 {
    [a[0] * b[0], a[1] * b[1], a[2] * b[2]]
}
pub(crate) fn d3(a: F3, b: F3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn x3(a: F3, b: F3) -> F3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
pub(crate) fn u3(a: F3) -> F3 {
    k3(a, 1.0 / d3(a, a).sqrt().max(1e-20))
}

struct Node {
    min: F3,
    max: F3,
    /// Erstes Dreieck oder rechtes Kind.
    at: u32,
    /// Zahl der Dreiecke, 0 bei Verzweigungen. Das linke Kind folgt direkt.
    n: u32,
}
/// Dreiecke mehrerer Körper, nach Lage sortiert.
pub struct Tree {
    nodes: Vec<Node>,
    tris: Vec<[F3; 3]>,
    /// Körper und Dreieck.
    ids: Vec<(u32, u32)>,
    mid: V3,
    pub size: f64,
}
#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub t: f32,
    pub item: u32,
    pub tri: u32,
    pub u: f32,
    pub v: f32,
}
impl Tree {
    pub fn new(list: &[Arc<Solid>]) -> Tree {
        let mut all = Bounds::default();
        list.iter().for_each(|s| all.join(&s.bounds()));
        let mid = all.center();
        let mut raw: Vec<([F3; 3], (u32, u32), F3)> = list
            .iter()
            .enumerate()
            .flat_map(|(i, s)| (0..s.tris.len()).map(move |t| (s.tri(t).map(|p| f3(sub(p, mid))), (i as u32, t as u32))))
            .map(|(p, id)| (p, id, k3(a3(a3(p[0], p[1]), p[2]), 1.0 / 3.0)))
            .collect();
        let mut nodes = vec![];
        if !raw.is_empty() {
            build(&mut raw, 0, &mut nodes);
        }
        Tree { nodes, tris: raw.iter().map(|r| [r.0[0], s3(r.0[1], r.0[0]), s3(r.0[2], r.0[0])]).collect(), ids: raw.iter().map(|r| r.1).collect(), mid, size: len(all.size()) }
    }
    /// Erster Treffer eines Strahls bis zur Strecke `far`.
    pub fn hit(&self, o: V3, d: V3, far: f64) -> Option<Hit> {
        self.cast(f3(sub(o, self.mid)), f3(d), far as f32, false)
    }
    fn cast(&self, o: F3, d: F3, far: f32, any: bool) -> Option<Hit> {
        self.first(o, d, far, any).map(|h| h.1)
    }
    /// Treffer samt Platz des Dreiecks im Baum.
    fn first(&self, o: F3, d: F3, far: f32, any: bool) -> Option<(usize, Hit)> {
        let inv = d.map(|v| 1.0 / if v.abs() < 1e-12 { 1e-12 } else { v });
        let slab = |n: &Node, best: f32| {
            let (mut lo, mut hi) = (0.0f32, best);
            for k in 0..3 {
                let (a, b) = ((n.min[k] - o[k]) * inv[k], (n.max[k] - o[k]) * inv[k]);
                lo = lo.max(a.min(b));
                hi = hi.min(a.max(b));
            }
            if lo <= hi { lo } else { f32::INFINITY }
        };
        let mut best: Option<(usize, Hit)> = None;
        let mut far = far;
        let mut stack = [0u32; 64];
        let mut top = usize::from(!self.nodes.is_empty());
        while top > 0 {
            top -= 1;
            let i = stack[top] as usize;
            let n = &self.nodes[i];
            if slab(n, far) == f32::INFINITY {
                continue;
            }
            if n.n > 0 {
                for k in n.at as usize..(n.at + n.n) as usize {
                    let [a, e, f] = self.tris[k];
                    let h = x3(d, f);
                    let det = d3(e, h);
                    if det.abs() < 1e-12 {
                        continue;
                    }
                    let inv = 1.0 / det;
                    let s = s3(o, a);
                    let u = d3(s, h) * inv;
                    if !(0.0..=1.0).contains(&u) {
                        continue;
                    }
                    let q = x3(s, e);
                    let v = d3(d, q) * inv;
                    let t = d3(f, q) * inv;
                    if v >= 0.0 && u + v <= 1.0 && t > 1e-6 && t < far {
                        far = t;
                        best = Some((k, Hit { t, item: self.ids[k].0, tri: self.ids[k].1, u, v }));
                        if any {
                            return best;
                        }
                    }
                }
                continue;
            }
            let (l, r) = (i as u32 + 1, n.at);
            let (a, b) = (slab(&self.nodes[l as usize], far), slab(&self.nodes[r as usize], far));
            // Das nähere Kind zuerst.
            for (c, t) in if a < b { [(r, b), (l, a)] } else { [(l, a), (r, b)] } {
                if t < f32::INFINITY && top < stack.len() {
                    stack[top] = c;
                    top += 1;
                }
            }
        }
        best
    }
}
/// Einzelne Dreiecke ohne Körper, etwa Grashalme.
pub(crate) struct Raw(Tree);
impl Raw {
    pub fn new(list: Vec<[F3; 3]>) -> Raw {
        let mut raw: Vec<_> = list.into_iter().enumerate().map(|(i, p)| (p, (0, i as u32), k3(a3(a3(p[0], p[1]), p[2]), 1.0 / 3.0))).collect();
        let mut nodes = vec![];
        if !raw.is_empty() {
            build(&mut raw, 0, &mut nodes);
        }
        Raw(Tree { nodes, tris: raw.iter().map(|r| [r.0[0], s3(r.0[1], r.0[0]), s3(r.0[2], r.0[0])]).collect(), ids: raw.iter().map(|r| r.1).collect(), mid: [0.0; 3], size: 0.0 })
    }
    /// Strecke, Nummer des Dreiecks und seine Normale.
    pub fn hit(&self, o: F3, d: F3, far: f32) -> Option<(f32, u32, F3)> {
        let (k, h) = self.0.first(o, d, far, false)?;
        let [_, a, b] = self.0.tris[k];
        Some((h.t, h.tri, u3(x3(a, b))))
    }
}
fn build(list: &mut [([F3; 3], (u32, u32), F3)], from: u32, nodes: &mut Vec<Node>) {
    let grow = |b: &mut (F3, F3), p: F3| (0..3).for_each(|k| (b.0[k], b.1[k]) = (b.0[k].min(p[k]), b.1[k].max(p[k])));
    let empty = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    let (mut b, mut c) = (empty, empty);
    for t in list.iter() {
        t.0.iter().for_each(|p| grow(&mut b, *p));
        grow(&mut c, t.2);
    }
    let me = nodes.len();
    nodes.push(Node { min: b.0, max: b.1, at: from, n: list.len() as u32 });
    if list.len() <= 4 {
        return;
    }
    let area = |b: &(F3, F3)| {
        let s = s3(b.1, b.0);
        if s[0] < 0.0 { 0.0 } else { s[0] * s[1] + s[1] * s[2] + s[2] * s[0] }
    };
    // Teilen, wo die Hüllen beider Seiten am kleinsten sind.
    const BINS: usize = 12;
    let mut best = (f32::INFINITY, 0, 0);
    for k in 0..3 {
        let w = c.1[k] - c.0[k];
        if w <= 1e-9 {
            continue;
        }
        let mut bins = [(empty, 0usize); BINS];
        for t in list.iter() {
            let i = (((t.2[k] - c.0[k]) / w * BINS as f32) as usize).min(BINS - 1);
            t.0.iter().for_each(|p| grow(&mut bins[i].0, *p));
            bins[i].1 += 1;
        }
        let join = |r: &[((F3, F3), usize)]| {
            let mut b = empty;
            r.iter().filter(|x| x.1 > 0).for_each(|x| { grow(&mut b, x.0.0); grow(&mut b, x.0.1) });
            (area(&b), r.iter().map(|x| x.1).sum::<usize>())
        };
        for i in 1..BINS {
            let (l, r) = (join(&bins[..i]), join(&bins[i..]));
            let cost = l.0 * l.1 as f32 + r.0 * r.1 as f32;
            if l.1 > 0 && r.1 > 0 && cost < best.0 {
                best = (cost, k, i);
            }
        }
    }
    let (_, k, cut) = best;
    let mut m = 0;
    if best.0.is_finite() {
        let w = c.1[k] - c.0[k];
        for i in 0..list.len() {
            if (((list[i].2[k] - c.0[k]) / w * BINS as f32) as usize).min(BINS - 1) < cut {
                list.swap(i, m);
                m += 1;
            }
        }
    } else {
        m = list.len() / 2;
    }
    // Sehr tiefe Bäume passen nicht auf den Stapel; dann bleibt ein großes Blatt.
    if m == 0 || m == list.len() {
        return;
    }
    nodes[me].n = 0;
    let (l, r) = list.split_at_mut(m);
    build(l, from, nodes);
    nodes[me].at = nodes.len() as u32;
    build(r, from + m as u32, nodes);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Env {
    /// Heller Raum mit großen Leuchtflächen.
    #[default]
    Studio,
    Sky,
    Sunset,
    /// Dunkler Raum mit einer Leuchte.
    Dark,
}
impl Env {
    /// Wie dieses Licht auf eine Kulisse in der Ferne fällt.
    fn cast(self) -> F3 {
        match self {
            Env::Studio | Env::Sky => [1.0; 3],
            Env::Sunset => [1.12, 0.78, 0.56],
            Env::Dark => [0.10, 0.11, 0.14],
        }
    }
    pub const ALL: [Env; 4] = [Env::Studio, Env::Sky, Env::Sunset, Env::Dark];
    pub fn name(self, de: bool) -> &'static str {
        let (d, e) = match self {
            Env::Studio => ("Studio", "Studio"),
            Env::Sky => ("Tageslicht", "Daylight"),
            Env::Sunset => ("Abendlicht", "Sunset"),
            Env::Dark => ("Dunkler Raum", "Dark room"),
        };
        if de { d } else { e }
    }
    fn light(self, d: F3) -> F3 {
        let up = d[2];
        let mix = |a: F3, b: F3, k: f32| a3(k3(a, 1.0 - k), k3(b, k));
        let soft = |x: f32, w: f32, e: f32| ((w - x.abs()) / e).clamp(0.0, 1.0);
        match self {
            Env::Studio => {
                let base = mix([0.36, 0.37, 0.39], [0.82, 0.84, 0.88], (up * 0.5 + 0.5).clamp(0.0, 1.0));
                // Leuchte über dem Tisch und zwei schmale an den Seiten.
                let top = if up > 0.0 { soft(d[0] / up, 0.75, 0.12) * soft(d[1] / up, 0.45, 0.12) * 3.6 } else { 0.0 };
                let a = d[1].atan2(d[0]);
                let side = |at: f32| { let w = (a - at + 9.424_778).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI; soft(w, 0.22, 0.05) * soft(up - 0.32, 0.38, 0.06) };
                a3(base, k3([1.0, 0.99, 0.97], top + 2.4 * side(-2.5) + 1.7 * side(-0.35)))
            }
            Env::Sky => if up > 0.0 { mix([0.86, 0.92, 1.0], [0.24, 0.45, 0.86], up.powf(0.5)) } else { mix([0.62, 0.62, 0.6], [0.4, 0.39, 0.37], (-up * 3.0).min(1.0)) },
            Env::Sunset => if up > 0.0 { mix([1.25, 0.62, 0.32], [0.16, 0.2, 0.42], up.powf(0.42)) } else { mix([0.5, 0.32, 0.24], [0.16, 0.13, 0.14], (-up * 3.0).min(1.0)) },
            Env::Dark => {
                let top = if up > 0.0 { soft(d[0] / up + 0.4, 0.5, 0.1) * soft(d[1] / up + 0.3, 0.5, 0.1) * 7.0 } else { 0.0 };
                a3([0.035, 0.037, 0.045], k3([1.0, 0.95, 0.88], top))
            }
        }
    }
    fn sun(self) -> F3 {
        match self {
            Env::Studio => [1.5, 1.47, 1.42],
            Env::Sky => [3.4, 3.2, 2.9],
            Env::Sunset => [3.6, 2.0, 1.0],
            Env::Dark => [0.8, 0.8, 0.85],
        }
    }
}
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Shot {
    pub w: usize,
    pub h: usize,
    /// Strahlen je Bildpunkt.
    pub rays: usize,
    pub env: Env,
    /// Richtung der Sonne: Himmelsrichtung und Höhe in Grad.
    pub sun: [f64; 2],
    /// Helligkeit der Sonne und Weichheit ihrer Schatten, 0 bis 1.
    pub power: f32,
    pub soft: f32,
    /// Helligkeit des ganzen Bildes, 1 ist neutral.
    pub bright: f32,
    /// Boden unter dem Modell; er spiegelt so stark wie angegeben.
    pub floor: bool,
    pub mirror: f32,
    /// Hintergrund: Farbe, sonst die Umgebung.
    pub back: Option<[u8; 3]>,
    pub transparent: bool,
    /// Kulisse oder Foto hinter dem Modell; geht der Farbe vor.
    pub scene: Scene,
    pub lens: Lens,
    /// Eigene Leuchten.
    pub lamps: Vec<Lamp>,
    /// Helligkeit der Umgebung und ihre Drehung in Grad.
    pub glow: f32,
    pub turn: f64,
    /// Rundumbild statt der fertigen Umgebung; gelesen liegt es in `sky`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pano: Option<PathBuf>,
    #[serde(skip)]
    pub sky: Option<Arc<Pano>>,
    /// Maße, nach denen sich Licht und Boden richten, wenn sich das Modell in einem Film bewegt.
    #[serde(skip)]
    pub base: Option<Bounds>,
}
impl Default for Shot {
    fn default() -> Self {
        Shot { w: 1600, h: 1200, rays: 96, env: Env::Studio, sun: [-60.0, 50.0], power: 1.0, soft: 0.35, bright: 1.0, floor: true, mirror: 0.12, back: Some([238, 240, 244]), transparent: false, scene: Scene::default(), lens: Lens::default(), lamps: vec![], glow: 1.0, turn: 0.0, pano: None, sky: None, base: None }
    }
}

/// Zufallszahlen, für jeden Bildpunkt eine eigene Folge.
struct Dice(u32);
impl Dice {
    fn new(a: usize, b: usize) -> Dice {
        let mut h = (a as u32).wrapping_mul(1_973).wrapping_add((b as u32).wrapping_mul(9_277_477)) ^ 0x9e37_79b9;
        h = (h ^ (h >> 16)).wrapping_mul(0x7feb_352d);
        h = (h ^ (h >> 15)).wrapping_mul(0x846c_a68b);
        Dice((h ^ (h >> 16)) | 1)
    }
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / 16_777_216.0
    }
}
/// Zwei Richtungen quer zu `n`.
fn sides(n: F3) -> (F3, F3) {
    let a = if n[0].abs() < 0.6 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    let u = u3(x3(a, n));
    (u, x3(n, u))
}
fn around(n: F3, x: f32, y: f32, z: f32) -> F3 {
    let (u, v) = sides(n);
    a3(a3(k3(u, x), k3(v, y)), k3(n, z))
}
fn linear(c: F3) -> F3 {
    c.map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) })
}
fn encode(v: f32) -> f32 {
    if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}
/// Körper samt Oberfläche.
pub struct Part {
    pub item: Item,
    pub finish: Finish,
}
struct Stage<'a> {
    tree: Tree,
    parts: &'a [Part],
    tint: Vec<Vec<Option<F3>>>,
    shot: &'a Shot,
    sun: F3,
    floor: Option<f32>,
    set: Option<Set>,
    bulbs: Vec<Bulb>,
    /// Drehung der Umgebung als Sinus und Kosinus.
    turn: [f32; 2],
}
struct Meet {
    p: F3,
    n: F3,
    /// Tatsächliche Seite des Dreiecks, ohne Glättung.
    flat: F3,
    color: F3,
    finish: Finish,
    t: f32,
    floor: bool,
    /// Gehört zur Kulisse; die spiegelt auch flach gesehen nur wenig.
    set: bool,
}
impl Stage<'_> {
    fn meet(&self, o: F3, d: F3, fine: bool) -> Option<Meet> {
        let hit = self.tree.cast(o, d, f32::INFINITY, false);
        let ground = self.floor.filter(|_| d[2] < -1e-6).map(|z| (z - o[2]) / d[2]).filter(|t| *t > 1e-4 && hit.is_none_or(|h| *t < h.t));
        if let Some(t) = ground {
            let p = a3(o, k3(d, t));
            let c = self.shot.back.map_or([0.62, 0.62, 0.62], |b| linear(b.map(|v| v as f32 / 255.0)));
            return Some(Meet { p, n: [0.0, 0.0, 1.0], flat: [0.0, 0.0, 1.0], color: c.map(|c| c.clamp(0.02, 0.92)), finish: Finish { gloss: 0.9, metal: false, clear: 0.0 }, t, floor: true, set: false });
        }
        if let Some(s) = self.set.as_ref().and_then(|s| s.hit(o, d, hit.map_or(f32::INFINITY, |h| h.t), fine)) {
            return Some(Meet { p: a3(o, k3(d, s.t)), n: s.n, flat: s.flat, color: s.color, finish: Finish { gloss: s.gloss, metal: false, clear: 0.0 }, t: s.t, floor: false, set: true });
        }
        let h = hit?;
        let part = &self.parts[h.item as usize];
        let s = &part.item.solid;
        let tri = h.tri as usize;
        let ns = s.normals()[tri].map(f3);
        let n = u3(a3(a3(k3(ns[0], 1.0 - h.u - h.v), k3(ns[1], h.u)), k3(ns[2], h.v)));
        let p = a3(o, k3(d, h.t));
        let color = match (self.tint[h.item as usize][s.of[tri] as usize], &part.item.tex) {
            (Some(c), _) => c,
            (None, Some((t, back))) => {
                let w = add(p.map(f64::from), self.tree.mid);
                linear(t.color(back.at(w), back.dir(n.map(f64::from)), 0.0))
            }
            _ => linear(part.item.color),
        };
        Some(Meet { p, n, flat: f3(s.tri_normal(tri)), color, finish: part.finish, t: h.t, floor: false, set: false })
    }
    fn dark(&self, o: F3, d: F3, mut far: f32, fine: bool) -> bool {
        if self.set.as_ref().is_some_and(|s| s.blocks(o, d, far, fine)) {
            return true;
        }
        // Durchscheinende Körper werfen nur schwachen Schatten; hier genügt es, sie zu überspringen.
        let mut o = o;
        for _ in 0..8 {
            match self.tree.cast(o, d, far, false) {
                None => return false,
                Some(h) if self.parts[h.item as usize].finish.clear > 0.5 => {
                    o = a3(o, k3(d, h.t + self.eps()));
                    far -= h.t + self.eps();
                }
                Some(_) => return true,
            }
        }
        true
    }
    fn eps(&self) -> f32 {
        (self.tree.size as f32 * 2e-5).max(1e-5)
    }
    /// Richtung in der Umgebung, bevor sie gedreht wurde, und umgekehrt.
    fn spun(&self, d: F3, back: f32) -> F3 {
        let [s, c] = [self.turn[0] * back, self.turn[1]];
        [d[0] * c + d[1] * s, d[1] * c - d[0] * s, d[2]]
    }
    fn sky(&self, d: F3) -> F3 {
        let d = self.spun(d, 1.0);
        k3(self.shot.sky.as_ref().map_or_else(|| self.shot.env.light(d), |p| p.light(d)), self.shot.glow.max(0.0))
    }
    /// Was in einer Richtung zu sehen ist: die Ferne der Kulisse, sonst die Umgebung.
    fn view(&self, d: F3) -> F3 {
        let Some(s) = &self.set else { return self.sky(d) };
        let c = if self.shot.sky.is_some() { [1.0; 3] } else { self.shot.env.cast() };
        k3(m3(s.far(d), c), self.shot.glow.max(0.0))
    }
    fn sunlight(&self) -> F3 {
        k3(if self.shot.sky.is_some() { [3.0, 2.9, 2.75] } else { self.shot.env.sun() }, self.shot.power.max(0.0))
    }
    /// Zielt auf eine helle Stelle des Rundumbilds: Richtung und Wahrscheinlichkeit je Raumwinkel.
    fn bright(&self, dice: &mut Dice) -> Option<(F3, f32)> {
        let p = self.shot.sky.as_ref().filter(|_| self.shot.glow > 0.0)?;
        let q = p.pick([dice.next(), dice.next(), dice.next()]);
        let k = p.odds(q);
        (k > 0.0).then(|| (self.spun(q, -1.0), k))
    }
    /// Anteil einer zufällig gestreuten Richtung, damit das Licht des Rundumbilds nicht doppelt zählt.
    fn share(&self, d: F3, pdf: f32) -> f32 {
        match &self.shot.sky {
            Some(p) if pdf.is_finite() => pdf / (pdf + p.odds(self.spun(d, 1.0))).max(1e-9),
            _ => 1.0,
        }
    }
    /// Licht aus einer Richtung.
    fn trace(&self, mut o: F3, mut d: F3, dice: &mut Dice, first: Option<Meet>) -> F3 {
        let mut sum = [0.0; 3];
        let mut left = [1.0f32; 3];
        let mut meet = first;
        // Leuchten zeigen sich nur in Spiegelungen; sonst sind sie an jedem Treffer schon gezählt.
        let (mut see, mut pdf) = (false, f32::INFINITY);
        for depth in 0..8 {
            let next = meet.take().or_else(|| self.meet(o, d, pdf.is_infinite()));
            if see {
                let far = next.as_ref().map_or(f32::INFINITY, |m| m.t);
                self.bulbs.iter().for_each(|b| sum = a3(sum, m3(left, b.seen(o, d, far))));
            }
            let Some(m) = next else {
                // Gespiegelt zeigt sich die Kulisse, gestreut zählt das Licht der Umgebung.
                let s = if pdf.is_infinite() { self.view(d) } else { k3(self.sky(d), self.share(d, pdf)) };
                // Sehr helle Funken begrenzen, sonst bleiben einzelne weiße Punkte.
                let s = if depth > 0 { s.map(|v| v.min(6.0)) } else { s };
                return a3(sum, m3(left, s));
            };
            let enter = d3(d, m.flat) < 0.0;
            let side = if enter { 1.0 } else { -1.0 };
            let mut n = k3(m.n, side);
            if d3(n, d) > -1e-3 {
                n = k3(m.flat, side);
            }
            let off = k3(m.flat, side * self.eps());
            let f = m.finish;
            let cos = (-d3(d, n)).clamp(0.0, 1.0);
            let rough = (1.0 - f.gloss).clamp(0.0, 1.0).powi(2).max(0.002);
            let fresnel = |f0: f32| f0 + (1.0 - f0) * (1.0 - cos).powi(5);
            let shine = if m.floor { self.shot.mirror.clamp(0.0, 1.0) * (0.25 + 0.75 * (1.0 - cos).powi(3)) } else if f.metal { 1.0 } else { (fresnel(0.04) * (0.25 + 0.75 * f.gloss)).min(if m.set { 0.5 * f.gloss * f.gloss } else { 1.0 }) };
            // Seltene, aber helle Spiegelungen öfter prüfen und dafür schwächer zählen, das rauscht weniger.
            let odds = if depth == 0 && !m.floor && shine > 0.0 && shine < 0.25 { 0.25 } else { shine };
            // Spiegelnd, hindurch oder gestreut.
            let glossy = |s: &Self, dice: &mut Dice| {
                let _ = s;
                let (a, b) = (dice.next(), dice.next());
                let z = ((1.0 - a) / (1.0 + (rough * rough - 1.0) * a)).max(0.0).sqrt();
                let r = (1.0 - z * z).max(0.0).sqrt();
                let w = around(n, r * (b * std::f32::consts::TAU).cos(), r * (b * std::f32::consts::TAU).sin(), z);
                let q = s3(d, k3(w, 2.0 * d3(d, w)));
                if d3(q, n) > 0.0 { u3(q) } else { u3(s3(q, k3(n, 2.0 * d3(q, n)))) }
            };
            if dice.next() < odds {
                left = k3(left, shine / odds);
                if f.metal && !m.floor {
                    left = m3(left, m.color.map(|c| c + (1.0 - c) * (1.0 - cos).powi(5)));
                }
                o = a3(m.p, off);
                // Sonne und Leuchten in rauen Spiegelflächen direkt treffen.
                if rough > 0.05 {
                    self.each(o, depth, dice, |l, far, c| {
                        let h = u3(s3(l, d));
                        let nh = d3(n, h).max(0.0);
                        let a2 = rough * rough;
                        let g = a2 / (std::f32::consts::PI * (nh * nh * (a2 - 1.0) + 1.0).powi(2));
                        if d3(n, l) > 0.0 && !self.dark(o, l, far, depth == 0) {
                            sum = a3(sum, m3(left, k3(c, (g / (4.0 * cos.max(0.15))).min(4.0))));
                        }
                    });
                }
                (see, pdf) = (rough <= 0.05, f32::INFINITY);
                d = glossy(self, dice);
            } else if f.clear > 0.0 && dice.next() < f.clear {
                left = k3(left, (1.0 - shine) / (1.0 - odds));
                let eta = if enter { 1.0 / 1.45 } else { 1.45 };
                let k = 1.0 - eta * eta * (1.0 - cos * cos);
                left = m3(left, m.color.map(|c| if enter { 0.35 + 0.65 * c } else { 1.0 }));
                if k < 0.0 {
                    d = u3(a3(d, k3(n, 2.0 * cos)));
                    o = a3(m.p, off);
                } else {
                    d = u3(a3(k3(d, eta), k3(n, eta * cos - k.sqrt())));
                    o = s3(m.p, off);
                }
            } else {
                left = k3(m3(left, m.color), (1.0 - shine) / (1.0 - odds));
                o = a3(m.p, off);
                self.each(o, depth, dice, |l, far, c| {
                    let nl = d3(n, l);
                    if nl > 0.0 && !self.dark(o, l, far, depth == 0) {
                        sum = a3(sum, m3(left, k3(c, nl / std::f32::consts::PI)));
                    }
                });
                if let Some((l, k)) = self.bright(dice) {
                    let q = d3(n, l) / std::f32::consts::PI;
                    if q > 0.0 && !self.dark(o, l, f32::INFINITY, depth == 0) {
                        sum = a3(sum, m3(left, k3(self.sky(l), q / (k + q))));
                    }
                }
                let (a, b) = (dice.next(), dice.next() * std::f32::consts::TAU);
                let r = a.sqrt();
                d = u3(around(n, r * b.cos(), r * b.sin(), (1.0 - a).sqrt()));
                (see, pdf) = (false, (d3(n, d) / std::f32::consts::PI).max(1e-6));
            }
            if depth > 2 {
                let q = left[0].max(left[1]).max(left[2]).min(0.95);
                if dice.next() > q {
                    break;
                }
                left = k3(left, 1.0 / q);
            }
        }
        sum
    }
    /// Licht von Sonne und Leuchten an einem Punkt: Richtung, Entfernung, Stärke. Weit hinten im Weg genügt eine Leuchte.
    fn each(&self, p: F3, depth: usize, dice: &mut Dice, mut f: impl FnMut(F3, f32, F3)) {
        if self.shot.power > 0.0 {
            f(self.aim(dice), f32::INFINITY, self.sunlight());
        }
        let n = self.bulbs.len();
        let (from, to, k) = if depth == 0 || n < 2 { (0, n, 1.0) } else { let i = ((dice.next() * n as f32) as usize).min(n - 1); (i, i + 1, n as f32) };
        for b in &self.bulbs[from..to] {
            if let Some((l, t, c)) = b.shine(p, dice.next(), dice.next()) {
                f(l, t * 0.9999, k3(c, k));
            }
        }
    }
    /// Zufällige Stelle auf der Sonnenscheibe.
    fn aim(&self, dice: &mut Dice) -> F3 {
        let r = dice.next().sqrt() * self.shot.soft.clamp(0.0, 1.0) * 0.35;
        let a = dice.next() * std::f32::consts::TAU;
        u3(around(self.sun, r * a.cos(), r * a.sin(), 1.0))
    }
}

/// Rendert ein Bild, RGBA ohne vormultiplizierte Deckkraft. `go` bekommt den Anteil, der fertig ist, und kann abbrechen.
pub fn render(parts: &[Part], cam: &Camera, shot: &Shot, go: &(dyn Fn(f32) -> bool + Sync)) -> Option<Vec<u8>> {
    let (w, h) = (shot.w.max(1), shot.h.max(1));
    let solids: Vec<Arc<Solid>> = parts.iter().map(|p| p.item.solid.clone()).collect();
    let tree = Tree::new(&solids);
    parts.par_iter().for_each(|p| _ = p.item.solid.normals());
    let tint = parts
        .iter()
        .map(|p| {
            let mut v = vec![None; p.item.solid.faces.len()];
            for (f, c, _) in &p.item.tint {
                if let Some(v) = v.get_mut(*f as usize) {
                    *v = Some(linear(*c));
                }
            }
            v
        })
        .collect();
    let mut b = Bounds::default();
    solids.iter().for_each(|s| b.join(&s.bounds()));
    let b = shot.base.unwrap_or(b);
    let size = len(b.size());
    let (yaw, up) = (shot.sun[0].to_radians(), shot.sun[1].clamp(2.0, 90.0).to_radians());
    let set = if shot.transparent || b.is_empty() {
        None
    } else {
        let z = |v: V3| sub(v, tree.mid);
        Set::new(&shot.scene, &Bounds { min: z(b.min), max: z(b.max) }, &tree.tris)
    };
    let photo = shot.scene.image.as_ref().filter(|_| set.is_none() && !shot.transparent);
    // Vor einer Kulisse gibt es einen Horizont, ohne Perspektive wäre überall dieselbe Stelle zu sehen.
    let cam = &Camera { persp: cam.persp || set.is_some(), ..*cam };
    let floor = (set.is_none() && shot.floor && !b.is_empty()).then(|| (b.min[2] - tree.mid[2]) as f32 - tree.size as f32 * 1e-4);
    let bulbs = if b.is_empty() { vec![] } else { shot.lamps.iter().filter(|l| l.on && l.power > 0.0).map(|l| Bulb::new(l, b.center(), size, tree.mid)).collect() };
    let turn = shot.turn.to_radians().sin_cos();
    let st = Stage { bulbs, turn: [turn.0 as f32, turn.1 as f32], sun: f3([up.cos() * yaw.cos(), up.cos() * yaw.sin(), up.sin()]), floor, set, tree, parts, tint, shot };
    let rays = shot.rays.max(1);
    let back = shot.back.filter(|_| st.set.is_none() && photo.is_none()).map(|c| linear(c.map(|v| v as f32 / 255.0)));
    // Licht, das ein freier Punkt am Boden bekommt.
    let mut dice = Dice::new(7, 7);
    let open = (0..4096)
        .map(|_| {
            if let Some((l, k)) = st.bright(&mut dice) {
                return d3(st.sky(l), [0.3, 0.5, 0.2]) * l[2].max(0.0) / std::f32::consts::PI / k;
            }
            let (a, b) = (dice.next(), dice.next() * std::f32::consts::TAU);
            d3(st.sky([a.sqrt() * b.cos(), a.sqrt() * b.sin(), (1.0 - a).sqrt()]), [0.3, 0.5, 0.2])
        })
        .sum::<f32>()
        / 4096.0
        + d3(st.sunlight(), [0.3, 0.5, 0.2]) * st.sun[2].max(0.0) / std::f32::consts::PI;
    // Unschärfe entsteht, weil Strahlen von verschiedenen Stellen der Linse auf denselben Punkt der Schärfeebene zielen.
    let [right, high, toward] = cam.axes();
    let far = shot.lens.far();
    let away = cam.span * far;
    let wide = shot.lens.blur.clamp(0.0, 1.0) * cam.span * OPEN;
    let sharp = shot.lens.focus.unwrap_or(cam.target);
    let shoot = |at: [f64; 2], [a, b]: [f64; 2]| {
        let (o, d) = cam.ray_from(at, w as f64, h as f64, far);
        if wide <= 0.0 {
            return (o, d);
        }
        let z = dot(sub(o, sharp), toward).max(cam.span * 0.02);
        let p = mad(o, d, z / -dot(d, toward).min(-1e-6));
        let (r, a) = (a.sqrt() * wide, b * std::f64::consts::TAU);
        let o = mad(mad(o, right, r * a.cos()), high, r * a.sin());
        (o, unit(sub(p, o)))
    };
    // Ein Rundumbild bleibt hinter dem Modell sichtbar, der Boden fängt dort nur Schatten auf.
    let round = photo.is_some() || shot.sky.is_some() && back.is_none();
    let done = AtomicUsize::new(0);
    let stop = AtomicUsize::new(0);
    // Farbe, Deckkraft und Hilfen zum Glätten: Grundfarbe, Normale, Entfernung.
    let mut img: Vec<Dot> = vec![Dot::default(); w * h];
    img.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        if stop.load(Ordering::Relaxed) > 0 {
            return;
        }
        for (x, px) in row.iter_mut().enumerate() {
            let mut dice = Dice::new(x + 1, y + 1);
            // Die Stellen auf der Linse verteilen sich gleichmäßig, das rauscht viel weniger als gewürfelte.
            let mut on = [f64::from(dice.next()), f64::from(dice.next())];
            for _ in 0..rays {
                on = [(on[0] + 0.754_877_666_246_693).fract(), (on[1] + 0.569_840_290_998_053).fract()];
                let at = [x as f64 + f64::from(dice.next()), y as f64 + f64::from(dice.next())];
                let (o, d) = shoot(at, on);
                let (o, d) = (f3(sub(o, st.tree.mid)), f3(d));
                match st.meet(o, d, true) {
                    // Ohne Hintergrund bleibt vom Boden nur, was er dunkler ist: der Schatten.
                    Some(m) if m.floor && (shot.transparent || back.is_some() || round) => {
                        // Zählt nur, was der Boden an Licht verliert: Wo nichts im Weg steht, bleibt die Farbe genau.
                        let up = [0.0, 0.0, 1.0];
                        let p = a3(m.p, k3(up, st.eps()));
                        let lum = |c: F3| d3(c, [0.3, 0.5, 0.2]);
                        let (mut loss, mut whole) = (0.0, open);
                        st.each(p, 0, &mut dice, |l, far, c| {
                            let v = lum(c) * l[2].max(0.0) / std::f32::consts::PI;
                            if far.is_finite() {
                                whole += v;
                            }
                            if v > 0.0 && st.dark(p, l, far, true) {
                                loss += v;
                            }
                        });
                        if let Some((l, k)) = st.bright(&mut dice) {
                            let v = l[2].max(0.0) / std::f32::consts::PI;
                            if v > 0.0 && st.dark(p, l, f32::INFINITY, true) {
                                loss += lum(st.sky(l)) * v / (k + v) * 0.8;
                            }
                        }
                        let (a, b) = (dice.next(), dice.next() * std::f32::consts::TAU);
                        let q = [a.sqrt() * b.cos(), a.sqrt() * b.sin(), (1.0 - a).sqrt()];
                        if st.dark(p, q, f32::INFINITY, true) {
                            loss += lum(st.sky(q)) * st.share(q, q[2].max(1e-6) / std::f32::consts::PI) * 0.8;
                        }
                        // Mit der Entfernung geht der Boden in den Hintergrund über.
                        let fade = (1.0 - (m.t / (st.tree.size as f32 * 6.0 + away as f32)).powi(2)).clamp(0.0, 1.0);
                        let shade = (1.0 - loss / whole.max(1e-4) * fade).max(0.0);
                        let cos = (-d[2]).clamp(0.0, 1.0);
                        let shine = shot.mirror.clamp(0.0, 1.0) * (0.25 + 0.75 * (1.0 - cos).powi(3));
                        let see = [d[0], d[1], -d[2]];
                        let seen = if shine > 0.0 { st.meet(p, see, true) } else { None };
                        let (glow, w) = match seen {
                            Some(m) => (k3(st.trace(p, see, &mut dice, Some(m)).map(|v| v.min(4.0)), shot.bright), shine),
                            None => ([0.0; 3], 0.0),
                        };
                        px.c = a3(px.c, k3(glow, w));
                        if shot.transparent {
                            px.a += 1.0 - shade * (1.0 - w);
                        } else {
                            let behind = back.or_else(|| photo.map(|p| p.at(at[0], at[1], w as f64, h as f64))).unwrap_or_else(|| k3(st.sky(d), shot.bright));
                            px.c = a3(px.c, k3(behind, shade * (1.0 - w)));
                            px.a += 1.0;
                        }
                        px.n = a3(px.n, up);
                        px.k = a3(px.k, [1.0; 3]);
                    }
                    Some(m) => {
                        px.n = a3(px.n, m.n);
                        px.k = a3(px.k, m.color);
                        px.z += m.t;
                        px.a += 1.0;
                        px.c = a3(px.c, k3(st.trace(o, d, &mut dice, Some(m)).map(|v| v.min(12.0)), shot.bright));
                    }
                    None if shot.transparent => {}
                    None => {
                        let c = back.or_else(|| photo.map(|p| p.at(at[0], at[1], w as f64, h as f64))).unwrap_or_else(|| k3(st.view(d), shot.bright));
                        px.c = a3(px.c, c);
                        // Am weichen Horizont mischen sich Ferne und Boden; mit eigener Farbe rauscht der Übergang nicht.
                        px.k = a3(px.k, if st.set.is_some() { k3(c, 0.6) } else { [1.0; 3] });
                        px.a += 1.0;
                    }
                }
            }
            let q = 1.0 / rays as f32;
            *px = Dot { c: k3(px.c, q), a: px.a * q, n: k3(px.n, q), k: k3(px.k, q), z: px.z * q };
        }
        let n = done.fetch_add(1, Ordering::Relaxed) + 1;
        if !go(n as f32 / h as f32) {
            stop.store(1, Ordering::Relaxed);
        }
    });
    if stop.load(Ordering::Relaxed) > 0 {
        return None;
    }
    smooth(&mut img, w, h, rays);
    if shot.transparent {
        // Der Schatten steckt in der Deckkraft, die braucht ihre eigene Glättung.
        for step in [1isize, 2] {
            let a: Vec<f32> = (0..w * h)
                .into_par_iter()
                .map(|i| {
                    let p = &img[i];
                    if p.z != 0.0 || p.n[2] < 0.99 {
                        return p.a;
                    }
                    let near = (-2..=2isize).flat_map(|y| (-2..=2isize).map(move |x| ((i % w) as isize + x * step, (i / w) as isize + y * step))).filter(|(x, y)| *x >= 0 && *y >= 0 && *x < w as isize && *y < h as isize);
                    let (s, n) = near.map(|(x, y)| &img[y as usize * w + x as usize]).filter(|q| q.z == 0.0 && q.n[2] > 0.99).fold((0.0, 0.0), |(s, n), q| (s + q.a, n + 1.0));
                    s / f32::max(n, 1.0)
                })
                .collect();
            img.iter_mut().zip(a).for_each(|(p, a)| p.a = a);
        }
    }
    let plain = back.is_some() && !shot.transparent || photo.is_some();
    Some(
        img.par_iter()
            .flat_map_iter(|p| {
                let a = p.a.clamp(0.0, 1.0);
                let c = if a > 1e-4 { k3(p.c, 1.0 / a) } else { [0.0; 3] };
                // Helle Stellen laufen weich aus; ein fester Hintergrund behält dabei genau seine Farbe.
                let hide = plain && p.z == 0.0;
                let t = c.map(|v| encode(if hide { v } else { film(v) }).clamp(0.0, 1.0));
                [t[0], t[1], t[2], a].map(|v| (v * 255.0 + 0.5) as u8)
            })
            .collect(),
    )
}
/// Halbmesser der ganz offenen Linse als Anteil des Ausschnitts.
const OPEN: f64 = 0.09;
fn film(v: f32) -> f32 {
    if v <= 0.7 { v } else { 0.7 + 0.3 * (1.0 - (-(v - 0.7) / 0.3).exp()) }
}
#[derive(Clone, Copy, Default)]
struct Dot {
    c: F3,
    a: f32,
    n: F3,
    k: F3,
    z: f32,
}
/// Glättet Rauschen, ohne über Kanten, Farbwechsel und Texturen zu wischen.
fn smooth(img: &mut Vec<Dot>, w: usize, h: usize, rays: usize) {
    let strength = (24.0 / rays as f32).sqrt().min(1.6);
    if strength < 0.3 {
        return;
    }
    // Nur das Licht glätten, die Farbe der Oberfläche bleibt scharf.
    let base = |p: &Dot| p.k.map(|v| v.max(0.02));
    let mut light: Vec<F3> = img.iter().map(|p| { let k = base(p); [p.c[0] / k[0], p.c[1] / k[1], p.c[2] / k[2]] }).collect();
    for step in [1isize, 2, 4] {
        light = (0..w * h)
            .into_par_iter()
            .map(|i| {
                let (x, y) = ((i % w) as isize, (i / w) as isize);
                let (p, l) = (&img[i], light[i]);
                let (mut s, mut g) = ([0.0; 3], 0.0);
                for (dx, dy) in (-2..=2isize).flat_map(|b| (-2..=2isize).map(move |a| (a, b))) {
                    let (u, v) = (x + dx * step, y + dy * step);
                    if u < 0 || v < 0 || u >= w as isize || v >= h as isize {
                        continue;
                    }
                    let j = v as usize * w + u as usize;
                    let (q, m) = (&img[j], light[j]);
                    let near = (1.0 - (p.z - q.z).abs() / (0.01 * p.z.max(q.z) * step as f32 + 1e-3)).max(0.0);
                    let e = s3(l, m);
                    let bright = d3(l, [0.3, 0.6, 0.1]) + 0.05;
                    let k = [6.0, 4.0, 1.0][dx.unsigned_abs()] * [6.0, 4.0, 1.0][dy.unsigned_abs()] * d3(p.n, q.n).max(0.0).powi(32) * near * (1.0 - (p.a - q.a).abs()).max(0.0) * (-d3(e, e) / (bright * bright * 0.5 * strength)).exp();
                    s = a3(s, k3(m, k));
                    g += k;
                }
                if g > 1e-6 { k3(s, 1.0 / g) } else { l }
            })
            .collect();
    }
    img.par_iter_mut().zip(light).for_each(|(p, l)| p.c = m3(l, p.k.map(|v| v.max(0.02))));
}

// ---- Prüfungen ----

/// Wie gut ein Werkzeug an ein Dreieck kommt.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reach {
    Free,
    /// Aus der Hauptrichtung verdeckt, aus einer anderen Richtung frei.
    Turned,
    /// Teilweise verdeckt.
    Partly,
    Never,
}
/// Prüft, welche Dreiecke ein Werkzeug mit Durchmesser `size` erreicht: erst aus `main`, dann aus den fünf übrigen Achsrichtungen.
pub fn access(solids: &[Arc<Solid>], main: V3, size: f64) -> Vec<Vec<Reach>> {
    let tree = Tree::new(solids);
    let r = (size / 2.0).max(0.0);
    let eps = (tree.size * 1e-4).max(1e-4);
    let far = tree.size * 4.0 + size;
    let free = |p: V3, n: V3, d: V3| {
        if dot(n, d) < -1e-6 {
            return false;
        }
        let side = across(d);
        let up = cross(d, side);
        let ring = |c: V3, r: f64, k: usize| { let a = TAU * k as f64 / 8.0; mad(mad(c, side, r * a.cos()), up, r * a.sin()) };
        // Zylindrisches Werkzeug mit flacher Stirn: An Wänden liegt es mit dem Mantel an, auf dem Grund darf es überall stehen, wo es die Stelle noch deckt.
        let flat = mad(n, d, -dot(n, d));
        let base = mad(mad(p, n, eps), d, eps);
        let fits = |c: V3| tree.hit(c, d, far).is_none() && (r == 0.0 || (0..8).all(|k| tree.hit(c, unit(sub(ring(c, 1.0, k), c)), r * 0.96).is_none() && tree.hit(ring(c, r * 0.96, k), d, far).is_none()));
        if r > 0.0 && len(flat) > 0.05 {
            return fits(mad(base, unit(flat), r));
        }
        fits(base) || r > 0.0 && (0..8).any(|k| fits(ring(base, r * 0.9, k)))
    };
    let main = unit(main);
    let other: Vec<V3> = (0..6).map(|k| { let mut v = [0.0; 3]; v[k / 2] = if k % 2 == 0 { 1.0 } else { -1.0 }; v }).filter(|v| dot(*v, main) < 0.999).collect();
    solids
        .iter()
        .map(|s| {
            (0..s.tris.len())
                .into_par_iter()
                .map(|i| {
                    let t = s.tri(i);
                    let m = mul(add(add(t[0], t[1]), t[2]), 1.0 / 3.0);
                    let n = s.tri_normal(i);
                    let spots = [m, lerp(m, t[0], 0.7), lerp(m, t[1], 0.7), lerp(m, t[2], 0.7)];
                    let count = |d: V3| spots.iter().filter(|p| free(**p, n, d)).count();
                    match count(main) {
                        4 => Reach::Free,
                        0 if other.iter().any(|d| count(*d) == 4) => Reach::Turned,
                        0 => Reach::Never,
                        _ => Reach::Partly,
                    }
                })
                .collect()
        })
        .collect()
}
/// Krümmung je Dreieck in 1/mm: positiv nach außen gewölbt, negativ nach innen.
pub fn bend(s: &Solid) -> Vec<f64> {
    let ns = s.normals();
    (0..s.tris.len())
        .into_par_iter()
        .map(|i| {
            let (p, n) = (s.tri(i), ns[i]);
            (0..3)
                .map(|k| {
                    let e = sub(p[(k + 1) % 3], p[k]);
                    dot(sub(n[(k + 1) % 3], n[k]), e) / dot(e, e).max(1e-12)
                })
                .fold(0.0, |a: f64, b| if b.abs() > a.abs() { b } else { a })
        })
        .collect()
}
/// Schwerpunkt mehrerer Körper mit ihrer Dichte und die Masse in Gramm.
pub fn center(list: &[(&Solid, f64)]) -> (V3, f64) {
    let (c, g) = list.iter().fold(([0.0; 3], 0.0), |(c, g), (s, d)| {
        let m = s.mass();
        let w = m.volume / 1000.0 * d;
        (mad(c, m.center, w), g + w)
    });
    (if g > 0.0 { mul(c, 1.0 / g) } else { [0.0; 3] }, g)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::make::{Prim, primitive};
    use crate::solid::{Op, boolean, ray_tri};

    fn part(s: Solid, color: [f32; 3]) -> Part {
        Part { item: Item::new(Arc::new(s), color), finish: Finish { gloss: 0.4, metal: false, clear: 0.0 } }
    }
    #[test]
    fn the_tree_finds_what_a_full_search_finds() {
        let list = [Arc::new(primitive(Prim::Torus, [30.0, 8.0, 0.0], &Frame::XY, 1).unwrap()), Arc::new(primitive(Prim::Sphere, [14.0, 0.0, 0.0], &Frame::XY, 2).unwrap())];
        let t = Tree::new(&list);
        let mut dice = Dice::new(3, 4);
        let mut hits = 0;
        for _ in 0..400 {
            let mut v = || f64::from(dice.next()) * 2.0 - 1.0;
            let (o, q) = (mul(unit([v(), v(), v()]), 60.0), [v() * 18.0, v() * 18.0, v() * 5.0]);
            let d = unit(sub(q, o));
            let slow = list.iter().flat_map(|s| (0..s.tris.len()).filter_map(|i| ray_tri(o, d, s.tri(i)))).fold(f64::INFINITY, f64::min);
            match t.hit(o, d, 1e9) {
                Some(h) => {
                    hits += 1;
                    assert!((f64::from(h.t) - slow).abs() < 1e-3);
                }
                None => assert!(slow.is_infinite()),
            }
        }
        assert!(hits > 100);
    }
    #[test]
    fn a_picture_has_light_and_shadow() {
        let s = primitive(Prim::Box, [20.0; 3], &Frame::XY, 1).unwrap();
        let mut cam = Camera::default();
        cam.fit(&s.bounds(), 1.0);
        cam.span *= 1.6;
        let shot = Shot { w: 80, h: 80, rays: 16, ..Default::default() };
        let parts = [part(s, [0.8, 0.1, 0.1])];
        let p = render(&parts, &cam, &shot, &|_| true).unwrap();
        let at = |x: usize, y: usize| <[u8; 4]>::try_from(&p[(y * 80 + x) * 4..(y * 80 + x) * 4 + 4]).unwrap();
        assert_eq!(at(1, 1), [238, 240, 244, 255], "Hintergrund bleibt genau");
        let mid = at(40, 40);
        assert!(mid[0] > 90 && mid[0] > mid[1] * 2, "{mid:?}");
        let shade = p.chunks_exact(4).filter(|c| c[0].abs_diff(c[1]) < 12 && c[0] < 228).count();
        assert!(shade > 30, "{shade}");
        // Durchsichtig: Ecken leer, Schatten halb.
        let q = render(&parts, &cam, &Shot { transparent: true, ..shot.clone() }, &|_| true).unwrap();
        assert!(q[3] < 4 && q[(40 * 80 + 40) * 4 + 3] > 250 && q.chunks_exact(4).any(|c| (30..220).contains(&c[3])));
        assert!(render(&parts, &cam, &shot, &|_| false).is_none());
    }
    #[test]
    fn lamps_surroundings_and_lens_change_the_picture() {
        use crate::light::Form;
        let s = primitive(Prim::Box, [20.0; 3], &Frame::XY, 1).unwrap();
        let mut cam = Camera::default();
        cam.fit(&s.bounds(), 1.0);
        let parts = [part(s, [0.7; 3])];
        let dim = Shot { w: 60, h: 60, rays: 24, env: Env::Dark, glow: 0.0, power: 0.0, back: Some([20; 3]), ..Default::default() };
        let mid = |s: &Shot| { let p = render(&parts, &cam, s, &|_| true).unwrap(); <[u8; 3]>::try_from(&p[(30 * 60 + 30) * 4..(30 * 60 + 30) * 4 + 3]).unwrap() };
        assert!(mid(&dim)[0] < 12, "ohne Licht dunkel");
        for form in Form::ALL {
            let lit = |power: f32, on: bool| mid(&Shot { lamps: vec![Lamp { color: [255, 40, 40], way: [-135.0, 50.0], power, on, ..Lamp::new(form) }], ..dim.clone() });
            let (a, b) = (lit(1.0, true), lit(0.2, true));
            assert!(a[0] > 90 && a[0] > a[1] * 2 && a[0] > b[0] + 20, "{form:?} {a:?} {b:?}");
            assert!(lit(1.0, false)[0] < 12);
        }
        // Rundumbild: hell aus Richtung der Kamera, sonst dunkel; gedreht fällt das Licht auf die Rückseite.
        let (w, h) = (64, 32);
        let px = (0..w * h).map(|i| { let a = (0.5 - ((i % w) as f32 + 0.5) / w as f32) * 360.0; if (a + 135.0).abs() < 25.0 && (8..16).contains(&(i / w)) { [40.0; 3] } else { [0.01; 3] } }).collect();
        let sky = Some(Arc::new(Pano::new(w, h, px).unwrap()));
        let side = |turn: f64| { let p = render(&parts, &cam, &Shot { sky: sky.clone(), turn, glow: 1.0, ..dim.clone() }, &|_| true).unwrap(); p[(40 * 60 + 30) * 4] };
        assert!(side(0.0) > side(180.0).saturating_add(60), "{} {}", side(0.0), side(180.0));
        // Unschärfe weicht die Kante des Klotzes auf, Weitwinkel ändert die Perspektive.
        let look = |l: Lens| render(&parts, &cam, &Shot { w: 60, h: 60, rays: 48, floor: false, lens: l, ..Default::default() }, &|_| true).unwrap();
        let (plain, soft, wide) = (look(Lens::default()), look(Lens { blur: 1.0, focus: Some([-35.0, -35.0, 30.0]), ..Default::default() }), look(Lens { mm: 18.0, ..Default::default() }));
        let edge = |p: &[u8]| p.chunks_exact(4 * 60).map(|r| r.chunks_exact(4).zip(r.chunks_exact(4).skip(1)).map(|(a, b)| a[0].abs_diff(b[0])).max().unwrap()).max().unwrap();
        assert!(edge(&plain) * 2 > edge(&soft) * 3, "{} {}", edge(&plain), edge(&soft));
        assert_ne!(plain, wide);
        // Ältere Einstellungen bleiben lesbar.
        let old: Shot = serde_json::from_str(r#"{"w":10,"h":10,"rays":4,"env":"sky"}"#).unwrap();
        assert_eq!((old.env, old.glow, old.lens), (Env::Sky, 1.0, Lens::default()));
    }
    #[test]
    fn tools_reach_open_faces_only() {
        // Klotz mit Tasche von oben und Bohrung von der Seite.
        let b = primitive(Prim::Box, [40.0, 40.0, 20.0], &Frame::XY, 1).unwrap();
        let b = boolean(&b, &primitive(Prim::Box, [20.0, 20.0, 10.0], &Frame::XY.shifted(12.0), 2).unwrap(), Op::Cut).unwrap();
        let s = boolean(&b, &primitive(Prim::Cylinder, [6.0, 8.0, 0.0], &Frame { o: [-21.0, 0.0, 6.0], x: [0.0, 1.0, 0.0], y: [0.0, 0.0, 1.0] }, 3).unwrap(), Op::Cut).unwrap();
        let s = Arc::new(s);
        let r = &access(std::slice::from_ref(&s), [0.0, 0.0, 1.0], 3.0)[0];
        let of = |want: &dyn Fn(usize) -> bool| (0..s.tris.len()).filter(|i| want(*i)).map(|i| r[i]).collect::<Vec<_>>();
        let top = of(&|i| s.tri(i).iter().all(|p| p[2] > 19.9));
        assert!(!top.is_empty() && top.iter().all(|r| *r == Reach::Free));
        let hole = of(&|i| s.faces[s.of[i] as usize].name.feat == 3);
        assert!(!hole.is_empty() && !hole.contains(&Reach::Free) && hole.contains(&Reach::Turned), "{hole:?}");
        assert!(of(&|i| s.tri(i).iter().all(|p| p[2] < 0.1)).iter().all(|r| *r == Reach::Turned));
        // Ein zu dickes Werkzeug kommt nicht auf den Grund der Tasche.
        let r = &access(std::slice::from_ref(&s), [0.0, 0.0, 1.0], 25.0)[0];
        assert!((0..s.tris.len()).filter(|i| s.tri(*i).iter().all(|p| (p[2] - 12.0).abs() < 0.01)).all(|i| r[i] != Reach::Free));
    }
    #[test]
    fn curvature_and_center() {
        let c = primitive(Prim::Cylinder, [20.0, 10.0, 0.0], &Frame::XY, 1).unwrap();
        let k = bend(&c);
        assert!(k.iter().any(|v| (v - 0.1).abs() < 0.002) && k.contains(&0.0));
        let b = primitive(Prim::Box, [10.0; 3], &Frame { o: [100.0, 0.0, 0.0], ..Frame::XY }, 2).unwrap();
        let a = primitive(Prim::Box, [10.0; 3], &Frame::XY, 2).unwrap();
        let (p, g) = center(&[(&a, 1.0), (&b, 3.0)]);
        assert!((p[0] - 75.0).abs() < 1e-6 && (g - 4.0).abs() < 1e-9);
    }
}
