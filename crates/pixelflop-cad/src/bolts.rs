//! Schraubenverbindungen: übereinander liegende Löcher finden und Schraube, Scheiben und Mutter dazu vorschlagen.
//!
//! Gesucht wird an der Form, nicht an den Schritten. So klappt es auch mit eingelesenen Teilen und über Bauteile hinweg.

use crate::expr::Num;
use crate::inspect::overlap;
use crate::math::*;
use crate::model::{Kind, Model, State};
use crate::parts::{Item, METRIC, Metric, Stock, holds};
use crate::refs::{BodyId, FaceRef, PlaneRef};
use crate::solid::{Solid, Surf, ray_tri};
use std::collections::BTreeMap;

/// Handelsübliche Längen.
const LENGTHS: [f64; 31] = [3.0, 4.0, 5.0, 6.0, 8.0, 10.0, 12.0, 14.0, 16.0, 20.0, 25.0, 30.0, 35.0, 40.0, 45.0, 50.0, 55.0, 60.0, 65.0, 70.0, 75.0, 80.0, 90.0, 100.0, 110.0, 120.0, 130.0, 140.0, 150.0, 180.0, 200.0];
/// So weit dürfen Achsen und Stirnseiten auseinander liegen.
const OFF: f64 = 0.35;
/// Größtes Loch, das noch zu einer Schraube gehört.
const MOST: f64 = 13.0;

/// Ein Ende eines Lochs: Senkung mit ihrem Radius oder Kegel mit Steigung und Radius an der Öffnung.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Rim {
    step: Option<f64>,
    cone: Option<(f64, f64)>,
    /// Das Loch hört im Körper auf.
    shut: bool,
}
/// Loch in einem Körper; Längen zählen auf der gemeinsamen Achse.
#[derive(Clone, Debug, PartialEq)]
struct Layer {
    body: BodyId,
    /// Ganzes Loch und sein engster Teil.
    all: [f64; 2],
    slim: [f64; 2],
    d: f64,
    /// Außenmaß des Gewindes, falls eines geschnitten ist.
    thread: Option<f64>,
    rim: [Rim; 2],
}
/// Löcher mehrerer Körper hintereinander auf einer Achse.
#[derive(Clone, Debug, PartialEq)]
pub struct Stack {
    pub o: V3,
    pub a: V3,
    layers: Vec<Layer>,
    /// Größter Versatz der Achsen.
    pub off: f64,
}
impl Stack {
    pub fn bodies(&self) -> Vec<BodyId> {
        let mut v: Vec<BodyId> = vec![];
        self.layers.iter().for_each(|l| if !v.contains(&l.body) { v.push(l.body) });
        v
    }
    /// Kleinster Durchmesser.
    pub fn d(&self) -> f64 {
        self.layers.iter().map(|l| l.d).fold(f64::INFINITY, f64::min)
    }
    pub fn center(&self) -> V3 {
        mad(self.o, self.a, (self.layers[0].all[0] + self.layers[self.layers.len() - 1].all[1]) / 2.0)
    }
}

struct Bore {
    o: V3,
    a: V3,
    l: Layer,
}
struct Bit {
    o: V3,
    a: V3,
    at: [f64; 2],
    r: [f64; 2],
}
/// Achsen einheitlich ausrichten, damit gleiche Löcher gleich aussehen.
fn aim(a: V3) -> V3 {
    let k = [2, 0, 1].into_iter().find(|k| a[*k].abs() > 1e-6).unwrap_or(2);
    if a[k] < 0.0 { mul(a, -1.0) } else { a }
}
fn coax(o: V3, a: V3, p: V3, b: V3) -> Option<f64> {
    let v = sub(p, o);
    let d = len(sub(v, mul(a, dot(v, a))));
    (dot(a, b).abs() > 0.9998 && d <= OFF).then_some(d)
}
/// Alle runden Löcher eines Körpers.
fn bores(id: BodyId, s: &Solid) -> Vec<Bore> {
    let mut of: Vec<Vec<usize>> = vec![vec![]; s.faces.len()];
    s.of.iter().enumerate().for_each(|(i, f)| of[*f as usize].push(i));
    let mut bits: Vec<(Bit, bool, Vec<f64>)> = vec![];
    for (f, tris) in of.iter().enumerate().filter(|f| !f.1.is_empty()) {
        let (o, a, round) = match s.faces[f].surf {
            Surf::Cylinder { o, a, r } if r <= MOST => (o, a, Some(r)),
            Surf::Cone { o, a, .. } => (o, a, None),
            _ => continue,
        };
        let a = aim(unit(a));
        let o = mad(o, a, -dot(o, a));
        let t = s.tri(tris[0]);
        let c = mul(add(add(t[0], t[1]), t[2]), 1.0 / 3.0);
        let out = sub(sub(c, o), mul(a, dot(sub(c, o), a)));
        if dot(s.tri_normal(tris[0]), out) >= 0.0 {
            continue;
        }
        let base = Frame::on(o, a);
        let (mut at, mut r, mut turn) = ([f64::INFINITY, f64::NEG_INFINITY], [0.0; 2], vec![]);
        for p in tris.iter().flat_map(|i| s.tri(*i)) {
            let (h, q) = (dot(sub(p, o), a), base.to2(p));
            if h < at[0] {
                (at[0], r[0]) = (h, round.unwrap_or(q[0].hypot(q[1])));
            }
            if h > at[1] {
                (at[1], r[1]) = (h, round.unwrap_or(q[0].hypot(q[1])));
            }
            if q[0].hypot(q[1]) > 1e-6 {
                turn.push(angle2(q));
            }
        }
        // Halbe Zylinder derselben Bohrung zusammenlegen.
        let near = |x: f64, y: f64| (x - y).abs() < 1e-3;
        match bits.iter_mut().find(|b| b.1 == round.is_some() && coax(b.0.o, b.0.a, o, a).is_some_and(|d| d < 1e-3) && near(b.0.r[0], r[0]) && near(b.0.r[1], r[1]) && b.0.at[0] < at[1] + 1e-3 && at[0] < b.0.at[1] + 1e-3) {
            Some(b) => {
                b.0.at = [b.0.at[0].min(at[0]), b.0.at[1].max(at[1])];
                b.2.extend(turn);
            }
            None => bits.push((Bit { o, a, at, r }, round.is_some(), turn)),
        }
    }
    // Nur was rundum geht, ist ein Loch und keine Hohlkehle.
    let around = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        let wrap = v.first().zip(v.last()).map_or(TAU, |(a, b)| a + TAU - b);
        v.windows(2).map(|w| w[1] - w[0]).fold(wrap, f64::max) < 1.7
    };
    bits.retain_mut(|b| around(&mut b.2));
    bits.sort_by(|x, y| x.0.at[0].total_cmp(&y.0.at[0]));
    let mut chains: Vec<Vec<(Bit, bool)>> = vec![];
    for (b, round, _) in bits {
        let fits = |c: &&mut Vec<(Bit, bool)>| coax(c[0].0.o, c[0].0.a, b.o, b.a).is_some_and(|d| d < 0.01) && c.iter().any(|x| (x.0.at[1] - b.at[0]).abs() < 0.05);
        match chains.iter_mut().find(fits) {
            Some(c) => c.push((b, round)),
            None => chains.push(vec![(b, round)]),
        }
    }
    let mut out = vec![];
    for c in chains {
        let Some(slim) = c.iter().filter(|x| x.1).map(|x| &x.0).min_by(|x, y| x.r[0].total_cmp(&y.r[0])) else { continue };
        let all = [c.iter().map(|x| x.0.at[0]).fold(f64::INFINITY, f64::min), c.iter().map(|x| x.0.at[1]).fold(f64::NEG_INFINITY, f64::max)];
        let rim = [0, 1].map(|k| {
            let side: Vec<&(Bit, bool)> = c.iter().filter(|x| if k == 0 { x.0.at[1] <= slim.at[0] + 0.05 } else { x.0.at[0] >= slim.at[1] - 0.05 }).collect();
            let step = side.iter().filter(|x| x.1).map(|x| x.0.r[0]).filter(|r| *r > slim.r[0] + 0.2).reduce(f64::min);
            let cone = side.iter().filter(|x| !x.1 && x.0.r[k] > x.0.r[1 - k]).map(|x| ((x.0.r[1] - x.0.r[0]).abs() / (x.0.at[1] - x.0.at[0]).max(1e-6), x.0.r[k])).next();
            let shut = holds(s, mad(slim.o, slim.a, if k == 0 { all[0] - 0.05 } else { all[1] + 0.05 }));
            Rim { step, cone, shut }
        });
        out.push(Bore { o: slim.o, a: slim.a, l: Layer { body: id, all, slim: slim.at, d: slim.r[0] * 2.0, thread: None, rim } });
    }
    out
}
/// Tastet einen Körper rund um die Achse ab: kleinster und größter Radius, wenn dort ein Loch ist.
fn feel(s: &Solid, o: V3, f: &Frame) -> Option<[f64; 2]> {
    const N: usize = 24;
    let mut r = [f64::INFINITY, 0.0_f64];
    for i in 0..N {
        let p = polar([0.0; 2], 1.0, TAU * (i as f64 + 0.37) / N as f64);
        let d = add(mul(f.x, p[0]), mul(f.y, p[1]));
        let hit = (0..s.tris.len()).filter_map(|i| ray_tri(o, d, s.tri(i)).filter(|k| *k > 1e-6).map(|k| (k, dot(s.tri_normal(i), d)))).min_by(|a, b| a.0.total_cmp(&b.0))?;
        // Von innen gegen eine Wand heißt: Der Punkt steckt im Material.
        if hit.1 >= 0.0 || hit.0 > MOST {
            return None;
        }
        r = [r[0].min(hit.0), r[1].max(hit.0)];
    }
    (r[1] < r[0] * 1.35 + 0.1).then_some(r)
}
/// Loch ohne glatte Wand, das bei `from` beginnt: Gewinde oder eingelesene Netze.
fn probe(id: BodyId, s: &Solid, o: V3, a: V3, from: f64, dir: f64) -> Option<Layer> {
    let b = s.bounds();
    let start = mad(o, a, from + dir * 0.05);
    if !(0..3).all(|k| start[k] > b.min[k] - MOST && start[k] < b.max[k] + MOST) {
        return None;
    }
    let f = Frame::on(o, a);
    let (mut r, mut h) = ([f64::INFINITY, 0.0_f64], 0.0);
    while h < 200.0 {
        let Some(x) = feel(s, mad(o, a, from + dir * (h + 0.3)), &f) else { break };
        r = [r[0].min(x[0]), r[1].max(x[1])];
        h += 0.4;
    }
    if h < 1.0 {
        return None;
    }
    let end = from + dir * (h + 0.1);
    let shut = holds(s, mad(o, a, end + dir * 0.6));
    let span = [from.min(end), from.max(end)];
    let mut rim = [Rim::default(); 2];
    rim[usize::from(dir > 0.0)].shut = shut;
    let deep = r[1] - r[0] > 0.12;
    Some(Layer { body: id, all: span, slim: span, d: r[0] * 2.0, thread: deep.then_some(r[1] * 2.0), rim })
}
/// Alle Stellen, an denen Löcher von mindestens zwei Körpern aneinander anschließen und noch nichts darin steckt.
pub fn find(st: &State, skip: &dyn Fn(BodyId) -> bool) -> Vec<Stack> {
    let bodies: Vec<_> = st.bodies.iter().filter(|b| !skip(b.id)).collect();
    let mut left: Vec<Bore> = bodies.iter().flat_map(|b| bores(b.id, &b.solid)).collect();
    let mut out = vec![];
    while let Some(first) = left.pop() {
        let (o, a) = (first.o, first.a);
        let mut row = vec![(first.l, 0.0)];
        let mut i = 0;
        while i < left.len() {
            match coax(o, a, left[i].o, left[i].a) {
                Some(d) => row.push((left.swap_remove(i).l, d)),
                None => i += 1,
            }
        }
        row.sort_by(|x, y| x.0.all[0].total_cmp(&y.0.all[0]).then(y.0.all[1].total_cmp(&x.0.all[1])));
        let mut runs: Vec<Vec<(Layer, f64)>> = vec![];
        for l in row {
            match runs.last_mut() {
                Some(r) if l.0.all[0] <= r[r.len() - 1].0.all[1] + OFF => {
                    let last = &mut r.last_mut().unwrap().0;
                    // Buchse in einer Bohrung: Das engere Loch zählt.
                    if l.0.all[1] <= last.all[1] + 0.1 { last.d = last.d.min(l.0.d) } else { r.push(l) }
                }
                _ => runs.push(vec![l]),
            }
        }
        for mut r in runs {
            for dir in [-1.0, 1.0] {
                let k = if dir > 0.0 { r.len() - 1 } else { 0 };
                let (end, open) = if dir > 0.0 { (r[k].0.all[1], !r[k].0.rim[1].shut) } else { (r[k].0.all[0], !r[k].0.rim[0].shut) };
                let on = r[k].0.body;
                if let Some(l) = bodies.iter().filter(|b| open && b.id != on).find_map(|b| probe(b.id, &b.solid, o, a, end, dir)) {
                    r.insert(if dir > 0.0 { r.len() } else { 0 }, (l, 0.0));
                }
            }
            let off = r.iter().map(|l| l.1).fold(0.0, f64::max);
            let s = Stack { o, a, layers: r.into_iter().map(|l| l.0).collect(), off };
            let full = |p: V3| bodies.iter().any(|b| b.solid.bounds().touches(&Bounds { min: p, max: p }, 0.1) && holds(&b.solid, p));
            if s.bodies().len() > 1 && !s.layers.iter().any(|l| full(mad(o, a, (l.slim[0] + l.slim[1]) / 2.0))) {
                out.push(s);
            }
        }
    }
    let key = |s: &Stack| s.center().map(|v| (v * 100.0).round() as i64);
    out.sort_by_key(|s| { let k = key(s); (-k[2], k[1], k[0]) });
    out
}

/// Was die Schraube hält.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    Nut,
    /// Gewinde oder Kernloch im letzten Teil.
    Thread,
    /// Einpressmutter im letzten Teil.
    Insert,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wish {
    /// Kopfform, wo keine Senkung sie vorgibt.
    pub head: Stock,
    pub washers: bool,
}
impl Default for Wish {
    fn default() -> Self {
        Wish { head: Stock::Socket, washers: true }
    }
}
/// Ein Teil der Verbindung; `f` steht auf der Auflage, z zeigt in das Material.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub kind: Stock,
    pub f: Frame,
    /// Abstand zur Auflage, etwa für eine Scheibe darunter.
    pub lift: f64,
    pub body: BodyId,
    /// Die Drehung um die Achse zählt, weil eine Tasche sie vorgibt.
    set: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Bolt {
    pub size: &'static str,
    pub head: Stock,
    pub len: f64,
    /// Dicke der verschraubten Teile.
    pub grip: f64,
    pub hold: Hold,
    pub pieces: Vec<Piece>,
    /// Keine lieferbare Länge greift weit genug.
    pub short: bool,
    /// Kopf oder Mutter stoßen an ein Teil.
    pub tight: bool,
}
impl Bolt {
    pub fn washers(&self) -> usize {
        self.pieces.iter().filter(|p| p.kind == Stock::Washer).count()
    }
}
fn pick(far: &Layer, rest: f64, off: f64) -> Option<(&'static Metric, Hold)> {
    let clear = |m: &Metric, d: f64, most: f64| d - off >= m.d + 0.1 && d <= m.free * most;
    let all = METRIC.iter().rev();
    if let Some(t) = far.thread {
        return all.filter(|m| (t - m.d).abs() < 0.45 && clear(m, rest, 1.5)).min_by(|x, y| (t - x.d).abs().total_cmp(&(t - y.d).abs())).map(|m| (m, Hold::Thread));
    }
    if let Some(m) = all.clone().find(|m| far.d > m.d - 1.35 * m.pitch && far.d < m.d + 0.05 && clear(m, rest, 1.25)) {
        return Some((m, Hold::Thread));
    }
    if let Some(m) = all.clone().find(|m| m.insert.is_some_and(|i| (far.d - i[2]).abs() < 0.2 && far.d > rest + 0.2) && clear(m, rest, 1.25)) {
        return Some((m, Hold::Insert));
    }
    let d = far.d.min(rest);
    let shut = far.rim.iter().any(|r| r.shut);
    all.clone().find(|m| !shut && clear(m, d, 1.3)).map(|m| (m, Hold::Nut))
}
/// Passende Teile für eine Stelle, vom Kopf her gedacht. `None`, wenn keine Schraube passt.
pub fn suit(s: &Stack, wish: Wish, st: &State) -> Option<Bolt> {
    // Beide Richtungen versuchen: Gewinde und Senkungen geben vor, wo der Kopf sitzt, sonst liegt er oben.
    let mut best: Option<(i32, Bolt)> = None;
    for down in [true, false] {
        let mut l = s.layers.clone();
        let mut dir = s.a;
        if down {
            dir = mul(dir, -1.0);
            l.reverse();
            for l in &mut l {
                for v in [&mut l.all, &mut l.slim] {
                    *v = [-v[1], -v[0]];
                }
                l.rim.reverse();
            }
        }
        let (near, far) = (&l[0], &l[l.len() - 1]);
        if near.rim[0].shut || l[..l.len() - 1].iter().any(|l| l.rim.iter().any(|r| r.shut)) {
            continue;
        }
        let rest = l[..l.len() - 1].iter().map(|l| l.d).fold(f64::INFINITY, f64::min);
        let Some((m, hold)) = pick(far, rest, s.off) else { continue };
        let Some(b) = build(s.o, dir, &l, m, hold, wish, st) else { continue };
        let rank = i32::from(hold != Hold::Nut) * 4 + i32::from(near.rim[0].cone.is_some_and(|c| c.1 > m.d * 0.8) || near.rim[0].step.is_some()) * 2 - i32::from(b.tight) * 3 - i32::from(b.short);
        if best.as_ref().is_none_or(|x| rank > x.0) {
            best = Some((rank, b));
        }
    }
    best.map(|b| b.1)
}
fn build(o: V3, dir: V3, l: &[Layer], m: &'static Metric, hold: Hold, wish: Wish, st: &State) -> Option<Bolt> {
    let (near, far) = (&l[0], &l[l.len() - 1]);
    let sink = near.rim[0].cone.is_some_and(|(k, r)| (0.75..1.35).contains(&k) && r >= m.flat[0] * 0.42) && near.rim[0].step.is_none();
    let head = if sink { Stock::Flat } else if wish.head == Stock::Hex { Stock::Hex } else { Stock::Socket };
    let half = if head == Stock::Hex { m.hex[0] / 3f64.sqrt() } else { m.socket[0] / 2.0 };
    let seat = |rim: &Rim, slim: f64, all: f64, need: f64| if rim.step.is_some_and(|r| r >= need + 0.05) { slim } else { all };
    let s0 = if sink { near.all[0] } else { seat(&near.rim[0], near.slim[0], near.all[0], half) };
    let s1 = match hold {
        Hold::Nut => seat(&far.rim[1], far.slim[1], far.all[1], m.hex[0] / 3f64.sqrt()),
        _ => far.all[0],
    };
    let frame = |s: f64, n: V3| Frame::on(mad(o, dir, s), n);
    let back = mul(dir, -1.0);
    let part = |kind, len| Item { kind, size: m.name, len, sunk: false, thread: false, play: 0.0 };
    let hits = |kind, f: &Frame, len: f64, lift: f64| {
        // Ein Hauch Luft, damit bloßes Aufliegen nicht zählt.
        part(kind, len).solid(&f.shifted(-lift - 0.01), 0).is_ok_and(|p| st.bodies.iter().any(|b| overlap(&p, &b.solid) > 0.02))
    };
    let mut pieces = vec![];
    let top = frame(s0, dir);
    let mut lift = [0.0; 2];
    if wish.washers && !sink && !hits(Stock::Washer, &top, 0.0, 0.0) {
        lift[0] = m.washer[2];
        pieces.push(Piece { kind: Stock::Washer, f: top, lift: 0.0, body: near.body, set: false });
    }
    let mut under = frame(s1, back);
    let mut set = false;
    if hold == Hold::Nut {
        // In einer Sechskanttasche liegt die Mutter wie die Tasche.
        if let Some(n) = st.body(far.body).ok().and_then(|b| pocket(&b.solid, mad(o, dir, s1), dir, m.hex[0] / 2.0)) {
            let y = unit(cross(back, n));
            let (c, s) = ((PI / 6.0).cos(), (PI / 6.0).sin());
            under.x = unit(add(mul(n, c), mul(y, s)));
            under.y = cross(back, under.x);
            set = true;
        }
        if wish.washers && !set && !hits(Stock::Washer, &under, 0.0, 0.0) {
            lift[1] = m.washer[2];
            pieces.push(Piece { kind: Stock::Washer, f: under, lift: 0.0, body: far.body, set });
        }
    }
    let before = lift[0] + s1 - s0;
    let (len, short) = match hold {
        Hold::Nut => {
            let need = before + lift[1] + m.hex[2] + m.pitch;
            LENGTHS.iter().find(|l| **l >= need - 1e-6).map(|l| (*l, false))?
        }
        _ => {
            let room = far.slim[1] - far.all[0];
            let most = if far.rim[1].shut { room - 0.5 } else { room + 2.0 * m.pitch };
            let grab = match (hold, m.insert) { (Hold::Insert, Some(i)) => i[1] + 1.0, _ => 2.5 * m.d };
            let len = *LENGTHS.iter().rev().find(|l| **l <= before + most.min(grab) + 1e-6)?;
            let least = match (hold, m.insert) { (Hold::Insert, Some(i)) => i[1] * 0.6, _ => m.d };
            if len <= before {
                return None;
            }
            (len, len < before + least)
        }
    };
    let mut tight = hits(head, &top, len, lift[0]) && hold == Hold::Nut;
    if hold != Hold::Nut {
        // Der Schaft steckt mit Absicht im Kernloch, hier zählt nur der Kopf.
        let stub = (s1 - s0 + lift[0]).max(1.0);
        tight = hits(head, &top, stub, lift[0]);
    }
    pieces.push(Piece { kind: head, f: top, lift: lift[0], body: near.body, set: false });
    match hold {
        Hold::Nut => {
            tight |= hits(Stock::Nut, &under, 0.0, lift[1]);
            pieces.push(Piece { kind: Stock::Nut, f: under, lift: lift[1], body: far.body, set });
        }
        Hold::Insert => pieces.push(Piece { kind: Stock::Insert, f: frame(s1, dir), lift: 0.0, body: far.body, set: false }),
        Hold::Thread => {}
    }
    Some(Bolt { size: m.name, head, len, grip: s1 - s0, hold, pieces, short, tight })
}
/// Normale einer Wand neben der Achse, die eine Mutter mit halber Schlüsselweite `w` festhält.
fn pocket(s: &Solid, p: V3, dir: V3, w: f64) -> Option<V3> {
    let q = mad(p, dir, 0.4);
    let walls = |f: u32| match s.faces[f as usize].surf {
        Surf::Plane { n, d } if dot(n, dir).abs() < 1e-3 && (w - 0.05..w + 0.5).contains(&(dot(n, q) - d)) => Some(n),
        _ => None,
    };
    let v: Vec<V3> = (0..s.faces.len() as u32).filter(|f| walls(*f).is_some() && s.face_dist(*f, q) < w + 0.6).filter_map(walls).collect();
    v.iter().find(|n| v.iter().any(|x| dot(**n, *x) < -0.99) || v.len() > 2).copied()
}

/// Ein Schritt je gleicher Teile auf einer Ebene, dazu das Bauteil, mit dem sie sich bewegen.
/// `maps` bringt Bauteile aus der gezeichneten Lage an ihren Platz.
pub fn steps(m: &Model, st: &State, maps: &BTreeMap<u32, Map>, bolts: &[Bolt], thread: bool) -> Vec<(Kind, Option<u32>)> {
    struct Group {
        kind: Stock,
        size: &'static str,
        len: f64,
        lift: f64,
        comp: Option<u32>,
        on: PlaneRef,
        f: Frame,
        set: bool,
        at: Vec<V2>,
    }
    let mut list: Vec<Group> = vec![];
    for b in bolts {
        // Alles hängt an dem Teil unter dem Kopf. Kopien haben keine eigenen Körper, dort bleibt es frei stehen.
        let own = |x: BodyId| m.asm.owner(x).filter(|_| m.asm.source(x) == x);
        let copied = |x: BodyId| m.asm.source(x) != x;
        let first = b.pieces.iter().map(|p| p.body).find(|x| !copied(*x));
        let comp = first.and_then(own);
        let map = comp.and_then(|c| maps.get(&c)).copied().unwrap_or(Map::ONE).back();
        for p in &b.pieces {
            // Die Ebene zeigt aus dem Material heraus.
            let f = Frame { o: map.at(p.f.o), x: map.dir(p.f.x), y: mul(map.dir(p.f.y), -1.0) };
            let same = !copied(p.body) && own(p.body) == comp;
            let on = same.then(|| rest(st, p.body, &f)).flatten().filter(|_| !p.set);
            let (on, f) = match on.and_then(|r| Some((PlaneRef::Face(r), st.plane(&PlaneRef::Face(r)).ok()?))) {
                Some(x) => x,
                None => (PlaneRef::Free(f), f),
            };
            let len = if p.kind.screw() { b.len } else { 10.0 };
            let at = f.to2(map.at(p.f.o)).map(|v| (v * 1e4).round() / 1e4);
            let twin = |g: &&mut Group| {
                let flush = dot(g.f.n(), f.n()) > 0.99999 && g.f.height(f.o).abs() < 1e-4;
                let host = match (&g.on, &on) { (PlaneRef::Face(a), PlaneRef::Face(b)) => a.body == b.body, (PlaneRef::Free(_), PlaneRef::Free(_)) => !p.set && !g.set, _ => false };
                g.kind == p.kind && g.size == b.size && g.len == len && g.lift == p.lift && g.comp == comp && flush && host
            };
            match list.iter_mut().find(twin) {
                Some(g) => g.at.push(g.f.to2(map.at(p.f.o)).map(|v| (v * 1e4).round() / 1e4)),
                None => list.push(Group { kind: p.kind, size: b.size, len, lift: p.lift, comp, on, f, set: p.set, at: vec![at] }),
            }
        }
    }
    let num = |v: f64| Num::from(v);
    list.into_iter()
        .map(|g| {
            let spots = crate::model::Spots::On { plane: g.on, at: g.at.iter().map(|p| p.map(num)).collect() };
            let sunk = g.kind == Stock::Insert;
            (Kind::Part { spots, kind: g.kind, size: g.size.into(), len: num(g.len), sunk, thread: thread && (g.kind.screw() || g.kind == Stock::Nut), bore: false, show: true, play: num(0.0), flip: false, lift: num(g.lift), targets: vec![] }, g.comp)
        })
        .collect()
}
/// Ebene Fläche des Körpers, auf der das Teil sitzt.
fn rest(st: &State, body: BodyId, f: &Frame) -> Option<FaceRef> {
    let s = &st.body(body).ok()?.solid;
    let hit = (0..s.faces.len() as u32).filter(|i| matches!(s.faces[*i as usize].surf, Surf::Plane { n, d } if dot(n, f.n()) > 0.99999 && (dot(n, f.o) - d).abs() < 1e-3)).map(|i| (s.face_dist(i, f.o), i)).min_by(|a, b| a.0.total_cmp(&b.0))?;
    (hit.0 < MOST).then(|| FaceRef::to(body, s, hit.1)).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::make::Prim;
    use crate::model::{Design, HoleKind, Spots};

    fn plate(d: &mut Design, z: f64, h: f64) -> BodyId {
        let id = d.add("", Kind::Primitive { shape: Prim::Box, on: PlaneRef::Xy, at: [0.0, 0.0, z].map(Into::into), size: [60.0, 40.0, h].map(Into::into), turn: 0.0.into(), op: Default::default(), targets: vec![] }).unwrap();
        BodyId(id, 0)
    }
    fn drill(d: &mut Design, b: BodyId, z: f64, w: f64, deep: Option<f64>, kind: HoleKind, thread: Option<f64>) {
        let spots = Spots::On { plane: PlaneRef::Free(Frame::on([0.0, 0.0, z], [0.0, 0.0, 1.0])), at: vec![[(-20.0).into(), 0.0.into()], [20.0.into(), 0.0.into()]] };
        d.add("", Kind::Hole { spots, d: w.into(), depth: deep.map(Into::into), flat: false, kind, thread: thread.map(Into::into), play: 0.0.into(), flip: false, targets: vec![b] }).unwrap();
    }
    fn all(d: &Design, w: Wish) -> Vec<Bolt> {
        let st = d.state();
        find(&st, &|_| false).iter().filter_map(|s| suit(s, w, &st)).collect()
    }
    #[test]
    fn plates_get_screw_washers_and_nut() {
        let mut d = Design::default();
        let (a, b) = (plate(&mut d, 0.0, 6.0), plate(&mut d, 6.0, 8.0));
        drill(&mut d, a, 6.0, 4.5, None, HoleKind::Simple, None);
        assert!(find(&d.state(), &|_| false).is_empty());
        drill(&mut d, b, 14.0, 4.5, None, HoleKind::Simple, None);
        let v = all(&d, Wish::default());
        assert_eq!(v.len(), 2, "{v:?}");
        let x = &v[0];
        assert_eq!((x.size, x.head, x.hold, x.washers()), ("M4", Stock::Socket, Hold::Nut, 2));
        // 14 mm Teile, zwei Scheiben, Mutter und ein Gang: 19,5 mm.
        assert!((x.grip - 14.0).abs() < 1e-6 && x.len == 20.0 && !x.tight && !x.short, "{x:?}");
        // Eingesetzt liegen gleiche Teile in einem Schritt, danach ist nichts mehr offen.
        let list = steps(&d.model, &d.state(), &BTreeMap::new(), &v, false);
        assert_eq!(list.len(), 4);
        for (k, _) in list {
            d.add("", k).unwrap();
        }
        let st = d.state();
        assert_eq!(st.bodies.len(), 2 + 8);
        let mut b = Bounds::default();
        st.bodies.iter().for_each(|x| b.join(&x.solid.bounds()));
        // Kopf mit Scheibe oben, Schraubenende unten.
        assert!((b.max[2] - 18.8).abs() < 1e-6 && (b.min[2] - (14.8 - 20.0)).abs() < 1e-6, "{b:?}");
        for i in 0..st.bodies.len() {
            for j in i + 1..st.bodies.len() {
                // Die glatte Mutter sitzt genau auf dem Schaft.
                let x = overlap(&st.bodies[i].solid, &st.bodies[j].solid);
                assert!(x < 0.3, "{:?} {:?}: {x}", st.bodies[i].id, st.bodies[j].id);
            }
        }
        assert!(find(&st, &|_| false).is_empty());
    }
    #[test]
    fn threads_and_sinks_decide_the_side() {
        // Gewinde oben, Senkung unten: Der Kopf muss nach unten.
        let mut d = Design::default();
        let (a, b) = (plate(&mut d, 0.0, 6.0), plate(&mut d, 6.0, 12.0));
        drill(&mut d, a, 6.0, 5.5, None, HoleKind::Simple, None);
        drill(&mut d, b, 18.0, 4.2, None, HoleKind::Simple, None);
        let v = all(&d, Wish { washers: false, ..Default::default() });
        assert_eq!(v.len(), 2);
        assert_eq!((v[0].size, v[0].hold), ("M5", Hold::Thread));
        assert!(v[0].pieces.len() == 1 && v[0].pieces[0].f.n()[2] > 0.9 && v[0].len == 16.0, "{:?}", v[0]);
        // Echtes Gewinde wird ertastet.
        let mut d = Design::default();
        let (a, b) = (plate(&mut d, 0.0, 12.0), plate(&mut d, 12.0, 5.0));
        drill(&mut d, a, 12.0, 6.0, None, HoleKind::Simple, Some(1.0));
        drill(&mut d, b, 17.0, 6.6, None, HoleKind::Simple, None);
        let v = all(&d, Wish::default());
        assert_eq!(v.len(), 2);
        assert_eq!((v[0].size, v[0].hold, v[0].washers()), ("M6", Hold::Thread, 1), "{:?}", v[0]);
    }
}
