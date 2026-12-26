//! Schichten für Drucker mit geschmolzenem Kunststoff: Wände, Deckflächen, Füllung, Stützen, Vorschau und Druckdatei.

use crate::Error;
use crate::area::{Area, slices, start_near};
use crate::gcode::{num, plain};
use crate::make::{area2, inside};
use crate::math::*;
use crate::solid::Solid;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::fmt::Write;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fill {
    Lines,
    Grid,
    Triangles,
    /// Wellen, die sich von Schicht zu Schicht drehen; in alle Richtungen gleich fest.
    #[default]
    Gyroid,
    Rings,
}
impl Fill {
    pub const ALL: [Fill; 5] = [Fill::Gyroid, Fill::Grid, Fill::Triangles, Fill::Lines, Fill::Rings];
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Seam {
    /// Alle Anfänge hinten übereinander.
    #[default]
    Back,
    Near,
    /// In einspringenden Ecken, sonst in den schärfsten.
    Corner,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Flavor {
    #[default]
    Marlin,
    Klipper,
    RepRap,
}
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Setup {
    /// Seite, die nach oben zeigt: +x −x +y −y +z −z.
    pub up: u8,
    pub bed: V3,
    /// Runder Tisch mit dem Nullpunkt in der Mitte.
    pub round: bool,
    pub nozzle: f64,
    pub filament: f64,
    pub layer: f64,
    pub first: f64,
    /// Breite einer Bahn.
    pub width: f64,
    pub walls: u32,
    pub top: u32,
    pub bottom: u32,
    /// Füllung in Prozent.
    pub infill: f64,
    pub fill: Fill,
    pub seam: Seam,
    /// Eine einzige Wand, die ohne Absatz nach oben läuft.
    pub vase: bool,
    pub support: bool,
    /// Überhang gegen die Senkrechte, ab dem gestützt wird.
    pub limit: f64,
    /// Freie Schichten zwischen Stütze und Teil, Abstand zur Seite und Dichte in Prozent.
    pub gap: u32,
    pub aside: f64,
    pub dense: f64,
    pub brim: f64,
    pub skirt: u32,
    pub temp: f64,
    pub bed_temp: f64,
    pub fan: f64,
    /// Geschwindigkeiten in mm/s: Außenwand, Innenwand, Füllung, Leerweg, erste Schicht.
    pub speed: [f64; 5],
    pub accel: f64,
    /// Kürzeste Zeit je Schicht in Sekunden.
    pub cool: f64,
    pub retract: f64,
    pub retract_speed: f64,
    pub hop: f64,
    pub flow: f64,
    pub flavor: Flavor,
    /// Eigene Zeilen am Anfang und Ende; leer nimmt die üblichen. {temp}, {bed} werden ersetzt.
    pub start: String,
    pub end: String,
}
impl Default for Setup {
    fn default() -> Self {
        Setup {
            up: 4,
            bed: [220.0, 220.0, 250.0],
            round: false,
            nozzle: 0.4,
            filament: 1.75,
            layer: 0.2,
            first: 0.25,
            width: 0.45,
            walls: 3,
            top: 5,
            bottom: 4,
            infill: 15.0,
            fill: Fill::Gyroid,
            seam: Seam::Back,
            vase: false,
            support: false,
            limit: 50.0,
            gap: 1,
            aside: 0.6,
            dense: 15.0,
            brim: 0.0,
            skirt: 2,
            temp: 210.0,
            bed_temp: 60.0,
            fan: 100.0,
            speed: [40.0, 60.0, 80.0, 150.0, 20.0],
            accel: 1500.0,
            cool: 8.0,
            retract: 0.8,
            retract_speed: 40.0,
            hop: 0.0,
            flow: 1.0,
            flavor: Flavor::Marlin,
            start: String::new(),
            end: String::new(),
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Outer,
    Inner,
    Solid,
    Infill,
    Support,
    Brim,
}
impl Kind {
    pub const ALL: [Kind; 6] = [Kind::Outer, Kind::Inner, Kind::Solid, Kind::Infill, Kind::Support, Kind::Brim];
    /// Farbe in der Vorschau.
    pub fn color(self) -> [u8; 3] {
        match self {
            Kind::Outer => [242, 140, 40],
            Kind::Inner => [247, 201, 72],
            Kind::Solid => [201, 80, 142],
            Kind::Infill => [192, 57, 43],
            Kind::Support => [67, 170, 139],
            Kind::Brim => [87, 117, 230],
        }
    }
}
#[derive(Clone, PartialEq, Debug)]
pub struct Road {
    pub kind: Kind,
    pub width: f64,
    /// Geschlossene Ränder wiederholen den ersten Punkt.
    pub pts: Vec<V2>,
}
impl Road {
    pub fn length(&self) -> f64 {
        self.pts.windows(2).map(|w| dist2(w[0], w[1])).sum()
    }
}
#[derive(Clone, Default, Debug)]
pub struct Layer {
    /// Oberkante und Höhe.
    pub z: f64,
    pub h: f64,
    pub roads: Vec<Road>,
    /// Umriss, in dem Leerwege keine Fäden ziehen.
    inside: Area,
    pub seconds: f64,
}
#[derive(Clone, Default, Debug)]
pub struct Job {
    pub map: Map,
    pub layers: Vec<Layer>,
    pub seconds: f64,
    /// Filament in mm und cm³.
    pub length: f64,
    pub volume: f64,
    /// Teile der Volumen für Stützen und Rand.
    pub waste: f64,
    /// Ragt über den Bauraum hinaus.
    pub large: bool,
}

/// Querschnitt einer Bahn: Rechteck mit runden Seiten.
fn bead(w: f64, h: f64) -> f64 {
    if w > h { h * (w - h) + PI * h * h / 4.0 } else { w * h * PI / 4.0 }
}
impl Job {
    /// Strecken der Deckschichten, die von oben zu sehen sind, je Schicht.
    pub fn tops(&self) -> Vec<Vec<[V2; 2]>> {
        (0..self.layers.len())
            .into_par_iter()
            .map(|i| {
                let over = self.layers.get(i + 1).map(|l| l.inside.loops()).unwrap_or_default();
                let free = |p: V2| over.iter().filter(|l| inside(l, p)).count() % 2 == 0;
                let l = &self.layers[i];
                l.roads.iter().filter(|r| r.kind == Kind::Solid).flat_map(|r| r.pts.windows(2)).filter(|w| free(lerp2(w[0], w[1], 0.5))).map(|w| [w[0], w[1]]).collect()
            })
            .collect()
    }
}
impl Setup {
    pub fn place(&self, parts: &[&Solid]) -> (Map, Bounds) {
        let mut up = [0.0; 3];
        up[(self.up / 2 % 3) as usize] = if self.up.is_multiple_of(2) { 1.0 } else { -1.0 };
        let turn = if up[2] > 0.5 { Map::ONE } else if up[2] < -0.5 { Map::turn([0.0; 3], [1.0, 0.0, 0.0], PI) } else { Map::turn([0.0; 3], cross(up, [0.0, 0.0, 1.0]), PI / 2.0) };
        let b = Bounds::of(parts.iter().flat_map(|s| s.verts.iter().map(|p| turn.at(*p))));
        let mid = if self.round { [0.0; 2] } else { [self.bed[0] / 2.0, self.bed[1] / 2.0] };
        let c = b.center();
        let t = [mid[0] - c[0], mid[1] - c[1], -b.min[2]];
        (turn.then(&Map::shift(t)), Bounds { min: add(b.min, t), max: add(b.max, t) })
    }
    fn fits(&self, b: &Bounds) -> bool {
        let edge = self.brim.max(0.0);
        let flat = if self.round { (b.size()[0] / 2.0).hypot(b.size()[1] / 2.0) + edge <= self.bed[0] / 2.0 } else { b.size()[0] + 2.0 * edge <= self.bed[0] && b.size()[1] + 2.0 * edge <= self.bed[1] };
        flat && b.max[2] <= self.bed[2]
    }
    pub fn slice(&self, parts: &[&Solid], stop: &AtomicBool) -> Result<Job, Error> {
        if parts.is_empty() {
            return Err(Error::Empty);
        }
        if parts.iter().any(|s| s.is_open()) {
            return Err(Error::OpenSheet);
        }
        let ok = |v: f64, a: f64, b: f64| v.is_finite() && (a..=b).contains(&v);
        if !ok(self.layer, 0.02, 2.0) || !ok(self.first, 0.02, 2.0) || !ok(self.width, 0.05, 5.0) || !ok(self.filament, 0.5, 5.0) || self.speed.iter().any(|s| !ok(*s, 0.5, 2000.0)) || !ok(self.accel, 1.0, 1e6) || !ok(self.flow, 0.1, 5.0) {
            return Err(Error::Size);
        }
        let (map, b) = self.place(parts);
        let n = 1 + ((b.max[2] - self.first) / self.layer - 0.01).ceil().max(0.0) as usize;
        if n > 20000 {
            return Err(Error::Size);
        }
        let halt = || stop.load(Ordering::Relaxed);
        // Geschnitten wird in der Mitte jeder Schicht.
        let zs: Vec<f64> = (0..n).map(|i| if i == 0 { self.first / 2.0 } else { self.first + (i as f64 - 0.5) * self.layer }).collect();
        let moved: Vec<Vec<Area>> = parts.iter().map(|s| slices(&s.moved(&map), &zs)).collect();
        if halt() {
            return Err(Error::Stopped);
        }
        let w = self.width;
        let flat: Vec<Area> = (0..n).into_par_iter().map(|i| Area::join(moved.iter().map(|m| &m[i])).simplify(0.01)).collect();
        let props = if self.support && !self.vase { self.props(&flat) } else { vec![Area::default(); n] };
        if halt() {
            return Err(Error::Stopped);
        }
        // Raum innerhalb der Wände
        let walls = if self.vase { 1 } else { self.walls.max(1) };
        let cores: Vec<Area> = flat.par_iter().map(|a| a.offset(-w * f64::from(walls))).collect();
        let solids: Vec<Area> = (0..n)
            .into_par_iter()
            .map(|i| {
                let c = &cores[i];
                if c.is_empty() || (self.vase && i >= self.bottom as usize) {
                    return Area::default();
                }
                let (lo, hi) = (i as i64 - i64::from(self.bottom), i + self.top as usize);
                if (self.bottom > 0 && lo < 0) || (self.top > 0 && hi >= n) || self.infill > 99.0 {
                    return c.clone();
                }
                // Überdeckt von allen Schichten darüber und darunter bleibt nur Füllung.
                let mut hid = c.clone();
                for j in (lo.max(0) as usize..=hi.min(n - 1)).filter(|j| *j != i) {
                    hid = hid.and(&flat[j]);
                    if hid.is_empty() {
                        break;
                    }
                }
                let s = c.minus(&hid).open(w * 0.25);
                // Etwas über den Rand, damit die Deckfläche aufliegt.
                if s.is_empty() { s } else { s.offset(w * 2.0).and(c) }
            })
            .collect();
        let mut layers: Vec<Layer> = (0..n)
            .into_par_iter()
            .map(|i| {
                if halt() {
                    return Layer::default();
                }
                let h = if i == 0 { self.first } else { self.layer };
                let mut l = Layer { z: self.first + i as f64 * self.layer, h, inside: flat[i].clone(), ..Default::default() };
                if i == 0 {
                    self.edge(&flat[0].or(&props[0]), &mut l.roads);
                }
                self.prop(&props[i], i, &mut l.roads);
                self.fill(i, l.z, &flat[i], &cores[i], &solids[i], walls, &mut l.roads);
                l
            })
            .collect();
        if halt() {
            return Err(Error::Stopped);
        }
        layers.retain(|l| !l.roads.is_empty());
        // Anfänge und Reihenfolge hängen an der vorigen Schicht.
        let mut at = [b.min[0], b.min[1]];
        for l in &mut layers {
            at = self.order(l, at);
        }
        let mut job = Job { map, large: !self.fits(&b), ..Default::default() };
        for l in &mut layers {
            for r in &l.roads {
                let v = r.length() * bead(r.width, l.h) * self.flow / 1000.0;
                job.volume += v;
                job.waste += if matches!(r.kind, Kind::Support | Kind::Brim) { v } else { 0.0 };
            }
            l.seconds = self.seconds(l);
            job.seconds += l.seconds;
        }
        job.length = job.volume * 1000.0 / (PI * self.filament * self.filament / 4.0);
        job.layers = layers;
        if job.layers.is_empty() { Err(Error::Empty) } else { Ok(job) }
    }
    /// Bereiche für Stützen, von oben nach unten gesammelt.
    fn props(&self, flat: &[Area]) -> Vec<Area> {
        let n = flat.len();
        let reach = self.layer * self.limit.clamp(5.0, 85.0).to_radians().tan();
        let hang: Vec<Area> = (0..n)
            .into_par_iter()
            .map(|i| {
                if i == 0 {
                    return Area::default();
                }
                // Was weiter ausladend ist als erlaubt; schmale Streifen halten auch so.
                let over = flat[i].minus(&flat[i - 1].offset(reach)).open(self.width * 0.25);
                if over.is_empty() { over } else { over.offset(reach + self.width).and(&flat[i]) }
            })
            .collect();
        let mut out = vec![Area::default(); n];
        let mut all = Area::default();
        let gap = self.gap as usize;
        for i in (0..n).rev() {
            if let Some(h) = hang.get(i + 1 + gap).filter(|h| !h.is_empty()) {
                all = all.or(h).simplify(0.02);
            }
            if all.is_empty() {
                continue;
            }
            let mut near = flat[i].offset(self.aside);
            // Auch über Flächen des Teils bleibt etwas Luft.
            for j in 1..=gap.min(i) {
                near = near.or(&flat[i - j]);
            }
            out[i] = all.minus(&near).open(self.width);
            all = all.minus(&flat[i]);
        }
        out
    }
    fn prop(&self, a: &Area, i: usize, out: &mut Vec<Road>) {
        if a.is_empty() {
            return;
        }
        let w = self.width;
        let step = w / (self.dense / 100.0).clamp(0.05, 1.0);
        // Die unterste Schicht hält dichter am Bett.
        let step = if i == 0 { step.min(w * 2.5) } else { step };
        lines(&a.offset(-w / 2.0), 0.0, step, 0.0, Kind::Support, w, step * 1.6, out);
    }
    /// Rand und Umrandung auf dem Bett, von außen nach innen.
    fn edge(&self, a: &Area, out: &mut Vec<Road>) {
        let w = self.width;
        let solid = a.solid();
        let n = (self.brim.max(0.0) / w).round() as usize;
        let rings = |d: f64, out: &mut Vec<Road>| {
            for l in solid.offset(d).loops().into_iter().filter(|l| area2(l) > 0.0) {
                out.push(ring(l, Kind::Brim, w));
            }
        };
        if n > 0 {
            (0..n).rev().for_each(|k| rings(w * (k as f64 + 0.5), out));
        } else if self.skirt > 0 {
            // Umrandung in Abstand um alles herum
            let far = solid.offset(8.0).solid().offset(-4.0);
            for k in (0..self.skirt).rev() {
                far.offset(w * f64::from(k)).loops().into_iter().filter(|l| area2(l) > 0.0).for_each(|l| out.push(ring(l, Kind::Brim, w)));
            }
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn fill(&self, i: usize, z: f64, a: &Area, core: &Area, solid: &Area, walls: u32, out: &mut Vec<Road>) {
        let w = self.width;
        for part in a.parts() {
            // Innere Wände zuerst, dann die Außenwand: Sie hat dann Halt.
            for k in (0..walls).rev() {
                for l in part.offset(-w * (f64::from(k) + 0.5)).loops() {
                    out.push(ring(l, if k == 0 { Kind::Outer } else { Kind::Inner }, w));
                }
            }
            // Stellen, die für eine ganze Bahn zu schmal sind, mit feineren Bahnen
            let thin = part.minus(&part.open(w / 2.0).offset(w * 0.02)).open(w * 0.12);
            for t in thin.parts().iter().filter(|t| t.size() > w * w) {
                t.offset(-w * 0.14).loops().into_iter().for_each(|l| out.push(ring(l, Kind::Outer, w * 0.55)));
            }
        }
        if core.is_empty() {
            return;
        }
        // Füllung greift ein Stück in die Wand.
        let grip = w * 0.15 - w / 2.0;
        if !solid.is_empty() {
            let turn = if i.is_multiple_of(2) { PI / 4.0 } else { 3.0 * PI / 4.0 };
            lines(&solid.offset(grip), turn, w, 0.0, Kind::Solid, w, w * 2.5, out);
        }
        if self.vase || self.infill < 0.5 {
            return;
        }
        let rest = core.minus(solid).offset(grip);
        let d = (self.infill / 100.0).min(1.0);
        match self.fill {
            Fill::Lines => lines(&rest, if i.is_multiple_of(2) { PI / 4.0 } else { 3.0 * PI / 4.0 }, w / d, 0.0, Kind::Infill, w, w / d * 1.6, out),
            Fill::Grid => [PI / 4.0, 3.0 * PI / 4.0].iter().for_each(|t| lines(&rest, *t, 2.0 * w / d, 0.0, Kind::Infill, w, 0.0, out)),
            Fill::Triangles => (0..3).for_each(|k| lines(&rest, PI / 3.0 * f64::from(k), 3.0 * w / d, 0.0, Kind::Infill, w, 0.0, out)),
            Fill::Rings => {
                let mut a = rest;
                while !a.is_empty() {
                    a.loops().into_iter().for_each(|l| out.push(ring(l, Kind::Infill, w)));
                    a = a.offset(-w / d);
                }
            }
            Fill::Gyroid => {
                // Die Fläche hat je Periode L etwa 2,43 / L Linie auf jeder Schicht.
                for l in gyroid(&rest, z, 2.43 * w / d) {
                    out.push(Road { kind: Kind::Infill, width: w, pts: l });
                }
            }
        }
    }
    /// Sortiert die Bahnen einer Schicht und legt die Anfänge fest.
    fn order(&self, l: &mut Layer, mut at: V2) -> V2 {
        let mut out: Vec<Road> = Vec::with_capacity(l.roads.len());
        let mut left = std::mem::take(&mut l.roads);
        // Rand, Stützen, Wände, Deckfläche, Füllung; innerhalb davon immer die nächste.
        let rank = |k: Kind| match k {
            Kind::Brim => 0,
            Kind::Support => 1,
            Kind::Inner => 2,
            Kind::Outer => 3,
            Kind::Solid => 4,
            Kind::Infill => 5,
        };
        left.sort_by_key(|r| rank(r.kind));
        for group in left.chunk_by_mut(|a, b| a.kind == b.kind) {
            let mut idx: Vec<usize> = (0..group.len()).collect();
            while !idx.is_empty() {
                let near = |r: &Road| {
                    let (a, b) = (r.pts[0], r.pts[r.pts.len() - 1]);
                    if a == b { r.pts.iter().map(|p| dist2(*p, at)).fold(f64::INFINITY, f64::min) } else { dist2(a, at).min(dist2(b, at)) }
                };
                let k = (0..idx.len()).min_by(|a, b| near(&group[idx[*a]]).total_cmp(&near(&group[idx[*b]]))).unwrap_or(0);
                let mut r = group[idx.swap_remove(k)].clone();
                let closed = r.pts.len() > 3 && r.pts[0] == r.pts[r.pts.len() - 1];
                if closed {
                    r.pts.pop();
                    match (self.seam, r.kind) {
                        (Seam::Back, Kind::Outer) => {
                            let i = (0..r.pts.len()).max_by(|a, b| (r.pts[*a][1] + r.pts[*a][0] * 1e-4).total_cmp(&(r.pts[*b][1] + r.pts[*b][0] * 1e-4))).unwrap_or(0);
                            r.pts.rotate_left(i);
                        }
                        (Seam::Corner, Kind::Outer) => {
                            let n = r.pts.len();
                            let sharp = |i: usize| {
                                let (a, b, c) = (r.pts[(i + n - 1) % n], r.pts[i], r.pts[(i + 1) % n]);
                                let t = cross2(unit2(sub2(b, a)), unit2(sub2(c, b))).atan2(dot2(unit2(sub2(b, a)), unit2(sub2(c, b))));
                                (if t < -0.3 { 10.0 - t } else { t.abs() }) - dist2(b, at) * 1e-3
                            };
                            let i = (0..n).max_by(|a, b| sharp(*a).total_cmp(&sharp(*b))).unwrap_or(0);
                            r.pts.rotate_left(i);
                        }
                        _ => start_near(&mut r.pts, at),
                    }
                    r.pts.push(r.pts[0]);
                } else if dist2(r.pts[r.pts.len() - 1], at) < dist2(r.pts[0], at) {
                    r.pts.reverse();
                }
                at = r.pts[r.pts.len() - 1];
                out.push(r);
            }
        }
        l.roads = out;
        at
    }
    fn pace(&self, k: Kind, first: bool) -> f64 {
        let v = match k {
            Kind::Outer => self.speed[0],
            Kind::Inner => self.speed[1],
            Kind::Solid | Kind::Support => (self.speed[1] + self.speed[2]) / 2.0,
            Kind::Infill => self.speed[2],
            Kind::Brim => self.speed[1],
        };
        if first { v.min(self.speed[4]) } else { v }
    }
    /// Wie stark eine Schicht gebremst wird, damit sie abkühlt.
    fn slow(&self, l: &Layer) -> f64 {
        let first = l.z <= self.first + 1e-9;
        let t: f64 = l.roads.iter().map(|r| r.length() / self.pace(r.kind, first)).sum();
        (t / self.cool.max(1e-6)).clamp(0.2, 1.0)
    }
    fn seconds(&self, l: &Layer) -> f64 {
        let first = l.z <= self.first + 1e-9;
        let slow = self.slow(l);
        let mut at = l.roads[0].pts[0];
        let mut t = 0.0;
        // Weg mit Anfahren und Bremsen.
        let run = |d: f64, v: f64| if d < v * v / self.accel { 2.0 * (d / self.accel).sqrt() } else { d / v + v / self.accel };
        for r in &l.roads {
            t += run(dist2(at, r.pts[0]), self.speed[3]);
            let v = self.pace(r.kind, first) * slow;
            // An scharfen Ecken bremst der Drucker, auf Bögen kaum.
            let mut d = 0.0;
            for i in 0..r.pts.len() - 1 {
                d += dist2(r.pts[i], r.pts[i + 1]);
                let sharp = r.pts.get(i + 2).is_none_or(|c| dot2(unit2(sub2(r.pts[i + 1], r.pts[i])), unit2(sub2(*c, r.pts[i + 1]))) < 0.8);
                if sharp {
                    t += run(d, v);
                    d = 0.0;
                }
            }
            at = r.pts[r.pts.len() - 1];
        }
        t
    }
    fn commands(&self, own: &str, usual: &str) -> String {
        let s = if own.trim().is_empty() { usual } else { own };
        s.replace("{temp}", &num(self.temp, 0)).replace("{bed}", &num(self.bed_temp, 0)).replace("{height}", &num(self.bed[2], 0))
    }
    /// Druckdatei.
    pub fn gcode(&self, job: &Job, title: &str) -> String {
        let mut o = String::with_capacity(job.layers.iter().map(|l| l.roads.iter().map(|r| r.pts.len() * 26).sum::<usize>()).sum());
        _ = writeln!(o, "; {} - PixelFlop", plain(title));
        _ = writeln!(o, ";FLAVOR:{}\n;TIME:{}\n;Filament used: {}m\n;Layer height: {}\n;LAYER_COUNT:{}", match self.flavor { Flavor::Marlin => "Marlin", Flavor::Klipper => "Klipper", Flavor::RepRap => "RepRap" }, num(job.seconds, 0), num(job.length / 1000.0, 3), num(self.layer, 3), job.layers.len());
        let usual = match self.flavor {
            Flavor::Klipper => "START_PRINT BED_TEMP={bed} EXTRUDER_TEMP={temp}\nG21\nG90\nM83",
            _ => "M140 S{bed}\nM104 S{temp}\nG21\nG90\nM83\nG28\nM190 S{bed}\nM109 S{temp}\nG92 E0\nG1 Z2 F600\nG1 X5 Y5 F3000\nG1 Z0.3 F600\nG1 X65 E9 F900\nG1 X65 Y5.4 F3000\nG1 X5 E9 F900\nG1 E-1 F2400\nG1 Z2 F600\nG1 E1 F2400",
        };
        o.push_str(&self.commands(&self.start, usual));
        o.push('\n');
        let per = |w: f64, h: f64| bead(w, h) * self.flow / (PI * self.filament * self.filament / 4.0);
        let back = self.retract.max(0.0);
        let mut at = [f64::NAN; 2];
        for (i, l) in job.layers.iter().enumerate() {
            _ = writeln!(o, ";LAYER:{i}\nG1 Z{} F600", num(l.z, 3));
            let mut feed = 0.0;
            // Der Lüfter bleibt auf dem Bett aus und läuft dann hoch.
            if i <= 3 {
                let f = self.fan.clamp(0.0, 100.0) / 100.0 * [0.0, 0.33, 0.66, 1.0][i];
                _ = writeln!(o, "{}", if f > 0.0 { format!("M106 S{}", num(f * 255.0, 0)) } else { "M107".into() });
            }
            let slow = self.slow(l);
            let mut kind = None;
            let spiral = self.vase && i >= self.bottom.max(1) as usize;
            for r in &l.roads {
                let p = r.pts[0];
                let d = dist2(at, p);
                if at[0].is_nan() || d > 0.01 && !spiral || d > self.width * 3.0 {
                    let far = at[0].is_nan() || d > 1.5 && (d > 30.0 || !clear(&l.inside, at, p));
                    if far && back > 0.0 {
                        _ = writeln!(o, "G1 E-{} F{}", num(back, 4), num(self.retract_speed * 60.0, 0));
                        if self.hop > 0.0 {
                            _ = writeln!(o, "G1 Z{} F1200", num(l.z + self.hop, 3));
                        }
                    }
                    _ = writeln!(o, "G0 X{} Y{} F{}", num(p[0], 3), num(p[1], 3), num(self.speed[3] * 60.0, 0));
                    if far && back > 0.0 {
                        if self.hop > 0.0 {
                            _ = writeln!(o, "G1 Z{} F1200", num(l.z, 3));
                        }
                        _ = writeln!(o, "G1 E{} F{}", num(back, 4), num(self.retract_speed * 60.0, 0));
                    }
                    feed = 0.0;
                }
                if kind != Some(r.kind) {
                    kind = Some(r.kind);
                    _ = writeln!(o, ";TYPE:{}", match r.kind { Kind::Outer => "WALL-OUTER", Kind::Inner => "WALL-INNER", Kind::Solid => "SKIN", Kind::Infill => "FILL", Kind::Support => "SUPPORT", Kind::Brim => "SKIRT" });
                }
                let v = self.pace(r.kind, i == 0) * slow * 60.0;
                let e = per(r.width, l.h);
                let all = r.length();
                let mut gone = 0.0;
                for w in r.pts.windows(2) {
                    let d = dist2(w[0], w[1]);
                    gone += d;
                    _ = write!(o, "G1 X{} Y{}", num(w[1][0], 3), num(w[1][1], 3));
                    if spiral && r.kind == Kind::Outer {
                        _ = write!(o, " Z{}", num(l.z - l.h * (1.0 - gone / all), 3));
                    }
                    _ = write!(o, " E{}", num(d * e, 5));
                    if v != feed {
                        _ = write!(o, " F{}", num(v, 0));
                        feed = v;
                    }
                    o.push('\n');
                }
                at = r.pts[r.pts.len() - 1];
            }
        }
        let usual = match self.flavor {
            Flavor::Klipper => "END_PRINT",
            _ => "G1 E-2 F2400\nG91\nG1 Z5 F600\nG90\nM107\nM104 S0\nM140 S0\nG28 X0\nM84",
        };
        o.push_str(&self.commands(&self.end, usual));
        o.push('\n');
        o
    }
}
/// Bleibt der gerade Weg im Teil?
fn clear(a: &Area, p: V2, q: V2) -> bool {
    let l = a.loops();
    let c = |x: V2, y: V2, z: V2| cross2(sub2(y, x), sub2(z, x));
    let m = lerp2(p, q, 0.5);
    l.iter().filter(|l| inside(l, m)).count() % 2 == 1 && !l.iter().any(|l| l.iter().zip(l.iter().cycle().skip(1)).any(|(s, t)| c(p, q, *s) * c(p, q, *t) < 0.0 && c(*s, *t, p) * c(*s, *t, q) < 0.0))
}
fn ring(mut l: Vec<V2>, kind: Kind, width: f64) -> Road {
    l.push(l[0]);
    Road { kind, width, pts: l }
}
/// Schraffur; Nachbarzeilen, die höchstens `join` auseinander enden, hängen zusammen.
#[allow(clippy::too_many_arguments)]
fn lines(a: &Area, angle: f64, step: f64, at: f64, kind: Kind, width: f64, join: f64, out: &mut Vec<Road>) {
    if a.is_empty() {
        return;
    }
    // Offene Züge, die in der vorigen Zeile geendet haben
    let mut open: Vec<Vec<V2>> = vec![];
    let mut done: Vec<Vec<V2>> = vec![];
    for (i, row) in a.hatch(angle, step, at).into_iter().enumerate() {
        let mut next = vec![];
        for [p, q] in row {
            let (p, q) = if i.is_multiple_of(2) { (p, q) } else { (q, p) };
            let k = (0..open.len()).filter(|k| dist2(open[*k][open[*k].len() - 1], p) <= join).min_by(|x, y| dist2(open[*x][open[*x].len() - 1], p).total_cmp(&dist2(open[*y][open[*y].len() - 1], p)));
            match k {
                Some(k) => {
                    let mut l = open.swap_remove(k);
                    l.extend([p, q]);
                    next.push(l);
                }
                None => next.push(vec![p, q]),
            }
        }
        done.append(&mut open);
        open = next;
    }
    done.append(&mut open);
    out.extend(done.into_iter().map(|pts| Road { kind, width, pts }));
}
/// Schnitt durch die Fläche sin x · cos y + sin y · cos z + sin z · cos x = 0 mit der Periode `size`.
fn gyroid(a: &Area, z: f64, size: f64) -> Vec<Vec<V2>> {
    if a.is_empty() {
        return vec![];
    }
    let k = TAU / size;
    // Etwas größer, damit jede Linie außerhalb beginnt.
    let [lo, hi] = a.bounds();
    let (lo, hi) = (sub2(lo, [0.1; 2]), add2(hi, [0.1; 2]));
    let (sz, cz) = (z * k).sin_cos();
    // Je nach Höhe laufen die Wellen entlang x oder y.
    let along = cz.abs() >= sz.abs();
    let (u, v) = if along { ([lo[0], hi[0]], [lo[1], hi[1]]) } else { ([lo[1], hi[1]], [lo[0], hi[0]]) };
    let n = ((u[1] - u[0]) * k / 0.35).ceil().max(2.0) as usize;
    let mut out = vec![];
    let loops = a.loops();
    let wave = |t: f64, second: bool| {
        let (s, c) = t.sin_cos();
        // r · sin(w + f) = g
        let (p, q, g) = if along { (cz, s, -sz * c) } else { (c, sz, -cz * s) };
        let m = (if along { cz } else { sz }).signum();
        let (r, f, g) = if along { (p.hypot(q), (q * m).atan2(p * m), g * m) } else { (p.hypot(q), (p * m).atan2(q * m), g * m) };
        // Bei der zweiten Form steht der Kosinus der gesuchten Größe vorn: sin z · cos x + cos y · sin x.
        let h = (g / r).clamp(-1.0, 1.0);
        if along { if second { PI - h.asin() - f } else { h.asin() - f } } else if second { -h.acos() + f } else { h.acos() + f }
    };
    let (a0, a1) = ((v[0] * k / TAU).floor() as i64 - 1, (v[1] * k / TAU).ceil() as i64 + 1);
    for second in [false, true] {
        let base: Vec<(f64, f64)> = (0..=n).map(|i| { let t = u[0] + (u[1] - u[0]) * i as f64 / n as f64; (t, wave(t * k, second) / k) }).collect();
        for j in a0..=a1 {
            let shift = j as f64 * size;
            let line: Vec<V2> = base.iter().map(|(t, w)| if along { [*t, w + shift] } else { [w + shift, *t] }).collect();
            out.extend(clip(&loops, &line));
        }
    }
    out
}
/// Teile eines Linienzugs, die in der Fläche liegen.
fn clip(loops: &[Vec<V2>], line: &[V2]) -> Vec<Vec<V2>> {
    let mut out: Vec<Vec<V2>> = vec![];
    let b = Bounds::of(line.iter().map(|p| [p[0], p[1], 0.0]));
    let edges: Vec<(V2, V2)> = loops
        .iter()
        .flat_map(|l| l.iter().copied().zip(l.iter().copied().cycle().skip(1)))
        .filter(|(a, c)| a[0].min(c[0]) <= b.max[0] && a[0].max(c[0]) >= b.min[0] && a[1].min(c[1]) <= b.max[1] && a[1].max(c[1]) >= b.min[1])
        .collect();
    let mut on = loops.iter().filter(|l| inside(l, line[0])).count() % 2 == 1;
    let mut now: Vec<V2> = if on { vec![line[0]] } else { vec![] };
    for w in line.windows(2) {
        let d = sub2(w[1], w[0]);
        let mut hit: Vec<f64> = edges
            .iter()
            .filter_map(|(a, c)| {
                let (x, y) = (cross2(d, sub2(*a, w[0])), cross2(d, sub2(*c, w[0])));
                if (x >= 0.0) == (y >= 0.0) {
                    return None;
                }
                let p = lerp2(*a, *c, x / (x - y));
                let t = dot2(sub2(p, w[0]), d) / dot2(d, d);
                (0.0..1.0).contains(&t).then_some(t)
            })
            .collect();
        hit.sort_by(f64::total_cmp);
        for t in hit {
            let p = lerp2(w[0], w[1], t);
            if on {
                now.push(p);
                out.push(std::mem::take(&mut now));
            } else {
                now = vec![p];
            }
            on = !on;
        }
        if on {
            now.push(w[1]);
        }
    }
    out.push(now);
    out.retain(|l| l.windows(2).map(|w| dist2(w[0], w[1])).sum::<f64>() > 0.3);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::make::{Prim, primitive};
    use crate::solid::{Op, boolean};
    static GO: AtomicBool = AtomicBool::new(false);

    #[test]
    fn a_full_block_uses_its_own_volume() {
        let s = primitive(Prim::Box, [20.0, 20.0, 10.0], &Frame::XY, 1).unwrap();
        let set = Setup { infill: 100.0, skirt: 0, first: 0.2, ..Default::default() };
        let j = set.slice(&[&s], &GO).unwrap();
        assert_eq!(j.layers.len(), 50);
        // Zwischen runden Bahnen bleibt Luft.
        assert!((3.5..4.05).contains(&j.volume), "{}", j.volume);
        let hollow = Setup { infill: 0.0, ..set.clone() }.slice(&[&s], &GO).unwrap();
        assert!(hollow.volume < j.volume * 0.5);
        for fill in Fill::ALL {
            let f = Setup { infill: 20.0, fill, ..set.clone() }.slice(&[&s], &GO).unwrap();
            let l = &f.layers[25];
            let core = (20.0 - 6.0 * 0.45_f64).powi(2);
            let part: f64 = l.roads.iter().filter(|r| r.kind == Kind::Infill).map(Road::length).sum::<f64>() * 0.45 / core;
            assert!((0.14..0.27).contains(&part), "{fill:?}: {part}");
            assert!(l.roads.iter().flat_map(|r| &r.pts).all(|p| (p[0] - 110.0).abs() < 10.0 && (p[1] - 110.0).abs() < 10.0));
        }
        let g = set.gcode(&j, "Würfel");
        let e: f64 = g.lines().skip_while(|l| !l.starts_with(";LAYER:0")).filter(|l| l.starts_with("G1 X")).filter_map(|l| l.split(" E").nth(1)?.split(' ').next()?.parse::<f64>().ok()).sum();
        assert!((e - j.length).abs() < j.length * 0.01, "{e} {}", j.length);
        assert!(g.is_ascii() && !g.contains("NaN") && g.matches(";LAYER:").count() == 50);
    }
    #[test]
    fn a_table_needs_support_and_a_cone_does_not() {
        let top = primitive(Prim::Box, [40.0, 40.0, 4.0], &Frame::XY.shifted(16.0), 1).unwrap();
        let leg = primitive(Prim::Box, [10.0, 10.0, 17.0], &Frame::XY, 2).unwrap();
        let s = boolean(&top, &leg, Op::Join).unwrap();
        let set = Setup { support: true, layer: 0.25, ..Default::default() };
        let j = set.slice(&[&s], &GO).unwrap();
        let has = |j: &Job, i: usize| j.layers[i].roads.iter().any(|r| r.kind == Kind::Support);
        assert!(has(&j, 0) && has(&j, 40) && !has(&j, 63) && !has(&j, 70));
        assert!(j.waste > 0.5 && j.waste < j.volume * 0.7);
        // Umgedreht steht der Tisch auf der Platte.
        let j = Setup { up: 5, ..set.clone() }.slice(&[&s], &GO).unwrap();
        assert!(!(0..j.layers.len()).any(|i| has(&j, i)));
        let big = primitive(Prim::Box, [240.0, 10.0, 10.0], &Frame::XY, 1).unwrap();
        assert!(set.slice(&[&big], &GO).unwrap().large && !j.large);
    }
    #[test]
    fn a_vase_climbs_without_steps() {
        let s = primitive(Prim::Cylinder, [30.0, 20.0, 0.0], &Frame::XY, 1).unwrap();
        let set = Setup { vase: true, ..Default::default() };
        let j = set.slice(&[&s], &GO).unwrap();
        assert!(j.layers[20].roads.len() == 1);
        let g = set.gcode(&j, "Vase");
        let z: Vec<f64> = g.lines().skip_while(|l| !l.starts_with(";LAYER:10")).filter(|l| l.starts_with("G1 X")).filter_map(|l| l.split(" Z").nth(1)?.split(' ').next()?.parse().ok()).collect();
        assert!(z.len() > 1000 && z.windows(2).all(|w| w[1] >= w[0] - 1e-9 && w[1] - w[0] < 0.05));
    }
}
