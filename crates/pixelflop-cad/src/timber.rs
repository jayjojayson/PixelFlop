//! Holz als durchgehender Stoff: Jahresringe um ein Mark, das neben dem Körper liegt. Längsseiten zeigen dadurch von selbst
//! Fladern und Streifen, Stirnseiten Ringe, und über runde Kanten läuft die Maserung ohne Naht. `grain.wgsl` rechnet dasselbe.

use crate::math::*;

type F3 = [f32; 3];

/// Was gerechnet wird: Holz oder Spuren der Bearbeitung auf Metall. Die Nummer steht auch in `grain.wgsl`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Trace {
    #[default]
    Wood = 0,
    Turned = 1,
    Sunburst = 2,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Timber {
    pub trace: Trace,
    /// Richtung der Fasern: 0, 1 oder 2.
    pub along: usize,
    /// Mitte des Körpers, grob gerastet, damit die Maserung beim Ändern nicht mitwandert.
    pub mid: V3,
    pub base: [u8; 3],
    /// Vergrößerung gegenüber echtem Holz.
    pub scale: f64,
}

fn rnd(x: i32, y: i32, z: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(374_761_393).wrapping_add((y as u32).wrapping_mul(668_265_263)).wrapping_add((z as u32).wrapping_mul(2_246_822_519));
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h = (h ^ (h >> 16)).wrapping_mul(2_654_435_769);
    ((h >> 12) & 0xffff) as f32 / 65535.0
}
/// Weiches Rauschen im Raum, -1 bis 1.
fn noise(x: f32, y: f32, z: f32) -> f32 {
    let (i, j, k) = (x.floor(), y.floor(), z.floor());
    let s = |t: f32| t * t * (3.0 - 2.0 * t);
    let (u, v, w) = (s(x - i), s(y - j), s(z - k));
    let (i, j, k) = (i as i32, j as i32, k as i32);
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let row = |j: i32, k: i32| mix(rnd(i, j, k), rnd(i + 1, j, k), u);
    let a = mix(mix(row(j, k), row(j + 1, k), v), mix(row(j, k + 1), row(j + 1, k + 1), v), w);
    a * 2.0 - 1.0
}
fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
impl Timber {
    pub fn new(b: &Bounds, base: [u8; 3], scale: f64) -> Timber {
        let s = b.size();
        let along = if s[0] >= s[1] * 0.999 && s[0] >= s[2] * 0.999 { 0 } else if s[1] >= s[2] * 0.999 { 1 } else { 2 };
        let grid = 40.0 * scale;
        let mid = b.center().map(|v| if v.is_finite() { (v / grid).round() * grid } else { 0.0 });
        Timber { trace: Trace::Wood, along, mid, base, scale }
    }
    /// Drehrillen oder Strahlen um die Achse, um die der Körper am ehesten rund ist.
    pub fn metal(b: &Bounds, base: [u8; 3], scale: f64, trace: Trace) -> Timber {
        let s = b.size();
        let odd = |i: usize| (s[(i + 1) % 3] - s[(i + 2) % 3]).abs() / s[(i + 1) % 3].max(s[(i + 2) % 3]).max(1e-9);
        let along = [2, 0, 1].into_iter().reduce(|a, b| if odd(b) < odd(a) - 1e-3 { b } else { a }).unwrap_or(2);
        Timber { trace, along, mid: b.center().map(|v| if v.is_finite() { v } else { 0.0 }), base, scale }
    }
    fn traced(&self, [x, y, z]: F3, end: f32, step: f32) -> F3 {
        let keep = |size: f32| 1.0 - smooth(0.3, 0.9, step / size);
        let r = (y * y + z * z).sqrt();
        let (c, s) = if r > 1e-4 { (y / r, z / r) } else { (1.0, 0.0) };
        // Zwei gegenüberliegende helle Keile, wie sie auf rundum bearbeitetem Metall stehen.
        let beam = (c * c - s * s) * end;
        let k = if self.trace == Trace::Turned {
            let line = |t: f32| 0.6 * noise(t / 0.8, 0.5, 3.5) * keep(0.8) + 0.5 * noise(t / 0.3, 0.5, 8.5) * keep(0.3);
            0.88 + 0.16 * (line(r) * end + line(x) * (1.0 - end)) + 0.09 * beam
        } else {
            let ray = |f: f32, seed: f32| noise(c * f, s * f, seed) * keep(r.max(1e-6) / f);
            0.86 + 0.13 * ray(38.0, 2.5) + 0.09 * ray(13.0, 6.5) + 0.07 * noise(c * 2.2, s * 2.2, 4.5) * end + 0.1 * beam
        };
        self.base.map(|b| (b as f32 / 255.0 * k).clamp(0.0, 1.0))
    }
    /// Farbe an einem Punkt. `step` ist der Abstand zum nächsten Bildpunkt in Millimetern: Was feiner ist, verschwindet.
    pub fn color(&self, p: V3, n: V3, step: f32) -> F3 {
        let q: F3 = std::array::from_fn(|i| ((p[(self.along + i) % 3] - self.mid[(self.along + i) % 3]) / self.scale) as f32);
        let [x, y, z] = q;
        let step = step / self.scale as f32;
        if self.trace != Trace::Wood {
            let e = n[self.along] as f32;
            return self.traced(q, e * e, step);
        }
        let keep = |size: f32| 1.0 - smooth(0.3, 0.9, step / size);
        // Das Mark wandert langsam, dadurch schneidet eine Längsseite die Ringe schräg an: So entstehen Fladern.
        let u = y + 24.0 + 20.0 * noise(x / 310.0, 3.5, 7.5) + 4.0 * noise(x / 120.0, y / 45.0, z / 45.0);
        let v = z + 66.0 + 34.0 * noise(x / 270.0, 11.5, 2.5) + 5.0 * noise(x / 95.0, y / 38.0 + 9.0, z / 38.0);
        let r = (u * u + v * v).sqrt() + 0.7 * noise(x / 42.0, y / 9.0, z / 9.0);
        let g = r / 4.2 + 0.8 * noise(r / 19.0, 0.5, 5.5);
        let ring = g.floor();
        let f = g - ring;
        // Frühholz dunkelt langsam nach, das Spätholz endet scharf.
        let strong = 0.4 + 0.6 * rnd(ring as i32, 17, 5);
        let s = step / 4.2;
        let late = f * f * f * (1.0 - smooth((1.0 - s).min(0.9), 1.0, f)) * strong;
        let late = 0.14 + (late - 0.14) * keep(4.2);
        let fiber = 0.6 * noise(x / 60.0, y / 1.3, z / 1.3) * keep(1.3) + 0.5 * noise(x / 24.0, y / 0.5, z / 0.5) * keep(0.5);
        let pore = 0.07 + (smooth(0.35, 0.75, noise(x / 8.0, y / 0.6, z / 0.6)) * (1.0 - 0.6 * f) - 0.07) * keep(0.6);
        let cloud = noise(x / 180.0, y / 26.0, z / 26.0);
        let k = (0.24 + 0.85 * late + 0.10 * fiber + 0.10 * cloud).clamp(0.0, 1.0);
        let end = smooth(0.55, 0.95, (n[self.along] as f32).abs());
        let shade = (1.0 - 0.3 * pore) * (1.0 - 0.2 * end);
        let (light, dark): (F3, F3) = ([1.17, 1.16, 1.13], [0.60, 0.47, 0.36]);
        std::array::from_fn(|i| (self.base[i] as f32 / 255.0 * (light[i] + (dark[i] - light[i]) * k) * shade).clamp(0.0, 1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metal_turns_around_the_axis() {
        let b = |s: V3| Bounds { min: [0.0; 3], max: s };
        for (s, a) in [([60.0, 60.0, 8.0], 2), ([200.0, 30.0, 30.0], 0), ([30.0, 80.0, 30.0], 1), ([20.0; 3], 2)] {
            assert_eq!(Timber::metal(&b(s), [200; 3], 1.0, Trace::Turned).along, a);
        }
        let up = [0.0, 0.0, 1.0];
        let at = |t: &Timber, r: f64, a: f64| t.color([30.0 + r * a.cos(), 30.0 + r * a.sin(), 8.0], up, 0.0)[1];
        let way = |t: &Timber, f: &dyn Fn(f64) -> (f64, f64)| (0..200).map(|i| { let (p, q) = (f(i as f64), f(i as f64 + 1.0)); (at(t, p.0, p.1) - at(t, q.0, q.1)).abs() }).sum::<f32>();
        let (ring, ray): (&dyn Fn(f64) -> (f64, f64), &dyn Fn(f64) -> (f64, f64)) = (&|i| (20.0, i * 0.01), &|i| (10.0 + i * 0.08, 0.7));
        let t = Timber::metal(&b([60.0, 60.0, 8.0]), [200; 3], 1.0, Trace::Turned);
        assert!(way(&t, ray) > 4.0 * way(&t, ring));
        let t = Timber::metal(&b([60.0, 60.0, 8.0]), [200; 3], 1.0, Trace::Sunburst);
        assert!(way(&t, ring) > 20.0 * way(&t, ray));
    }
    #[test]
    fn grain_follows_the_longest_side() {
        let b = |s: V3| Bounds { min: [0.0; 3], max: s };
        for (i, s) in [[400.0, 100.0, 20.0], [100.0, 400.0, 20.0], [20.0, 30.0, 400.0]].into_iter().enumerate() {
            let t = Timber::new(&b(s), [190, 142, 92], 1.0);
            assert_eq!(t.along, i);
            // Längs der Fasern ändert sich wenig, quer dazu viel.
            let n: V3 = std::array::from_fn(|k| f64::from(u8::from(k == (i + 2) % 3)));
            let run = |k: usize| {
                let at = |d: f64| { let mut p = [10.0; 3]; p[k] += d; t.color(p, n, 0.0)[1] };
                (0..200).map(|j| (at(j as f64 * 0.5 + 0.5) - at(j as f64 * 0.5)).abs()).sum::<f32>()
            };
            assert!(run((i + 1) % 3) > 3.0 * run(i), "{} {}", run((i + 1) % 3), run(i));
        }
        // Aus der Ferne bleibt der mittlere Ton.
        let t = Timber::new(&b([400.0, 100.0, 20.0]), [190, 142, 92], 1.0);
        let mean = |step: f32| (0..4000).map(|i| t.color([i as f64 * 0.09, (i * 37 % 997) as f64 * 0.1, 20.0], [0.0, 0.0, 1.0], step)[1]).sum::<f32>() / 4000.0;
        assert!((mean(0.0) - mean(30.0)).abs() < 0.03, "{} {}", mean(0.0), mean(30.0));
    }
}
