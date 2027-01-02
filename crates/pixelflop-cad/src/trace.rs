//! Gerendertes Bild: verfolgt Licht vom Betrachter zurück bis zu Himmel, Sonne und Lampen. Dazu schnelle Strahltreffer für Prüfungen.

use crate::light::{Bulb, Lamp, Lens, Pano};
use crate::math::*;
use crate::scene::{Photo, Scene, Set};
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
    /// Wie stark Rauschen geglättet wird, 0 bis 1.
    pub clean: f32,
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
        Shot { w: 1600, h: 1200, rays: 96, env: Env::Studio, sun: [-60.0, 50.0], power: 1.0, soft: 0.35, bright: 1.0, floor: true, mirror: 0.12, back: Some([238, 240, 244]), transparent: false, clean: 0.6, scene: Scene::default(), lens: Lens::default(), lamps: vec![], glow: 1.0, turn: 0.0, pano: None, sky: None, base: None }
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
    tree: Arc<Tree>,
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
    /// Licht aus einer Richtung, und ob es vom ersten Treffer als Glanz zurückkam.
    fn trace(&self, mut o: F3, mut d: F3, dice: &mut Dice, first: Option<Meet>) -> (F3, bool) {
        let mut gloss = false;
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
                return (a3(sum, m3(left, s)), gloss);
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
                gloss |= depth == 0 && !f.metal;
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
        (sum, gloss)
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

/// Alles, was zum Belichten eines Bildes vorbereitet sein muss.
pub struct Job<'a> {
    st: Stage<'a>,
    cam: Camera,
    w: usize,
    h: usize,
    /// Feste Farbe hinter dem Modell.
    back: Option<F3>,
    photo: Option<Arc<Photo>>,
    /// Licht, das ein freier Punkt am Boden bekommt.
    open: f32,
    bounds: Bounds,
}
/// Belichtetes Bild. Die Werte sind Summen über alle Strahlen, darum lässt sich jederzeit weiter belichten.
#[derive(Clone, Default)]
pub struct Film {
    pub w: usize,
    pub h: usize,
    /// Strahlen je Bildpunkt bisher.
    pub rays: usize,
    pub dots: Vec<Dot>,
    /// Getrennte Anteile, nur wenn das Bild in Ebenen gebraucht wird.
    pub more: Vec<More>,
}
/// Summen eines Bildpunkts: Farbe und Deckkraft, dazu Hilfen zum Glätten. `beam.wgsl` legt sie genauso ab.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Dot {
    pub c: F3,
    pub a: f32,
    /// Normale und Entfernung.
    pub n: F3,
    pub z: f32,
    /// Grundfarbe und Quadrat der Helligkeit.
    pub k: F3,
    pub v: f32,
}
/// Anteile eines Bildpunkts, die zusammen seine Farbe ergeben.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct More {
    /// Spiegelung im Boden und ihre Deckkraft.
    pub glow: F3,
    pub wide: f32,
    /// Glanz auf dem Modell und wie viel vom Bildpunkt das Modell bedeckt.
    pub shine: F3,
    pub cover: f32,
    /// Farbe des Modells samt Glanz und die Dunkelheit des Schattens.
    pub body: F3,
    pub shade: f32,
}
impl Film {
    pub fn new(w: usize, h: usize, layers: bool) -> Film {
        Film { w, h, rays: 0, dots: vec![Dot::default(); w * h], more: if layers { vec![More::default(); w * h] } else { vec![] } }
    }
}
/// Ein Bild in Anteilen, von hinten nach vorn. Alles RGBA ohne vormultiplizierte Deckkraft.
pub struct Plates {
    /// Was hinter dem Modell steht; nichts bei durchsichtigem Hintergrund.
    pub back: Option<Vec<u8>>,
    pub shadow: Vec<u8>,
    /// Spiegelung im Boden.
    pub mirror: Vec<u8>,
    pub color: Vec<u8>,
    /// Glanz auf dem Modell, wird addiert.
    pub shine: Vec<u8>,
    /// Nah ist hell, ohne Modell schwarz.
    pub depth: Vec<u8>,
    /// Deckung je Körper.
    pub masks: Vec<Vec<u8>>,
}
fn lum(c: F3) -> f32 {
    d3(c, [0.3, 0.5, 0.2])
}
fn rgba(c: F3, a: f32) -> [u8; 4] {
    [c[0], c[1], c[2], a].map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
}

/// Rendert ein Bild, RGBA ohne vormultiplizierte Deckkraft. `go` bekommt den Anteil, der fertig ist, und kann abbrechen.
pub fn render(parts: &[Part], cam: &Camera, shot: &Shot, go: &(dyn Fn(f32) -> bool + Sync)) -> Option<Vec<u8>> {
    let job = Job::new(parts, cam, shot);
    let mut film = Film::new(job.w, job.h, false);
    job.expose(&mut film, shot.rays.max(1), go).then(|| job.develop(&film))
}
impl<'a> Job<'a> {
    pub fn new(parts: &'a [Part], cam: &Camera, shot: &'a Shot) -> Job<'a> {
        Self::on(Self::tree(parts), parts, cam, shot)
    }
    /// Suchbaum über alle Dreiecke; er gilt, solange sich die Körper nicht ändern.
    pub fn tree(parts: &[Part]) -> Arc<Tree> {
        let solids: Vec<Arc<Solid>> = parts.iter().map(|p| p.item.solid.clone()).collect();
        Arc::new(Tree::new(&solids))
    }
    pub fn on(tree: Arc<Tree>, parts: &'a [Part], cam: &Camera, shot: &'a Shot) -> Job<'a> {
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
        parts.iter().for_each(|p| b.join(&p.item.solid.bounds()));
        let b = shot.base.unwrap_or(b);
        let size = len(b.size());
        let (yaw, up) = (shot.sun[0].to_radians(), shot.sun[1].clamp(2.0, 90.0).to_radians());
        let set = if shot.transparent || b.is_empty() {
            None
        } else {
            let z = |v: V3| sub(v, tree.mid);
            Set::new(&shot.scene, &Bounds { min: z(b.min), max: z(b.max) }, &tree.tris)
        };
        let photo = shot.scene.image.clone().filter(|_| set.is_none() && !shot.transparent);
        // Vor einer Kulisse gibt es einen Horizont, ohne Perspektive wäre überall dieselbe Stelle zu sehen.
        let cam = Camera { persp: cam.persp || set.is_some(), ..*cam };
        let floor = (set.is_none() && shot.floor && !b.is_empty()).then(|| (b.min[2] - tree.mid[2]) as f32 - tree.size as f32 * 1e-4);
        let bulbs = if b.is_empty() { vec![] } else { shot.lamps.iter().filter(|l| l.on && l.power > 0.0).map(|l| Bulb::new(l, b.center(), size, tree.mid)).collect() };
        let turn = shot.turn.to_radians().sin_cos();
        let st = Stage { bulbs, turn: [turn.0 as f32, turn.1 as f32], sun: f3([up.cos() * yaw.cos(), up.cos() * yaw.sin(), up.sin()]), floor, set, tree, parts, tint, shot };
        let back = shot.back.filter(|_| st.set.is_none() && photo.is_none()).map(|c| linear(c.map(|v| v as f32 / 255.0)));
        let mut dice = Dice::new(7, 7);
        let open = (0..4096)
            .map(|_| {
                if let Some((l, k)) = st.bright(&mut dice) {
                    return lum(st.sky(l)) * l[2].max(0.0) / std::f32::consts::PI / k;
                }
                let (a, b) = (dice.next(), dice.next() * std::f32::consts::TAU);
                lum(st.sky([a.sqrt() * b.cos(), a.sqrt() * b.sin(), (1.0 - a).sqrt()]))
            })
            .sum::<f32>()
            / 4096.0
            + lum(st.sunlight()) * st.sun[2].max(0.0) / std::f32::consts::PI;
        Job { st, cam, w: shot.w.max(1), h: shot.h.max(1), back, photo, open, bounds: b }
    }
    pub fn size(&self) -> [usize; 2] {
        [self.w, self.h]
    }
    /// Halbmesser der Linse.
    fn wide(&self) -> f64 {
        self.st.shot.lens.blur.clamp(0.0, 1.0) * self.cam.span * OPEN
    }
    /// Strahl durch eine Stelle des Bildes. Unschärfe entsteht, weil Strahlen von verschiedenen Stellen der Linse auf
    /// denselben Punkt der Schärfeebene zielen.
    fn shoot(&self, at: [f64; 2], [a, b]: [f64; 2]) -> (F3, F3) {
        let lens = &self.st.shot.lens;
        let (o, d) = self.cam.ray_from(at, self.w as f64, self.h as f64, lens.far());
        let wide = self.wide();
        let (o, d) = if wide <= 0.0 {
            (o, d)
        } else {
            let [right, high, toward] = self.cam.axes();
            let z = dot(sub(o, lens.focus.unwrap_or(self.cam.target)), toward).max(self.cam.span * 0.02);
            let p = mad(o, d, z / -dot(d, toward).min(-1e-6));
            let (r, a) = (a.sqrt() * wide, b * std::f64::consts::TAU);
            let o = mad(mad(o, right, r * a.cos()), high, r * a.sin());
            (o, unit(sub(p, o)))
        };
        (f3(sub(o, self.st.tree.mid)), f3(d))
    }
    /// Was ohne Modell an dieser Stelle zu sehen wäre, hinter dem Boden.
    fn behind(&self, at: [f64; 2], d: F3) -> F3 {
        self.back.or_else(|| self.photo.as_ref().map(|p| p.at(at[0], at[1], self.w as f64, self.h as f64))).unwrap_or_else(|| k3(self.st.view(d), self.st.shot.bright))
    }
    /// Der Boden fängt nur Schatten und Spiegelung auf, dahinter bleibt etwas anderes sichtbar.
    fn catches(&self) -> bool {
        self.st.shot.transparent || self.back.is_some() || self.photo.is_some() || self.st.shot.sky.is_some()
    }
    /// Entfernung, bis zu der der Boden in den Hintergrund übergeht.
    fn fade(&self) -> f32 {
        self.st.tree.size as f32 * 6.0 + (self.cam.span * self.st.shot.lens.far()) as f32
    }
    /// Belichtet jeden Bildpunkt mit `rays` weiteren Strahlen; `false` nach einem Abbruch.
    pub fn expose(&self, film: &mut Film, rays: usize, go: &(dyn Fn(f32) -> bool + Sync)) -> bool {
        let (w, h, first) = (self.w, self.h, film.rays);
        let (done, stop) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let line = |y: usize, row: &mut [Dot], mut more: Option<&mut [More]>| {
            if stop.load(Ordering::Relaxed) > 0 {
                return;
            }
            for (x, px) in row.iter_mut().enumerate() {
                let mut dice = Dice::new(x + 1 + first * 7_919, y + 1 + first * 104_729);
                // Die Stellen im Bildpunkt und auf der Linse verteilen sich gleichmäßig, das rauscht viel weniger als gewürfelte.
                let mut on: [f64; 4] = std::array::from_fn(|_| f64::from(dice.next()));
                let mut none = More::default();
                let m = more.as_mut().map_or(&mut none, |m| &mut m[x]);
                for _ in 0..rays {
                    (0..4).for_each(|i| on[i] = (on[i] + SPREAD[i]).fract());
                    self.sample([x as f64 + on[0], y as f64 + on[1]], [on[2], on[3]], &mut dice, px, m);
                }
            }
            let n = done.fetch_add(1, Ordering::Relaxed) + 1;
            if !go(n as f32 / h as f32) {
                stop.store(1, Ordering::Relaxed);
            }
        };
        if film.more.is_empty() {
            film.dots.par_chunks_mut(w).enumerate().for_each(|(y, r)| line(y, r, None));
        } else {
            film.dots.par_chunks_mut(w).zip(film.more.par_chunks_mut(w)).enumerate().for_each(|(y, (r, m))| line(y, r, Some(m)));
        }
        film.rays += rays;
        stop.load(Ordering::Relaxed) == 0
    }
    fn sample(&self, at: [f64; 2], on: [f64; 2], dice: &mut Dice, px: &mut Dot, more: &mut More) {
        let (st, shot) = (&self.st, self.st.shot);
        let (o, d) = self.shoot(at, on);
        let was = lum(px.c);
        match st.meet(o, d, true) {
            // Ohne Hintergrund bleibt vom Boden nur, was er dunkler ist: der Schatten.
            Some(m) if m.floor && self.catches() => {
                // Zählt nur, was der Boden an Licht verliert: Wo nichts im Weg steht, bleibt die Farbe genau.
                let up = [0.0, 0.0, 1.0];
                let p = a3(m.p, k3(up, st.eps()));
                let (mut loss, mut whole) = (0.0, self.open);
                st.each(p, 0, dice, |l, far, c| {
                    let v = lum(c) * l[2].max(0.0) / std::f32::consts::PI;
                    if far.is_finite() {
                        whole += v;
                    }
                    if v > 0.0 && st.dark(p, l, far, true) {
                        loss += v;
                    }
                });
                if let Some((l, k)) = st.bright(dice) {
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
                let fade = (1.0 - (m.t / self.fade()).powi(2)).clamp(0.0, 1.0);
                let shade = (1.0 - loss / whole.max(1e-4) * fade).max(0.0);
                let cos = (-d[2]).clamp(0.0, 1.0);
                let shine = shot.mirror.clamp(0.0, 1.0) * (0.25 + 0.75 * (1.0 - cos).powi(3));
                let see = [d[0], d[1], -d[2]];
                let seen = if shine > 0.0 { st.meet(p, see, true) } else { None };
                let (glow, w) = match seen {
                    Some(m) => (k3(st.trace(p, see, dice, Some(m)).0.map(|v| v.min(4.0)), shot.bright), shine),
                    None => ([0.0; 3], 0.0),
                };
                more.glow = a3(more.glow, k3(glow, w));
                more.wide += w;
                more.shade += 1.0 - shade;
                px.c = a3(px.c, k3(glow, w));
                if shot.transparent {
                    px.a += 1.0 - shade * (1.0 - w);
                } else {
                    px.c = a3(px.c, k3(self.behind(at, d), shade * (1.0 - w)));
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
                // Boden und Kulisse gehören nicht zum Modell.
                let own = !m.floor && !m.set;
                let (c, gloss) = st.trace(o, d, dice, Some(m));
                let c = k3(c.map(|v| v.min(12.0)), shot.bright);
                px.c = a3(px.c, c);
                if own {
                    more.cover += 1.0;
                    more.body = a3(more.body, c);
                    if gloss {
                        more.shine = a3(more.shine, c);
                    }
                }
            }
            None if shot.transparent => {}
            None => {
                let c = self.behind(at, d);
                px.c = a3(px.c, c);
                // Am weichen Horizont mischen sich Ferne und Boden; mit eigener Farbe rauscht der Übergang nicht.
                px.k = a3(px.k, if st.set.is_some() { k3(c, 0.6) } else { [1.0; 3] });
                px.a += 1.0;
            }
        }
        let l = lum(px.c) - was;
        px.v += l * l;
    }
    fn smooth(&self, img: &[Dot], light: Vec<F3>, rays: usize, raw: bool) -> Vec<F3> {
        let s = self.st.shot;
        smooth(img, light, self.w, self.h, rays, [s.clean, s.lens.blur.clamp(0.0, 1.0) as f32], raw)
    }
    /// Hinter dem Modell steht eine Farbe oder ein Foto, das genau so bleiben soll.
    fn plain(&self) -> bool {
        self.back.is_some() && !self.st.shot.transparent || self.photo.is_some()
    }
    /// Macht aus dem belichteten Film ein Bild: glätten, Lichter weich auslaufen lassen, umrechnen.
    pub fn develop(&self, film: &Film) -> Vec<u8> {
        let (w, h, clean) = (film.w, film.h, self.st.shot.clean);
        let mut img = mean(film);
        let c = self.smooth(&img, img.iter().map(|p| p.c).collect(), film.rays, false);
        img.par_iter_mut().zip(c).for_each(|(p, c)| p.c = c);
        if self.st.shot.transparent {
            // Der Schatten steckt in der Deckkraft, die braucht ihre eigene Glättung.
            let on = |p: &Dot| p.z == 0.0 && p.n[2] > 0.99;
            let a = soften(&img.iter().map(|p| p.a).collect::<Vec<_>>(), &img.iter().map(on).collect::<Vec<_>>(), w, h, clean);
            img.iter_mut().zip(a).for_each(|(p, a)| p.a = a);
        }
        let plain = self.plain();
        img.par_iter()
            .flat_map_iter(|p| {
                let a = p.a.clamp(0.0, 1.0);
                let c = if a > 1e-4 { k3(p.c, 1.0 / a) } else { [0.0; 3] };
                // Helle Stellen laufen weich aus; ein fester Hintergrund behält dabei genau seine Farbe.
                rgba(tone(c, plain && p.z == 0.0), a)
            })
            .collect()
    }
    /// Teilt den Film in Ebenen auf. `bare` ist dasselbe Bild ohne Modell und nur vor einer Kulisse nötig.
    pub fn plates(&self, film: &Film, bare: Option<&Film>) -> Plates {
        let (w, h, clean) = (film.w, film.h, self.st.shot.clean);
        let img = mean(film);
        let q = 1.0 / film.rays.max(1) as f32;
        let more: Vec<More> = film.more.par_iter().map(|m| More { glow: k3(m.glow, q), wide: m.wide * q, shine: k3(m.shine, q), cover: m.cover * q, body: k3(m.body, q), shade: m.shade * q }).collect();
        let over = |c: F3, k: f32| if k > 1e-4 { k3(c, 1.0 / k) } else { [0.0; 3] };
        // Glanz und Farbe getrennt glätten: Die Maserung bleibt scharf, der Glanz liegt glatt darüber.
        let shine = self.smooth(&img, more.iter().map(|m| m.shine).collect(), film.rays, true);
        let body = self.smooth(&img, more.iter().map(|m| s3(m.body, m.shine)).collect(), film.rays, false);
        let glow = self.smooth(&img, more.iter().map(|m| m.glow).collect(), film.rays, true);
        let pair: Vec<[[u8; 4]; 2]> = (0..w * h)
            .into_par_iter()
            .map(|i| {
                let k = more[i].cover;
                let (b, s) = (over(body[i], k), over(shine[i], k));
                let (low, all) = (tone(b, false), tone(a3(b, s), false));
                [rgba(low, k), rgba(s3(all, low), k)]
            })
            .collect();
        let free: Vec<bool> = more.iter().map(|m| m.cover < 0.999).collect();
        let (mut back, shadow) = match bare {
            Some(b) => {
                let plain = mean(b);
                let c = self.smooth(&plain, plain.iter().map(|p| p.c).collect(), b.rays, false);
                // Schatten ist, um wie viel dunkler die Kulisse mit dem Modell ist.
                let lit = self.smooth(&img, img.iter().zip(&more).map(|(p, m)| s3(p.c, m.body)).collect(), film.rays, false);
                let dim = (0..w * h).map(|i| { let k = 1.0 - more[i].cover; if k < 1e-3 { 0.0 } else { (1.0 - lum(lit[i]) / (lum(c[i]) * k).max(1e-4)).clamp(0.0, 1.0) * k } }).collect::<Vec<_>>();
                (Some(c.into_par_iter().map(|c| rgba(tone(c, false), 1.0)).collect::<Vec<_>>()), dim)
            }
            None => {
                let sky = (!self.st.shot.transparent).then(|| {
                    (0..w * h)
                        .into_par_iter()
                        .map(|i| {
                            let at = [(i % w) as f64 + 0.5, (i / w) as f64 + 0.5];
                            let d = self.shoot(at, [0.0; 2]).1;
                            rgba(tone(self.behind(at, d), self.plain()), 1.0)
                        })
                        .collect::<Vec<_>>()
                });
                (sky, more.iter().map(|m| m.shade).collect())
            }
        };
        if bare.is_none() && self.st.floor.is_some() && !self.catches() {
            // Ein Boden mit eigener Farbe steht nicht hinter, sondern unter dem Modell: Er bleibt, wie er gerendert ist.
            let lit = self.smooth(&img, img.iter().zip(&more).map(|(p, m)| s3(p.c, m.body)).collect(), film.rays, false);
            if let Some(b) = &mut back {
                b.par_iter_mut().enumerate().for_each(|(i, b)| {
                    let k = 1.0 - more[i].cover;
                    if k > 0.02 {
                        *b = rgba(tone(over(lit[i], k), false), 1.0);
                    }
                });
            }
        }
        let shadow = soften(&shadow, &free, w, h, clean);
        let (depth, masks) = self.mattes();
        Plates {
            back: back.map(|b| b.into_flattened()),
            // Der Schatten wirkt auf lineares Licht; als schwarze Ebene braucht er dafür eine angepasste Deckkraft.
            shadow: shadow.iter().flat_map(|s| rgba([0.0; 3], 1.0 - encode((1.0 - s).clamp(0.0, 1.0)))).collect(),
            mirror: (0..w * h).into_par_iter().flat_map_iter(|i| rgba(tone(over(glow[i], more[i].wide), false), more[i].wide)).collect(),
            color: pair.iter().flat_map(|p| p[0]).collect(),
            shine: pair.iter().flat_map(|p| p[1]).collect(),
            depth,
            masks,
        }
    }
    /// Dasselbe Bild ohne Modell, aber mit seinem Licht und seiner Kulisse.
    pub fn bare(&self) -> Option<Shot> {
        self.st.set.is_some().then(|| Shot { base: Some(self.bounds), ..self.st.shot.clone() })
    }
    /// Tiefe als Graubild und Deckung je Körper, mit einem festen Raster von Strahlen je Bildpunkt.
    fn mattes(&self) -> (Vec<u8>, Vec<Vec<u8>>) {
        const SIDE: usize = 4;
        let (w, h, n) = (self.w, self.h, self.st.parts.len());
        let rows: Vec<Vec<(u32, f32, Vec<(u32, u32)>)>> = (0..h)
            .into_par_iter()
            .map(|y| {
                (0..w)
                    .map(|x| {
                        let (mut hits, mut sum, mut list): (u32, f32, Vec<(u32, u32)>) = (0, 0.0, vec![]);
                        for i in 0..SIDE * SIDE {
                            let at = [x as f64 + ((i % SIDE) as f64 + 0.5) / SIDE as f64, y as f64 + ((i / SIDE) as f64 + 0.5) / SIDE as f64];
                            let on = [(i as f64 * 0.754_877_666 + 0.5).fract(), (i as f64 * 0.569_840_291 + 0.5).fract()];
                            let (o, d) = self.shoot(at, on);
                            if let Some(t) = self.st.tree.cast(o, d, f32::INFINITY, false) {
                                hits += 1;
                                sum += t.t;
                                match list.iter_mut().find(|l| l.0 == t.item) {
                                    Some(l) => l.1 += 1,
                                    None => list.push((t.item, 1)),
                                }
                            }
                        }
                        (hits, sum / hits.max(1) as f32, list)
                    })
                    .collect()
            })
            .collect();
        let (lo, hi) = rows.iter().flatten().filter(|p| p.0 > 0).fold((f32::INFINITY, 0.0f32), |(a, b), p| (a.min(p.1), b.max(p.1)));
        let (mut depth, mut masks) = (Vec::with_capacity(w * h * 4), vec![vec![0u8; w * h]; n]);
        let all = (SIDE * SIDE) as f32;
        for (i, p) in rows.iter().flatten().enumerate() {
            let g = if p.0 == 0 { 0.0 } else { (1.0 - 0.85 * (p.1 - lo) / (hi - lo).max(1e-6)) * p.0 as f32 / all };
            depth.extend(rgba([g; 3], 1.0));
            p.2.iter().for_each(|(k, c)| masks[*k as usize][i] = (*c as f32 / all * 255.0 + 0.5) as u8);
        }
        (depth, masks)
    }
}
/// Mittelwerte statt Summen; aus der Summe der Quadrate wird die Streuung des Mittelwerts.
fn mean(film: &Film) -> Vec<Dot> {
    let n = film.rays.max(1) as f32;
    let q = 1.0 / n;
    film.dots
        .par_iter()
        .map(|p| {
            let c = k3(p.c, q);
            let l = lum(c);
            Dot { c, a: p.a * q, n: k3(p.n, q), k: k3(p.k, q), z: p.z * q, v: (p.v * q - l * l).max(0.0) / (n - 1.0).max(1.0) }
        })
        .collect()
}
/// Farbe fürs Auge, 0 bis 1.
fn tone(c: F3, plain: bool) -> F3 {
    c.map(|v| encode(if plain { v } else { film(v) }).clamp(0.0, 1.0))
}
/// Schrittweiten, mit denen sich vier Werte gemeinsam gleichmäßig verteilen.
const SPREAD: [f64; 4] = [0.856_674_883_854_502_9, 0.733_891_856_627_126, 0.628_706_721_037_911_2, 0.538_597_254_690_703_2];
/// Halbmesser der ganz offenen Linse als Anteil des Ausschnitts.
const OPEN: f64 = 0.09;
fn film(v: f32) -> f32 {
    if v <= 0.7 { v } else { 0.7 + 0.3 * (1.0 - (-(v - 0.7) / 0.3).exp()) }
}
/// Nachbarn eines Bildpunkts im Raster `step`, mit ihrem Abstand.
fn round(i: usize, w: usize, h: usize, step: isize, reach: isize) -> impl Iterator<Item = (isize, isize, usize)> {
    let (x, y) = ((i % w) as isize, (i / w) as isize);
    (-reach..=reach).flat_map(move |b| (-reach..=reach).map(move |a| (a, b))).filter_map(move |(a, b)| {
        let (u, v) = (x + a * step, y + b * step);
        (u >= 0 && v >= 0 && u < w as isize && v < h as isize).then(|| (a, b, v as usize * w + u as usize))
    })
}
/// Glättet einen einzelnen Wert, aber nur zwischen Punkten, die `on` sind.
fn soften(v: &[f32], on: &[bool], w: usize, h: usize, clean: f32) -> Vec<f32> {
    let mut v = v.to_vec();
    if clean <= 0.0 {
        return v;
    }
    for step in [1isize, 2] {
        v = (0..w * h)
            .into_par_iter()
            .map(|i| {
                if !on[i] {
                    return v[i];
                }
                let (s, n) = round(i, w, h, step, 2).filter(|q| on[q.2]).fold((0.0, 0.0), |(s, n), q| (s + v[q.2], n + 1.0));
                v[i] + (s / f32::max(n, 1.0) - v[i]) * (clean * 2.0).min(1.0)
            })
            .collect();
    }
    v
}
/// Glättet Rauschen, ohne über Kanten, Farbwechsel und Texturen zu wischen. Wie weit ein Punkt von seinen Nachbarn
/// nimmt, entscheidet, wie unsicher er selbst noch ist: Was schon ruhig ist, bleibt, wie es ist.
/// `raw`: Die Werte hängen nicht von der Grundfarbe ab.
fn smooth(img: &[Dot], light: Vec<F3>, w: usize, h: usize, rays: usize, [clean, blur]: [f32; 2], raw: bool) -> Vec<F3> {
    if clean <= 0.0 || rays == 0 {
        return light;
    }
    // Nur das Licht glätten, die Farbe der Oberfläche bleibt scharf.
    let base = |i: usize| if raw { [1.0; 3] } else { img[i].k.map(|v| v.max(0.02)) };
    let mut light: Vec<F3> = light.into_par_iter().enumerate().map(|(i, c)| { let k = base(i); [c[0] / k[0], c[1] / k[1], c[2] / k[2]] }).collect();
    let mut var: Vec<f32> = (0..w * h).into_par_iter().map(|i| img[i].v / lum(base(i)).powi(2)).collect();
    // Wenige Strahlen schätzen ihre Streuung schlecht, die Nachbarn helfen mit.
    var = (0..w * h).into_par_iter().map(|i| { let (s, n) = round(i, w, h, 1, 1).fold((0.0, 0.0), |(s, n), (a, b, j)| { let k = [2.0, 1.0][a.unsigned_abs()] * [2.0, 1.0][b.unsigned_abs()]; (s + var[j] * k, n + k) }); s / n }).collect();
    // Wie ähnlich zwei Bildpunkte liegen: gleiche Richtung, gleiche Tiefe, gleiche Deckung.
    // Wo die Linse unscharf zeichnet, schwanken Lage und Richtung selbst und taugen kaum als Grenze.
    let (slack, sharp) = if blur > 0.0 { (0.01 + 0.4 * blur.sqrt(), 4) } else { (0.01, 48) };
    let like = |i: usize, j: usize, step: isize| {
        let (p, q) = (&img[i], &img[j]);
        let near = (1.0 - (p.z - q.z).abs() / (slack * p.z.max(q.z) * step as f32 + 1e-3)).max(0.0);
        let big = d3(p.n, p.n).max(d3(q.n, q.n));
        let turn = if big < 1e-6 { 1.0 } else { (d3(p.n, q.n) / big).clamp(0.0, 1.0).powi(sharp) };
        near * turn * (1.0 - (p.a - q.a).abs()).max(0.0)
    };
    // Einzelne Funken, die weit über allen Nachbarn liegen, auf deren Höhe holen.
    light = (0..w * h)
        .into_par_iter()
        .map(|i| {
            let l = lum(light[i]);
            if var[i] <= 1e-9 {
                return light[i];
            }
            let mut top = [0.0f32; 2];
            for (a, b, j) in round(i, w, h, 1, 1) {
                if (a, b) != (0, 0) && like(i, j, 1) > 0.2 {
                    let v = lum(light[j]);
                    top = if v > top[0] { [v, top[0]] } else { [top[0], top[1].max(v)] };
                }
            }
            if top[1] > 0.0 && l > top[1] * 1.6 { k3(light[i], top[1] * 1.6 / l) } else { light[i] }
        })
        .collect();
    let (reach, first) = (7.0 * clean.min(1.0), var.clone());
    for step in [1isize, 2, 4, 8, 16] {
        let (l, v): (Vec<F3>, Vec<f32>) = (0..w * h)
            .into_par_iter()
            .map(|i| {
                if var[i] <= 1e-10 {
                    return (light[i], var[i]);
                }
                let wide = reach * var[i].sqrt() + 1e-5;
                let (mut s, mut g, mut e) = (light[i], 1.0f32, var[i]);
                for (a, b, j) in round(i, w, h, step, 2) {
                    if (a, b) == (0, 0) {
                        continue;
                    }
                    const K: [f32; 3] = [1.0, 2.0 / 3.0, 1.0 / 6.0];
                    let far = s3(light[i], light[j]);
                    let off = (0.3 * far[0].abs() + 0.5 * far[1].abs() + 0.2 * far[2].abs()) / wide;
                    if off > 6.0 {
                        continue;
                    }
                    let k = K[a.unsigned_abs()] * K[b.unsigned_abs()] * like(i, j, step) * (-off).exp();
                    s = a3(s, k3(light[j], k));
                    g += k;
                    e += var[j] * k * k;
                }
                (k3(s, 1.0 / g), e / (g * g))
            })
            .unzip();
        (light, var) = (l, v);
    }
    let out: Vec<F3> = light.into_par_iter().enumerate().map(|(i, l)| m3(l, base(i))).collect();
    // An Kanten findet ein Bildpunkt kaum seinesgleichen. Er ist eine Mischung aus beiden Seiten, und die sind schon glatt:
    // Lage und Grundfarbe verraten, in welchem Verhältnis. Je sicherer sein eigener Wert ist, desto mehr zählt der.
    let sure: Vec<bool> = (0..w * h).into_par_iter().map(|i| var[i] <= 1e-9 || var[i] < 0.12 * first[i]).collect();
    let guide = |i: usize| { let p = &img[i]; [p.n[0], p.n[1], p.n[2], p.k[0], p.k[1], p.k[2], p.a] };
    (0..w * h)
        .into_par_iter()
        .map(|i| {
            if sure[i] {
                return out[i];
            }
            let at = guide(i);
            let side: Vec<(usize, [f32; 7], f32)> = round(i, w, h, 1, 2).filter(|q| sure[q.2]).map(|(a, b, j)| { let g = guide(j); (j, std::array::from_fn(|k| g[k] - at[k]), 0.004 * (a * a + b * b) as f32) }).collect();
            let dot = |a: &[f32; 7], b: &[f32; 7]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>();
            let mut best = (0.12, 0, 0, 0.0);
            for (x, (p, g, far)) in side.iter().enumerate() {
                let own = dot(g, g) + 2.0 * far;
                if own < best.0 {
                    best = (own, *p, *p, 0.0);
                }
                for (q, f, off) in &side[x + 1..] {
                    let way: [f32; 7] = std::array::from_fn(|k| f[k] - g[k]);
                    let t = (-dot(g, &way) / dot(&way, &way).max(1e-9)).clamp(0.0, 1.0);
                    let rest: [f32; 7] = std::array::from_fn(|k| g[k] + way[k] * t);
                    let miss = dot(&rest, &rest) + far + off;
                    if miss < best.0 {
                        best = (miss, *p, *q, t);
                    }
                }
            }
            let (miss, p, q, t) = best;
            if miss >= 0.12 {
                return out[i];
            }
            let mix = a3(k3(out[p], 1.0 - t), k3(out[q], t));
            let (off, noise) = (lum(s3(mix, out[i])), img[i].v);
            let k = clean.min(1.0) * noise / (noise + off * off / 9.0 + 1e-9);
            a3(k3(out[i], 1.0 - k), k3(mix, k))
        })
        .collect()
}

// ---- Für die Grafikkarte ----

/// Dieselben Daten als flache Listen, wie `beam.wgsl` sie liest.
pub struct Pack {
    /// Je Knoten acht Zahlen: kleinste Ecke, `at`, größte Ecke, `n`.
    pub nodes: Vec<u32>,
    /// Je Dreieck sechzehn: Ecke und Körper, zwei Kanten mit je einer Normale, dritte Normale, eigene Farbe.
    pub tris: Vec<u32>,
    /// Körper, Leuchten und Texturen; die Plätze stehen in `look`.
    pub data: Vec<u32>,
    /// Rundumbild oder Foto.
    pub image: Vec<u32>,
    pub look: Vec<u32>,
}
/// Länge eines Körpers in `data`.
const BODY: usize = 24;
/// Normale in 32 Bit: auf ein Achteck gefaltet.
fn fold(n: F3) -> u32 {
    let s = n[0].abs() + n[1].abs() + n[2].abs();
    let [x, y] = [n[0] / s.max(1e-20), n[1] / s.max(1e-20)];
    let one = |v: f32| if v < 0.0 { -1.0 } else { 1.0 };
    let [x, y] = if n[2] < 0.0 { [(1.0 - y.abs()) * one(x), (1.0 - x.abs()) * one(y)] } else { [x, y] };
    let q = |v: f32| (v.clamp(-1.0, 1.0) * 32767.0).round() as i16 as u16 as u32;
    q(x) | q(y) << 16
}
/// Lineare Farbe in 32 Bit mit gemeinsamem Exponenten.
fn shared(c: F3) -> u32 {
    let top = c[0].max(c[1]).max(c[2]).clamp(0.0, 65_000.0);
    if top < 1e-9 {
        return 0;
    }
    let e = (top.log2().floor() as i32 + 1).max(-15);
    let k = (9 - e) as f32;
    let (e, k) = if (top * k.exp2()).round() > 511.0 { (e + 1, k - 1.0) } else { (e, k) };
    let q = |v: f32| (v.clamp(0.0, 65_000.0) * k.exp2()).round().min(511.0) as u32;
    q(c[0]) | q(c[1]) << 9 | q(c[2]) << 18 | ((e + 15) as u32) << 27
}
impl Job<'_> {
    /// Nichts, wenn die Kulisse zu aufwendig ist: Die rechnet der Prozessor.
    /// `None` bei einer Kulisse. Ohne `whole` fehlen Knoten und Dreiecke, weil sie schon drüben liegen.
    pub fn pack(&self, whole: bool) -> Option<Pack> {
        let (st, shot) = (&self.st, self.st.shot);
        if st.set.is_some() {
            return None;
        }
        let bits = |v: F3| v.map(f32::to_bits);
        let nodes = st.tree.nodes.iter().filter(|_| whole).flat_map(|n| { let (a, b) = (bits(n.min), bits(n.max)); [a[0], a[1], a[2], n.at, b[0], b[1], b[2], n.n] }).collect();
        let tris = st
            .tree
            .tris
            .par_iter()
            .zip(&st.tree.ids)
            .filter(|_| whole)
            .flat_map_iter(|([a, e, f], (item, tri))| {
                let s = &st.parts[*item as usize].item.solid;
                let n = s.normals()[*tri as usize].map(|n| fold(f3(n)));
                // Die tatsächliche Richtung der Fläche, auch wenn die Ecken anders herum liegen.
                let flat = fold(f3(s.tri_normal(*tri as usize)));
                let own = st.tint[*item as usize][s.of[*tri as usize] as usize];
                let c = own.map_or(0, shared);
                let (a, e, f) = (bits(*a), bits(*e), bits(*f));
                [a[0], a[1], a[2], *item, e[0], e[1], e[2], n[0], f[0], f[1], f[2], n[1], n[2], flat, c, u32::from(own.is_some())]
            })
            .collect();
        let mut data: Vec<u32> = vec![0; st.parts.len() * BODY];
        for (i, p) in st.parts.iter().enumerate() {
            let mut b = [0u32; BODY];
            b[..3].copy_from_slice(&bits(linear(p.item.color)));
            (b[3], b[4], b[5]) = (p.finish.gloss.to_bits(), u32::from(p.finish.metal), p.finish.clear.to_bits());
            if let Some((t, back)) = &p.item.tex {
                // Die Strahlen zählen von der Mitte der Szene aus, die Textur von der Lage des Körpers.
                let o = back.at(st.tree.mid);
                back.c.iter().flatten().enumerate().for_each(|(k, v)| b[12 + k] = (*v as f32).to_bits());
                if let Some(w) = &t.wood {
                    (b[6], b[7], b[9]) = (1, w.along as u32 + 4 * w.trace as u32, u32::from_le_bytes([w.base[0], w.base[1], w.base[2], 255]));
                    b[8] = (w.scale as f32).to_bits();
                    (0..3).for_each(|k| b[21 + k] = ((o[k] - w.mid[k]) as f32).to_bits());
                } else {
                    (b[6], b[7], b[9], b[10]) = (2, t.w as u32, t.h as u32, data.len() as u32);
                    b[8] = (t.size as f32).to_bits();
                    // Große Abstände vom Ursprung würden die Kacheln verschmieren.
                    (0..3).for_each(|k| b[21 + k] = (o[k].rem_euclid(t.size) as f32).to_bits());
                    data.extend(t.px.iter().map(|p| u32::from_le_bytes(*p)));
                }
            }
            data[i * BODY..(i + 1) * BODY].copy_from_slice(&b);
        }
        let bulbs = data.len();
        st.bulbs.iter().for_each(|b| data.extend(b.pack()));
        let (mut image, mut size, mut grid) = (vec![], [0u32; 2], [0u32; 2]);
        if let Some(p) = &shot.sky {
            (image, size, grid) = p.pack(shared);
        }
        // Ein Foto liegt schon in der Größe des Bildes vor.
        let photo = image.len();
        if let Some(p) = &self.photo {
            let (w, h) = (self.w, self.h);
            image.par_extend((0..w * h).into_par_iter().map(|i| shared(p.at((i % w) as f64 + 0.5, (i / w) as f64 + 0.5, w as f64, h as f64))));
        }
        let cam = &self.cam;
        let ([right, high, toward], k) = (cam.axes(), cam.span / self.h as f64);
        let mid = f3(sub(cam.target, st.tree.mid));
        let sharp = f3(sub(shot.lens.focus.unwrap_or(cam.target), st.tree.mid));
        let sun = st.sunlight();
        let flags = u32::from(cam.persp) | u32::from(st.floor.is_some()) << 1 | u32::from(shot.transparent) << 2 | u32::from(self.back.is_some()) << 3 | u32::from(self.photo.is_some()) << 4 | u32::from(shot.sky.is_some()) << 5 | u32::from(self.catches()) << 6;
        let back = shot.back.map_or([0.62; 3], |b| linear(b.map(|v| v as f32 / 255.0)));
        let v = |v: F3, w: f32| [v[0], v[1], v[2], w].map(f32::to_bits);
        let look = [
            v(f3(mul(right, k)), self.w as f32),
            v(f3(mul(high, k)), self.h as f32),
            v(f3(toward), (cam.span * if cam.persp { shot.lens.far() } else { 50.0 }) as f32),
            v(mid, self.wide() as f32),
            v(sharp, (cam.span * 0.02) as f32),
            v(st.sun, shot.soft.clamp(0.0, 1.0) * 0.35),
            v(sun, if shot.power > 0.0 { 1.0 } else { 0.0 }),
            v([st.turn[0], st.turn[1], shot.glow.max(0.0)], shot.bright),
            v(back, self.open),
            v([st.floor.unwrap_or(0.0), shot.mirror.clamp(0.0, 1.0), self.fade()], st.eps()),
            [flags, shot.env as u32, st.bulbs.len() as u32, bulbs as u32],
            [size[0], size[1], grid[0], grid[1]],
            [photo as u32, st.tree.nodes.len() as u32, 0, 0],
        ]
        .concat();
        Some(Pack { nodes, tris, data, image, look })
    }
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
    fn group() -> (Vec<Part>, Camera) {
        let parts = vec![
            part(primitive(Prim::Box, [30.0, 30.0, 20.0], &Frame::XY, 1).unwrap(), [0.7; 3]),
            Part { item: Item::new(Arc::new(primitive(Prim::Sphere, [22.0, 0.0, 0.0], &Frame { o: [30.0, -12.0, 11.0], ..Frame::XY }, 2).unwrap()), [0.9, 0.7, 0.3]), finish: Finish { gloss: 0.8, metal: true, clear: 0.0 } },
            part(primitive(Prim::Torus, [30.0, 8.0, 0.0], &Frame { o: [-35.0, -12.0, 4.0], ..Frame::XY }, 3).unwrap(), [0.8, 0.1, 0.1]),
        ];
        let mut b = Bounds::default();
        parts.iter().for_each(|p| b.join(&p.item.solid.bounds()));
        let mut cam = Camera::default();
        cam.fit(&b, 4.0 / 3.0);
        (parts, cam)
    }
    /// Mittlere Abweichung zweier Bilder je Farbwert.
    fn apart(a: &[u8], b: &[u8]) -> f64 {
        a.iter().zip(b).map(|(a, b)| f64::from(a.abs_diff(*b))).sum::<f64>() / a.len() as f64
    }
    #[test]
    fn smoothing_comes_close_to_a_long_exposure() {
        let (parts, cam) = group();
        let shot = |rays, clean| Shot { w: 200, h: 150, rays, clean, env: Env::Dark, ..Default::default() };
        let take = |rays, clean| render(&parts, &cam, &shot(rays, clean), &|_| true).unwrap();
        let (long, raw, clean) = (take(1200, 0.0), take(12, 0.0), take(12, 0.6));
        let (a, b) = (apart(&raw, &long), apart(&clean, &long));
        assert!(b < a * 0.55, "roh {a}, geglättet {b}");
        // Lange belichtet darf das Glätten kaum noch etwas ändern.
        assert!(apart(&take(1200, 0.6), &long) < 0.6);
        // In Schritten belichtet wird das Bild genauso gut.
        let s = shot(12, 0.6);
        let job = Job::new(&parts, &cam, &s);
        let mut f = Film::new(200, 150, false);
        assert!(job.expose(&mut f, 5, &|_| true) && job.expose(&mut f, 7, &|_| true));
        assert!(apart(&job.develop(&f), &long) < b * 1.15);
    }
    #[test]
    fn plates_add_up_to_the_picture() {
        let (parts, cam) = group();
        for place in [None, Some(crate::scene::Place::Table)] {
            let shot = Shot { w: 200, h: 150, rays: 64, scene: Scene { place, ..Default::default() }, ..Default::default() };
            let job = Job::new(&parts, &cam, &shot);
            let mut f = Film::new(200, 150, true);
            job.expose(&mut f, 64, &|_| true);
            let bare = job.bare().map(|s| { let j = Job::new(&[], &cam, &s); let mut f = Film::new(200, 150, false); j.expose(&mut f, 64, &|_| true); f });
            assert_eq!(bare.is_some(), place.is_some());
            let (p, all) = (job.plates(&f, bare.as_ref()), job.develop(&f));
            let back = p.back.as_ref().unwrap();
            // Von hinten nach vorn übereinandergelegt, der Glanz addiert.
            let sum: Vec<u8> = (0..200 * 150)
                .flat_map(|i| {
                    let mut c = [0, 1, 2].map(|k| f64::from(back[i * 4 + k]));
                    for l in [&p.shadow, &p.mirror, &p.color] {
                        let a = f64::from(l[i * 4 + 3]) / 255.0;
                        (0..3).for_each(|k| c[k] = c[k] * (1.0 - a) + f64::from(l[i * 4 + k]) * a);
                    }
                    let a = f64::from(p.shine[i * 4 + 3]) / 255.0;
                    (0..3).for_each(|k| c[k] = (c[k] + f64::from(p.shine[i * 4 + k]) * a).min(255.0));
                    [c[0] as u8, c[1] as u8, c[2] as u8, 255]
                })
                .collect();
            let d = apart(&sum, &all);
            assert!(d < 4.0, "{place:?}: {d}");
            // Jeder Körper hat seine Maske, und nah ist heller als fern.
            assert_eq!(p.masks.len(), 3);
            assert!(p.masks.iter().all(|m| m.iter().filter(|v| **v > 200).count() > 300));
            let deep = |m: &[u8]| { let v: Vec<f64> = (0..m.len()).filter(|i| m[*i] == 255).map(|i| f64::from(p.depth[i * 4])).collect(); v.iter().sum::<f64>() / v.len() as f64 };
            let far = |i: usize| cam.project(parts[i].item.solid.bounds().center(), 200.0, 150.0).unwrap().1;
            let (mut a, mut b) = ((far(0), deep(&p.masks[0])), (far(1), deep(&p.masks[1])));
            if a.0 < b.0 {
                std::mem::swap(&mut a, &mut b);
            }
            assert!(a.1 > b.1, "Tiefe: {a:?} {b:?}");
        }
    }
}
