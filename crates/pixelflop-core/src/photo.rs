//! Fotos entwickeln: Weißabgleich, Belichtung, Tonwerte, Klarheit, Rauschen und Objektivfehler.

use crate::area::{Area, LOCAL};
use crate::buffer::{PixelBuf, lumaf};
use crate::color::{decode_srgb, encode_srgb};
use crate::filters::{box_blur_planes, per_px};
use rayon::prelude::*;
use std::borrow::Cow;

/// Geführter Filter: glättet `p`, folgt dabei aber den Kanten von `g`.
pub(crate) fn guided(g: &[f32], p: &[f32], w: usize, h: usize, radius: f32, eps: f32) -> Vec<f32> {
    let (a, b) = slopes(g, p, w, h, radius, eps);
    (0..g.len()).into_par_iter().map(|i| a[i] * g[i] + b[i]).collect()
}
/// Steigung und Versatz, mit denen `g` örtlich `p` ergibt.
fn slopes(g: &[f32], p: &[f32], w: usize, h: usize, radius: f32, eps: f32) -> (Vec<f32>, Vec<f32>) {
    let r = radius.max(0.5);
    // Alle Mittelwerte entstehen in einem Durchgang, das spart viele Wege durch den Speicher.
    let mut m = vec![0f32; g.len() * 4];
    m.par_chunks_exact_mut(4).with_min_len(4096).enumerate().for_each(|(i, m)| m.copy_from_slice(&[g[i], p[i], g[i] * p[i], g[i] * g[i]]));
    box_blur_planes(&mut m, w, h, 4, r);
    let mut o = vec![0f32; g.len() * 2];
    o.par_chunks_exact_mut(2).with_min_len(4096).zip(m.par_chunks_exact(4)).for_each(|(o, m)| {
        let a = (m[2] - m[0] * m[1]) / ((m[3] - m[0] * m[0]).max(0.0) + eps);
        o.copy_from_slice(&[a, m[1] - a * m[0]]);
    });
    box_blur_planes(&mut o, w, h, 2, r);
    (o.par_chunks_exact(2).map(|o| o[0]).collect(), o.par_chunks_exact(2).map(|o| o[1]).collect())
}

/// Bringt eine Ebene auf eine andere Größe; beim Verkleinern zählt der Mittelwert.
pub(crate) fn stretch(a: &[f32], w: usize, h: usize, nw: usize, nh: usize) -> Vec<f32> {
    let (kx, ky) = (w as f32 / nw as f32, h as f32 / nh as f32);
    let small = kx > 1.0 || ky > 1.0;
    (0..nw * nh)
        .into_par_iter()
        .map(|i| {
            let (x, y) = ((i % nw) as f32, (i / nw) as f32);
            if small {
                let (x0, y0) = ((x * kx) as usize, (y * ky) as usize);
                let (x1, y1) = ((((x + 1.0) * kx) as usize).clamp(x0 + 1, w.max(x0 + 1)), (((y + 1.0) * ky) as usize).clamp(y0 + 1, h.max(y0 + 1)));
                let s: f32 = (y0..y1).map(|y| a[y * w + x0..y * w + x1].iter().sum::<f32>()).sum();
                return s / ((x1 - x0) * (y1 - y0)) as f32;
            }
            let (x, y) = (((x + 0.5) * kx - 0.5).max(0.0), ((y + 0.5) * ky - 0.5).max(0.0));
            let (x0, y0) = (x as usize, y as usize);
            let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
            let (u, v) = (x - x0 as f32, y - y0 as f32);
            let g = |x: usize, y: usize| a[y * w + x];
            (g(x0, y0) * (1.0 - u) + g(x1, y0) * u) * (1.0 - v) + (g(x0, y1) * (1.0 - u) + g(x1, y1) * u) * v
        })
        .collect()
}
/// Geführter Filter für große Radien: Die Beiwerte entstehen an einer kleinen Fassung, die Kanten kommen vom großen Bild.
/// `radius` ist ein Anteil der kurzen Seite.
pub(crate) fn guided_fast(g: &[f32], p: &[f32], w: usize, h: usize, radius: f32, eps: f32) -> Vec<f32> {
    let k = (768.0 / w.max(h) as f32).min(1.0);
    let (sw, sh) = (((w as f32 * k).round() as usize).max(1), ((h as f32 * k).round() as usize).max(1));
    let r = (radius * sw.min(sh) as f32).max(1.0);
    if (sw, sh) == (w, h) {
        return guided(g, p, w, h, r, eps);
    }
    let (sg, sp) = (stretch(g, w, h, sw, sh), stretch(p, w, h, sw, sh));
    let (a, b) = slopes(&sg, &sp, sw, sh, r, eps);
    let (a, b) = (stretch(&a, sw, sh, w, h), stretch(&b, sw, sh, w, h));
    (0..g.len()).into_par_iter().map(|i| a[i] * g[i] + b[i]).collect()
}

pub const EXPOSURE: usize = 2;
pub const COUNT: usize = 17;
/// Womit eine Kameradatei startet: etwas Kontrast und Schärfe, dazu weniger Farbrauschen.
pub fn raw_defaults() -> Vec<f32> {
    let mut v = vec![0.0; COUNT];
    (v[3], v[11], v[13]) = (18.0, 30.0, 25.0);
    v
}

/// Regler an jeder Stelle des Fotos: die gemeinsamen und was die Bereiche dazugeben.
struct Knobs {
    all: [f32; LOCAL],
    /// Wirkung je Bildpunkt und Werte eines Bereichs
    parts: Vec<(Vec<f32>, [f32; LOCAL])>,
}
/// Schärfe und Rauschen beginnen bei null, die übrigen Regler gehen in beide Richtungen.
const LOW: [f32; LOCAL] = [-100.0, -100.0, -10.0, -100.0, -100.0, -100.0, -100.0, -100.0, -100.0, -100.0, -100.0, 0.0, 0.0, 0.0];
const HIGH: [f32; LOCAL] = [100.0, 100.0, 10.0, 100.0, 100.0, 100.0, 100.0, 100.0, 100.0, 100.0, 100.0, 100.0, 100.0, 100.0];
impl Knobs {
    fn at(&self, i: usize) -> [f32; LOCAL] {
        let mut k = self.all;
        let mut any = false;
        for (m, v) in self.parts.iter().map(|p| (p.0[i], &p.1)).filter(|p| p.0 > 0.0) {
            any = true;
            (0..LOCAL).for_each(|j| k[j] += v[j] * m);
        }
        if any {
            (0..LOCAL).for_each(|j| k[j] = k[j].clamp(LOW[j], HIGH[j]));
        }
        k
    }
    /// Größter Wert, den ein Regler irgendwo erreichen kann, als Anteil.
    fn most(&self, j: usize) -> f32 {
        self.parts.iter().fold(self.all[j], |a, p| a + p.1[j].max(0.0)).min(HIGH[j]) / 100.0
    }
    fn used(&self, j: usize) -> bool {
        self.all[j] != 0.0 || self.parts.iter().any(|p| p.1[j] != 0.0)
    }
}
/// Weißabgleich und Belichtung als Faktoren für Licht.
fn gains(k: &[f32; LOCAL]) -> [f32; 3] {
    let (t, m) = (k[0] / 100.0, k[1] / 100.0);
    let g = [2f32.powf(t * 0.6 + m * 0.2), 2f32.powf(-m * 0.4), 2f32.powf(-t * 0.6 + m * 0.2)];
    let l = g[0] * 0.2126 + g[1] * 0.7152 + g[2] * 0.0722;
    g.map(|v| v / l * 2f32.powf(k[EXPOSURE]))
}
/// Behebt die Objektivfehler einer Entwicklung, falls welche eingestellt sind.
fn straight<'a>(src: &'a PixelBuf, v: &[f32]) -> Cow<'a, PixelBuf> {
    let k = |i: usize| v.get(i).copied().unwrap_or(0.0);
    let lens = [k(14), k(16), k(15)];
    if lens == [0.0; 3] { Cow::Borrowed(src) } else { Cow::Owned(lens_fix(src, &lens)) }
}
fn light(b: &PixelBuf) -> Vec<f32> {
    (0..b.w as usize * b.h as usize).into_par_iter().map(|i| lumaf(b.at(i * 4)) / 255.0).collect()
}
/// Helligkeit des Fotos nach der Objektivkorrektur, als Halt für die Ränder der Bereiche.
pub(crate) fn light_of(src: &PixelBuf, v: &[f32]) -> Vec<f32> {
    light(&straight(src, v))
}

/// Entwickelt ein Bild. Werte über Weiß (32 Bit) bleiben für die Lichter nutzbar.
pub fn develop(src: &PixelBuf, v: &[f32]) -> PixelBuf {
    develop_areas(src, v, &[])
}
/// Dasselbe mit Bereichen, deren Regler zu denen des ganzen Fotos dazukommen.
pub fn develop_areas(src: &PixelBuf, v: &[f32], areas: &[Area]) -> PixelBuf {
    let src = &*straight(src, v);
    let (w, h) = (src.w as usize, src.h as usize);
    if w * h == 0 {
        return src.clone();
    }
    let areas: Vec<&Area> = areas.iter().filter(|a| a.works()).collect();
    let hold = areas.iter().any(|a| a.edges).then(|| light(src));
    let k = Knobs {
        all: std::array::from_fn(|i| v.get(i).copied().unwrap_or(0.0)),
        parts: areas.iter().map(|a| (a.mask(w, h, hold.as_deref()), std::array::from_fn(|i| a.v.get(i).copied().unwrap_or(0.0)))).collect(),
    };
    drop(hold);
    // Weißabgleich und Belichtung gelten für Licht, also linear.
    let same = gains(&k.all);
    let tint = k.parts.iter().any(|p| p.1[..3].iter().any(|v| *v != 0.0));
    let mut px: Vec<[f32; 3]> = (0..w * h)
        .into_par_iter()
        .map(|i| {
            let p = src.at(i * 4);
            let gain = if tint && k.parts.iter().any(|p| p.0[i] > 0.0) { gains(&k.at(i)) } else { same };
            [0, 1, 2].map(|c| if gain == [1.0; 3] { p[c] / 255.0 } else { encode_srgb(decode_srgb(p[c] / 255.0) * gain[c]) })
        })
        .collect();
    let light = |px: &[[f32; 3]]| -> Vec<f32> { px.par_iter().map(|p| lumaf([p[0], p[1], p[2], 0.0])).collect() };
    let mut l = light(&px);
    // Geglättet wird einmal mit dem größten Wert, schwächere Stellen bekommen davon einen Anteil.
    let share = |i: usize, j: usize, most: f32| if k.parts.is_empty() { 1.0 } else { k.at(i)[j] / 100.0 / most };
    // Rauschen zuerst, sonst würde es mit geschärft.
    let n = k.most(13);
    if n > 0.0 {
        let r = 1.5 + n * 6.0;
        for c in [0, 2] {
            let d: Vec<f32> = px.iter().zip(&l).map(|(p, l)| p[c] - l).collect();
            let s = guided(&l, &d, w, h, r, 0.002 + n * 0.02);
            px.par_iter_mut().enumerate().for_each(|(i, p)| {
                let f = share(i, 13, n);
                p[c] = l[i] + if f == 1.0 { s[i] } else { d[i] + (s[i] - d[i]) * f };
            });
        }
        // Grün so nachführen, dass die Helligkeit gleich bleibt.
        px.par_iter_mut().zip(&l).for_each(|(p, l)| {
            let e = lumaf([p[0], p[1], p[2], 0.0]) - l;
            p[1] -= e / 0.59;
        });
    }
    let n = k.most(12);
    if n > 0.0 {
        let s = guided(&l, &l, w, h, 1.0 + n * 2.0, (0.01 + n * 0.07).powi(2));
        px.par_iter_mut().enumerate().for_each(|(i, p)| {
            let d = (s[i] - l[i]) * share(i, 12, n);
            (0..3).for_each(|c| p[c] += d);
        });
        l = light(&px);
    }
    let base = if k.used(4) || k.used(5) || k.used(8) { guided(&l, &l, w, h, (w.min(h) as f32 / 45.0).max(2.0), 0.012) } else { vec![] };
    let sharp = if k.most(11) > 0.0 {
        let mut b = l.clone();
        box_blur_planes(&mut b, w, h, 1, 1.0);
        b
    } else {
        vec![]
    };
    let peak = src.peak();
    per_px(src, |x, y| {
        let i = y as usize * w + x as usize;
        let [.., contrast, high, shadow, white, black, clarity, vib, sat, crisp, _, _] = k.at(i).map(|v| v / 100.0);
        let (mut p, l0, a) = (px[i], l[i].max(1e-4), src.at(i * 4)[3]);
        let mut t = l0;
        if !base.is_empty() {
            let b = base[i].max(1e-3);
            let mut n = b;
            if shadow != 0.0 && n < 1.0 {
                n = n.powf(1.0 - 0.55 * shadow * (1.0 - n).powi(2));
            }
            if n > 0.5 && high != 0.0 {
                let e = n - 0.5;
                n = 0.5 + if high < 0.0 { e / (1.0 - high * e * 1.6) } else { e * (1.0 + high * e * 0.8) };
            }
            t = (t * n / b + (l0 - b) * clarity * 0.8 * (1.0 - (2.0 * b.min(1.0) - 1.0).powi(4))).max(0.0);
        }
        if !sharp.is_empty() {
            t = (t + (l0 - sharp[i]) * crisp * 2.0).max(0.0);
        }
        let f = t / l0;
        p = p.map(|v| v * f);
        p = p.map(|v| {
            let v = (v + black * 0.12) / (1.0 + black * 0.12 - white * 0.18);
            if v <= 0.0 || v >= 1.0 { v.max(0.0) } else { v + contrast * 1.5 * v * (1.0 - v) * (2.0 * v - 1.0) }
        });
        if vib != 0.0 || sat != 0.0 {
            let m = lumaf([p[0], p[1], p[2], 0.0]);
            let (hi, lo) = (p[0].max(p[1]).max(p[2]), p[0].min(p[1]).min(p[2]));
            let s = if hi > 0.0 { (hi - lo) / hi } else { 0.0 };
            let g = (1.0 + sat) * (1.0 + vib * (1.0 - s));
            p = p.map(|v| (m + (v - m) * g.max(0.0)).max(0.0));
        }
        let o = p.map(|v| (v * 255.0).min(peak));
        [o[0], o[1], o[2], a]
    })
}

/// Objektivfehler: Verzerrung, Farbrand, Randhelligkeit, dazu Mittelpunkt des Abfalls, Farbrand rot und blau,
/// stürzende Linien senkrecht und waagerecht, Drehung und Größe.
pub fn lens_fix(b: &PixelBuf, v: &[f32]) -> PixelBuf {
    let g = |i: usize| v.get(i).copied().unwrap_or(0.0);
    let (cx, cy) = (b.w as f32 / 2.0, b.h as f32 / 2.0);
    let r = cx.hypot(cy).max(1.0);
    let k = g(0) / 100.0 * 0.4;
    // Kleinere Werte lassen die Abdunklung weiter innen beginnen.
    let fall = 2f32.powf(1.0 + g(3) / 100.0 * 1.5);
    let (pv, ph) = (g(6) / 100.0 * 0.6, g(7) / 100.0 * 0.6);
    let (sin, cos) = (-g(8).to_radians()).sin_cos();
    let zoom = 1.0 / (1.0 + g(9) / 100.0).max(0.05);
    let edge = [(g(1) + g(4)) / r, (g(5) - g(1)) / r];
    let place = |x: f32, y: f32| {
        let (u, v) = ((x - cx) * zoom, (y - cy) * zoom);
        let (u, v) = (u * cos - v * sin, u * sin + v * cos);
        let d = (1.0 + pv * v / cy + ph * u / cx).max(0.05);
        let (u, v) = (u / d, v / d);
        let q = (u * u + v * v) / (r * r);
        (u * (1.0 + k * q), v * (1.0 + k * q), q.sqrt())
    };
    let shade = g(2) / 100.0;
    let color = edge != [0.0; 2];
    per_px(b, |x, y| {
        let (u, v, q) = place(x as f32 + 0.5, y as f32 + 0.5);
        let at = |e: f32| b.sample(cx + u * (1.0 + e), cy + v * (1.0 + e), false);
        let mut c = at(0.0);
        if color {
            (c[0], c[2]) = (at(edge[0])[0], at(edge[1])[2]);
        }
        if shade != 0.0 {
            let f = 1.0 + shade * q.powf(fall);
            (0..3).for_each(|i| c[i] = (c[i] * f.max(0.0)).clamp(0.0, b.peak()));
        }
        c
    })
}

/// Wechselt die Abbildung eines Weitwinkelbilds. `how`: 0 Fischauge geraderichten, 1 gedehnte Ränder stauchen,
/// 2 auf einen Zylinder legen. `angle` ist der Bildwinkel über die Breite in Grad.
pub fn wide_angle(b: &PixelBuf, how: f32, angle: f32, amount: f32, size: f32) -> PixelBuf {
    let (cx, cy) = (b.w as f32 / 2.0, b.h as f32 / 2.0);
    let half = (angle.clamp(10.0, 178.0) / 2.0).to_radians();
    let m = (amount / 100.0).clamp(0.0, 1.0);
    let zoom = 100.0 / size.max(10.0);
    // Brennweiten in Pixeln, einmal gerade und einmal nach Winkel.
    let (flat, round) = (cx / half.min(1.5).tan(), cx / half);
    per_px(b, |x, y| {
        let (u, v) = ((x as f32 + 0.5 - cx) * zoom, (y as f32 + 0.5 - cy) * zoom);
        let (su, sv) = match how.round() as i32 {
            0 => {
                // Ziel ist gerade: die Mitte behält ihren Maßstab.
                let d = u.hypot(v).max(1e-3);
                let k = (d / round).atan() * round / d;
                (u * k, v * k)
            }
            1 => {
                let d = u.hypot(v).max(1e-3);
                let a = (d / flat).min(1.5);
                let k = a.tan() * flat / d;
                (u * k, v * k)
            }
            _ => {
                let a = (u / flat).clamp(-1.5, 1.5);
                (a.tan() * flat, v / a.cos())
            }
        };
        b.sample(cx + u + (su - u) * m, cy + v + (sv - v) * m, false)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp() -> PixelBuf {
        let mut b = PixelBuf::new(120, 80);
        for y in 0..80 {
            for x in 0..120 {
                b.set(x, y, [(x * 2) as u8, (x * 2) as u8, (x * 2) as u8, 255]);
            }
        }
        b
    }
    #[test]
    fn nothing_set_changes_nothing() {
        let b = ramp();
        assert_eq!(develop(&b, &[0.0; COUNT]), b);
        assert_eq!(wide_angle(&b, 1.0, 90.0, 0.0, 100.0), b);
    }
    #[test]
    fn sliders_push_in_their_direction() {
        let b = ramp();
        let one = |i: usize, v: f32| {
            let mut k = vec![0.0; COUNT];
            k[i] = v;
            develop(&b, &k)
        };
        let mid = |p: &PixelBuf| p.get(60, 40);
        assert!(mid(&one(EXPOSURE, 1.0))[0] > 150);
        let warm = mid(&one(0, 60.0));
        assert!(warm[0] > 125 && warm[2] < 115, "{warm:?}");
        assert!(one(5, 80.0).get(15, 40)[0] > 40 && one(5, 80.0).get(115, 40)[0].abs_diff(230) < 6);
        assert!(one(4, -80.0).get(118, 40)[0] < 225 && one(4, -80.0).get(20, 40)[0].abs_diff(40) < 4);
        assert!(one(3, 60.0).get(100, 40)[0] > 205 && one(3, 60.0).get(20, 40)[0] < 36);
    }
    #[test]
    fn highlights_come_back_from_above_white() {
        let mut b = PixelBuf::new(64, 64);
        b.set_depth(32);
        b.rows(|_, r| (0..r.len()).for_each(|x| r.put(x, [if x < 32 { 280.0 } else { 330.0 }; 4])));
        let mut k = vec![0.0; COUNT];
        k[4] = -100.0;
        let mut o = develop(&b, &k);
        o.set_depth(8);
        assert!(o.get(5, 5)[0] < o.get(60, 5)[0] && o.get(60, 5)[0] < 255, "{:?} {:?}", o.get(5, 5), o.get(60, 5));
    }
    #[test]
    fn noise_drops_but_edges_stay() {
        let mut b = PixelBuf::new(100, 60);
        for y in 0..60 {
            for x in 0..100 {
                let n = (crate::filters::rnd(x, y, 1) * 24.0) as u8;
                let v = if x < 50 { 40 } else { 200 };
                b.set(x, y, [v + n, v + n / 2, v + 12, 255]);
            }
        }
        let mut k = vec![0.0; COUNT];
        (k[12], k[13]) = (80.0, 80.0);
        let o = develop(&b, &k);
        let var = |b: &PixelBuf| (10..40).map(|x| (b.get(x, 30)[0] as f32 - b.get(x + 1, 30)[0] as f32).abs()).sum::<f32>();
        assert!(var(&o) < var(&b) * 0.45, "{} {}", var(&o), var(&b));
        assert!(o.get(53, 30)[0] as i32 - o.get(46, 30)[0] as i32 > 120);
    }
}
