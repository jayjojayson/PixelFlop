//! Fotos entwickeln: Weißabgleich, Belichtung, Tonwerte, Klarheit, Rauschen und Objektivfehler.

use crate::buffer::{PixelBuf, lumaf};
use crate::color::{decode_srgb, encode_srgb};
use crate::filters::{box_blur_planes, per_px};
use rayon::prelude::*;

/// Geführter Filter: glättet `p`, folgt dabei aber den Kanten von `g`.
pub(crate) fn guided(g: &[f32], p: &[f32], w: usize, h: usize, radius: f32, eps: f32) -> Vec<f32> {
    let blur = |mut v: Vec<f32>| {
        box_blur_planes(&mut v, w, h, 1, radius.max(0.5));
        v
    };
    let two = |f: &(dyn Fn(usize) -> f32 + Sync)| blur((0..g.len()).into_par_iter().map(f).collect());
    let (mg, mp) = (blur(g.to_vec()), blur(p.to_vec()));
    let (gp, gg) = (two(&|i| g[i] * p[i]), two(&|i| g[i] * g[i]));
    let a: Vec<f32> = (0..g.len()).map(|i| (gp[i] - mg[i] * mp[i]) / ((gg[i] - mg[i] * mg[i]).max(0.0) + eps)).collect();
    let b = blur((0..g.len()).map(|i| mp[i] - a[i] * mg[i]).collect());
    let a = blur(a);
    (0..g.len()).into_par_iter().map(|i| a[i] * g[i] + b[i]).collect()
}

/// Regler der Entwicklung in der Reihenfolge der Filterparameter.
struct Knobs<'a>(&'a [f32]);
impl Knobs<'_> {
    /// Anteil von −1 bis 1.
    fn at(&self, i: usize) -> f32 {
        self.0.get(i).copied().unwrap_or(0.0) / 100.0
    }
}
pub const EXPOSURE: usize = 2;
pub const COUNT: usize = 17;
/// Womit eine Kameradatei startet: etwas Kontrast und Schärfe, dazu weniger Farbrauschen.
pub fn raw_defaults() -> Vec<f32> {
    let mut v = vec![0.0; COUNT];
    (v[3], v[11], v[13]) = (18.0, 30.0, 25.0);
    v
}

/// Entwickelt ein Bild. Werte über Weiß (32 Bit) bleiben für die Lichter nutzbar.
pub fn develop(src: &PixelBuf, v: &[f32]) -> PixelBuf {
    let k = Knobs(v);
    let lens = [k.at(14) * 100.0, k.at(16) * 100.0, k.at(15) * 100.0];
    let fixed;
    let src = if lens == [0.0; 3] {
        src
    } else {
        fixed = lens_fix(src, &lens);
        &fixed
    };
    let (w, h) = (src.w as usize, src.h as usize);
    if w * h == 0 {
        return src.clone();
    }
    // Weißabgleich und Belichtung gelten für Licht, also linear.
    let ev = v.get(EXPOSURE).copied().unwrap_or(0.0);
    let gain = {
        let (t, m) = (k.at(0), k.at(1));
        let g = [2f32.powf(t * 0.6 + m * 0.2), 2f32.powf(-m * 0.4), 2f32.powf(-t * 0.6 + m * 0.2)];
        let l = g[0] * 0.2126 + g[1] * 0.7152 + g[2] * 0.0722;
        g.map(|v| v / l * 2f32.powf(ev))
    };
    let mut px: Vec<[f32; 3]> = (0..w * h)
        .into_par_iter()
        .map(|i| {
            let p = src.at(i * 4);
            [0, 1, 2].map(|c| if gain == [1.0; 3] { p[c] / 255.0 } else { encode_srgb(decode_srgb(p[c] / 255.0) * gain[c]) })
        })
        .collect();
    let light = |px: &[[f32; 3]]| -> Vec<f32> { px.par_iter().map(|p| lumaf([p[0], p[1], p[2], 0.0])).collect() };
    let mut l = light(&px);
    // Rauschen zuerst, sonst würde es mit geschärft.
    if k.at(13) > 0.0 {
        let r = 1.5 + k.at(13) * 6.0;
        for c in [0, 2] {
            let d: Vec<f32> = px.iter().zip(&l).map(|(p, l)| p[c] - l).collect();
            let d = guided(&l, &d, w, h, r, 0.002 + k.at(13) * 0.02);
            px.par_iter_mut().zip(&d).zip(&l).for_each(|((p, d), l)| p[c] = l + d);
        }
        // Grün so nachführen, dass die Helligkeit gleich bleibt.
        px.par_iter_mut().zip(&l).for_each(|(p, l)| {
            let e = lumaf([p[0], p[1], p[2], 0.0]) - l;
            p[1] -= e / 0.59;
        });
    }
    if k.at(12) > 0.0 {
        let n = k.at(12);
        let s = guided(&l, &l, w, h, 1.0 + n * 2.0, (0.01 + n * 0.07).powi(2));
        px.par_iter_mut().zip(&s).zip(&l).for_each(|((p, s), l)| (0..3).for_each(|c| p[c] += s - l));
        l = light(&px);
    }
    let (contrast, high, shadow, white, black, clarity) = (k.at(3), k.at(4), k.at(5), k.at(6), k.at(7), k.at(8));
    let base = if high != 0.0 || shadow != 0.0 || clarity != 0.0 { guided(&l, &l, w, h, (w.min(h) as f32 / 45.0).max(2.0), 0.012) } else { vec![] };
    let sharp = if k.at(11) > 0.0 {
        let mut b = l.clone();
        box_blur_planes(&mut b, w, h, 1, 1.0);
        b
    } else {
        vec![]
    };
    let (vib, sat) = (k.at(9), k.at(10));
    let peak = src.peak();
    per_px(src, |x, y| {
        let i = y as usize * w + x as usize;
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
            t = (t + (l0 - sharp[i]) * k.at(11) * 2.0).max(0.0);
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
