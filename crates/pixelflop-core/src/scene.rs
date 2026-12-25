//! Licht und Gegenstände im Bild: Beleuchtungseffekte, neu beleuchten, Bäume und verzierte Rahmen.

use crate::buffer::{PixelBuf, lumaf};
use crate::filters::*;
use rayon::prelude::*;

pub const OWN: &[&str] = &["lightspot", "lightpoint", "lightsun", "relight", "tree", "ornament", "bevelmat", "deckle"];

type V3 = [f32; 3];
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn unit(a: V3) -> V3 {
    let l = dot(a, a).sqrt().max(1e-6);
    a.map(|v| v / l)
}
fn smooth(a: f32, b: f32, v: f32) -> f32 {
    let t = ((v - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
/// Lichtfarbe von kühl (-1) bis warm (1), etwa gleich hell.
fn tone(w: f32) -> V3 {
    if w >= 0.0 { [1.0 + 0.12 * w, 1.0 - 0.1 * w, 1.0 - 0.5 * w] } else { [1.0 + 0.4 * w, 1.0 + 0.08 * w, 1.0 - 0.14 * w] }
}
/// Höhen aus der Helligkeit, leicht geglättet.
fn heights(b: &PixelBuf, sigma: f32) -> Vec<f32> {
    let (w, h) = (b.w as usize, b.h as usize);
    let mut v: Vec<f32> = (0..w * h).into_par_iter().map(|i| lumaf(b.at(i * 4)) / 255.0 * b.at(i * 4)[3] / 255.0).collect();
    box_blur_planes(&mut v, w, h, 1, sigma);
    v
}
fn normal(v: &[f32], w: i32, h: i32, x: i32, y: i32, k: f32) -> V3 {
    let at = |x: i32, y: i32| v[(y.clamp(0, h - 1) * w + x.clamp(0, w - 1)) as usize];
    unit([(at(x - 1, y) - at(x + 1, y)) * k, (at(x, y - 1) - at(x, y + 1)) * k, 1.0])
}

struct Seg {
    a: [f32; 2],
    b: [f32; 2],
    r: [f32; 2],
    c: V3,
}
/// Einfacher Zufall mit fester Folge.
struct Dice(u32, i32);
impl Dice {
    fn next(&mut self) -> f32 {
        self.1 += 1;
        rnd(self.1, self.1 >> 9, self.0)
    }
    fn around(&mut self, v: f32) -> f32 {
        (self.next() - 0.5) * 2.0 * v
    }
}

/// Zeichnet Striche mit runden Enden der Reihe nach übereinander.
fn paint(o: &mut PixelBuf, list: &[Seg]) {
    let (w, h) = (o.w as i32, o.h as i32);
    // Waagrechte Streifen parallel, in jedem dieselbe Reihenfolge.
    const BAND: i32 = 32;
    let mut bands: Vec<Vec<u32>> = vec![vec![]; (h / BAND + 1) as usize];
    for (i, s) in list.iter().enumerate() {
        let r = s.r[0].max(s.r[1]) + 1.0;
        let (y0, y1) = (s.a[1].min(s.b[1]) - r, s.a[1].max(s.b[1]) + r);
        if y1 < 0.0 || y0 >= h as f32 {
            continue;
        }
        for b in (y0.max(0.0) as i32 / BAND)..=(y1.min(h as f32 - 1.0) as i32 / BAND) {
            bands[b as usize].push(i as u32);
        }
    }
    let base = o.clone();
    let rows: Vec<Vec<f32>> = bands
        .par_iter()
        .enumerate()
        .map(|(n, list_)| {
            let (top, end) = (n as i32 * BAND, ((n as i32 + 1) * BAND).min(h));
            let mut px: Vec<f32> = (top..end).flat_map(|y| (0..w).flat_map(move |x| [x, y])).collect::<Vec<i32>>().chunks_exact(2).flat_map(|p| base.px(p[0], p[1])).collect();
            for i in list_ {
                let s = &list[*i as usize];
                let r = s.r[0].max(s.r[1]) + 1.0;
                let (x0, x1) = ((s.a[0].min(s.b[0]) - r).max(0.0) as i32, (s.a[0].max(s.b[0]) + r).min(w as f32 - 1.0) as i32);
                let (y0, y1) = ((s.a[1].min(s.b[1]) - r).max(top as f32) as i32, (s.a[1].max(s.b[1]) + r).min(end as f32 - 1.0) as i32);
                let d = [s.b[0] - s.a[0], s.b[1] - s.a[1]];
                let l2 = (d[0] * d[0] + d[1] * d[1]).max(1e-6);
                let l = l2.sqrt();
                for y in y0..=y1 {
                    for x in x0..=x1 {
                        let p = [x as f32 + 0.5 - s.a[0], y as f32 + 0.5 - s.a[1]];
                        let t = ((p[0] * d[0] + p[1] * d[1]) / l2).clamp(0.0, 1.0);
                        let q = [p[0] - d[0] * t, p[1] - d[1] * t];
                        let r = s.r[0] + (s.r[1] - s.r[0]) * t;
                        let a = (r + 0.5 - q[0].hypot(q[1])).clamp(0.0, 1.0) * (r * 2.0).min(1.0);
                        if a <= 0.0 {
                            continue;
                        }
                        // Rundung: zur Lichtseite oben links heller.
                        let side = (q[0] * -0.7 + q[1] * -0.7) / r.max(0.5) * if l > r { 1.0 } else { 0.7 };
                        let k = 1.0 + 0.28 * side.clamp(-1.0, 1.0);
                        let i = (((y - top) * w + x) * 4) as usize;
                        let v = crate::paint::paint_over([px[i], px[i + 1], px[i + 2], px[i + 3]], [q8(s.c[0] * k), q8(s.c[1] * k), q8(s.c[2] * k), 255.0], a, false);
                        px[i..i + 4].copy_from_slice(&v);
                    }
                }
            }
            px
        })
        .collect();
    let rows = &rows;
    o.rows(|y, r| {
        let line = &rows[y / BAND as usize][(y % BAND as usize) * w as usize * 4..];
        (0..r.len()).for_each(|x| r.put(x, [line[x * 4], line[x * 4 + 1], line[x * 4 + 2], line[x * 4 + 3]]));
    });
}
fn q8(v: f32) -> f32 {
    v.clamp(0.0, 255.0)
}

/// Laubbaum: Äste teilen sich, an den dünnen sitzen Blätter.
#[allow(clippy::too_many_arguments)]
fn broadleaf(d: &mut Dice, out: &mut Vec<Seg>, leaves: &mut Vec<Seg>, at: [f32; 2], angle: f32, len: f32, r: f32, deep: i32, full: f32, leaf: f32, hue: f32) {
    // Jeder Ast krümmt sich in kleinen Stücken.
    let (mut p, mut a) = (at, angle);
    let n = 4;
    for i in 0..n {
        a += d.around(0.16);
        let q = [p[0] + a.cos() * len / n as f32, p[1] + a.sin() * len / n as f32];
        let k = |i: i32| r * (1.0 - 0.38 * i as f32 / n as f32);
        let s = 0.85 + d.next() * 0.3;
        out.push(Seg { a: p, b: q, r: [k(i), k(i + 1)], c: [92.0 * s, 68.0 * s, 48.0 * s] });
        p = q;
        if deep <= 2 {
            let many = full * leaf_count(len, leaf) / n as f32;
            for _ in 0..(many + d.next()) as i32 {
                let (t, u) = (d.next() * std::f32::consts::TAU, d.next().sqrt() * len * 0.55);
                let c = [q[0] + t.cos() * u, q[1] + t.sin() * u];
                let (t, k) = (d.next() * std::f32::consts::TAU, leaf * (0.7 + d.next() * 0.6));
                // Oben und links trifft mehr Licht auf die Krone.
                let s = 0.62 + d.next() * 0.5;
                let g = [58.0 + 150.0 * hue, 128.0 - 38.0 * hue, 44.0 - 14.0 * hue];
                let warm = d.around(18.0);
                leaves.push(Seg { a: c, b: [c[0] + t.cos() * k, c[1] + t.sin() * k], r: [k * 0.42, k * 0.16], c: [(g[0] + warm) * s, (g[1] + warm * 0.5) * s, g[2] * s] });
            }
        }
    }
    if deep <= 0 || r < 0.35 {
        return;
    }
    let kids = if d.next() < 0.45 { 3 } else { 2 };
    for i in 0..kids {
        let turn = (i as f32 - (kids - 1) as f32 / 2.0) * (0.9 / (kids - 1) as f32) + d.around(0.2);
        // Zweige streben ein wenig nach oben.
        let mut b = a + turn;
        b += (-std::f32::consts::FRAC_PI_2 - b) * 0.2;
        let l = len * (0.7 + d.next() * 0.16);
        broadleaf(d, out, leaves, p, b, l, r * 0.62, deep - 1, full, leaf, hue);
    }
}
fn leaf_count(len: f32, leaf: f32) -> f32 {
    (len / leaf.max(0.5)).powi(2).clamp(2.0, 26.0) * 0.8
}
/// Nadelbaum: gerader Stamm, nach oben kürzere Zweige voller Nadeln.
fn conifer(d: &mut Dice, out: &mut Vec<Seg>, x: f32, foot: f32, tall: f32, r: f32, full: f32, leaf: f32) {
    out.push(Seg { a: [x, foot], b: [x, foot - tall], r: [r, r * 0.08], c: [84.0, 62.0, 46.0] });
    let rings = 26;
    for i in 0..rings {
        let t = i as f32 / rings as f32;
        let y = foot - tall * (0.12 + 0.86 * t);
        let reach = tall * 0.3 * (1.0 - t).powf(0.85) * (0.85 + d.next() * 0.3);
        for side in [-1.0, 1.0, -0.55, 0.55, -0.2, 0.2] {
            let l = reach * f32::abs(side) * (0.85 + d.next() * 0.3) + tall * 0.012;
            let end = [x + l * side.signum(), y + l * (0.32 + d.around(0.08))];
            out.push(Seg { a: [x, y], b: end, r: [r * 0.22 * (1.0 - t) + 0.3, 0.2], c: [78.0, 60.0, 44.0] });
            let n = (l / leaf.max(0.6) * 5.0 * full) as i32;
            for _ in 0..n.min(260) {
                let u = d.next();
                let p = [x + (end[0] - x) * u, y + (end[1] - y) * u];
                let a = if d.next() < 0.5 { 0.9 } else { 2.2 } + d.around(0.5);
                let k = leaf * (0.7 + d.next() * 0.7);
                let s = 0.55 + 0.55 * d.next() + 0.12 * t;
                out.push(Seg { a: p, b: [p[0] + a.cos() * k, p[1] + a.sin() * k], r: [leaf * 0.12, leaf * 0.05], c: [38.0 * s, 92.0 * s, 58.0 * s] });
            }
        }
    }
}

pub fn apply(id: &str, b: &PixelBuf, g: &(impl Fn(usize) -> f32 + Sync), fg: Px, bg: Px) -> PixelBuf {
    let (w, h) = (b.w as i32, b.h as i32);
    let (wf, hf) = (w as f32, h as f32);
    let size = wf.max(hf);
    match id {
        "lightspot" | "lightpoint" | "lightsun" => {
            // Gemeinsam: Stärke, Umgebung, Farbe, Relief, Glanz. Dahinter die Lage der Lichtquelle.
            let (power, ambient, c) = (g(0) / 100.0, g(1) / 100.0, tone(g(2) / 100.0));
            let (relief, gloss) = (g(3) / 100.0 * 14.0 * (size / 1000.0).clamp(0.4, 4.0), g(4) / 100.0);
            let v = heights(b, 0.8);
            let (lx, ly) = (wf * g(5) / 100.0, hf * g(6) / 100.0);
            let (sun, spot) = (id == "lightsun", id == "lightspot");
            let reach = size * g(7) / 100.0;
            let a = if sun { g(5) } else { g(8) }.to_radians();
            let aim = [a.cos(), -a.sin()];
            let up = g(6).to_radians();
            let far = unit([aim[0] * up.cos(), aim[1] * up.cos(), up.sin().max(0.02)]);
            // Kegel: Die Lampe steht bei der Mitte und strahlt in Richtung des Winkels.
            let cone = g(9).to_radians().max(0.03);
            per_px(b, |x, y| {
                let p = b.px(x, y);
                let n = normal(&v, w, h, x, y, relief);
                let (dx, dy) = (x as f32 + 0.5 - lx, y as f32 + 0.5 - ly);
                let (l, fall) = if sun {
                    (far, 1.0)
                } else {
                    let d = dx.hypot(dy);
                    let l = unit([-dx, -dy, reach * 0.35]);
                    let t = (d / reach.max(1.0)).min(1.0);
                    let mut f = (1.0 - t * t).powi(2);
                    if spot {
                        let off = ((dx * aim[0] + dy * aim[1]) / d.max(1e-3)).clamp(-1.0, 1.0).acos();
                        f *= 1.0 - smooth(cone * 0.45, cone, off * (d / (reach * 0.04)).min(1.0));
                    }
                    (l, f)
                };
                // Flach liegende Stellen sollen bei Stärke 100 % unverändert hell bleiben.
                let flat = if sun { l[2].max(0.15) } else { 1.0 };
                let lit = if sun { dot(n, l).max(0.0) / flat } else { (dot(n, l) / l[2].max(0.2)).clamp(0.0, 3.0) } * fall * power;
                let half = unit([l[0], l[1], l[2] + 1.0]);
                let shine = dot(n, half).max(0.0).powf(40.0) * gloss * fall * power * 0.8;
                let o = [0, 1, 2].map(|i| q(p[i] * (ambient + lit * c[i]) + 255.0 * shine * c[i]));
                [o[0], o[1], o[2], p[3]]
            })
        }
        "relight" => {
            // Schätzt die Form aus großen und kleinen Helligkeitsunterschieden und nimmt das alte Licht teilweise heraus.
            let (power, side, up, c) = (g(0) / 100.0, g(1).to_radians(), g(2).to_radians(), tone(g(3) / 100.0));
            let (even, shade, detail) = (g(4) / 100.0, g(5) / 100.0, g(6) / 100.0);
            let k = size / 1000.0;
            let (big, small) = (heights(b, (18.0 * k).max(1.5)), heights(b, (2.5 * k).max(0.8)));
            let old = heights(b, (90.0 * k).max(4.0));
            let mean = old.iter().sum::<f32>() / old.len().max(1) as f32;
            let l = unit([side.cos() * up.cos(), -side.sin() * up.cos(), up.sin().max(0.05)]);
            per_px(b, |x, y| {
                let p = b.px(x, y);
                let (a, c1) = (normal(&big, w, h, x, y, 60.0 * k.max(0.3)), normal(&small, w, h, x, y, 12.0 * detail * k.max(0.3)));
                let n = unit([a[0] + c1[0], a[1] + c1[1], a[2] + c1[2]]);
                let d = dot(n, l) / l[2].max(0.25);
                let lit = if d > 1.0 { 1.0 + (d - 1.0) * power } else { 1.0 - (1.0 - d.max(0.0)) * shade };
                let flat = 1.0 + ((mean + 0.05) / (old[(y * w + x) as usize] + 0.05) - 1.0) * even;
                let warm = ((d - 0.6) * 1.2).clamp(0.0, 1.0);
                let o = [0, 1, 2].map(|i| q(p[i] * flat.clamp(0.4, 2.5) * lit.clamp(0.0, 3.0) * (1.0 + (c[i] - 1.0) * warm)));
                [o[0], o[1], o[2], p[3]]
            })
        }
        "tree" => {
            let mut d = Dice(g(8) as u32 + 3, 0);
            let tall = hf * g(0) / 100.0;
            let (x, foot) = (wf * g(1) / 100.0, hf * g(2) / 100.0);
            let (r, deep) = (tall * g(3) / 100.0 / 2.0, g(4).round() as i32);
            let (full, leaf) = (g(5) / 100.0, (tall * g(6) / 1000.0).max(0.8));
            let (mut wood, mut leaves) = (vec![], vec![]);
            if g(9) >= 0.5 {
                conifer(&mut d, &mut wood, x, foot, tall, r.max(0.5), full, leaf * 1.6);
            } else {
                broadleaf(&mut d, &mut wood, &mut leaves, [x, foot], -std::f32::consts::FRAC_PI_2, tall * 0.27, r.max(0.5), deep, full, leaf, g(7) / 100.0);
                // Ein Teil der Blätter liegt hinter den Ästen; vorn zählt die Höhe für das Licht.
                let top = leaves.iter().map(|l| l.a[1]).fold(f32::MAX, f32::min);
                for l in &mut leaves {
                    let k = 1.12 - 0.45 * ((l.a[1] - top) / tall.max(1.0)).clamp(0.0, 1.0);
                    l.c = l.c.map(|v| v * k);
                }
                let front = leaves.split_off(leaves.len() / 2);
                leaves.append(&mut wood);
                leaves.extend(front);
                wood = leaves;
            }
            let mut o = b.clone();
            paint(&mut o, &wood);
            o
        }
        "ornament" => {
            let m = wf.min(hf) * g(0) / 100.0;
            let kind = g(1).round() as i32;
            let shine = g(2) / 100.0;
            per_px(b, |x, y| {
                let p = b.px(x, y);
                let Some(f) = Edge::at(x, y, wf, hf, m) else { return p };
                let v = pattern(kind, &f, m);
                // Höhe des Musters auf einem gewölbten Profil, beleuchtet von oben links.
                let e = 0.6;
                let up = |dx: f32, dy: f32| Edge::of(x as f32 + 0.5 + dx, y as f32 + 0.5 + dy, wf, hf, m).map_or(0.0, |f| profile(f.t) + 0.5 * pattern(kind, &f, m));
                let s = (up(e, e) - up(-e, -e)) * m * 0.16;
                let l = (0.86 + s.clamp(-0.5, 0.6)) * (0.8 + 0.2 * v);
                let hot = (s - 0.12).clamp(0.0, 0.5) * shine * 400.0;
                let c = [0, 1, 2].map(|i| q((bg[i] + (fg[i] - bg[i]) * v) * l + hot));
                [c[0], c[1], c[2], 255.0]
            })
        }
        "bevelmat" => {
            // Passepartout: Karton mit schräg geschnittener, heller Kante und weichem Schatten auf dem Bild.
            let m = wf.min(hf) * g(0) / 100.0;
            let cut = (wf.min(hf) * g(1) / 100.0).max(1.0);
            let shade = g(2) / 100.0;
            per_px(b, |x, y| {
                let p = b.px(x, y);
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let d = fx.min(fy).min(wf - fx).min(hf - fy);
                if d < m {
                    let grain = (rnd(x, y, 61) - 0.5) * 5.0 + (fbm(fx / 5.0, fy / 5.0, 62) - 0.5) * 10.0;
                    let c = [0, 1, 2].map(|i| q(bg[i] + grain));
                    return [c[0], c[1], c[2], 255.0];
                }
                if d < m + cut {
                    let lit = if fx.min(fy) <= d + 0.01 { 214.0 } else { 252.0 };
                    return [lit, lit, lit * 0.985, 255.0];
                }
                let s = (fx - m - cut).min(fy - m - cut).max(0.0) / (cut * 4.0).max(2.0);
                let k = 1.0 - shade * (1.0 - s.min(1.0)).powi(2);
                [p[0] * k, p[1] * k, p[2] * k, p[3]]
            })
        }
        _ => {
            // Büttenrand: ausgefranste Kante, außen Papier oder nichts.
            let m = wf.min(hf) * g(0) / 100.0;
            let (rough, soft) = (g(1) / 100.0, (g(2) / 100.0 * m).max(0.7));
            let s = (m * 0.9).max(3.0);
            let clear = g(4) >= 0.5;
            per_px(b, |x, y| {
                let p = b.px(x, y);
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let d = fx.min(fy).min(wf - fx).min(hf - fy);
                if d > m * 2.2 + soft {
                    return p;
                }
                let n = fbm(fx / s, fy / s, g(3) as u32 + 71) * 0.7 + fbm(fx / s * 5.0, fy / s * 5.0, g(3) as u32 + 72) * 0.3;
                let a = ((d - m * (1.0 + (n - 0.5) * 2.2 * rough)) / soft + 0.5).clamp(0.0, 1.0);
                if clear {
                    return [p[0], p[1], p[2], p[3] * a];
                }
                crate::paint::paint_over([bg[0], bg[1], bg[2], 255.0], p, a, false)
            })
        }
    }
}

/// Lage auf einer Rahmenleiste: `t` quer von außen (0) nach innen (1), `u` längs in Rahmenbreiten.
struct Edge {
    t: f32,
    u: f32,
}
impl Edge {
    fn at(x: i32, y: i32, w: f32, h: f32, m: f32) -> Option<Edge> {
        Self::of(x as f32 + 0.5, y as f32 + 0.5, w, h, m)
    }
    fn of(x: f32, y: f32, w: f32, h: f32, m: f32) -> Option<Edge> {
        let (dx, dy) = (x.min(w - x), y.min(h - y));
        let d = dx.min(dy);
        if d >= m || m < 1.0 {
            return None;
        }
        // Das Muster beginnt an jeder Leiste in der Mitte und geht mit ganzen Wiederholungen auf.
        let (along, len) = if dy <= dx { (x, w) } else { (y, h) };
        let n = (len / m).round().max(1.0);
        Some(Edge { t: (d / m).max(0.0), u: along / len * n })
    }
}
fn profile(t: f32) -> f32 {
    // Außen und innen je ein schmaler Wulst, dazwischen eine flache Wölbung.
    let bump = |c: f32, r: f32| (1.0 - ((t - c) / r).powi(2)).max(0.0).sqrt() * r;
    bump(0.09, 0.09).max(bump(0.93, 0.07)).max(bump(0.5, 0.42) * 0.35)
}
/// Muster in der Mitte der Leiste, 0 bis 1.
fn pattern(kind: i32, e: &Edge, m: f32) -> f32 {
    use std::f32::consts::TAU;
    let soft = (1.5 / m).max(0.02);
    let (u, v) = (e.u.rem_euclid(1.0) - 0.5, (e.t - 0.5) / 0.7);
    if v.abs() > 0.5 {
        return 0.0;
    }
    let fill = |d: f32| smooth(soft, -soft, d);
    match kind {
        // Perlen
        1 => {
            let k = (e.u * 3.0).rem_euclid(1.0) - 0.5;
            fill((k / 3.0).hypot(v * 0.7) - 0.13)
        }
        // Rauten
        2 => fill((u.abs() * 1.4 + v.abs() * 1.4) - 0.6) - fill((u.abs() * 1.4 + v.abs() * 1.4) - 0.3),
        // Wellenranke mit Blättern
        3 => {
            let c = (e.u * TAU).sin() * 0.26;
            let stem = fill((v - c).abs() * 0.7 - 0.04);
            let leaf = |a: f32, s: f32| {
                let (x, y) = ((e.u - a + 0.5).rem_euclid(1.0) - 0.5, v - s * 0.12);
                fill((x * 2.2).hypot(y * 2.6) - 0.36)
            };
            stem.max(leaf(0.25, -1.0)).max(leaf(0.75, 1.0))
        }
        // Mäander
        4 => {
            let (x, y) = (u + 0.5, v + 0.5);
            let bar = |x0: f32, x1: f32, y0: f32, y1: f32| fill((x0 - x).max(x - x1).max(y0 - y).max(y - y1));
            bar(0.0, 1.0, 0.0, 0.13).max(bar(0.0, 0.12, 0.0, 1.0)).max(bar(0.0, 0.8, 0.87, 1.0)).max(bar(0.68, 0.8, 0.3, 1.0)).max(bar(0.34, 0.8, 0.3, 0.43)).max(bar(0.34, 0.46, 0.3, 0.68))
        }
        // Schuppen
        5 => {
            let row = (v * 3.0).floor();
            let (x, y) = ((e.u * 3.0 + row.rem_euclid(2.0) * 0.5).rem_euclid(1.0) - 0.5, (v * 3.0).rem_euclid(1.0));
            1.0 - fill((x.hypot(y - 0.15) - 0.55).abs() - 0.08)
        }
        // Kordel
        _ => (((e.u * 3.0 + v * 1.2) * TAU).sin() * 0.5 + 0.5) * (1.0 - (v * 2.0).powi(4)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Bilder zum Ansehen: `PIXELFLOP_SHOTS=… cargo test -p pixelflop-core --lib scene -- --ignored`
    #[test]
    #[ignore]
    fn look() {
        let Ok(dir) = std::env::var("PIXELFLOP_SHOTS") else { return };
        let mut p = PixelBuf::new(360, 260);
        p.rows(|y, r| (0..r.len()).for_each(|x| {
            let d = ((x as f32 - 180.0).hypot(y as f32 - 130.0) / 90.0).min(1.0);
            let k = (1.0 - d * d).max(0.0).sqrt();
            r.put(x, if d < 1.0 { [80.0 + 140.0 * k, 120.0 * k + 40.0, 60.0, 255.0] } else { [150.0 + y as f32 * 0.2, 180.0, 215.0 - y as f32 * 0.3, 255.0] });
        }));
        let mut all = PixelBuf::new(360 * 4, 260 * 3);
        let mut runs: Vec<(&str, Vec<f32>)> = OWN.iter().map(|id| (*id, defaults(find(id).unwrap()))).collect();
        let mut t = defaults(find("tree").unwrap());
        t[9] = 1.0;
        runs.push(("tree", t.clone()));
        (t[9], t[7], t[8]) = (0.0, 80.0, 5.0);
        runs.push(("tree", t));
        for k in [1.0, 4.0] {
            runs.push(("ornament", vec![14.0, k, 60.0]));
        }
        for (i, (id, v)) in runs.iter().enumerate() {
            let o = crate::filters::apply(id, &p, v, [212, 170, 80, 255], [90, 50, 30, 255]);
            crate::paint::stamp(&mut all, &o, (i as i32 % 4 * 360, i as i32 / 4 * 260), false, &|_, _| 1.0);
        }
        let o = crate::io::flat::ExportOptions::default();
        std::fs::write(format!("{dir}/scene.png"), crate::io::flat::encode(&all, &Default::default(), &o).unwrap()).unwrap();
    }
}
