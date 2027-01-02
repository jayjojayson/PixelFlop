//! Treppen: gerade, mit Podest über Eck oder gegenläufig, und als Wendel.

use crate::error::Error;
use crate::make::{Loop, Region, prism};
use crate::math::*;
use crate::roof::merge;
use crate::solid::Solid;
use serde::{Deserialize, Serialize};
use std::f64::consts::{FRAC_PI_2, TAU};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Plan {
    #[default]
    Straight,
    /// Viertelpodest über Eck.
    Corner,
    /// Halbpodest, zweiter Lauf zurück.
    Back,
    Spiral,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rail {
    #[default]
    None,
    Left,
    Right,
    Both,
}
pub struct Stairs {
    pub plan: Plan,
    /// Höhe von Boden zu Boden.
    pub rise: f64,
    pub width: f64,
    /// Auftritt, bei der Wendel auf der Lauflinie.
    pub going: f64,
    /// Zahl der Steigungen; 0 wählt sie nach der Höhe.
    pub n: usize,
    /// Massiv statt Stufen auf Wangen.
    pub solid: bool,
    /// Dreht rechts statt links.
    pub right: bool,
    pub rail: Rail,
}
/// Kopfhöhe, ab der die Decke darüber offen sein muss.
pub const HEAD: f64 = 2000.0;
const BOARD: f64 = 40.0;
const PLATE: f64 = 160.0;
const HAND: f64 = 900.0;
const CORE: f64 = 70.0;

/// Lauf oder Podest von oben gesehen: Rand und Höhe der niedrigsten Trittfläche.
struct Spot {
    rim: Vec<V2>,
    z: f64,
}
#[derive(Default)]
pub struct Built {
    /// Stufen, Wangen oder Säule, Geländer.
    pub parts: [Option<Solid>; 3],
    spots: Vec<Spot>,
}
#[derive(Default)]
struct Kit {
    parts: [Vec<Solid>; 3],
    spots: Vec<Spot>,
}
/// Zieht einen Umriss aus Länge und Höhe quer zum Lauf von `a` bis `b`.
fn side(f: &Frame, l: Vec<V2>, a: f64, b: f64, feat: u32) -> Result<Solid, Error> {
    prism(&Region::new(Loop::polygon(l), vec![]), &Frame { o: f.o, x: f.x, y: f.n() }, [-b, -a], 0.0, feat)
}
fn flat(f: &Frame, l: Vec<V2>, h: [f64; 2], feat: u32) -> Result<Solid, Error> {
    prism(&Region::new(Loop::polygon(l), vec![]), f, h, 0.0, feat)
}
fn block(a: V2, b: V2) -> Vec<V2> {
    vec![a, [b[0], a[1]], b, [a[0], b[1]]]
}
impl Stairs {
    /// Zahl der Steigungen und deren Höhe.
    pub fn steps(&self) -> (usize, f64) {
        let n = if self.n == 0 { ((self.rise / 180.0).round() as usize).max(2) } else { self.n };
        (n, self.rise / n as f64)
    }
    /// `f` liegt am Antritt in der Mitte des Laufs, x zeigt in Laufrichtung, die Normale nach oben.
    pub fn build(&self, f: &Frame, feat: u32) -> Result<Built, Error> {
        let (n, r) = self.steps();
        let (w, g) = (self.width, self.going);
        let least = match self.plan { Plan::Straight | Plan::Spiral => 2, _ => 4 };
        if !(n >= least && n <= 200 && r > 1.0 && w > 200.0 && g > 50.0) {
            return Err(Error::Stairs);
        }
        let mut kit = Kit::default();
        let hand = if self.right { -1.0 } else { 1.0 };
        let (left, right) = (matches!(self.rail, Rail::Left | Rail::Both), matches!(self.rail, Rail::Right | Rail::Both));
        match self.plan {
            Plan::Spiral => self.spiral(f, n, r, hand, left || right, &mut kit, feat)?,
            Plan::Straight => self.flight(f, n - 1, 0.0, r, [left, right], true, &mut kit, feat)?,
            _ => {
                let a = (n - 2) / 2;
                let b = n - 2 - a;
                self.flight(f, a, 0.0, r, [left, right], true, &mut kit, feat)?;
                let x = a as f64 * g;
                let z = (a + 1) as f64 * r;
                let gap = if self.plan == Plan::Back { 100.0 } else { 0.0 };
                // Podest: vom linken bis zum rechten Rand, in Drehrichtung verlängert.
                let far = if self.plan == Plan::Back { w * 1.5 + gap } else { w / 2.0 };
                let (lo, hi) = if hand > 0.0 { (-w / 2.0, far) } else { (-far, w / 2.0) };
                let rim = block([x, lo], [x + w, hi]);
                let t = if self.solid { PLATE } else { BOARD * 1.5 };
                kit.parts[0].push(flat(f, rim.clone(), [z - t, z], feat)?);
                kit.spots.push(Spot { rim: rim.iter().map(|p| { let q = f.at(*p); [q[0], q[1]] }).collect(), z: f.o[2] + z });
                if !self.solid {
                    for c in [[x, lo], [x + w - 80.0, lo], [x + w - 80.0, hi - 80.0], [x, hi - 80.0]] {
                        kit.parts[1].push(flat(f, block(c, [c[0] + 80.0, c[1] + 80.0]), [0.0, z - t], feat)?);
                    }
                }
                // Das Geländer läuft außen um das Podest.
                let out = if hand > 0.0 { right } else { left };
                if out {
                    let e = (w / 2.0 - 30.0) * -hand;
                    let mut l = vec![[x, e], [x + w - 30.0, e]];
                    if self.plan == Plan::Back {
                        l.extend([[x + w - 30.0, (far - 30.0) * hand], [x, (far - 30.0) * hand]]);
                    } else {
                        l.push([x + w - 30.0, w / 2.0 * hand]);
                    }
                    let top: Vec<V3> = l.iter().map(|p| [p[0], p[1], z + HAND]).collect();
                    self.bar(f, &top, &mut kit, feat)?;
                    for p in l.windows(2) {
                        let m = (dist2(p[0], p[1]) / 250.0).ceil().max(1.0) as usize;
                        for i in 0..m {
                            self.post(f, lerp2(p[0], p[1], (i as f64 + 0.5) / m as f64), z, z + HAND, &mut kit, feat)?;
                        }
                    }
                }
                let next = if self.plan == Plan::Back {
                    Frame { o: f.at([x, (w + gap) * hand]), x: mul(f.x, -1.0), y: mul(f.y, -1.0) }
                } else {
                    Frame { o: f.at([x + w / 2.0, w / 2.0 * hand]), x: mul(f.y, hand), y: mul(f.x, -hand) }
                };
                self.flight(&next, b, z, r, [left, right], false, &mut kit, feat)?;
            }
        }
        let [a, b, c] = kit.parts;
        let one = |l: Vec<Solid>| if l.is_empty() { Ok(None) } else { merge(l).map(Some) };
        Ok(Built { parts: [one(a)?, one(b)?, one(c)?], spots: kit.spots })
    }
    /// Ein gerader Lauf mit `k` Stufen, der in der Höhe `z` beginnt.
    #[allow(clippy::too_many_arguments)]
    fn flight(&self, f: &Frame, k: usize, z: f64, r: f64, rail: [bool; 2], floor: bool, kit: &mut Kit, feat: u32) -> Result<(), Error> {
        let (w, g) = (self.width, self.going);
        let (e, end) = (w / 2.0, k as f64 * g);
        for i in 0..k {
            let rim = block([i as f64 * g, -e], [(i + 1) as f64 * g, e]);
            kit.spots.push(Spot { rim: rim.iter().map(|p| { let q = f.at(*p); [q[0], q[1]] }).collect(), z: f.o[2] + z + (i + 1) as f64 * r });
        }
        let slope = r / g;
        let tall = (1.0 + slope * slope).sqrt();
        let high = |x: f64| z + x * slope;
        if self.solid {
            let d = PLATE * tall;
            let mut l = vec![];
            if floor {
                l.push([0.0, z]);
                let x = d / slope;
                if x < end {
                    l.push([x, z]);
                    l.push([end, high(end) - d]);
                } else {
                    l.push([end, z]);
                }
            } else {
                // Unten schließt die Platte an das Podest an.
                l.extend([[0.0, z - PLATE], [0f64.max((d - PLATE) / slope).min(end), z - PLATE], [end, high(end) - d]]);
            }
            for i in (0..k).rev() {
                let y = z + (i + 1) as f64 * r;
                l.extend([[(i + 1) as f64 * g, y], [i as f64 * g, y]]);
            }
            l.dedup_by(|a, b| dist2(*a, *b) < 1e-6);
            kit.parts[0].push(side(f, l, -e, e, feat)?);
        } else {
            for i in 0..k {
                let y = z + (i + 1) as f64 * r;
                // Etwas Unterschnitt, damit der Fuß Platz hat.
                let from = if i == 0 && !floor { 0.0 } else { -30.0 };
                kit.parts[0].push(flat(f, block([i as f64 * g + from, BOARD - e], [(i + 1) as f64 * g, e - BOARD]), [y - BOARD, y], feat)?);
            }
            let (up, down) = (60.0 * tall + r, 200.0 * tall - r);
            let (lo, top) = (high(0.0), high(end));
            let mut l = vec![[end, top - down], [end, top + up], [0.0, lo + up]];
            let x = (down / slope).min(end);
            if down > 0.0 { l.extend([[0.0, lo], [x, lo]]) } else { l.push([0.0, lo - down]) }
            l.dedup_by(|a, b| dist2(*a, *b) < 1e-6);
            for y in [-e, e - BOARD] {
                kit.parts[1].push(side(f, l.clone(), y, y + BOARD, feat)?);
            }
        }
        for (on, s) in rail.into_iter().zip([1.0, -1.0]) {
            if on {
                let y = s * (e - if self.solid { 30.0 } else { BOARD / 2.0 });
                self.bar(f, &[[0.0, y, high(0.0) + r + HAND], [end, y, high(end) + r + HAND]], kit, feat)?;
                for i in 0..k {
                    let x = (i as f64 + 0.5) * g;
                    self.post(f, [x, y], z + (i + 1) as f64 * r - if self.solid { 0.0 } else { 20.0 }, high(x) + r + HAND, kit, feat)?;
                }
            }
        }
        Ok(())
    }
    /// Handlauf durch Punkte im System von `f`.
    fn bar(&self, f: &Frame, l: &[V3], kit: &mut Kit, feat: u32) -> Result<(), Error> {
        for p in l.windows(2) {
            let d = [p[1][0] - p[0][0], p[1][1] - p[0][1]];
            let (u, n) = (unit2(d), len2(d));
            let dir = add(mul(f.x, u[0]), mul(f.y, u[1]));
            let g = Frame { o: f.up([p[0][0], p[0][1]], 0.0), x: dir, y: cross(f.n(), dir) };
            // An Ecken greifen die Stücke ineinander.
            let e = 20.0;
            let k = (p[1][2] - p[0][2]) / n;
            let (a, b) = (p[0][2] - e * k, p[1][2] + e * k);
            kit.parts[2].push(side(&g, vec![[-e, a], [n + e, b], [n + e, b + 40.0], [-e, a + 40.0]], -22.0, 22.0, feat)?);
        }
        Ok(())
    }
    fn post(&self, f: &Frame, p: V2, a: f64, b: f64, kit: &mut Kit, feat: u32) -> Result<(), Error> {
        kit.parts[2].push(flat(f, block([p[0] - 8.0, p[1] - 8.0], [p[0] + 8.0, p[1] + 8.0]), [a - 2.0, b + 10.0], feat)?);
        Ok(())
    }
    /// Die Säule steht neben dem Antritt, der Lauf dreht sich um sie.
    #[allow(clippy::too_many_arguments)]
    fn spiral(&self, f: &Frame, n: usize, r: f64, hand: f64, rail: bool, kit: &mut Kit, feat: u32) -> Result<(), Error> {
        let (w, out) = (self.width, self.width + CORE);
        let step = self.going / (CORE + w * 0.6);
        // Nach einer Umdrehung braucht es Kopfhöhe.
        if step > FRAC_PI_2 || TAU / step * r < HEAD * 0.9 && n as f64 * step > TAU {
            return Err(Error::Stairs);
        }
        let c = [0.0, hand * (CORE + w / 2.0)];
        let on = |a: f64, d: f64| add2(c, [d * a.sin(), -hand * d * a.cos()]);
        let t = if self.solid { r + 60.0 } else { BOARD * 1.25 };
        for i in 0..n - 1 {
            let (a, b) = (i as f64 * step, (i + 1) as f64 * step);
            let over = if self.solid { 0.0 } else { 30.0 / out };
            let k = ((step * out / 60.0).ceil() as usize).max(3);
            let z = (i + 1) as f64 * r;
            let arc = |d: f64, a: f64, b: f64| (0..=k).map(move |j| on(a + (b - a) * j as f64 / k as f64, d)).collect::<Vec<_>>();
            let mut l = arc(out, a - over, b);
            l.extend([on(b, CORE * 0.7), on(a - over, CORE * 0.7)]);
            kit.parts[0].push(flat(f, l, [(z - t).max(0.0), z], feat)?);
            let mut l = arc(out + 20.0, a, b);
            l.push(c);
            kit.spots.push(Spot { rim: l.iter().map(|p| { let q = f.at(*p); [q[0], q[1]] }).collect(), z: f.o[2] + z });
            if rail {
                self.post(f, on((a + b) / 2.0, out - 25.0), z, z + r / 2.0 + HAND, kit, feat)?;
            }
        }
        kit.parts[1].push(prism(&Region::new(Loop::circle(c, CORE, 0), vec![]), f, [0.0, self.rise + HAND], 0.0, feat)?);
        if rail {
            let m = (n - 1) * 3;
            let l: Vec<V3> = (0..=m).map(|i| { let s = i as f64 / 3.0; let p = on(s * step, out - 25.0); [p[0], p[1], (s + 1.0) * r + HAND] }).collect();
            self.bar(f, &l, kit, feat)?;
        }
        Ok(())
    }
}
impl Built {
    /// Öffnung in einer Decke zwischen `z[0]` und `z[1]`: überall dort, wo sonst Kopfhöhe fehlt.
    pub fn hole(&self, z: [f64; 2], feat: u32) -> Result<Option<Solid>, Error> {
        let l: Vec<Solid> = self
            .spots
            .iter()
            .filter(|s| s.z > z[0] - HEAD && s.z < z[1] + 1.0)
            .map(|s| {
                let r = Region::new(Loop::polygon(s.rim.clone()), vec![]);
                // Ein wenig größer, damit zwischen den Stufen nichts stehen bleibt.
                prism(&Region::new(r.outer.offset(0.5), vec![]), &Frame::XY, [z[0] - 1.0, z[1] + 1.0], 0.0, feat)
            })
            .collect::<Result<_, _>>()?;
        if l.is_empty() { Ok(None) } else { merge(l).map(Some) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const BASE: Stairs = Stairs { plan: Plan::Straight, rise: 2700.0, width: 900.0, going: 270.0, n: 0, solid: true, right: false, rail: Rail::None };

    #[test]
    fn steps_follow_the_height() {
        assert_eq!(BASE.steps(), (15, 180.0));
        let b = BASE.build(&Frame::XY, 1).unwrap();
        let s = b.parts[0].as_ref().unwrap();
        // Die oberste Steigung endet auf dem Boden darüber.
        assert!((s.bounds().max[2] - 2520.0).abs() < 1e-6 && (s.bounds().max[0] - 14.0 * 270.0).abs() < 1e-6);
        assert!(b.parts[1].is_none() && b.parts[2].is_none());
        assert!(Stairs { n: 1, ..BASE }.build(&Frame::XY, 1).is_err());
    }
    #[test]
    fn every_form_is_whole_and_reaches_the_top() {
        for plan in [Plan::Straight, Plan::Corner, Plan::Back, Plan::Spiral] {
            for (solid, right) in [(true, false), (false, true)] {
                let b = Stairs { plan, solid, right, rail: Rail::Both, ..BASE }.build(&Frame::XY, 1).unwrap();
                for s in b.parts.iter().flatten() {
                    assert!(s.check().is_ok(), "{plan:?} {solid}");
                }
                let s = b.parts[0].as_ref().unwrap();
                assert!((s.bounds().max[2] - 2520.0).abs() < 1e-3 && s.bounds().min[2] >= -1e-6, "{plan:?} {:?}", s.bounds());
                assert!(b.parts[2].as_ref().unwrap().bounds().max[2] > 3500.0);
                // Linksherum liegt der zweite Lauf bei größerem y.
                let y = s.bounds().center()[1];
                assert!(plan == Plan::Straight || (y < 0.0) == right, "{plan:?} {y}");
            }
        }
    }
    #[test]
    fn the_ceiling_opens_where_heads_would_hit() {
        let b = BASE.build(&Frame::XY, 1).unwrap();
        let h = b.hole([2500.0, 2700.0], 2).unwrap().unwrap().bounds();
        // Unter der Decke bleiben 2 m frei: ab der dritten Stufe.
        assert!((h.min[0] - 2.0 * 270.0).abs() < 1.0 && (h.max[0] - 3780.0).abs() < 1.0, "{h:?}");
        assert!(b.hole([6000.0, 6200.0], 2).unwrap().is_none());
    }
}
