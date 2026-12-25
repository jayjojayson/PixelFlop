//! Antriebsteile als Baustein: Zahnrad, Zahnstange, Riemenscheibe und Keilwelle, dazu die Gewindereihen nach Norm.

use crate::Error;
use crate::make::{self, Loop, Region, Trace};
use crate::math::*;
use crate::parts::block;
use crate::solid::{Op, Solid, boolean, unite};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Gewindereihen: Name, Bezeichnung, Außendurchmesser und Steigung in mm.
pub const THREADS: [(&str, &[(&str, f64, f64)]); 5] = [
    (
        "M",
        &[
            ("M1.6", 1.6, 0.35), ("M2", 2.0, 0.4), ("M2.5", 2.5, 0.45), ("M3", 3.0, 0.5), ("M4", 4.0, 0.7), ("M5", 5.0, 0.8), ("M6", 6.0, 1.0), ("M8", 8.0, 1.25), ("M10", 10.0, 1.5), ("M12", 12.0, 1.75), ("M14", 14.0, 2.0), ("M16", 16.0, 2.0),
            ("M18", 18.0, 2.5), ("M20", 20.0, 2.5), ("M22", 22.0, 2.5), ("M24", 24.0, 3.0), ("M27", 27.0, 3.0), ("M30", 30.0, 3.5), ("M36", 36.0, 4.0),
        ],
    ),
    (
        "MF",
        &[
            ("M8x1", 8.0, 1.0), ("M10x1", 10.0, 1.0), ("M10x1.25", 10.0, 1.25), ("M12x1", 12.0, 1.0), ("M12x1.25", 12.0, 1.25), ("M12x1.5", 12.0, 1.5), ("M14x1.5", 14.0, 1.5), ("M16x1.5", 16.0, 1.5), ("M18x1.5", 18.0, 1.5), ("M20x1.5", 20.0, 1.5),
            ("M24x2", 24.0, 2.0), ("M30x2", 30.0, 2.0),
        ],
    ),
    (
        "UNC",
        &[
            ("#4-40", 2.845, 0.635), ("#6-32", 3.505, 0.79375), ("#8-32", 4.166, 0.79375), ("#10-24", 4.826, 25.4 / 24.0), ("1/4-20", 6.35, 1.27), ("5/16-18", 7.9375, 25.4 / 18.0), ("3/8-16", 9.525, 1.5875), ("7/16-14", 11.1125, 25.4 / 14.0),
            ("1/2-13", 12.7, 25.4 / 13.0), ("5/8-11", 15.875, 25.4 / 11.0), ("3/4-10", 19.05, 2.54), ("7/8-9", 22.225, 25.4 / 9.0), ("1-8", 25.4, 3.175),
        ],
    ),
    (
        "UNF",
        &[
            ("#4-48", 2.845, 25.4 / 48.0), ("#6-40", 3.505, 0.635), ("#8-36", 4.166, 25.4 / 36.0), ("#10-32", 4.826, 0.79375), ("1/4-28", 6.35, 25.4 / 28.0), ("5/16-24", 7.9375, 25.4 / 24.0), ("3/8-24", 9.525, 25.4 / 24.0), ("7/16-20", 11.1125, 1.27),
            ("1/2-20", 12.7, 1.27), ("5/8-18", 15.875, 25.4 / 18.0), ("3/4-16", 19.05, 1.5875), ("7/8-14", 22.225, 25.4 / 14.0), ("1-12", 25.4, 25.4 / 12.0),
        ],
    ),
    (
        "G",
        &[
            ("G1/8", 9.728, 25.4 / 28.0), ("G1/4", 13.157, 25.4 / 19.0), ("G3/8", 16.662, 25.4 / 19.0), ("G1/2", 20.955, 25.4 / 14.0), ("G3/4", 26.441, 25.4 / 14.0), ("G1", 33.249, 25.4 / 11.0), ("G1 1/4", 41.91, 25.4 / 11.0), ("G1 1/2", 47.803, 25.4 / 11.0),
            ("G2", 59.614, 25.4 / 11.0),
        ],
    ),
];
/// Durchmesser und Steigung zu einer Bezeichnung wie `M8`, `1/4-20` oder `G1/2`.
pub fn thread(name: &str) -> Option<(f64, f64)> {
    let n = name.trim();
    THREADS.iter().flat_map(|s| s.1).find(|t| t.0.eq_ignore_ascii_case(n)).map(|t| (t.1, t.2))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GearKind {
    #[default]
    Spur,
    /// Hohlrad mit Zähnen innen.
    Inner,
    Rack,
}
/// Zahnrad mit Evolventenverzahnung.
#[derive(Clone, Copy, Debug)]
pub struct Gear {
    pub kind: GearKind,
    /// Modul: Teilkreisdurchmesser durch Zähnezahl.
    pub m: f64,
    pub z: usize,
    pub width: f64,
    /// Eingriffswinkel in Grad.
    pub angle: f64,
    /// Schrägungswinkel in Grad.
    pub helix: f64,
    /// Pfeilverzahnung.
    pub double: bool,
    /// Bohrung, beim Hohlrad Außendurchmesser (0: passend), bei der Zahnstange Höhe unter den Zähnen.
    pub bore: f64,
    /// Um so viel sind die Zähne dünner.
    pub play: f64,
}
/// Rand aus Zähnen: Ecken, Kennung und Form je Abschnitt.
#[derive(Default)]
struct Rim(Loop);
impl Rim {
    fn put(&mut self, p: V2, id: u32, t: Trace) {
        self.0.pts.push(p);
        self.0.src.push((id, t));
    }
    /// Bogen um den Nullpunkt ohne seinen Endpunkt.
    fn arc(&mut self, r: f64, a: f64, b: f64, id: u32) {
        let n = ((b - a) / TAU * segments(r) as f64).ceil().max(1.0) as usize;
        (0..n).for_each(|i| self.put(polar([0.0; 2], r, a + (b - a) * i as f64 / n as f64), id, Trace::Arc { c: [0.0; 2], r }));
    }
}
impl Gear {
    pub fn pitch(&self) -> f64 {
        self.m * self.z as f64
    }
    /// Zahnprofil mit Kopf- und Fußhöhe in Modul.
    fn teeth(&self, head: f64, foot: f64, thin: f64) -> Result<Loop, Error> {
        let (z, m) = (self.z as f64, self.m);
        let w = self.angle.to_radians();
        let rp = self.pitch() / 2.0;
        let (rb, ra, rf) = (rp * w.cos(), rp + head * m, rp - foot * m);
        let inv = |a: f64| a.tan() - a;
        let half = |r: f64| PI / 2.0 / z - thin / 2.0 / rp + inv(w) - inv((rb / r).min(1.0).acos());
        if rf < 0.3 * m || half(ra) <= 0.0 || half(rf.max(rb)) >= PI / z {
            return Err(Error::Size);
        }
        // Unterhalb des Grundkreises läuft die Flanke gerade zur Mitte.
        let low = rf.max(rb);
        let mut r: Vec<f64> = (0..=8).map(|i| low + (ra - low) * (i as f64 / 8.0).powf(1.5)).collect();
        if rf < rb - 1e-6 {
            r.insert(0, rf);
        }
        let mut l = Rim::default();
        for i in 0..self.z {
            let (c, id) = (TAU * i as f64 / z, i as u32 * 4);
            let n = r.len() - 1;
            (0..n).for_each(|k| l.put(polar([0.0; 2], r[k], c - half(r[k].max(rb))), id, Trace::Free));
            l.arc(ra, c - half(ra), c + half(ra), id + 1);
            (1..=n).rev().for_each(|k| l.put(polar([0.0; 2], r[k], c + half(r[k].max(rb))), id + 2, Trace::Free));
            let end = half(rf.max(rb));
            l.arc(rf, c + end, c + TAU / z - end, id + 3);
        }
        Ok(l.0)
    }
    pub fn solid(&self, f: &Frame, feat: u32) -> Result<Solid, Error> {
        let Gear { kind, m, z, width, angle, helix, bore, play, .. } = *self;
        let most = if kind == GearKind::Rack { 2 } else { 5 };
        if m <= 0.0 || width <= 0.0 || bore < 0.0 || play < 0.0 || !(10.0..=35.0).contains(&angle) || helix.abs() > 60.0 {
            return Err(Error::Size);
        }
        if !(most..=400).contains(&z) {
            return Err(Error::Count);
        }
        let rp = self.pitch() / 2.0;
        // Verschiebung auf dem Teilkreis über die Breite.
        let run = width * helix.to_radians().tan();
        let steps = if helix == 0.0 { 1 } else { ((run.abs() / rp / 0.05).ceil() as usize).clamp(4, 120).next_multiple_of(2) };
        let levels = |k: f64| -> Vec<(f64, f64)> {
            (0..=steps)
                .map(|i| {
                    let t = i as f64 / steps as f64;
                    let s = if self.double { 0.5 - (t - 0.5).abs() } else { t };
                    (width * t, run * s * k)
                })
                .collect()
        };
        match kind {
            GearKind::Rack => {
                let base = if bore == 0.0 { 2.0 * m } else { bore };
                let (p, t) = (PI * m, angle.to_radians().tan());
                let half = |y: f64| p / 4.0 - play / 2.0 - y * t;
                if half(m) <= 0.0 {
                    return Err(Error::Size);
                }
                let mut pts = vec![[p * z as f64, -1.25 * m - base]];
                for i in (0..z).rev() {
                    let c = p * (i as f64 + 0.5);
                    if i + 1 == z {
                        pts.push([p * z as f64, -1.25 * m]);
                    }
                    pts.extend([[c + half(-1.25 * m), -1.25 * m], [c + half(m), m], [c - half(m), m], [c - half(-1.25 * m), -1.25 * m]]);
                }
                pts.extend([[0.0, -1.25 * m], [0.0, -1.25 * m - base]]);
                let mid = p * z as f64 / 2.0;
                pts.iter_mut().for_each(|q| q[0] -= mid);
                make::stack(&Region::new(Loop::polygon(pts), vec![]), f, &levels(1.0), false, feat)
            }
            GearKind::Spur => {
                let g = make::stack(&Region::new(self.teeth(1.0, 1.25, play)?, vec![]), f, &levels(1.0 / rp), true, feat)?;
                if bore == 0.0 {
                    return Ok(g);
                }
                if bore / 2.0 >= rp - 1.3 * m {
                    return Err(Error::Size);
                }
                hollow(g, f, bore, width, feat)
            }
            GearKind::Inner => {
                let outer = if bore == 0.0 { 2.0 * rp + 8.0 * m } else { bore };
                if outer / 2.0 <= rp + 1.4 * m {
                    return Err(Error::Size);
                }
                // Die Lücken haben die Form eines Zahnrads.
                let mut h = levels(1.0 / rp);
                let more = |a: (f64, f64), b: (f64, f64)| (a.0 - (b.0 - a.0) * 0.1, a.1 - (b.1 - a.1) * 0.1);
                let (lo, hi) = (more(h[0], h[1]), more(h[steps], h[steps - 1]));
                (h[0], h[steps]) = (lo, hi);
                let gap = make::stack(&Region::new(self.teeth(1.25, 1.0, -play)?, vec![]), f, &h, true, feat)?;
                let ring = make::prism(&Region::new(Loop::circle([0.0; 2], outer / 2.0, 0), vec![]), f, [0.0, width], 0.0, feat)?;
                boolean(&block(ring, 0x800), &gap, Op::Cut)
            }
        }
    }
}
fn hollow(s: Solid, f: &Frame, d: f64, h: f64, feat: u32) -> Result<Solid, Error> {
    let t = make::prism(&Region::new(Loop::circle([0.0; 2], d / 2.0, 0), vec![]), f, [-1.0, h + 1.0], 0.0, feat)?;
    boolean(&s, &block(t, 0x900), Op::Cut)
}

/// Zahnriemen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Belt {
    #[default]
    Gt2,
    Gt3,
    Htd3,
    Htd5,
    T25,
    T5,
    T10,
    Mxl,
    Xl,
}
impl Belt {
    pub const ALL: [Belt; 9] = [Belt::Gt2, Belt::Gt3, Belt::Htd3, Belt::Htd5, Belt::T25, Belt::T5, Belt::T10, Belt::Mxl, Belt::Xl];
    pub fn name(self) -> &'static str {
        ["GT2 (2 mm)", "GT2 (3 mm)", "HTD 3M", "HTD 5M", "T2.5", "T5", "T10", "MXL", "XL"][self as usize]
    }
    /// Teilung, Abstand der Wirklinie, Lückentiefe, Lückenbreite, rund?
    fn data(self) -> (f64, f64, f64, f64, bool) {
        match self {
            Belt::Gt2 => (2.0, 0.254, 0.764, 1.494, true),
            Belt::Gt3 => (3.0, 0.381, 1.169, 2.31, true),
            Belt::Htd3 => (3.0, 0.381, 1.289, 2.27, true),
            Belt::Htd5 => (5.0, 0.5715, 2.199, 3.781, true),
            Belt::T25 => (2.5, 0.26, 0.7, 1.678, false),
            Belt::T5 => (5.0, 0.42, 1.19, 3.264, false),
            Belt::T10 => (10.0, 0.93, 2.5, 6.13, false),
            Belt::Mxl => (2.032, 0.254, 0.508, 1.321, false),
            Belt::Xl => (5.08, 0.254, 1.27, 3.051, false),
        }
    }
    /// Außendurchmesser einer Scheibe.
    pub fn outer(self, z: usize) -> f64 {
        let d = self.data();
        d.0 * z as f64 / PI - 2.0 * d.1
    }
}
/// Riemenscheibe mit Bordscheiben. `play` weitet die Lücken.
#[allow(clippy::too_many_arguments)]
pub fn pulley(f: &Frame, belt: Belt, z: usize, width: f64, flange: f64, bore: f64, play: f64, feat: u32) -> Result<Solid, Error> {
    if !(8..=300).contains(&z) {
        return Err(Error::Count);
    }
    let (_, _, deep, wide, round) = belt.data();
    let r = belt.outer(z) / 2.0;
    let (deep, wide) = (deep + play / 2.0, wide + play);
    if width <= 0.0 || flange < 0.0 || play < 0.0 || bore < 0.0 || bore / 2.0 >= r - deep - 0.3 {
        return Err(Error::Size);
    }
    let mut l = Rim::default();
    let half = (wide / 2.0 / r).asin();
    let h0 = r * half.cos();
    if TAU / z as f64 <= 2.0 * half {
        return Err(Error::Size);
    }
    for i in 0..z {
        let (c, id) = (TAU * i as f64 / z as f64, i as u32 * 4);
        let d = polar([0.0; 2], 1.0, c);
        let at = |x: f64, y: f64| add2(mul2(d, y), mul2(perp(d), x));
        if round {
            // Kreis durch beide Ränder und den Grund.
            let t = deep - (r - h0);
            let q = (wide * wide / 4.0 + t * t) / (2.0 * t);
            let m = h0 - t + q;
            let a = (wide / 2.0).atan2(m - h0);
            let n = 12;
            (0..n).for_each(|k| {
                let w = -a + 2.0 * a * k as f64 / n as f64;
                l.put(at(q * w.sin(), m - q * w.cos()), id, Trace::Arc { c: at(0.0, m), r: q });
            });
        } else {
            let b = wide / 2.0 - deep * 25f64.to_radians().tan();
            for (k, p) in [[-wide / 2.0, h0], [-b, r - deep], [b, r - deep]].into_iter().enumerate() {
                l.put(at(p[0], p[1]), id + k as u32, Trace::Line);
            }
        }
        l.arc(r, c + half, c + TAU / z as f64 - half, id + 3);
    }
    let body = make::prism(&Region::new(l.0, vec![]), f, [flange, flange + width], 0.0, feat)?;
    let mut all = vec![Arc::new(body)];
    if flange > 0.0 {
        for (k, h) in [[0.0, flange], [flange + width, 2.0 * flange + width]].into_iter().enumerate() {
            let s = make::prism(&Region::new(Loop::circle([0.0; 2], r + deep.max(1.0) + 0.5, 0), vec![]), f, h, 0.0, feat)?;
            all.push(Arc::new(block(s, 0x801 + k as u32)));
        }
    }
    let s = unite(&all)?;
    if bore == 0.0 { Ok(s) } else { hollow(s, f, bore, width + 2.0 * flange, feat) }
}

/// Gängige Keilwellen: Bezeichnung, Keile, Innen- und Außendurchmesser, Keilbreite.
pub const SPLINES: [(&str, usize, f64, f64, f64); 9] = [
    ("6x11x14", 6, 11.0, 14.0, 3.0),
    ("6x13x16", 6, 13.0, 16.0, 3.5),
    ("6x16x20", 6, 16.0, 20.0, 4.0),
    ("6x18x22", 6, 18.0, 22.0, 5.0),
    ("6x21x25", 6, 21.0, 25.0, 5.0),
    ("6x23x26", 6, 23.0, 26.0, 6.0),
    ("6x26x30", 6, 26.0, 30.0, 6.0),
    ("6x28x32", 6, 28.0, 32.0, 7.0),
    ("8x32x36", 8, 32.0, 36.0, 6.0),
];
/// Welle mit geraden Keilen; `grow` vergrößert alle Seiten für eine Nabe.
#[allow(clippy::too_many_arguments)]
pub fn splined(f: &Frame, n: usize, inner: f64, outer: f64, b: f64, h: [f64; 2], grow: f64, feat: u32) -> Result<Solid, Error> {
    if !(1..=60).contains(&n) {
        return Err(Error::Count);
    }
    let (r, q, b) = (inner / 2.0 + grow, outer / 2.0 + grow, b / 2.0 + grow);
    if r <= 0.0 || q <= r || b <= 0.0 || b >= r || (b / r).asin() >= PI / n as f64 - 1e-3 {
        return Err(Error::Size);
    }
    let (lo, hi) = ((b / r).asin(), (b / q).asin());
    let mut l = Rim::default();
    for i in 0..n {
        let (c, id) = (TAU * i as f64 / n as f64, i as u32 * 4);
        l.put(polar([0.0; 2], r, c - lo), id, Trace::Line);
        l.arc(q, c - hi, c + hi, id + 1);
        l.put(polar([0.0; 2], q, c + hi), id + 2, Trace::Line);
        l.arc(r, c + lo, c + TAU / n as f64 - lo, id + 3);
    }
    make::prism(&Region::new(l.0, vec![]), f, h, 0.0, feat)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64, tol: f64) {
        assert!((a - b).abs() <= tol * b.abs().max(1e-9), "{a} statt {b}");
    }
    fn vol(s: &Solid) -> f64 {
        s.mass().volume
    }
    const G: Gear = Gear { kind: GearKind::Spur, m: 2.0, z: 20, width: 8.0, angle: 20.0, helix: 0.0, double: false, bore: 0.0, play: 0.0 };

    #[test]
    fn gears_mesh_without_touching() {
        let g = G.solid(&Frame::XY, 1).unwrap();
        near(g.bounds().size()[0], 44.0, 1e-3);
        // Die Zähne füllen etwa den Teilkreis.
        near(vol(&g), PI * 400.0 * 8.0, 0.03);
        for helix in [0.0, 20.0] {
            let a = Gear { helix, play: 0.1, ..G };
            let b = Gear { helix: -helix, z: 31, ..a };
            let (s, t) = (a.solid(&Frame::XY, 1).unwrap(), b.solid(&Frame::XY, 2).unwrap());
            // Zahn auf Lücke: 31 Zähne haben gegenüber dem ersten eine Lücke.
            for k in 0..4 {
                let w = TAU / 20.0 * k as f64 / 4.0;
                let s = s.mapped(&Map::turn([0.0; 3], [0.0, 0.0, 1.0], w), |n| n);
                let t = t.mapped(&Map::turn([0.0; 3], [0.0, 0.0, 1.0], -w * 20.0 / 31.0).then(&Map::shift([51.0, 0.0, 0.0])), |n| n);
                assert!(vol(&boolean(&s, &t, Op::Intersect).unwrap()) < 0.02, "{helix} {k}");
            }
        }
        let ring = Gear { kind: GearKind::Inner, z: 50, play: 0.1, ..G }.solid(&Frame::XY, 3).unwrap();
        let s = Gear { play: 0.1, ..G }.solid(&Frame::XY, 1).unwrap().mapped(&Map::shift([30.0, 0.0, 0.0]), |n| n);
        // Im Hohlrad steht Zahn in Lücke.
        assert!(vol(&boolean(&s, &ring, Op::Intersect).unwrap()) < 0.02);
        assert!(boolean(&s, &ring, Op::Join).unwrap().check().is_ok());
        let r = Gear { kind: GearKind::Rack, z: 10, ..G }.solid(&Frame::XY, 1).unwrap();
        near(r.bounds().size()[0], PI * 20.0, 1e-9);
        near(vol(&r), (PI * 20.0 * 4.0 + 10.0 * 4.5 * (PI + 0.5 * 20f64.to_radians().tan())) * 8.0, 1e-9);
        let d = Gear { helix: 30.0, double: true, bore: 8.0, ..G }.solid(&Frame::XY, 1).unwrap();
        near(vol(&d), vol(&g) - PI * 16.0 * 8.0, 5e-3);
        assert_eq!(Gear { z: 3, ..G }.solid(&Frame::XY, 1).unwrap_err(), Error::Count);
    }
    #[test]
    fn pulleys_and_splines() {
        for b in Belt::ALL {
            let s = pulley(&Frame::XY, b, 20, 7.0, 1.0, 5.0, 0.1, 1).unwrap();
            near(s.bounds().size()[2], 9.0, 1e-9);
            assert!(s.parts() == 1 && vol(&s) < PI * (b.outer(20) / 2.0 + 4.0).powi(2) * 9.0, "{b:?}");
        }
        near(Belt::Gt2.outer(20), 12.22, 1e-3);
        for (_, n, d, o, b) in SPLINES {
            let s = splined(&Frame::XY, n, d, o, b, [0.0, 10.0], 0.0, 1).unwrap();
            let hub = splined(&Frame::XY, n, d, o, b, [-1.0, 11.0], 0.1, 2).unwrap();
            near(s.bounds().size()[0], o, 2e-3);
            assert!(boolean(&s, &hub, Op::Cut).unwrap().is_empty());
        }
        assert_eq!(thread("g1/2"), Some((20.955, 25.4 / 14.0)));
        assert!(thread("M7").is_none());
    }
}
