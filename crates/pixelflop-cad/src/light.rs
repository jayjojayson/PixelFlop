//! Licht und Objektiv eines gerenderten Bildes: eigene Leuchten, ein Rundumbild als Umgebung, Brennweite und Schärfe.

use crate::math::*;
use serde::{Deserialize, Serialize};
use std::f32::consts::{PI as PI32, TAU};

type F3 = [f32; 3];

/// Objektiv der Kamera.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Lens {
    /// Brennweite in Millimetern, bezogen auf Kleinbild.
    pub mm: f64,
    /// Unschärfe vor und hinter dem scharfen Punkt, 0 bis 1; 0 zeigt alles scharf.
    pub blur: f64,
    /// Punkt, auf den scharf gestellt ist; ohne ihn die Mitte des Ausschnitts.
    pub focus: Option<V3>,
}
impl Default for Lens {
    fn default() -> Self {
        Lens { mm: NORMAL, blur: 0.0, focus: None }
    }
}
/// Brennweite, die der Ansicht im Fenster entspricht.
pub const NORMAL: f64 = 42.0;
impl Lens {
    /// Abstand der Kamera als Vielfaches des Ausschnitts; das Kleinbild ist 24 mm hoch.
    pub fn far(&self) -> f64 {
        self.mm.clamp(10.0, 600.0) / 24.0
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Form {
    /// Leuchtende Fläche, weiches Licht.
    #[default]
    Area,
    /// Leuchtet in alle Richtungen.
    Point,
    /// Lichtkegel.
    Spot,
}
impl Form {
    pub const ALL: [Form; 3] = [Form::Area, Form::Point, Form::Spot];
    pub fn name(self, de: bool) -> &'static str {
        let (d, e) = match self {
            Form::Area => ("Flächenlicht", "Area light"),
            Form::Point => ("Punktlicht", "Point light"),
            Form::Spot => ("Strahler", "Spotlight"),
        };
        if de { d } else { e }
    }
}
/// Eine eigene Leuchte. Lage und Größe zählen im Verhältnis zum Modell, damit sie zu jeder Größe passen.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Lamp {
    pub form: Form,
    pub on: bool,
    /// Himmelsrichtung und Höhe in Grad, von der Mitte des Modells aus.
    pub way: [f64; 2],
    /// Abstand und Größe als Vielfaches der Modellgröße.
    pub far: f64,
    pub size: f64,
    pub color: [u8; 3],
    /// Helligkeit, 1 ist kräftig.
    pub power: f32,
    /// Öffnung des Lichtkegels in Grad.
    pub angle: f64,
    /// Punkt, auf den sie zeigt; sonst die Mitte des Modells.
    pub aim: Option<V3>,
}
impl Default for Lamp {
    fn default() -> Self {
        Lamp { form: Form::Area, on: true, way: [-120.0, 45.0], far: 1.5, size: 0.6, color: [255, 244, 229], power: 1.0, angle: 40.0, aim: None }
    }
}
impl Lamp {
    pub fn new(form: Form) -> Lamp {
        Lamp { form, size: if form == Form::Area { 0.6 } else { 0.08 }, ..Default::default() }
    }
}

fn add3(a: F3, b: F3, k: f32) -> F3 {
    [a[0] + b[0] * k, a[1] + b[1] * k, a[2] + b[2] * k]
}
fn dot3(a: F3, b: F3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
/// Leuchte, fertig zum Rechnen.
pub(crate) struct Bulb {
    form: Form,
    at: F3,
    n: F3,
    u: F3,
    v: F3,
    half: f32,
    /// Lichtstärke je Farbe.
    c: F3,
    /// Kegel: innen volles, außen kein Licht.
    cone: [f32; 2],
    near: f32,
}
impl Bulb {
    /// `mid` und `size` beschreiben das Modell, `zero` den Ursprung der Rechnung.
    pub fn new(l: &Lamp, mid: V3, size: f64, zero: V3) -> Bulb {
        let size = size.max(1e-6);
        let (yaw, up) = (l.way[0].to_radians(), l.way[1].to_radians());
        let at = mad(mid, [up.cos() * yaw.cos(), up.cos() * yaw.sin(), up.sin()], l.far.max(0.05) * size);
        let n = unit(sub(l.aim.unwrap_or(mid), at));
        let n = if len(n) > 0.5 { n } else { [0.0, 0.0, -1.0] };
        let u = unit(cross(if n[2].abs() < 0.99 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] }, n));
        let f = |v: V3| v.map(|x| x as f32);
        let half = (l.size.max(0.005) * size / 2.0) as f32;
        // Mit Stärke 1 kommt aus dem anderthalbfachen Abstand etwa so viel Licht an wie von der Sonne.
        let k = l.power.max(0.0) * 3.0 * (1.5 * size as f32).powi(2);
        let half_angle = (l.angle.clamp(2.0, 170.0) / 2.0).to_radians();
        Bulb { form: l.form, at: f(sub(at, zero)), n: f(n), u: f(u), v: f(cross(n, u)), half, c: linear(l.color).map(|c| c * k), cone: [(half_angle * 0.8).cos() as f32, half_angle.cos() as f32], near: (0.1 * size as f32).powi(2) }
    }
    fn beam(&self, c: f32) -> f32 {
        let t = ((c - self.cone[1]) / (self.cone[0] - self.cone[1]).max(1e-6)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }
    /// Licht an einem Punkt: Richtung, Entfernung und Stärke bei senkrechtem Einfall.
    pub fn shine(&self, p: F3, a: f32, b: f32) -> Option<(F3, f32, F3)> {
        let (x, y) = if self.form == Form::Area { (2.0 * a - 1.0, 2.0 * b - 1.0) } else { (a.sqrt() * (b * TAU).cos(), a.sqrt() * (b * TAU).sin()) };
        let (u, v) = if self.form == Form::Point {
            let w = add3(self.at, p, -1.0).map(f64::from);
            let u = unit(cross(if w[2].abs() < 0.9 * len(w) { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] }, w));
            (u.map(|x| x as f32), unit(cross(w, u)).map(|x| x as f32))
        } else {
            (self.u, self.v)
        };
        let q = add3(add3(self.at, u, x * self.half), v, y * self.half);
        let l = add3(q, p, -1.0);
        let d2 = dot3(l, l);
        let t = d2.sqrt().max(1e-9);
        let l = l.map(|x| x / t);
        let c = -dot3(l, self.n);
        let k = match self.form {
            Form::Area => c.max(0.0),
            Form::Point => 1.0,
            Form::Spot => self.beam(c),
        };
        (k > 0.0).then(|| (l, t, self.c.map(|v| v * k / d2.max(self.near))))
    }
    /// Zwanzig Zahlen für die Grafikkarte.
    pub fn pack(&self) -> [u32; 20] {
        let v = |a: F3, b: f32| [a[0].to_bits(), a[1].to_bits(), a[2].to_bits(), b.to_bits()];
        let all = [v(self.at, self.half), v(self.n, self.near), v(self.u, self.cone[0]), v(self.v, self.cone[1]), v(self.c, self.form as u8 as f32)];
        std::array::from_fn(|i| all[i / 4][i % 4])
    }
    /// Die Leuchte selbst, wie sie sich in glatten Flächen spiegelt.
    pub fn seen(&self, o: F3, d: F3, far: f32) -> F3 {
        let w = add3(self.at, o, -1.0);
        let c = -dot3(d, self.n);
        let (t, k) = if self.form == Form::Point {
            let t = dot3(w, d);
            let q = add3(w, d, -t);
            (t, if dot3(q, q) < self.half * self.half { 1.0 / (PI32 * self.half * self.half) } else { 0.0 })
        } else {
            if c < 1e-4 {
                return [0.0; 3];
            }
            let t = -dot3(w, self.n) / c;
            let q = add3(d.map(|v| v * t), w, -1.0);
            let (x, y) = (dot3(q, self.u), dot3(q, self.v));
            let r = self.half;
            (t, match self.form {
                Form::Area if x.abs() < r && y.abs() < r => 1.0 / (4.0 * r * r),
                Form::Spot if x * x + y * y < r * r => self.beam(c) / (PI32 * r * r),
                _ => 0.0,
            })
        };
        if t <= 0.0 || t >= far || k <= 0.0 {
            return [0.0; 3];
        }
        let l = self.c.map(|v| v * k);
        // Kleine Leuchten wären im Spiegel beliebig hell.
        let top = l[0].max(l[1]).max(l[2]);
        if top > 12.0 { l.map(|v| v * 12.0 / top) } else { l }
    }
}
fn linear(c: [u8; 3]) -> F3 {
    c.map(|v| {
        let v = f32::from(v) / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    })
}

/// Rundumbild als Umgebung: links nach rechts einmal herum, oben der Himmel.
#[derive(Debug)]
pub struct Pano {
    w: usize,
    h: usize,
    px: Vec<F3>,
    /// Feld, nach dem helle Stellen gezielt getroffen werden: Spalten, Zeilen, Anteile und ihre Summen.
    grid: [usize; 2],
    part: Vec<f32>,
    sum: Vec<f64>,
}
impl PartialEq for Pano {
    fn eq(&self, o: &Pano) -> bool {
        std::ptr::eq(self, o)
    }
}
const WIDE: usize = 4096;
impl Pano {
    /// Aus linearen Werten. Die Helligkeit wird so angepasst, dass verschiedene Bilder gleich hell wirken.
    pub fn new(w: usize, h: usize, px: Vec<F3>) -> Option<Pano> {
        if w < 4 || h < 2 || px.len() != w * h {
            return None;
        }
        let mut px: Vec<F3> = px.into_iter().map(|p| p.map(|v| if v.is_finite() { v.clamp(0.0, 1e5) } else { 0.0 })).collect();
        let (mut w, mut h) = (w, h);
        let k = w.div_ceil(WIDE);
        if k > 1 && h / k > 1 {
            let (a, b) = (w / k, h / k);
            px = (0..a * b)
                .map(|i| {
                    let mut s = [0.0; 3];
                    (0..k * k).for_each(|j| s = add3(s, px[(i / a * k + j / k) * w + i % a * k + j % k], 1.0));
                    s.map(|v| v / (k * k) as f32)
                })
                .collect();
            (w, h) = (a, b);
        }
        let lum = |p: F3| dot3(p, [0.3, 0.5, 0.2]);
        let grid = [w.min(256), h.min(128)];
        let mut part = vec![0.0f64; grid[0] * grid[1]];
        // Licht, das von oben auf eine waagrechte Fläche fällt, samt etwas vom Rest.
        let (mut all, mut much) = (0.0f64, 0.0f64);
        for y in 0..h {
            let a = (y as f64 + 0.5) / h as f64 * PI;
            let (s, up) = (a.sin(), a.cos().max(0.0) + 0.15);
            for x in 0..w {
                let l = f64::from(lum(px[y * w + x]));
                part[y * grid[1] / h * grid[0] + x * grid[0] / w] += l * s;
                all += l * s * up;
                much += s * up;
            }
        }
        if all <= 0.0 {
            return None;
        }
        let k = (0.8 * much / all) as f32;
        px.iter_mut().for_each(|p| *p = p.map(|v| v * k));
        let total: f64 = part.iter().sum();
        let mut run = 0.0;
        let sum = part.iter().map(|v| { run += v / total; run }).collect();
        Some(Pano { w, h, px, grid, part: part.iter().map(|v| (v / total) as f32).collect(), sum })
    }
    /// Lage im Bild, 0 bis 1.
    fn spot(d: F3) -> [f32; 2] {
        [(0.5 - d[1].atan2(d[0]) / TAU).rem_euclid(1.0), d[2].clamp(-1.0, 1.0).acos() / PI32]
    }
    pub(crate) fn light(&self, d: F3) -> F3 {
        let [u, v] = Self::spot(d);
        let (x, y) = (u * self.w as f32 - 0.5, (v * self.h as f32 - 0.5).clamp(0.0, self.h as f32 - 1.0));
        let (fx, fy) = (x - x.floor(), y - y.floor());
        let at = |i: i64, j: usize| self.px[j.min(self.h - 1) * self.w + i.rem_euclid(self.w as i64) as usize];
        let (i, j) = (x.floor() as i64, y as usize);
        let mix = |a: F3, b: F3, k: f32| add3(a.map(|v| v * (1.0 - k)), b, k);
        mix(mix(at(i, j), at(i + 1, j), fx), mix(at(i, j + 1), at(i + 1, j + 1), fx), fy)
    }
    /// Bildpunkte, dann Anteile und Summen des Felds, dazu beide Maße.
    pub(crate) fn pack(&self, color: impl Fn(F3) -> u32 + Sync) -> (Vec<u32>, [u32; 2], [u32; 2]) {
        let mut v: Vec<u32> = self.px.iter().map(|p| color(*p)).collect();
        v.extend(self.part.iter().map(|p| p.to_bits()));
        v.extend(self.sum.iter().map(|p| (*p as f32).to_bits()));
        (v, [self.w as u32, self.h as u32], [self.grid[0] as u32, self.grid[1] as u32])
    }
    /// Wie wahrscheinlich `pick` eine Richtung liefert, je Raumwinkel.
    pub(crate) fn odds(&self, d: F3) -> f32 {
        let [u, v] = Self::spot(d);
        let [a, b] = self.grid;
        let (x, y) = (((u * a as f32) as usize).min(a - 1), ((v * b as f32) as usize).min(b - 1));
        self.part[y * a + x] * (a * b) as f32 / (2.0 * PI32 * PI32 * (v * PI32).sin().max(1e-4))
    }
    /// Richtung zu einer Stelle, helle häufiger.
    pub(crate) fn pick(&self, r: [f32; 3]) -> F3 {
        let [a, _] = self.grid;
        let i = self.sum.partition_point(|s| *s < f64::from(r[0])).min(self.sum.len() - 1);
        let u = ((i % a) as f32 + r[1]) / a as f32;
        let v = ((i / a) as f32 + r[2]) / self.grid[1] as f32 * PI32;
        let w = (0.5 - u) * TAU;
        [v.sin() * w.cos(), v.sin() * w.sin(), v.cos()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_surround_picture_is_hit_where_it_is_bright() {
        // Grauer Raum mit einer sehr hellen Stelle.
        let (w, h) = (64, 32);
        let mut px = vec![[0.2; 3]; w * h];
        px[8 * w + 40] = [400.0; 3];
        let p = Pano::new(w, h, px).unwrap();
        let lit = p.light(p.pick([0.5, 0.5, 0.5]));
        assert!(lit[0] > 10.0, "{lit:?}");
        // Die Wahrscheinlichkeiten ergeben über alle Richtungen eins.
        let (mut s, n) = (0.0, 400);
        for y in 0..n {
            for x in 0..n {
                let (z, a) = (2.0 * (y as f32 + 0.5) / n as f32 - 1.0, (x as f32 + 0.5) / n as f32 * TAU);
                let r = (1.0 - z * z).sqrt();
                s += p.odds([r * a.cos(), r * a.sin(), z]) * 4.0 * PI32 / (n * n) as f32;
            }
        }
        assert!((s - 1.0).abs() < 0.05, "{s}");
        let d = p.pick([0.1, 0.3, 0.7]);
        assert!((dot3(d, d) - 1.0).abs() < 1e-4 && p.odds(d) > 0.0);
        assert!(Pano::new(8, 4, vec![[0.0; 3]; 32]).is_none());
    }
    #[test]
    fn lamps_shine_where_they_point() {
        let l = Lamp { form: Form::Spot, way: [0.0, 90.0], far: 2.0, size: 0.01, angle: 30.0, ..Default::default() };
        let b = Bulb::new(&l, [0.0; 3], 10.0, [0.0; 3]);
        let at = |x: f32| b.shine([x, 0.0, 0.0], 0.0, 0.0).map_or(0.0, |s| s.2[0]);
        assert!(at(0.0) > 0.5 && at(20.0) == 0.0);
        let p = Bulb::new(&Lamp { form: Form::Point, ..l.clone() }, [0.0; 3], 10.0, [0.0; 3]);
        assert!(p.shine([20.0, 0.0, 0.0], 0.0, 0.0).unwrap().2[0] > 0.0);
        assert!(p.seen([0.0; 3], [0.0, 0.0, 1.0], 100.0)[0] > 1.0 && p.seen([0.0; 3], [1.0, 0.0, 0.0], 100.0)[0] == 0.0);
        let a = Bulb::new(&Lamp { form: Form::Area, size: 1.0, ..l }, [0.0; 3], 10.0, [0.0; 3]);
        assert!(a.seen([0.0; 3], [0.0, 0.0, 1.0], 100.0)[0] > 0.0 && a.seen([0.0; 3], [0.0, 0.0, 1.0], 5.0)[0] == 0.0);
        assert!(a.shine([0.0, 0.0, 30.0], 0.5, 0.5).is_none(), "von hinten dunkel");
    }
}
