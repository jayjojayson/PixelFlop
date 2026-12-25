//! Rahmen aus Profilen: Querschnitte, Ecken und die Aufteilung auf Stangen.

use crate::Error;
use crate::make::{self, Loop, Region, Trace};
use crate::math::*;
use crate::refs::BodyId;
use crate::solid::{Op, Solid, boolean, hull};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Profile {
    /// Quadrat- und Rechteckrohr.
    #[default]
    Box,
    Tube,
    Angle,
    Channel,
    Beam,
    Tee,
    Bar,
    Rod,
    /// Aluprofil mit einer Nut je Rastermaß.
    Slot,
}
impl Profile {
    pub const ALL: [(Profile, &'static str, &'static str); 9] = [
        (Profile::Box, "Rechteckrohr", "Rectangular tube"),
        (Profile::Tube, "Rundrohr", "Round tube"),
        (Profile::Angle, "Winkel (L)", "Angle (L)"),
        (Profile::Channel, "U-Profil", "Channel (U)"),
        (Profile::Beam, "Doppel-T-Träger", "I-beam"),
        (Profile::Tee, "T-Profil", "Tee"),
        (Profile::Bar, "Flachstab, Kantholz", "Flat bar, timber"),
        (Profile::Rod, "Rundstab", "Round bar"),
        (Profile::Slot, "Aluprofil mit Nuten", "Slotted aluminium profile"),
    ];
    /// Wie viele der Maße Breite, Höhe, Dicke und Flanschdicke gebraucht werden.
    pub fn sizes(self) -> [bool; 4] {
        match self {
            Profile::Box | Profile::Angle => [true, true, true, false],
            Profile::Tube => [true, false, true, false],
            Profile::Channel | Profile::Beam | Profile::Tee => [true; 4],
            Profile::Bar => [true, true, false, false],
            Profile::Rod => [true, false, false, false],
            Profile::Slot => [true, true, true, false],
        }
    }
}
/// Gängige Größen: Bezeichnung, Art, Breite, Höhe, Dicke, Flanschdicke. Walzradien sind nicht enthalten.
pub const PRESETS: &[(&str, Profile, [f64; 4])] = &[
    ("20 × 20 × 2", Profile::Box, [20.0, 20.0, 2.0, 0.0]),
    ("30 × 30 × 2", Profile::Box, [30.0, 30.0, 2.0, 0.0]),
    ("40 × 40 × 3", Profile::Box, [40.0, 40.0, 3.0, 0.0]),
    ("50 × 50 × 3", Profile::Box, [50.0, 50.0, 3.0, 0.0]),
    ("60 × 60 × 4", Profile::Box, [60.0, 60.0, 4.0, 0.0]),
    ("80 × 80 × 4", Profile::Box, [80.0, 80.0, 4.0, 0.0]),
    ("100 × 100 × 5", Profile::Box, [100.0, 100.0, 5.0, 0.0]),
    ("40 × 20 × 2", Profile::Box, [20.0, 40.0, 2.0, 0.0]),
    ("50 × 30 × 3", Profile::Box, [30.0, 50.0, 3.0, 0.0]),
    ("60 × 40 × 3", Profile::Box, [40.0, 60.0, 3.0, 0.0]),
    ("80 × 40 × 3", Profile::Box, [40.0, 80.0, 3.0, 0.0]),
    ("100 × 50 × 4", Profile::Box, [50.0, 100.0, 4.0, 0.0]),
    ("21,3 × 2,6 (½\")", Profile::Tube, [21.3, 21.3, 2.6, 0.0]),
    ("26,9 × 2,6 (¾\")", Profile::Tube, [26.9, 26.9, 2.6, 0.0]),
    ("33,7 × 2,6 (1\")", Profile::Tube, [33.7, 33.7, 2.6, 0.0]),
    ("42,4 × 2,6 (1¼\")", Profile::Tube, [42.4, 42.4, 2.6, 0.0]),
    ("48,3 × 2,6 (1½\")", Profile::Tube, [48.3, 48.3, 2.6, 0.0]),
    ("60,3 × 2,9 (2\")", Profile::Tube, [60.3, 60.3, 2.9, 0.0]),
    ("20 × 20 × 3", Profile::Angle, [20.0, 20.0, 3.0, 0.0]),
    ("30 × 30 × 3", Profile::Angle, [30.0, 30.0, 3.0, 0.0]),
    ("40 × 40 × 4", Profile::Angle, [40.0, 40.0, 4.0, 0.0]),
    ("50 × 50 × 5", Profile::Angle, [50.0, 50.0, 5.0, 0.0]),
    ("60 × 40 × 5", Profile::Angle, [40.0, 60.0, 5.0, 0.0]),
    ("UPN 80", Profile::Channel, [45.0, 80.0, 6.0, 8.0]),
    ("UPN 100", Profile::Channel, [50.0, 100.0, 6.0, 8.5]),
    ("UPN 120", Profile::Channel, [55.0, 120.0, 7.0, 9.0]),
    ("UPN 140", Profile::Channel, [60.0, 140.0, 7.0, 10.0]),
    ("UPN 160", Profile::Channel, [65.0, 160.0, 7.5, 10.5]),
    ("IPE 80", Profile::Beam, [46.0, 80.0, 3.8, 5.2]),
    ("IPE 100", Profile::Beam, [55.0, 100.0, 4.1, 5.7]),
    ("IPE 120", Profile::Beam, [64.0, 120.0, 4.4, 6.3]),
    ("IPE 140", Profile::Beam, [73.0, 140.0, 4.7, 6.9]),
    ("IPE 160", Profile::Beam, [82.0, 160.0, 5.0, 7.4]),
    ("IPE 200", Profile::Beam, [100.0, 200.0, 5.6, 8.5]),
    ("HEA 100", Profile::Beam, [100.0, 96.0, 5.0, 8.0]),
    ("HEA 120", Profile::Beam, [120.0, 114.0, 5.0, 8.0]),
    ("HEA 140", Profile::Beam, [140.0, 133.0, 5.5, 8.5]),
    ("HEA 160", Profile::Beam, [160.0, 152.0, 6.0, 9.0]),
    ("HEA 200", Profile::Beam, [200.0, 190.0, 6.5, 10.0]),
    ("30 × 30 × 4", Profile::Tee, [30.0, 30.0, 4.0, 4.0]),
    ("40 × 40 × 5", Profile::Tee, [40.0, 40.0, 5.0, 5.0]),
    ("50 × 50 × 6", Profile::Tee, [50.0, 50.0, 6.0, 6.0]),
    ("20 × 5", Profile::Bar, [20.0, 5.0, 0.0, 0.0]),
    ("30 × 5", Profile::Bar, [30.0, 5.0, 0.0, 0.0]),
    ("40 × 5", Profile::Bar, [40.0, 5.0, 0.0, 0.0]),
    ("40 × 60", Profile::Bar, [40.0, 60.0, 0.0, 0.0]),
    ("60 × 60", Profile::Bar, [60.0, 60.0, 0.0, 0.0]),
    ("60 × 120", Profile::Bar, [60.0, 120.0, 0.0, 0.0]),
    ("80 × 80", Profile::Bar, [80.0, 80.0, 0.0, 0.0]),
    ("100 × 100", Profile::Bar, [100.0, 100.0, 0.0, 0.0]),
    ("8", Profile::Rod, [8.0, 8.0, 0.0, 0.0]),
    ("10", Profile::Rod, [10.0, 10.0, 0.0, 0.0]),
    ("12", Profile::Rod, [12.0, 12.0, 0.0, 0.0]),
    ("20", Profile::Rod, [20.0, 20.0, 0.0, 0.0]),
    ("20 × 20", Profile::Slot, [20.0, 20.0, 6.0, 0.0]),
    ("20 × 40", Profile::Slot, [20.0, 40.0, 6.0, 0.0]),
    ("30 × 30", Profile::Slot, [30.0, 30.0, 8.0, 0.0]),
    ("40 × 40", Profile::Slot, [40.0, 40.0, 8.0, 0.0]),
    ("40 × 80", Profile::Slot, [40.0, 80.0, 8.0, 0.0]),
];

fn round(r: f64, id: u32) -> Loop {
    let n = segments(r);
    Loop { pts: (0..n).map(|i| polar([0.0; 2], r, TAU * i as f64 / n as f64)).collect(), src: vec![(id, Trace::Arc { c: [0.0; 2], r }); n] }
}
fn rect(w: f64, h: f64, id: u32) -> Loop {
    let mut l = Loop::polygon(vec![[-w / 2.0, -h / 2.0], [w / 2.0, -h / 2.0], [w / 2.0, h / 2.0], [-w / 2.0, h / 2.0]]);
    l.src.iter_mut().for_each(|s| s.0 += id);
    l
}
/// Querschnitt, dessen umschließendes Rechteck um den Nullpunkt liegt.
pub fn section(p: Profile, [w, h, t, f]: [f64; 4]) -> Result<Region, Error> {
    let need = p.sizes();
    if [w, h, t, f].iter().zip(need).any(|(v, n)| n && *v <= 0.0) {
        return Err(Error::Size);
    }
    let (x, y) = (w / 2.0, h / 2.0);
    let poly = |p: Vec<V2>| Region::new(Loop::polygon(p), vec![]);
    let fits = |ok: bool| if ok { Ok(()) } else { Err(Error::Size) };
    Ok(match p {
        Profile::Box => {
            fits(2.0 * t < w.min(h))?;
            Region::new(rect(w, h, 0), vec![rect(w - 2.0 * t, h - 2.0 * t, 4)])
        }
        Profile::Tube => {
            fits(2.0 * t < w)?;
            Region::new(round(x, 0), vec![round(x - t, 1)])
        }
        Profile::Rod => Region::new(round(x, 0), vec![]),
        Profile::Bar => Region::new(rect(w, h, 0), vec![]),
        Profile::Angle => {
            fits(t < w.min(h))?;
            poly(vec![[-x, -y], [x, -y], [x, t - y], [t - x, t - y], [t - x, y], [-x, y]])
        }
        Profile::Channel => {
            fits(t < w && 2.0 * f < h)?;
            poly(vec![[-x, -y], [x, -y], [x, f - y], [t - x, f - y], [t - x, y - f], [x, y - f], [x, y], [-x, y]])
        }
        Profile::Beam => {
            fits(t < w && 2.0 * f < h)?;
            let s = t / 2.0;
            poly(vec![[-x, -y], [x, -y], [x, f - y], [s, f - y], [s, y - f], [x, y - f], [x, y], [-x, y], [-x, y - f], [-s, y - f], [-s, f - y], [-x, f - y]])
        }
        Profile::Tee => {
            fits(t < w && f < h)?;
            let s = t / 2.0;
            poly(vec![[-s, -y], [s, -y], [s, y - f], [x, y - f], [x, y], [-x, y], [-x, y - f], [-s, y - f]])
        }
        Profile::Slot => {
            // Rastermaß ist die kleinere Seite; jede Rasterseite hat eine Nut mit hinterschnittener Kammer.
            let g = w.min(h);
            let (nx, ny) = ((w / g).round().max(1.0), (h / g).round().max(1.0));
            let (gx, gy) = (w / nx, h / ny);
            let (lip, room, deep) = (g * 0.075, g * 0.5, g * 0.29);
            fits(t < room)?;
            let mut p: Vec<V2> = vec![];
            // Eine Seite entlang der Richtung d, n zeigt nach innen.
            let mut edge = |from: V2, d: V2, n: V2, step: f64, count: usize| {
                p.push(from);
                for i in 0..count {
                    let m = add2(from, mul2(d, (i as f64 + 0.5) * step));
                    let q = |a: f64, b: f64| add2(m, add2(mul2(d, a), mul2(n, b)));
                    let k = (room - t) / 2.0;
                    p.extend([q(-t / 2.0, 0.0), q(-t / 2.0, lip), q(-room / 2.0, lip), q(-room / 2.0, (deep - k).max(lip)), q(-t / 2.0, deep), q(t / 2.0, deep), q(room / 2.0, (deep - k).max(lip)), q(room / 2.0, lip), q(t / 2.0, lip), q(t / 2.0, 0.0)]);
                }
            };
            edge([-x, -y], [1.0, 0.0], [0.0, 1.0], gx, nx as usize);
            edge([x, -y], [0.0, 1.0], [-1.0, 0.0], gy, ny as usize);
            edge([x, y], [-1.0, 0.0], [0.0, -1.0], gx, nx as usize);
            edge([-x, y], [0.0, -1.0], [1.0, 0.0], gy, ny as usize);
            p.dedup_by(|a, b| dist2(*a, *b) < 1e-9);
            let r = g * 0.085;
            let holes = (0..nx as usize)
                .flat_map(|i| (0..ny as usize).map(move |j| (i, j)))
                .map(|(i, j)| {
                    let c = [gx * (i as f64 + 0.5) - x, gy * (j as f64 + 0.5) - y];
                    let mut l = round(r, 0);
                    l.pts.iter_mut().for_each(|p| *p = add2(*p, c));
                    l.src.iter_mut().for_each(|s| *s = (500 + (i * 100 + j) as u32, Trace::Arc { c, r }));
                    l
                })
                .collect();
            Region::new(Loop::polygon(p), holes)
        }
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Corner {
    /// Beide Stäbe werden schräg geschnitten.
    #[default]
    Miter,
    /// Ein Stab läuft durch, der andere stößt an.
    Butt,
}
/// Mittellinie eines Stabs.
#[derive(Clone, Debug)]
pub struct Rail {
    pub pts: Vec<V3>,
    /// Richtung, in die die Höhe des Profils zeigen soll.
    pub up: V3,
}
impl Rail {
    fn ends(&self) -> [V3; 2] {
        [self.pts[0], self.pts[self.pts.len() - 1]]
    }
    /// Richtung nach außen an beiden Enden.
    fn out(&self, k: usize) -> V3 {
        let n = self.pts.len();
        if k == 0 { unit(sub(self.pts[0], self.pts[1])) } else { unit(sub(self.pts[n - 1], self.pts[n - 2])) }
    }
    fn straight(&self) -> bool {
        self.pts.len() == 2
    }
    fn len(&self) -> f64 {
        self.pts.windows(2).map(|w| dist(w[0], w[1])).sum()
    }
}
/// Woraus ein Stab besteht.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Stuff {
    /// Eigener Querschnitt aus einer Skizze.
    #[default]
    Own,
    Profile(Profile, [f64; 4]),
    /// Durchmesser und Wandstärke, ohne Wand ein Kabel oder Stab.
    Pipe(f64, f64),
}
impl Stuff {
    /// Maße ohne die Art, etwa „40 × 40 × 3“.
    pub fn size(&self) -> String {
        let list: Vec<f64> = match *self {
            Stuff::Own => vec![],
            Stuff::Profile(p, s) => {
                if let Some(n) = PRESETS.iter().find(|x| x.1 == p && x.2.iter().zip(s).zip(p.sizes()).all(|((a, b), need)| !need || (a - b).abs() < 1e-9)) {
                    return n.0.into();
                }
                s.into_iter().zip(p.sizes()).filter(|x| x.1).map(|x| x.0).collect()
            }
            Stuff::Pipe(d, w) => [d, w].into_iter().filter(|v| *v > 0.0).collect(),
        };
        list.iter().map(|v| crate::expr::show(*v)).collect::<Vec<_>>().join(" × ")
    }
}
/// Ein Teil, das von der Stange kommt: Stab, Rohr oder Kabel.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Member {
    pub stuff: Stuff,
    /// Größte Länge, bei Bögen und Rohren gestreckt.
    pub len: f64,
    /// Abweichung der Schnitte vom rechten Winkel in Grad.
    pub cuts: [f64; 2],
    /// Biegungen eines Rohrs: gerades Stück davor, Verdrehung, Winkel und Radius der Mittellinie.
    pub bends: Vec<[f64; 4]>,
    /// Gerades Stück nach der letzten Biegung.
    pub tail: f64,
}

/// Baut alle Stäbe und schneidet sie an den Knoten zu.
pub fn build(rails: &[Rail], r: &Region, turn: f64, corner: Corner, feat: u32) -> Result<Vec<(Solid, Member)>, Error> {
    let mut rails: Vec<Rail> = rails.iter().filter(|r| r.len() > 1e-6).cloned().collect();
    if rails.is_empty() {
        return Err(Error::Members);
    }
    if rails.len() > 500 {
        return Err(Error::Count);
    }
    const NEAR: f64 = 1e-4;
    // Zusammenhängende Züge laufen in dieselbe Richtung, damit ein Winkel überall gleich herum liegt.
    let at = |rails: &[Rail], p: V3| -> Vec<(usize, usize)> { rails.iter().enumerate().flat_map(|(i, r)| r.ends().into_iter().enumerate().filter(|(_, q)| dist(*q, p) < NEAR).map(move |(k, _)| (i, k)).collect::<Vec<_>>()).collect() };
    let mut seen = vec![false; rails.len()];
    for i in 0..rails.len() {
        if seen[i] {
            continue;
        }
        seen[i] = true;
        let mut todo = vec![(i, 0), (i, 1)];
        let mut chain = vec![i];
        while let Some((j, k)) = todo.pop() {
            let hit = at(&rails, rails[j].ends()[k]);
            if let [a, b] = hit[..] {
                let o = if a.0 == j { b } else { a };
                if !seen[o.0] {
                    seen[o.0] = true;
                    chain.push(o.0);
                    if o.1 == k {
                        rails[o.0].pts.reverse();
                    }
                    todo.push((o.0, k));
                }
            }
        }
        let up = rails[i].up;
        let turn: f64 = chain.iter().flat_map(|j| rails[*j].pts.windows(2)).map(|w| dot(up, cross(w[0], w[1]))).sum();
        if chain.len() > 2 && turn < 0.0 {
            chain.iter().for_each(|j| rails[*j].pts.reverse());
        }
    }
    let frame = |i: usize, k: usize| {
        let x = &rails[i];
        let d = if k == 0 { mul(x.out(0), -1.0) } else { x.out(1) };
        let up = if dot(d, x.up).abs() > 0.999 { if d[1].abs() < 0.9 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] } } else { x.up };
        let y = unit(sub(up, mul(d, dot(up, d))));
        let f = Frame { o: x.ends()[k], x: cross(y, d), y };
        let (c, s) = (turn.to_radians().cos(), turn.to_radians().sin());
        Frame { x: add(mul(f.x, c), mul(f.y, s)), y: add(mul(f.x, -s), mul(f.y, c)), ..f }
    };
    // Voller Umriss eines Stabs, weit über beide Enden hinaus. Damit wird ausgeklinkt.
    let size = r.outer.pts.iter().map(|p| len2(*p)).fold(0.0, f64::max);
    let full = {
        let p: Vec<V3> = r.outer.pts.iter().flat_map(|p| [[p[0], p[1], 0.0], [p[0], p[1], 1.0]]).collect();
        let mut h: Vec<V2> = hull(&p).iter().filter(|p| p[2] < 0.5).map(|p| [p[0], p[1]]).collect();
        let c = mul2(h.iter().fold([0.0; 2], |a, b| add2(a, *b)), 1.0 / h.len().max(1) as f64);
        h.sort_by(|a, b| angle2(sub2(*a, c)).total_cmp(&angle2(sub2(*b, c))));
        Region::new(Loop::polygon(h), vec![])
    };
    let blank = |i: usize, reach: [f64; 2]| make::prism(&full, &frame(i, 0), [-reach[0], rails[i].len() + reach[1]], 0.0, feat);
    // Wie weit der Querschnitt von Stab i in Richtung d reicht.
    let spread = |i: usize, k: usize, d: V3| {
        let f = frame(i, k);
        r.outer.pts.iter().map(|p| dot(add(mul(f.x, p[0]), mul(f.y, p[1])), d)).fold(0.0, f64::max)
    };
    enum End {
        Flat(f64),
        Plane(V3, f64),
        Cope(Vec<usize>, f64),
    }
    let mut ends: Vec<[End; 2]> = vec![];
    for i in 0..rails.len() {
        let end = |k: usize| -> Result<End, Error> {
            let p = rails[i].ends()[k];
            let d = rails[i].out(k);
            let hit = at(&rails, p);
            if hit.iter().filter(|h| h.0 == i).count() > 1 {
                return Ok(End::Flat(0.0));
            }
            // Ende mitten auf einem anderen Stab
            let on: Vec<usize> = (0..rails.len())
                .filter(|j| *j != i && rails[*j].straight() && !hit.iter().any(|h| h.0 == *j))
                .filter(|j| {
                    let [a, b] = rails[*j].ends();
                    let t = dot(sub(p, a), sub(b, a)) / dot(sub(b, a), sub(b, a));
                    t > 0.0 && t < 1.0 && dist(p, lerp(a, b, t)) < NEAR && len(cross(unit(sub(b, a)), d)) > 0.05
                })
                .collect();
            if !on.is_empty() {
                return Ok(End::Cope(on, 0.0));
            }
            if hit.len() == 1 {
                return Ok(End::Flat(0.0));
            }
            if hit.len() == 2 {
                let o = if hit[0].0 == i { hit[1] } else { hit[0] };
                let e = rails[o.0].out(o.1);
                let c = dot(d, e);
                if c < -0.9999 {
                    return Ok(End::Flat(0.0));
                }
                if c > 0.995 {
                    return Err(Error::PathBend);
                }
                if corner == Corner::Miter || !rails[i].straight() || !rails[o.0].straight() {
                    let half = ((PI - c.clamp(-1.0, 1.0).acos()) / 2.0).to_degrees();
                    return Ok(End::Plane(unit(sub(d, e)), half));
                }
            }
            // Senkrechte Stäbe gehen durch, dann die längeren.
            let mut order = hit.clone();
            let rank = |h: &(usize, usize)| ((rails[h.0].out(h.1)[2].abs() * 1e3).round(), (rails[h.0].len() * 1e3).round());
            order.sort_by(|a, b| rank(b).partial_cmp(&rank(a)).unwrap_or(std::cmp::Ordering::Equal).then(a.0.cmp(&b.0)));
            let pos = order.iter().position(|h| h.0 == i).unwrap_or(0);
            // Verlängerungen in gerader Linie zählen nicht als Hindernis.
            let before: Vec<usize> = order[..pos].iter().filter(|h| rails[h.0].straight() && len(cross(rails[h.0].out(h.1), d)) > 0.05).map(|h| h.0).collect();
            if before.is_empty() {
                let inline = order.iter().any(|h| h.0 != i && dot(rails[h.0].out(h.1), d) < -0.9999);
                return Ok(End::Flat(if inline { 0.0 } else { order.iter().filter(|h| h.0 != i).map(|h| spread(h.0, h.1, d)).fold(0.0, f64::max) }));
            }
            let tilt = before.iter().map(|j| dot(rails[*j].out(0), d).abs().min(1.0).asin().to_degrees()).fold(0.0, f64::max);
            Ok(End::Cope(before, tilt))
        };
        ends.push([end(0)?, end(1)?]);
    }
    let mut out = vec![];
    for (i, e) in ends.iter().enumerate() {
        let x = &rails[i];
        let more = e.each_ref().map(|e| match e {
            End::Flat(v) => *v,
            End::Plane(..) | End::Cope(..) => 0.0,
        });
        // An schrägen Schnitten erst länger lassen, dann abschneiden.
        let raw = e.each_ref().map(|e| match e {
            End::Flat(v) => *v,
            End::Plane(n, _) => {
                let k = dot(*n, if std::ptr::eq(e, &ends[i][0]) { x.out(0) } else { x.out(1) }).abs().max(0.05);
                size * (1.0 - k * k).sqrt() / k + 1.0
            }
            End::Cope(..) => 0.0,
        });
        let f = frame(i, 0);
        let mut s = if x.straight() {
            make::prism(r, &f, [-raw[0], x.len() + raw[1]], 0.0, feat)?
        } else {
            let mut path: Vec<(V3, u32)> = x.pts.iter().map(|p| (*p, 0)).collect();
            let n = path.len();
            if raw[0] > 0.0 {
                path[0].0 = mad(path[0].0, x.out(0), raw[0]);
            }
            if raw[1] > 0.0 {
                path[n - 1].0 = mad(path[n - 1].0, x.out(1), raw[1]);
            }
            make::sweep_along(r, &Frame { o: path[0].0, ..f }, &path, false, 0.0, feat)?
        };
        let mut cuts = [0.0; 2];
        let mid = x.pts[x.pts.len() / 2];
        let mid = if x.straight() { lerp(x.pts[0], x.pts[1], 0.5) } else { mid };
        for (k, e) in e.iter().enumerate() {
            match e {
                End::Flat(_) => {}
                End::Plane(n, w) => {
                    cuts[k] = *w;
                    let g = Frame::on(x.ends()[k], mul(*n, -1.0));
                    s = s.cut_plane(&g, crate::solid::Name { feat, part: make::START + k as u32, copy: 0 })?[0].clone();
                }
                End::Cope(l, w) => {
                    cuts[k] = *w;
                    for j in l {
                        s = boolean(&s, &blank(*j, [size, size])?, Op::Cut)?;
                    }
                }
            }
            if s.is_empty() {
                return Err(Error::Members);
            }
        }
        // Beim Ausklinken bleiben Reste jenseits des anderen Stabs stehen, der Hauptteil liegt in der Mitte.
        let mut parts = s.split_parts()?;
        if parts.len() > 1 {
            parts.sort_by(|a, b| a.mass().volume.total_cmp(&b.mass().volume));
        }
        let mut s = parts.pop().ok_or(Error::Members)?;
        let len = if x.straight() {
            let d = f.n();
            let h = s.verts.iter().map(|p| dot(sub(*p, mid), d));
            h.clone().fold(f64::NEG_INFINITY, f64::max) - h.fold(f64::INFINITY, f64::min)
        } else {
            x.len() + more[0] + more[1]
        };
        s.faces.iter_mut().for_each(|f| f.name.copy = i as u32);
        out.push((s, Member { len, cuts, ..Default::default() }));
    }
    Ok(out)
}

/// Zeile der Zuschnittliste: gleiche Teile mit ihren Körpern.
#[derive(Clone, Debug)]
pub struct Row {
    pub member: Member,
    pub bodies: Vec<BodyId>,
}
/// Fasst gleiche Teile zusammen, je Querschnitt die langen zuerst.
pub fn cut_list(members: &BTreeMap<BodyId, Member>) -> Vec<Row> {
    let near = |a: f64, b: f64, t: f64| (a - b).abs() < t;
    let same = |a: &Member, b: &Member| {
        let cuts = |x: [f64; 2], y: [f64; 2]| near(x[0], y[0], 0.05) && near(x[1], y[1], 0.05);
        let bends = a.bends.len() == b.bends.len() && a.bends.iter().flatten().zip(b.bends.iter().flatten()).all(|(x, y)| near(*x, *y, 0.05));
        a.stuff == b.stuff && near(a.len, b.len, 0.05) && bends && (cuts(a.cuts, b.cuts) || cuts(a.cuts, [b.cuts[1], b.cuts[0]]))
    };
    let mut rows: Vec<Row> = vec![];
    for (id, m) in members {
        match rows.iter_mut().find(|r| same(&r.member, m)) {
            Some(r) => r.bodies.push(*id),
            None => rows.push(Row { member: m.clone(), bodies: vec![*id] }),
        }
    }
    let key = |r: &Row| match r.member.stuff {
        Stuff::Profile(p, s) => (p as u8, s[0] * 1e4 + s[1], s[2]),
        Stuff::Pipe(d, w) => (100, d, w),
        Stuff::Own => (200, 0.0, 0.0),
    };
    rows.sort_by(|a, b| key(a).partial_cmp(&key(b)).unwrap_or(std::cmp::Ordering::Equal).then(b.member.len.total_cmp(&a.member.len)));
    rows
}

/// Verteilt Längen auf Stangen: lange zuerst, jede in die erste Stange mit Platz. `None`, wenn ein Stück länger als die Stange ist.
pub fn bars(lens: &[f64], stock: f64, kerf: f64) -> Option<Vec<Vec<usize>>> {
    let mut order: Vec<usize> = (0..lens.len()).collect();
    order.sort_by(|a, b| lens[*b].total_cmp(&lens[*a]).then(a.cmp(b)));
    let mut out: Vec<(f64, Vec<usize>)> = vec![];
    for i in order {
        if lens[i] > stock + 1e-9 {
            return None;
        }
        // Das letzte Stück darf bis zum Ende reichen, der Sägeschnitt zählt nur dazwischen.
        match out.iter_mut().find(|b| b.0 + kerf + lens[i] <= stock + 1e-9) {
            Some(b) => {
                b.0 += kerf + lens[i];
                b.1.push(i);
            }
            None => out.push((lens[i], vec![i])),
        }
    }
    Some(out.into_iter().map(|b| b.1).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-3 * b.abs().max(1.0), "{a} statt {b}");
    }
    fn rail(a: V3, b: V3) -> Rail {
        Rail { pts: vec![a, b], up: [0.0, 0.0, 1.0] }
    }

    #[test]
    fn every_preset_is_a_clean_section() {
        for (n, p, s) in PRESETS {
            let r = section(*p, *s).unwrap_or_else(|e| panic!("{n}: {e:?}"));
            let b = make::prism(&r, &Frame::XY, [0.0, 100.0], 0.0, 1).unwrap();
            b.check().unwrap();
            assert_eq!(b.parts(), 1, "{n}");
            close(b.bounds().size()[0], s[0]);
        }
        // IPE 100 hat 10,3 cm², die Walzradien machen etwa 0,3 davon aus.
        let a = section(Profile::Beam, [55.0, 100.0, 4.1, 5.7]).unwrap().area();
        assert!((950.0..1035.0).contains(&a), "{a}");
        assert!(section(Profile::Box, [20.0, 20.0, 10.0, 0.0]).is_err());
    }
    #[test]
    fn a_mitred_rectangle() {
        let p = [[0.0, 0.0, 0.0], [400.0, 0.0, 0.0], [400.0, 300.0, 0.0], [0.0, 300.0, 0.0]];
        // Eine Seite absichtlich verkehrt herum
        let rails = [rail(p[0], p[1]), rail(p[2], p[1]), rail(p[2], p[3]), rail(p[3], p[0])];
        let r = section(Profile::Box, [40.0, 40.0, 3.0, 0.0]).unwrap();
        let l = build(&rails, &r, 0.0, Corner::Miter, 1).unwrap();
        close(l[0].1.len, 440.0);
        close(l[1].1.len, 340.0);
        assert!(l.iter().all(|m| (m.1.cuts[0] - 45.0).abs() < 1e-6 && (m.1.cuts[1] - 45.0).abs() < 1e-6));
        // Gehrungen überlappen sich nicht, das Volumen ist Querschnitt mal Mittellinie.
        close(l.iter().map(|m| m.0.mass().volume).sum(), r.area() * 1400.0);
        assert!(boolean(&l[0].0, &l[1].0, Op::Intersect).unwrap().mass().volume < 1e-3);
        // Winkel liegen rundum gleich: Alle Schenkel zeigen zur selben Seite.
        let r = section(Profile::Angle, [40.0, 40.0, 4.0, 0.0]).unwrap();
        let l = build(&rails, &r, 0.0, Corner::Miter, 1).unwrap();
        close(l.iter().map(|m| m.0.mass().area).sum::<f64>() / 2.0, l[0].0.mass().area + l[1].0.mass().area);
        assert!(l.iter().enumerate().all(|(i, a)| l[i + 1..].iter().all(|b| boolean(&a.0, &b.0, Op::Intersect).unwrap().mass().volume < 1e-3)));
    }
    #[test]
    fn butt_corners_and_tees() {
        let rails = [rail([0.0; 3], [500.0, 0.0, 0.0]), rail([0.0; 3], [0.0, 300.0, 0.0]), rail([250.0, 0.0, 0.0], [250.0, 300.0, 0.0])];
        let r = section(Profile::Box, [40.0, 40.0, 3.0, 0.0]).unwrap();
        let l = build(&rails, &r, 0.0, Corner::Butt, 1).unwrap();
        // Der lange läuft durch, die anderen stoßen an.
        close(l[0].1.len, 520.0);
        close(l[1].1.len, 280.0);
        close(l[2].1.len, 280.0);
        // Rundrohr wird ausgeklinkt.
        let r = section(Profile::Tube, [40.0, 40.0, 3.0, 0.0]).unwrap();
        let l = build(&rails, &r, 0.0, Corner::Butt, 1).unwrap();
        assert!(l[2].1.len > 281.0, "{}", l[2].1.len);
        assert!(boolean(&l[0].0, &l[2].0, Op::Intersect).unwrap().mass().volume < 1e-3);
    }
    #[test]
    fn a_whole_cage() {
        let c = |i: usize| [f64::from(i as u32 & 1) * 600.0, f64::from((i as u32 >> 1) & 1) * 400.0, f64::from((i as u32 >> 2) & 1) * 800.0];
        let mut rails = vec![];
        for i in 0..8usize {
            for b in [1, 2, 4] {
                if i & b == 0 {
                    rails.push(rail(c(i), c(i | b)));
                }
            }
        }
        let r = section(Profile::Slot, [40.0, 40.0, 8.0, 0.0]).unwrap();
        let l = build(&rails, &r, 0.0, Corner::Miter, 1).unwrap();
        assert_eq!(l.len(), 12);
        let mut n: Vec<i64> = l.iter().map(|m| m.1.len.round() as i64).collect();
        n.sort_unstable();
        assert_eq!(n, [360, 360, 360, 360, 560, 560, 560, 560, 840, 840, 840, 840]);
        for i in 0..12 {
            for j in i + 1..12 {
                assert!(boolean(&l[i].0, &l[j].0, Op::Intersect).unwrap().mass().volume < 1e-2, "{i} {j}");
            }
        }
    }
    #[test]
    fn bars_are_filled_long_first() {
        let l = [2000.0, 3000.0, 1000.0, 2990.0, 500.0];
        let b = bars(&l, 6000.0, 5.0).unwrap();
        assert_eq!(b, vec![vec![1, 3], vec![0, 2, 4]]);
        assert!(bars(&[7000.0], 6000.0, 3.0).is_none());
    }
}
