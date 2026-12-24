//! Kunst-, Zeichen-, Mal- und Strukturfilter sowie die selteneren Filter der übrigen Gruppen.
//!
//! Zeichenfilter arbeiten mit zwei Farben: Vordergrund ist die Tinte, Hintergrund das Papier.

use crate::adjust::lerp_px;
use crate::buffer::{PixelBuf, lumaf};
use crate::filters::*;

/// Diese Filter verschieben oder mitteln nur vorhandene Farben. Alle anderen brauchen bei CMYK das ganze Bild.
pub fn keeps_inks(id: &str) -> bool {
    matches!(
        id,
        "blur" | "blurmore" | "smartblur" | "shapeblur" | "fieldblur" | "pathblur" | "sharpenmore" | "sharpenedges" | "despeckle" | "shear" | "displace" | "glass" | "oceanripple" | "facet" | "fragment" | "extrude" | "tiles"
            | "deinterlace" | "drybrush" | "paintdaubs" | "palette" | "spatter" | "sprayed" | "angled"
    )
}

/// Stammt der Filter aus diesem Modul?
pub fn own(id: &str) -> bool {
    OWN.contains(&id)
}
const OWN: &[&str] = &[
    "blur", "blurmore", "smartblur", "shapeblur", "fieldblur", "pathblur", "sharpenmore", "sharpenedges", "despeckle", "shear", "displace", "glass", "oceanripple", "diffuseglow", "facet", "fragment", "mezzotint", "extrude", "tiles", "contour", "flame", "pictureframe", "coloredpencil", "cutout", "drybrush", "filmgrain", "fresco", "neonglow", "paintdaubs", "palette", "plasticwrap", "posteredges", "roughpastels", "smudgestick", "sponge", "underpainting", "watercolor", "accented", "angled", "crosshatch", "darkstrokes", "inkoutlines", "spatter", "sprayed", "sumie", "basrelief", "chalk", "charcoal", "chrome", "conte", "graphicpen", "halftonepattern", "notepaper", "photocopy", "plaster", "reticulation", "stamp", "tornedges", "waterpaper", "craquelure", "grain", "mosaictiles", "patchwork", "stainedglass", "texturizer", "deinterlace", "ntsc", "custom", "hsb", "coloralpha", "replacecolor", "hdrtoning",
];

fn mix(a: Px, b: Px, t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}
fn with_a(c: [f32; 3], a: f32) -> Px {
    [q(c[0]), q(c[1]), q(c[2]), a]
}
/// Zeichnung aus Tinte und Papier; `f` liefert die Papierhelligkeit von 0 bis 1.
fn draw(b: &PixelBuf, ink: Px, paper: Px, f: impl Fn(i32, i32) -> f32 + Sync) -> PixelBuf {
    per_px(b, |x, y| with_a(mix(ink, paper, f(x, y)), b.px(x, y)[3]))
}
/// Helligkeit von 0 bis 1.
fn lum01(b: &PixelBuf, x: i32, y: i32) -> f32 {
    lumaf(b.px_clamped(x, y)) / 255.0
}
fn step(a: f32, b: f32, v: f32) -> f32 {
    let t = ((v - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
/// Kantenstärke von 0 bis 1.
fn edge(b: &PixelBuf, x: i32, y: i32) -> f32 {
    let e = sobel(b, x, y);
    (e[0].max(e[1]).max(e[2]) / 400.0).min(1.0)
}
/// Beleuchtetes Höhenfeld: positiv, wo die Fläche dem Licht von oben links zugewandt ist.
fn slope(f: &(impl Fn(f32, f32) -> f32 + Sync), x: f32, y: f32) -> f32 {
    f(x + 1.0, y + 1.0) - f(x - 1.0, y - 1.0)
}
/// Papier-, Leinwand-, Ziegel- oder Sandsteinstruktur als Höhe von 0 bis 1.
fn texture(kind: i32, x: f32, y: f32, scale: f32) -> f32 {
    let (u, v) = (x / scale, y / scale);
    match kind {
        1 => {
            // Leinwand: zwei Fadenrichtungen, die sich abwechselnd überdecken.
            let (a, b) = ((u * 0.8).sin(), (v * 0.8).sin());
            (if a * b > 0.0 { a.abs() } else { b.abs() }) * 0.8 + 0.2 * value_noise(u, v, 5)
        }
        2 => {
            let row = (v / 8.0).floor();
            let (bx, by) = ((u / 20.0 + row * 0.5).rem_euclid(1.0) * 20.0, v.rem_euclid(8.0));
            let d = bx.min(20.0 - bx).min(by.min(8.0 - by));
            step(0.3, 1.4, d) * 0.85 + 0.15 * value_noise(u, v, 6)
        }
        3 => value_noise(u * 0.7, v * 0.7, 7) * 0.6 + value_noise(u * 1.9, v * 1.9, 8) * 0.4,
        _ => fbm(u / 6.0, v / 6.0, 9),
    }
}
/// Verwischt entlang einer Richtung, die `dir` je Bildpunkt im Bogenmaß vorgibt.
fn brushed(b: &PixelBuf, len: f32, dir: impl Fn(i32, i32) -> f32 + Sync) -> PixelBuf {
    let n = (len.ceil() as i32).clamp(1, 40);
    per_px(b, |x, y| {
        let (s, c) = dir(x, y).sin_cos();
        let (mut o, mut k) = ([0f32; 3], 0f32);
        for i in -n..=n {
            let t = i as f32 / n as f32 * len;
            let p = b.sample(x as f32 + 0.5 + c * t, y as f32 + 0.5 + s * t, true);
            (0..3).for_each(|j| o[j] += p[j] * p[3]);
            k += p[3];
        }
        if k <= 0.0 { [0.0; 4] } else { with_a(o.map(|v| v / k), b.px(x, y)[3]) }
    })
}
/// Je Bildpunkt die ruhigste von vier Nachbarflächen, das gibt gemalte Flächen mit klaren Kanten.
fn daub(b: &PixelBuf, r: f32) -> PixelBuf {
    oil(b, (r as i32).clamp(1, 14), 0.0)
}
fn posterize(v: f32, n: f32) -> f32 {
    (v / 255.0 * (n - 1.0)).round() / (n - 1.0) * 255.0
}
fn poster(b: &PixelBuf, n: f32) -> PixelBuf {
    map_rgb(b, |c| c.map(|v| posterize(v, n)))
}
/// Kontrast um die Mitte und Helligkeit, beide als Faktor beziehungsweise Tonstufen.
fn tone(v: f32, contrast: f32, add: f32) -> f32 {
    (v - 127.5) * contrast + 127.5 + add
}
fn emboss_on(p: Px, d: f32) -> [f32; 3] {
    [p[0] + d, p[1] + d, p[2] + d]
}
/// Schraffur: 1 zwischen den Strichen, 0 auf dem Strich. Strichbreite folgt `dark`.
fn hatch(x: i32, y: i32, angle: f32, gap: f32, dark: f32, seed: u32) -> f32 {
    let (s, c) = angle.sin_cos();
    let (u, v) = (x as f32 * c + y as f32 * s, -(x as f32) * s + y as f32 * c);
    let wob = value_noise(u / 30.0, v / gap, seed) * gap * 0.5;
    let d = ((v + wob) / gap).rem_euclid(1.0);
    let breaks = value_noise(u / 12.0, (v / gap).floor(), seed + 3);
    step(dark * 0.9 - 0.12, dark * 0.9 + 0.12, d + (breaks - 0.5) * 0.35)
}

pub(crate) fn apply(id: &str, b: &PixelBuf, g: &(dyn Fn(usize) -> f32 + Sync), fg: Px, bg: Px) -> PixelBuf {
    let (w, h) = (b.w as f32, b.h as f32);
    let on = |i: usize| g(i) >= 0.5;
    let (a0, a1, a2) = (g(0), g(1), g(2));
    match id {
        // ---- Weich- und Scharfzeichnen, Rauschen
        "blur" => gaussian(b, 0.6),
        "blurmore" => gaussian(b, 1.8),
        "smartblur" => bilateral(b, a0.round().max(1.0) as i32, a1),
        "shapeblur" => {
            let r = a0.max(1.0);
            let (n, sides) = (((r * r) as usize).clamp(20, 200), a1.round().max(3.0));
            let pts: Vec<(i32, i32)> = (0..n)
                .map(|i| {
                    let (a, d) = (i as f32 * 2.399_963, ((i as f32 + 0.5) / n as f32).sqrt());
                    // Abstand zur Kante des Vielecks in dieser Richtung.
                    let half = std::f32::consts::PI / sides;
                    let k = half.cos() / ((a + half).rem_euclid(2.0 * half) - half).cos();
                    ((a.sin() * d * k * r).round() as i32, (-a.cos() * d * k * r).round() as i32)
                })
                .collect();
            per_px(b, |x, y| {
                let (mut s, mut k) = ([0f32; 3], 0f32);
                for (dx, dy) in &pts {
                    let p = b.px_clamped(x + dx, y + dy);
                    (0..3).for_each(|i| s[i] += p[i] * p[3]);
                    k += p[3];
                }
                if k <= 0.0 { [0.0; 4] } else { with_a(s.map(|v| v / k), k / n as f32) }
            })
        }
        "fieldblur" => {
            // Weichzeichnung nimmt entlang einer Richtung von `a0` nach `a1` zu.
            let (s, c) = a2.to_radians().sin_cos();
            let reach = (w * c.abs() + h * s.abs()).max(1.0);
            let top = a0.max(a1).max(0.1);
            blend_by(b, top, |x, y| {
                let t = ((x - w / 2.0) * c + (y - h / 2.0) * s) / reach + 0.5;
                (a0 + (a1 - a0) * t) / top
            })
        }
        "pathblur" => {
            let (len, bend, a) = (a0, a1 / 100.0, a2.to_radians());
            streak(b, (len.ceil() as usize + 1).min(120), |x, y, t| {
                let (s, c) = (a + bend * t * 3.0).sin_cos();
                (x + c * len * t, y - s * len * t)
            })
        }
        "sharpenmore" => zip(b, &gaussian(b, 1.0), |a, s| a + (a - s) * 3.0),
        "sharpenedges" => {
            let s = gaussian(b, 1.0);
            per_px(b, |x, y| {
                let (p, m) = (b.px(x, y), s.px(x, y));
                let k = step(0.05, 0.25, edge(b, x, y)) * 2.0;
                with_a([0, 1, 2].map(|i| p[i] + (p[i] - m[i]) * k), p[3])
            })
        }
        "despeckle" => {
            let m = median(b, 1);
            per_px(b, |x, y| lerp_px(m.px(x, y), b.px(x, y), step(0.1, 0.35, edge(&m, x, y))))
        }

        // ---- Verzerren
        "shear" => {
            let k = a0 / 100.0;
            let bow = |t: f32| (t * std::f32::consts::PI).sin();
            per_px(b, |x, y| {
                let (mut fx, mut fy) = (x as f32 + 0.5, y as f32 + 0.5);
                if on(1) {
                    fy += bow(fx / w) * k * h * 0.5;
                } else {
                    fx += bow(fy / h) * k * w * 0.5;
                }
                if on(2) {
                    (fx, fy) = (fx.rem_euclid(w), fy.rem_euclid(h));
                }
                b.sample(fx, fy, on(2))
            })
        }
        "displace" => {
            let s = a2.max(1.0);
            warp(b, true, |x, y| (x + (fbm(x / s, y / s, 21) - 0.5) * 2.0 * a0, y + (fbm(x / s, y / s, 22) - 0.5) * 2.0 * a1))
        }
        "glass" => {
            let s = a1.max(1.0);
            warp(b, true, |x, y| {
                let f = |x: f32, y: f32| value_noise(x / s, y / s, 31) + 0.5 * value_noise(x / s * 2.0, y / s * 2.0, 32);
                (x + (f(x + 1.0, y) - f(x - 1.0, y)) * a0 * s * 0.5, y + (f(x, y + 1.0) - f(x, y - 1.0)) * a0 * s * 0.5)
            })
        }
        "oceanripple" => {
            let s = a0.max(1.0) * 2.0;
            warp(b, true, |x, y| {
                let n = |k: u32| (value_noise(x / s, y / s, k) + value_noise(x / s * 0.43, y / s * 0.43, k + 1) - 1.0) * a1;
                (x + n(41), y + n(43))
            })
        }
        "diffuseglow" => {
            let glow = gaussian(b, 6.0);
            per_px(b, |x, y| {
                let p = b.px(x, y);
                let grain = (rnd(x, y, 51) - 0.5) * a0 * 6.0;
                let l = lumaf(glow.px(x, y)) / 255.0;
                with_a(mix([p[0] + grain, p[1] + grain, p[2] + grain, 0.0], bg, step(1.0 - a2 / 20.0, 1.2, l) * a1 / 10.0), p[3])
            })
        }

        // ---- Vergröbern und Stilisieren
        "facet" => daub(b, 2.0),
        "fragment" => per_px(b, |x, y| {
            let d = a0.round() as i32;
            let mut s = [0f32; 4];
            for (dx, dy) in [(-d, -d), (d, -d), (-d, d), (d, d)] {
                let p = b.px_clamped(x + dx, y + dy);
                (0..3).for_each(|i| s[i] += p[i] * p[3]);
                s[3] += p[3];
            }
            if s[3] <= 0.0 { [0.0; 4] } else { with_a([s[0] / s[3], s[1] / s[3], s[2] / s[3]], s[3] / 4.0) }
        }),
        "mezzotint" => per_px(b, |x, y| {
            let p = b.px(x, y);
            let n = if a0 < 1.5 { rnd(x, y, 61) } else { value_noise(x as f32 / a0, y as f32, 61) * 0.7 + rnd(x, y, 62) * 0.3 };
            with_a([0, 1, 2].map(|i| if p[i] / 255.0 > 0.15 + n * 0.7 { 255.0 } else { 0.0 }), p[3])
        }),
        "extrude" => {
            // Jede Zelle wird zum Block, der von der Bildmitte weg herausragt.
            let s = a0.max(4.0) as i32;
            let (cx, cy) = (w / 2.0, h / 2.0);
            per_px(b, |x, y| {
                let p = b.px(x, y);
                for k in (0..=8).rev() {
                    let z = 1.0 + a1 / 100.0 * 0.12 * k as f32;
                    let (sx, sy) = (((x as f32 - cx) / z + cx) as i32, ((y as f32 - cy) / z + cy) as i32);
                    let (gx, gy) = (sx.div_euclid(s), sy.div_euclid(s));
                    if rnd(gx, gy, 71) * 8.0 + 0.5 < k as f32 {
                        continue;
                    }
                    let c = b.px_clamped(gx * s + s / 2, gy * s + s / 2);
                    // Oben liegt die Vorderseite, darunter sind die Seiten dunkler.
                    let top = rnd(gx, gy, 71) * 8.0 + 0.5 < (k + 1) as f32;
                    let l = if top { 1.0 } else { 0.35 + 0.05 * k as f32 };
                    return with_a([c[0] * l, c[1] * l, c[2] * l], p[3]);
                }
                p
            })
        }
        "tiles" => {
            let n = a0.max(2.0);
            let s = w.min(h) / n;
            per_px(b, |x, y| {
                let (gx, gy) = ((x as f32 / s).floor(), (y as f32 / s).floor());
                let d = |k: u32| (rnd(gx as i32, gy as i32, k) - 0.5) * 2.0 * a1 / 100.0 * s;
                let (sx, sy) = (x as f32 + 0.5 - d(81), y as f32 + 0.5 - d(82));
                if (sx / s).floor() != gx || (sy / s).floor() != gy { with_a([bg[0], bg[1], bg[2]], b.px(x, y)[3]) } else { b.sample(sx, sy, true) }
            })
        }
        "contour" => per_px(b, |x, y| {
            let p = b.px(x, y);
            let line = |i: usize| [(1, 0), (0, 1), (-1, 0), (0, -1)].iter().any(|(dx, dy)| p[i] >= a0 && b.px_clamped(x + dx, y + dy)[i] < a0);
            with_a([0, 1, 2].map(|i| if line(i) { 0.0 } else { 255.0 }), p[3])
        }),

        // ---- Rendern
        "flame" => per_px(b, |x, y| {
            let p = b.px(x, y);
            let (cx, bw) = (w * a2 / 100.0, w * a1 / 200.0);
            let v = 1.0 - y as f32 / h;
            let tall = a0 / 100.0;
            let sway = (fbm(v * 3.0 + 9.0, g(3) * 7.0, 91) - 0.5) * bw * 1.6 * v;
            let u = (x as f32 - cx - sway) / bw.max(1.0);
            let n = fbm(x as f32 / bw.max(1.0) * 2.2, y as f32 / h * 4.0 + g(3) * 13.0, 92);
            let t = (1.0 - v / tall.max(0.01)) * 1.25 - u * u * (0.9 + v) + (n - 0.5) * 1.3;
            let k = step(0.0, 0.55, t);
            let c = [255.0 * step(0.0, 0.25, t), 230.0 * step(0.12, 0.75, t), 190.0 * step(0.55, 1.15, t)];
            // Licht addiert sich zum Bild.
            let lit = [0, 1, 2].map(|i| 255.0 - (255.0 - p[i]) * (255.0 - c[i] * k) / 255.0);
            with_a(lit, p[3].max(k * 255.0))
        }),
        "pictureframe" => {
            let m = w.min(h) * a0 / 100.0;
            per_px(b, |x, y| {
                let p = b.px(x, y);
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let d = [fx, fy, w - fx, h - fy];
                let (side, dist) = d.iter().copied().enumerate().min_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or((0, 0.0));
                if dist >= m || m < 1.0 {
                    return p;
                }
                let t = dist / m;
                // Profil aus zwei Wülsten; Licht von oben links.
                let rise = ((t * std::f32::consts::PI * 3.0).cos()) * 0.35;
                let light = if side < 2 { rise } else { -rise };
                let along = if side % 2 == 0 { fy } else { fx };
                let grain = if on(1) { (fbm(along / m.max(8.0) * 0.8, t * 9.0, 95) - 0.5) * 0.35 } else { 0.0 };
                let l = 0.85 + light + grain;
                with_a([fg[0] * l + 60.0 * (light + 0.2).max(0.0), fg[1] * l + 60.0 * (light + 0.2).max(0.0), fg[2] * l + 60.0 * (light + 0.2).max(0.0)], 255.0)
            })
        }

        // ---- Sonstige
        "custom" => {
            let k: [f32; 9] = std::array::from_fn(g);
            let sc = if g(9).abs() < 0.01 { 1.0 } else { g(9) };
            per_px(b, |x, y| {
                let mut s = [0f32; 3];
                for (j, k) in k.iter().enumerate() {
                    let p = b.px_clamped(x + j as i32 % 3 - 1, y + j as i32 / 3 - 1);
                    (0..3).for_each(|i| s[i] += p[i] * k);
                }
                with_a(s.map(|v| v / sc + g(10)), b.px(x, y)[3])
            })
        }
        "hsb" => map_rgb(b, |c| {
            let f = |v: f32| v / 255.0;
            if on(1) { from_hue(f(c[0]) * 360.0, f(c[1]), f(c[2]), on(0)) } else { to_hue([f(c[0]), f(c[1]), f(c[2])], on(0)) }.map(|v| v * 255.0)
        }),
        "coloralpha" => {
            // Entfernt genau den Anteil der Vordergrundfarbe; der Rest bleibt halb durchsichtig stehen.
            let t = a0 / 100.0;
            per_px(b, |x, y| {
                let p = b.px(x, y);
                let need = (0..3).map(|i| {
                    let (v, c) = (p[i], fg[i]);
                    if v > c { (v - c) / (255.0 - c).max(1.0) } else { (c - v) / c.max(1.0) }
                });
                let a = need.fold(0.0, f32::max);
                let k = ((a - t) / (1.0 - t).max(0.01)).clamp(0.0, 1.0);
                if k <= 0.0 {
                    return [0.0; 4];
                }
                with_a([0, 1, 2].map(|i| fg[i] + (p[i] - fg[i]) / a.max(k).max(0.001)), p[3] * k)
            })
        }
        "replacecolor" => {
            let soft = a0.max(1.0) * 1.8;
            map_rgb(b, |c| {
                let d = ((c[0] - fg[0]).powi(2) * 0.3 + (c[1] - fg[1]).powi(2) * 0.5 + (c[2] - fg[2]).powi(2) * 0.2).sqrt();
                let k = 1.0 - step(soft * 0.35, soft, d);
                if k <= 0.0 {
                    return c;
                }
                let [hu, s, l] = to_hue(c.map(|v| v / 255.0), true);
                let n = from_hue(hu * 360.0 + a1, (s * (1.0 + a2 / 100.0)).clamp(0.0, 1.0), (l + g(3) / 200.0).clamp(0.0, 1.0), true);
                [0, 1, 2].map(|i| c[i] + (n[i] * 255.0 - c[i]) * k)
            })
        }
        "hdrtoning" => {
            let base = bilateral(&gaussian(b, 1.0), (a0 as i32).clamp(2, 40), 60.0);
            let (strength, detail, gamma) = (a1 / 100.0, a2 / 100.0, g(3).max(0.1));
            per_px(b, |x, y| {
                let p = b.px(x, y);
                let (l, m) = (lumaf(p).max(1.0), lumaf(base.px(x, y)).max(1.0));
                // Grundhelligkeit zusammendrücken, Einzelheiten verstärken, Farbe im Verhältnis erhalten.
                let flat = 255.0 * (m / 255.0).powf(1.0 / (1.0 + strength));
                let n = (flat * (l / m).powf(1.0 + detail) / 255.0).clamp(0.0, 1.5).powf(1.0 / gamma) * 255.0;
                let sat = 1.0 + g(4) / 100.0;
                with_a([0, 1, 2].map(|i| n + (p[i] - l) * n / l * sat), p[3])
            })
        }
        "deinterlace" => {
            let odd = if on(0) { 1 } else { 0 };
            per_px(b, |x, y| {
                if y % 2 != odd {
                    return b.px(x, y);
                }
                let (u, d) = (b.px_clamped(x, y - 1), b.px_clamped(x, y + 1));
                if y == 0 { d } else if y + 1 >= b.h as i32 { u } else { lerp_px(u, d, 0.5) }
            })
        }
        "ntsc" => map_rgb(b, |c| {
            // Farbsignal auf den sendefähigen Bereich begrenzen, die Helligkeit bleibt.
            let y = 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
            let (i, v) = (0.596 * c[0] - 0.274 * c[1] - 0.322 * c[2], 0.211 * c[0] - 0.523 * c[1] + 0.312 * c[2]);
            let chroma = i.hypot(v);
            let k = if chroma <= 0.0 { 1.0 } else { ((285.0 - y).min(y + 85.0) / chroma).clamp(0.0, 1.0) };
            c.map(|p| y + (p - y) * k)
        }),

        // ---- Kunstfilter
        "coloredpencil" => {
            let e = gaussian(b, 0.8);
            per_px(b, |x, y| {
                let p = b.px(x, y);
                let d = 1.0 - lumaf(p) / 255.0;
                let line = hatch(x, y, 0.8, a0 + 2.0, (d + edge(&e, x, y)) * a1 / 10.0, 101).min(hatch(x, y, 2.3, a0 + 2.0, d * a1 / 14.0, 102));
                let paper = [a2 * 5.1; 4];
                with_a(mix(p, paper, line), p[3])
            })
        }
        "cutout" => poster(&daub(&gaussian(b, a1 * 0.6), a1 + 2.0), a0),
        "drybrush" => {
            let o = daub(b, a0);
            let t = zip(b, &gaussian(b, 1.2), |a, s| (a - s) * a1 / 10.0 + 128.0);
            zip(&o, &t, |a, d| a + d - 128.0)
        }
        "filmgrain" => per_px(b, |x, y| {
            let p = b.px(x, y);
            let l = lumaf(p) / 255.0;
            let n = (rnd(x, y, 111) + rnd(x, y, 112) - 1.0) * a0 * 6.0 * (1.0 - l * 0.6);
            let k = 1.0 + step(1.0 - a1 / 20.0, 1.0, l) * a2 / 20.0;
            with_a([0, 1, 2].map(|i| p[i] * k + n), p[3])
        }),
        "fresco" => {
            let o = daub(b, a0);
            per_px(b, |x, y| {
                let p = o.px(x, y);
                let d = edge(&o, x, y) * 60.0 * a1 / 10.0 + (rnd(x, y, 121) - 0.5) * a2 * 12.0;
                with_a([0, 1, 2].map(|i| tone(p[i], 1.35, -18.0) - d), p[3])
            })
        }
        "neonglow" => {
            let s = gaussian(b, a0.max(0.5));
            per_px(b, |x, y| {
                let l = lum01(&s, x, y);
                let ring = (edge(&s, x, y) * 5.0).min(1.0) * a1 / 50.0;
                let base = mix(fg, bg, l);
                // Leuchtfarbe ist die Gegenfarbe der Tinte, wenn diese dunkel ist.
                let c = if lumaf(fg) < 60.0 { [80.0, 190.0, 255.0] } else { [fg[0], fg[1], fg[2]] };
                with_a([0, 1, 2].map(|i| base[i] * 0.55 + c[i] * ring * 1.4), b.px(x, y)[3])
            })
        }
        "paintdaubs" => {
            let o = daub(b, a0);
            let k = a1 / 10.0;
            zip(&o, &gaussian(&o, 1.5), |a, s| a + (a - s) * k)
        }
        "palette" => daub(&daub(b, a0), (a0 / 2.0).max(1.0)),
        "plasticwrap" => {
            let s = gaussian(b, a1.max(1.0));
            let f = |x: f32, y: f32| lumaf(s.sample(x, y, true));
            per_px(b, |x, y| {
                let p = b.px(x, y);
                // Folie legt sich in Falten entlang der Helligkeitsstufen, jede Falte trägt ein schmales Glanzlicht.
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let fold = (f(fx, fy) / 255.0 * std::f32::consts::PI * 7.0 + slope(&f, fx, fy) * 0.12).sin();
                let shine = step(0.72, 1.0, fold);
                let shade = step(0.2, 1.0, -fold);
                with_a([0, 1, 2].map(|i| p[i] + (shine * 9.0 - shade * 2.5) * a0), p[3])
            })
        }
        "posteredges" => {
            let o = poster(b, a2);
            let s = gaussian(b, a0 * 0.4 + 0.4);
            per_px(b, |x, y| {
                let k = 1.0 - step(0.08, 0.35, edge(&s, x, y)) * a1 / 10.0;
                let p = o.px(x, y);
                with_a([p[0] * k, p[1] * k, p[2] * k], p[3])
            })
        }
        "roughpastels" => {
            let o = brushed(b, a0, |_, _| -0.75);
            per_px(b, |x, y| {
                let p = o.px(x, y);
                let f = |x: f32, y: f32| texture(1, x, y, 2.0);
                let t = slope(&f, x as f32, y as f32) * a1 * 5.0;
                let chalk = value_noise((x + y) as f32 / 14.0, (x - y) as f32 / 2.0, 131) - 0.5;
                with_a(emboss_on(p, t + chalk * a1 * 4.0), p[3])
            })
        }
        "smudgestick" => {
            let o = brushed(b, a0, |x, y| 0.8 + (value_noise(x as f32 / 40.0, y as f32 / 40.0, 135) - 0.5));
            map_rgb(&o, |c| {
                let l = (c[0] + c[1] + c[2]) / 765.0;
                c.map(|v| v + step(1.0 - a1 / 20.0, 1.0, l) * 6.0 * a2 - (1.0 - l) * a2 * 2.0)
            })
        }
        "sponge" => {
            let o = gaussian(b, a2.max(0.5));
            per_px(b, |x, y| {
                let p = o.px(x, y);
                let n = fbm(x as f32 / (a0 * 4.0 + 4.0), y as f32 / (a0 * 4.0 + 4.0), 141);
                with_a(emboss_on(p, (step(0.42, 0.6, n) - 0.6) * a1 * 6.0), p[3])
            })
        }
        "underpainting" => {
            let o = daub(&gaussian(b, a0 * 0.4), a0);
            per_px(b, |x, y| {
                let p = o.px(x, y);
                let f = |x: f32, y: f32| texture(1, x, y, 2.0);
                with_a(emboss_on(p, slope(&f, x as f32, y as f32) * a1 * 4.0), p[3])
            })
        }
        "watercolor" => {
            let o = daub(&gaussian(b, 0.8), a0);
            per_px(b, |x, y| {
                let p = o.px(x, y);
                // Farbe sammelt sich am Rand der Flecken, das Papier scheint leicht durch.
                let e = step(0.06, 0.4, edge(&o, x, y)) * a1 * 0.07;
                let n = (fbm(x as f32 / 18.0, y as f32 / 18.0, 151) - 0.5) * 26.0 * a2 / 3.0;
                let l = lumaf(p);
                with_a([0, 1, 2].map(|i| l + (p[i] - l) * 1.25 + 14.0 + n - e * 160.0), p[3])
            })
        }

        // ---- Malstriche
        "accented" => {
            let s = gaussian(b, a0 * 0.35);
            let o = daub(b, a2.max(1.0));
            per_px(b, |x, y| {
                let k = step(0.05, 0.3, edge(&s, x, y));
                let to = [a1 * 5.1; 4];
                with_a(mix(o.px(x, y), to, k * 0.85), b.px(x, y)[3])
            })
        }
        "angled" => {
            let l = gaussian(b, 2.0);
            let (p, m) = (brushed(b, a0, |_, _| -0.785), brushed(b, a0, |_, _| 0.785));
            let o = per_px(b, |x, y| if lum01(&l, x, y) * 100.0 > a1 { p.px(x, y) } else { m.px(x, y) });
            zip(&o, &gaussian(&o, 1.0), |a, s| a + (a - s) * a2 / 5.0)
        }
        "crosshatch" => {
            let (p, m) = (brushed(b, a0, |_, _| -0.785), brushed(b, a0, |_, _| 0.785));
            per_px(b, |x, y| {
                let n = value_noise((x + y) as f32 / a0.max(2.0), (x - y) as f32 / 1.5, 161) - value_noise((x - y) as f32 / a0.max(2.0), (x + y) as f32 / 1.5, 162);
                with_a(emboss_on(lerp_px(p.px(x, y), m.px(x, y), 0.5), n * a1 * 5.0), b.px(x, y)[3])
            })
        }
        "darkstrokes" => {
            let (long, short) = (brushed(b, 12.0, |_, _| 0.785), brushed(b, 4.0, |_, _| -0.785));
            per_px(b, |x, y| {
                let l = lum01(b, x, y);
                let k = step(a0 / 20.0, a0 / 20.0 + 0.4, l);
                let p = lerp_px(short.px(x, y), long.px(x, y), k);
                with_a([0, 1, 2].map(|i| p[i] - (1.0 - k) * a1 * 9.0 + k * a2 * 7.0), b.px(x, y)[3])
            })
        }
        "inkoutlines" => {
            let o = brushed(b, a0, |_, _| -0.785);
            let s = gaussian(b, 0.8);
            per_px(b, |x, y| {
                let e = step(0.1, 0.35, edge(&s, x, y));
                let p = o.px(x, y);
                let l = lumaf(p) / 255.0;
                with_a([0, 1, 2].map(|i| p[i] * (1.0 - e * 0.9) - (1.0 - l) * a1 + l * a2), p[3])
            })
        }
        "spatter" => {
            let soft = gaussian(b, a1 * 0.12);
            warp(&soft, true, |x, y| {
                let (i, j) = (x as i32, y as i32);
                (x + (rnd(i, j, 171) - 0.5) * a0 * 2.0 * value_noise(x / 5.0, y / 5.0, 173), y + (rnd(i, j, 172) - 0.5) * a0 * 2.0 * value_noise(x / 5.0, y / 5.0, 174))
            })
        }
        "sprayed" => {
            let (s, c) = a2.to_radians().sin_cos();
            warp(&brushed(b, a0, |_, _| -a2.to_radians()), true, |x, y| {
                let d = (rnd(x as i32, y as i32, 181) - 0.5) * 2.0 * a1;
                (x + s * d, y + c * d)
            })
        }
        "sumie" => {
            let o = brushed(&extreme(b, (a0 / 3.0).max(1.0) as usize, false), a0, |_, _| 0.785);
            map_rgb(&o, |c| c.map(|v| tone(v, 1.0 + a2 / 20.0, 0.0) - (1.0 - v / 255.0) * a1 * 9.0))
        }

        // ---- Zeichenfilter, zweifarbig
        "basrelief" => {
            let s = gaussian(b, a1.max(0.3));
            let f = |x: f32, y: f32| lumaf(s.sample(x, y, true)) / 255.0;
            draw(b, fg, bg, |x, y| 0.5 + slope(&f, x as f32 + 0.5, y as f32 + 0.5) * a0 * 0.45)
        }
        "chalk" => {
            let s = gaussian(b, 1.0);
            per_px(b, |x, y| {
                let l = lum01(&s, x, y);
                let coal = 1.0 - hatch(x, y, 0.785, 4.0, (0.55 - l).max(0.0) * a0 / 5.0, 191);
                let chalk = 1.0 - hatch(x, y, -0.785, 4.0, (l - 0.45).max(0.0) * a1 / 5.0, 192);
                let mid = [150.0, 150.0, 150.0, 255.0];
                let c = mix(mid, bg, chalk * 0.95);
                with_a(mix([c[0], c[1], c[2], 0.0], fg, coal * 0.95), b.px(x, y)[3])
            })
        }
        "charcoal" => {
            let s = gaussian(b, 0.8);
            draw(b, fg, bg, |x, y| {
                let dark = (1.0 - lum01(&s, x, y)) * a1 / 50.0 + edge(&s, x, y) * a0 * 0.5;
                hatch(x, y, 0.785, 3.0 + a0 * 0.4, dark, 201) * (0.92 + 0.08 * rnd(x, y, 202))
            })
        }
        "chrome" => {
            let s = gaussian(b, a1 * 0.8 + 1.0);
            per_px(b, |x, y| {
                let l = lum01(&s, x, y);
                let v = 0.5 + 0.5 * (l * (4.0 + a0) * std::f32::consts::PI).sin();
                with_a([step(0.1, 0.9, v) * 255.0; 3], b.px(x, y)[3])
            })
        }
        "conte" => per_px(b, |x, y| {
            let l = lum01(b, x, y);
            let f = |x: f32, y: f32| texture(1, x, y, 2.0);
            let t = slope(&f, x as f32, y as f32) * a2 * 0.06;
            let mid = [128.0, 128.0, 128.0, 255.0];
            let c = if l < 0.5 { mix(mid, fg, (0.5 - l) * 2.0 * a0 / 8.0 - t) } else { mix(mid, bg, (l - 0.5) * 2.0 * a1 / 8.0 + t) };
            with_a([0, 1, 2].map(|i| c[i] + t * 120.0), b.px(x, y)[3])
        }),
        "graphicpen" => {
            let a = a2.to_radians();
            draw(b, fg, bg, |x, y| {
                let (s, c) = a.sin_cos();
                let (u, v) = (x as f32 * c - y as f32 * s, x as f32 * s + y as f32 * c);
                let n = value_noise(u / a0.max(1.0), v * 0.9, 211);
                step(-0.06, 0.06, lum01(b, x, y) * 1.1 - 0.05 + (a1 - 50.0) / 100.0 - (0.15 + n * 0.7))
            })
        }
        "halftonepattern" => draw(b, fg, bg, |x, y| {
            let s = a0.max(1.0) * 2.0;
            let (u, v) = (x as f32 / s * std::f32::consts::TAU, y as f32 / s * std::f32::consts::TAU);
            let m = match a2.round() as i32 {
                1 => (((x as f32 - w / 2.0).hypot(y as f32 - h / 2.0)) / s * std::f32::consts::TAU).sin(),
                2 => v.sin(),
                _ => (u.sin() + v.sin()) / 2.0,
            };
            (lum01(b, x, y) - 0.5) * (1.0 + a1 / 6.0) + 0.5 + m * 0.35
        }),
        "notepaper" => {
            let s = gaussian(b, 1.5);
            let f = |x: f32, y: f32| step(a0 / 50.0 - 0.06, a0 / 50.0 + 0.06, lumaf(s.sample(x, y, true)) / 255.0);
            draw(b, fg, bg, |x, y| {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                0.55 + f(fx, fy) * 0.35 + slope(&f, fx, fy) * a2 * 0.04 + (rnd(x, y, 221) - 0.5) * a1 * 0.02
            })
        }
        "photocopy" => {
            let s = gaussian(b, a0.max(0.5));
            draw(b, fg, bg, |x, y| {
                let (l, m) = (lum01(b, x, y), lum01(&s, x, y));
                1.0 - ((m - l) * a1 * 0.6).clamp(0.0, 1.0) - (0.18 - l).max(0.0) * 1.5
            })
        }
        "plaster" => {
            let s = gaussian(b, a1.max(1.0));
            let cut = a0 / 50.0;
            let f = |x: f32, y: f32| step(cut - 0.12, cut + 0.12, 1.0 - lumaf(s.sample(x, y, true)) / 255.0);
            draw(b, fg, bg, |x, y| {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                0.25 + 0.6 * (1.0 - f(fx, fy)) - slope(&f, fx, fy) * 1.2
            })
        }
        "reticulation" => draw(b, fg, bg, |x, y| {
            let l = lum01(b, x, y);
            let n = value_noise(x as f32 / 2.2, y as f32 / 2.2, 231) * 0.6 + rnd(x, y, 232) * 0.4;
            step(-0.2, 0.2, l + (a1 - a2) / 100.0 - 0.15 - n * a0 / 50.0)
        }),
        "stamp" => {
            let s = gaussian(b, a1.max(0.3));
            let cut = a0 / 50.0;
            draw(b, fg, bg, |x, y| step(cut - 0.03, cut + 0.03, lum01(&s, x, y)))
        }
        "tornedges" => {
            let s = gaussian(b, (16.0 - a1).max(0.5) * 0.3);
            let cut = a0 / 50.0;
            draw(b, fg, bg, |x, y| {
                let n = fbm(x as f32 / 9.0, y as f32 / 9.0, 241) - 0.5;
                step(cut - 0.5 / a2.max(1.0), cut + 0.5 / a2.max(1.0), lum01(&s, x, y) + n * 0.3) * (0.94 + 0.06 * rnd(x, y, 242))
            })
        }
        "waterpaper" => {
            let (p, m) = (brushed(b, a0, |_, _| 0.0), brushed(b, a0, |_, _| std::f32::consts::FRAC_PI_2));
            per_px(b, |x, y| {
                let k = value_noise(x as f32 / 6.0, y as f32 / 6.0, 251);
                let c = lerp_px(p.px(x, y), m.px(x, y), k);
                with_a([0, 1, 2].map(|i| tone(c[i], a2 / 80.0, a1 - 60.0)), b.px(x, y)[3])
            })
        }

        // ---- Strukturen
        "craquelure" => per_px(b, |x, y| {
            let p = b.px(x, y);
            // Abstand zur Grenze zwischen zwei Zellen, leicht verwackelt.
            let j = (value_noise(x as f32 / 7.0, y as f32 / 7.0, 261) - 0.5) * 6.0;
            let (d0, d1, _) = two_cells(x as f32 + j, y as f32 + j, a0.max(4.0));
            let k = step(0.0, 1.0 + a1 * 0.35, d1 - d0);
            with_a([0, 1, 2].map(|i| p[i] * (1.0 - (1.0 - k) * (0.25 + (10.0 - a2) * 0.075))), p[3])
        }),
        "grain" => per_px(b, |x, y| {
            let p = b.px(x, y);
            let n = match a2.round() as i32 {
                1 => value_noise(x as f32 / 2.5, y as f32 / 2.5, 271) - 0.5,
                2 => value_noise(x as f32 / 30.0, y as f32, 272) - 0.5,
                3 => value_noise(x as f32, y as f32 / 30.0, 273) - 0.5,
                _ => rnd(x, y, 274) - 0.5,
            };
            with_a([0, 1, 2].map(|i| tone(p[i], 0.6 + a1 / 125.0, n * a0 * 2.0)), p[3])
        }),
        "mosaictiles" => per_px(b, |x, y| {
            let p = b.px(x, y);
            let s = a0.max(4.0);
            let j = |k: u32| (value_noise(x as f32 / s, y as f32 / s, k) - 0.5) * s * 0.35;
            let (u, v) = ((x as f32 + j(281)).rem_euclid(s), (y as f32 + j(282)).rem_euclid(s));
            let d = u.min(v).min(s - u).min(s - v);
            let k = step(a1 * 0.4, a1 * 0.4 + 1.5, d);
            let light = if u.min(v) < s - u.max(v) { 18.0 } else { -18.0 } * (1.0 - step(a1 * 0.4, a1 * 0.4 + 4.0, d));
            with_a([0, 1, 2].map(|i| (p[i] + light) * k + (a2 * 12.0 + p[i] * 0.3) * (1.0 - k)), p[3])
        }),
        "patchwork" => {
            let s = a0.max(3.0) as i32;
            per_px(b, |x, y| {
                let (gx, gy) = (x.div_euclid(s), y.div_euclid(s));
                let c = b.px_clamped(gx * s + s / 2, gy * s + s / 2);
                let (u, v) = (x.rem_euclid(s), y.rem_euclid(s));
                let lift = lumaf(c) / 255.0 * a1;
                let e = if u == 0 || v == 0 { lift * 5.0 } else if u == s - 1 || v == s - 1 { -lift * 7.0 } else { 0.0 };
                with_a(emboss_on(c, e), b.px(x, y)[3])
            })
        }
        "stainedglass" => {
            let hy = (w / 2.0).hypot(h / 2.0).max(1.0);
            per_px(b, |x, y| {
                let (d0, d1, c) = two_cells(x as f32, y as f32, a0.max(4.0));
                let p = b.px_clamped(c[0] as i32, c[1] as i32);
                let l = 1.0 + a2 * 0.06 * (1.0 - (x as f32 - w / 2.0).hypot(y as f32 - h / 2.0) / hy);
                let k = step(a1 * 0.5, a1 * 0.5 + 1.2, d1 - d0);
                with_a(mix(fg, [p[0] * l, p[1] * l, p[2] * l, 0.0], k), b.px(x, y)[3])
            })
        }
        "texturizer" => {
            let sc = a1.max(10.0) / 50.0;
            per_px(b, |x, y| {
                let p = b.px(x, y);
                let f = |x: f32, y: f32| texture(a0.round() as i32, x, y, sc);
                with_a(emboss_on(p, slope(&f, x as f32, y as f32) * a2 * 5.0), p[3])
            })
        }
        _ => b.clone(),
    }
}

/// Abstand zu den beiden nächsten Zellmittelpunkten und der nächste davon.
fn two_cells(x: f32, y: f32, s: f32) -> (f32, f32, [f32; 2]) {
    let (cx, cy) = ((x / s).floor() as i32, (y / s).floor() as i32);
    let (mut a, mut b, mut c) = (f32::MAX, f32::MAX, [0.0; 2]);
    for j in -2..=2 {
        for i in -2..=2 {
            let (gx, gy) = (cx + i, cy + j);
            let p = [(gx as f32 + rnd(gx, gy, 11)) * s, (gy as f32 + rnd(gx, gy, 12)) * s];
            let d = (p[0] - x).hypot(p[1] - y);
            if d < a {
                (a, b, c) = (d, a, p);
            } else if d < b {
                b = d;
            }
        }
    }
    (a, b, c)
}

/// Farbton, Sättigung und Helligkeit, alle von 0 bis 1. `hsl` wählt zwischen HSL und HSB.
fn to_hue(c: [f32; 3], hsl: bool) -> [f32; 3] {
    let (hi, lo) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
    let d = hi - lo;
    let h = if d <= 0.0 {
        0.0
    } else if hi == c[0] {
        ((c[1] - c[2]) / d).rem_euclid(6.0)
    } else if hi == c[1] {
        (c[2] - c[0]) / d + 2.0
    } else {
        (c[0] - c[1]) / d + 4.0
    };
    if hsl {
        let l = (hi + lo) / 2.0;
        [h / 6.0, if d <= 0.0 { 0.0 } else { d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-5) }, l]
    } else {
        [h / 6.0, if hi <= 0.0 { 0.0 } else { d / hi }, hi]
    }
}
fn from_hue(h: f32, s: f32, v: f32, hsl: bool) -> [f32; 3] {
    let c = if hsl { (1.0 - (2.0 * v - 1.0).abs()) * s } else { v * s };
    let m = if hsl { v - c / 2.0 } else { v - c };
    let k = h.rem_euclid(360.0) / 60.0;
    let x = c * (1.0 - (k % 2.0 - 1.0).abs());
    let r = match k as i32 {
        0 => [c, x, 0.0],
        1 => [x, c, 0.0],
        2 => [0.0, c, x],
        3 => [0.0, x, c],
        4 => [x, 0.0, c],
        _ => [c, 0.0, x],
    };
    r.map(|v| v + m)
}
