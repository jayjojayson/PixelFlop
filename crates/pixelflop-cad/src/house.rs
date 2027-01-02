//! Wände, Türen und Fenster.

use crate::error::Error;
use crate::make::{Loop, Region, prism};
use crate::math::*;
use crate::refs::BodyId;
use crate::solid::{Solid, ray_tri};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    /// Nur die Öffnung.
    Gap,
    #[default]
    Door,
    Window,
}
/// Was der Grundriss zusätzlich zeigt.
#[derive(Clone, Debug, PartialEq)]
pub enum Sign {
    /// Türblatt: Angelpunkt, Richtung zum Schloss, Richtung beim Öffnen und Breite.
    Door { body: BodyId, hinge: V3, along: V3, out: V3, w: f64 },
    /// Raum mit Mitte und Fläche in mm².
    Room { wall: BodyId, room: Room, name: String },
}
/// Türrahmen, Türblatt und Fensterrahmen in Millimetern.
const POST: f64 = 50.0;
const LEAF: f64 = 40.0;
const FRAME: f64 = 70.0;
const GLASS: f64 = 24.0;
/// Körper je Öffnung; der erste ist der Rahmen, danach kommen Türblätter oder Scheiben.
pub const PER: u32 = 16;
/// Ab hier zählen Rahmen, Türblätter und Scheiben, damit sie nicht mit Reststücken der Wand verwechselt werden.
pub const FIRST: u32 = 1000;

pub struct Opening {
    pub fit: Fit,
    pub w: f64,
    pub h: f64,
    /// Türblätter oder Fensterflügel nebeneinander.
    pub panes: usize,
    /// Angeln links, von der gewählten Seite gesehen.
    pub left: bool,
    /// Öffnet von der gewählten Seite weg.
    pub away: bool,
    /// Wie weit die Tür offen steht, in Grad.
    pub open: f64,
}
pub struct Built {
    pub cut: Solid,
    pub parts: Vec<Solid>,
    /// Je Türblatt: Nummer in `parts`, Angelpunkt, Richtungen und Breite.
    pub doors: Vec<(usize, V3, V3, V3, f64)>,
}
fn rect(a: V2, b: V2) -> Loop {
    Loop::polygon(vec![a, [b[0], a[1]], b, [a[0], b[1]]])
}
impl Opening {
    /// `f` liegt unten in der Mitte der Öffnung auf der gewählten Seite: x am Boden entlang, y nach oben. `t` ist die Wandstärke.
    pub fn build(&self, f: &Frame, t: f64, feat: u32) -> Result<Built, Error> {
        let (w, h) = (self.w, self.h);
        if !(w > 0.0 && h > 0.0 && t > 0.0) {
            return Err(Error::Size);
        }
        if self.panes == 0 || self.panes > if self.fit == Fit::Door { 2 } else { PER as usize - 1 } {
            return Err(Error::Count);
        }
        let r = w / 2.0;
        let flat = |l: Loop, h: [f64; 2]| prism(&Region::new(l, vec![]), f, h, 0.0, feat);
        // Etwas Überstand, damit keine dünne Haut stehen bleibt; eine Tür schneidet auch unten durch.
        let mut out = Built { cut: flat(rect([-r, 0.0], [r, h]), [-t - 0.5, 0.5])?, parts: vec![], doors: vec![] };
        match self.fit {
            Fit::Gap => {}
            Fit::Door => {
                let b = POST.min(w / 8.0);
                let u = Loop::polygon(vec![[-r, 0.0], [b - r, 0.0], [b - r, h - b], [r - b, h - b], [r - b, 0.0], [r, 0.0], [r, h], [-r, h]]);
                out.parts.push(flat(u, [-t, 0.0])?);
                let d = LEAF.min(t);
                let (gap, floor) = (3f64.min(b / 4.0), 5f64.min(h / 50.0));
                let deep = if self.away { [-t, d - t] } else { [-d, 0.0] };
                let face = if self.away { -t } else { 0.0 };
                let way = mul(f.n(), if self.away { -1.0 } else { 1.0 });
                let (lo, hi) = (b - r + gap, r - b - gap);
                let sides: Vec<(f64, f64)> = if self.panes == 2 {
                    vec![(lo, -gap / 2.0), (hi, gap / 2.0)]
                } else if self.left {
                    vec![(lo, hi)]
                } else {
                    vec![(hi, lo)]
                };
                for (pin, end) in sides {
                    let s = flat(rect([pin.min(end), floor], [pin.max(end), h - b - gap]), deep)?;
                    let hinge = f.up([pin, 0.0], face);
                    let along = mul(f.x, (end - pin).signum());
                    let turn = Map::turn(hinge, cross(along, way), self.open.clamp(0.0, 180.0).to_radians());
                    out.doors.push((out.parts.len(), hinge, along, way, (end - pin).abs()));
                    out.parts.push(if self.open == 0.0 { s } else { s.moved(&turn) });
                }
            }
            Fit::Window => {
                let n = self.panes as f64;
                let b = FRAME.min(w / (n * 4.0)).min(h / 4.0);
                let one = (w - b * (n + 1.0)) / n;
                let mid = -t / 2.0;
                let (d, g) = (FRAME.min(t) / 2.0, GLASS.min(t / 2.0) / 2.0);
                let hole = |i: usize| {
                    let x = b - r + i as f64 * (one + b);
                    rect([x, b], [x + one, h - b])
                };
                let mut holes: Vec<Loop> = (0..self.panes).map(hole).collect();
                // Jeder Abschnitt braucht seine eigene Nummer, sonst gelten die Seiten zweier Flügel als eine Fläche.
                holes.iter_mut().enumerate().for_each(|(i, l)| l.src.iter_mut().for_each(|s| s.0 += 4 * (i as u32 + 1)));
                out.parts.push(prism(&Region::new(rect([-r, 0.0], [r, h]), holes), f, [mid - d, mid + d], 0.0, feat)?);
                for i in 0..self.panes {
                    out.parts.push(flat(hole(i), [mid - g, mid + g])?);
                }
            }
        }
        Ok(out)
    }
}
/// Wandstärke an einer Stelle: von `p` auf der Oberfläche entgegen `n` bis zur Rückseite.
pub fn depth(s: &Solid, p: V3, n: V3) -> Option<f64> {
    let d = mul(n, -1.0);
    let o = mad(p, d, 0.01);
    // Der Strahl liegt etwas schräg im Raum, damit er keine Kante zwischen zwei Dreiecken trifft.
    let f = Frame::on(p, n);
    let o = f.up(add2(f.to2(o), [0.0137, 0.0071]), f.height(o));
    (0..s.tris.len()).filter_map(|i| ray_tri(o, d, s.tri(i))).fold(None, |a: Option<f64>, t| Some(a.map_or(t, |a| a.min(t)))).map(|t| t + 0.01)
}
/// Räume, die eine Wand rundum einschließt: Mitte am Boden und Fläche.
pub fn rooms(s: &Solid, f: &Frame, h: f64) -> Vec<Room> {
    let mut out: Vec<Room> = crate::roof::rims(s, f, h)
        .into_iter()
        .filter_map(|p| {
            let a = crate::make::area2(&p);
            // Innere Ränder laufen andersherum.
            (a < -1.0).then(|| {
                let r = Region::new(Loop::polygon(p), vec![]);
                let p = &r.outer.pts;
                Room { at: f.at(middle(&r)), area: -a, round: (0..p.len()).map(|i| dist2(p[i], p[(i + 1) % p.len()])).sum(), h: h.abs(), rim: p.clone() }
            })
        })
        .collect();
    out.sort_by(|a, b| b.area.total_cmp(&a.area));
    out
}
/// Ein Raum zwischen Wänden.
#[derive(Clone, Debug, PartialEq)]
pub struct Room {
    /// Mitte am Boden.
    pub at: V3,
    /// Fläche in mm² und Umfang in mm.
    pub area: f64,
    pub round: f64,
    /// Höhe der Wände.
    pub h: f64,
    /// Rand in der Ebene der Skizze.
    pub rim: Vec<V2>,
}
/// Name eines Raums, festgehalten an einer Stelle auf seinem Boden.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Label {
    pub wall: u32,
    pub at: V3,
    pub name: String,
}
/// Ein Geschoss beginnt auf einer Ebene; 0 steht für das unterste.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Storey {
    #[serde(default)]
    pub plane: u32,
    #[serde(default)]
    pub name: String,
}
/// Schwerpunkt, oder ein Punkt im Inneren, wenn der Schwerpunkt draußen liegt.
fn middle(r: &Region) -> V2 {
    let p = &r.outer.pts;
    let (mut c, mut s) = ([0.0; 2], 0.0);
    for i in 0..p.len() {
        let (a, b) = (sub2(p[i], p[0]), sub2(p[(i + 1) % p.len()], p[0]));
        let k = cross2(a, b);
        c = add2(c, mul2(add2(a, b), k / 3.0));
        s += k;
    }
    let c = add2(p[0], mul2(c, 1.0 / s));
    if r.contains(c) { c } else { r.point() }
}

#[cfg(test)]
mod tests {
    use crate::model::{Design, Kind, Model};
    use crate::sheet::{Facts, Look, Shape, Sheet, page};
    use serde_json::json;
    use std::collections::BTreeMap;
    use std::sync::Arc;

    /// Ein Haus mit zwei Räumen, Tür, Doppeltür und Fenster.
    fn house() -> Design {
        let mut d = Design::new(Model::default());
        let mut s = crate::sketch::Sketch::new(crate::refs::PlaneRef::Xy);
        s.add_rect([0.0, 0.0], [8000.0, 5000.0]);
        s.add_line([5000.0, 0.0], [5000.0, 5000.0]);
        d.add("", Kind::Sketch { sketch: s }).unwrap();
        for k in [
            json!({"type": "wall", "sketch": 1, "t": 240, "h": 2600}),
            json!({"type": "opening", "fit": "door", "spots": {"on": {"plane": {"free": {"o": [2000, -120, 1000], "x": [1, 0, 0], "y": [0, 0, 1]}}, "at": [[0, 0]]}}, "w": 1010, "h": 2130, "left": true}),
            json!({"type": "opening", "fit": "window", "spots": {"on": {"plane": {"free": {"o": [2500, 5120, 1000], "x": [-1, 0, 0], "y": [0, 0, 1]}}, "at": [[0, 0]]}}, "w": 1800, "h": 1200, "sill": 900, "panes": 2}),
            json!({"type": "opening", "fit": "door", "spots": {"on": {"plane": {"free": {"o": [5120, 2500, 1000], "x": [0, 1, 0], "y": [0, 0, 1]}}, "at": [[0, 0]]}}, "w": 1500, "h": 2130, "panes": 2, "away": true, "open": 60}),
        ] {
            d.add("", serde_json::from_value(k).unwrap()).unwrap();
        }
        d
    }
    #[test]
    fn a_house_with_doors_and_a_floor_plan() {
        let d = house();
        let st = d.state();
        // Wand, Tür mit Blatt, Fenster mit zwei Scheiben, Doppeltür mit zwei Blättern
        assert_eq!(st.bodies.len(), 1 + 2 + 3 + 3);
        let wall = st.bodies[0].solid.mass().volume / 1e9;
        let area = 8.24 * 5.24 - (4.76 * 4.76 + 2.76 * 4.76);
        let gone = 0.24 * (1.01 * 2.13 + 1.8 * 1.2 + 1.5 * 2.13);
        assert!((wall - (area * 2.6 - gone)).abs() < 1e-6, "{wall}");
        let rooms: Vec<f64> = st.signs.iter().filter_map(|s| if let super::Sign::Room { room, .. } = s { Some(room.area / 1e6) } else { None }).collect();
        assert!((rooms[0] - 4.76 * 4.76).abs() < 1e-6 && (rooms[1] - 2.76 * 4.76).abs() < 1e-6 && rooms.len() == 2, "{rooms:?}");
        // Glas und Holz bringen ihr Aussehen mit.
        let m = |i: usize| d.model.look(st.bodies[i].id).map(|l| l.material);
        assert_eq!([m(0), m(2), m(4)], [Some(15), Some(13), Some(14)]);

        let mut s: Sheet = crate::sheet::tests::sheet();
        s.setup.scale = 0.02;
        s.center = [4000.0, 2500.0, 1300.0];
        s.views[0].look = Look::Plan { h: 1100.0 };
        s.views[0].hidden = false;
        let bodies: Vec<_> = st.bodies.iter().map(|b| (b.id, b.solid.clone())).collect();
        let v = s.show(2, &bodies).unwrap();
        assert!((v.hi[0] - v.lo[0] - 8240.0).abs() < 1.0 && (v.hi[1] - v.lo[1] - 5240.0).abs() < 800.0, "{:?} {:?}", v.lo, v.hi);
        let facts = Facts { signs: st.signs.clone(), comma: true, ..Default::default() };
        let (ink, _) = page::ink(&s, &BTreeMap::from([(2, Arc::new(v))]), &facts);
        let words: Vec<&str> = ink.iter().filter_map(|i| if let Shape::Text { text, .. } = &i.shape { Some(text.as_str()) } else { None }).collect();
        assert!(words.contains(&"22,66 m²") && words.contains(&"13,14 m²"), "{words:?}");
        if let Ok(p) = std::env::var("PIXELFLOP_SHOTS") {
            std::fs::write(format!("{p}/grundriss.svg"), crate::sheet::out::svg(&s, &ink)).unwrap();
        }
    }
    #[test]
    fn openings_need_a_wall() {
        let mut d = house();
        let flat = |z: f64, w: f64| -> Kind { serde_json::from_value(json!({"type": "opening", "spots": {"on": {"plane": {"free": {"o": [1000, 0, z], "x": [1, 0, 0], "y": [0, 1, 0]}}, "at": [[0, 0]]}}, "w": w, "h": 2000})).unwrap() };
        assert_eq!(d.add("", flat(2600.0, 900.0)), Err(crate::Error::NoWall));
        let off: Kind = serde_json::from_value(json!({"type": "opening", "spots": {"on": {"plane": "xz", "at": [[2000, 9000]]}}, "w": 900, "h": 2000})).unwrap();
        assert_eq!(d.add("", off), Err(crate::Error::NoWall));
    }
}
