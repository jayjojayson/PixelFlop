//! Auswahlen als Graustufenmaske in Dokumentgröße.

use crate::buffer::{IRect, Mask, PixelBuf};
use rayon::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Combine {
    Replace,
    Add,
    Subtract,
    Intersect,
}

/// Verknüpft eine neue Form mit der vorhandenen Auswahl. Leere Ergebnisse heben die Auswahl auf.
pub fn combine(old: Option<&Mask>, new: Mask, mode: Combine) -> Option<Mask> {
    let mut n = new;
    if let Some(o) = old.filter(|o| o.w == n.w && o.h == n.h) {
        for (b, a) in n.data.iter_mut().zip(&o.data) {
            *b = match mode {
                Combine::Replace => *b,
                Combine::Add => (*b).max(*a),
                Combine::Subtract => ((*a as u32 * (255 - *b as u32) + 127) / 255) as u8,
                Combine::Intersect => ((*a as u32 * *b as u32 + 127) / 255) as u8,
            };
        }
    } else if matches!(mode, Combine::Subtract | Combine::Intersect) {
        // Ohne Auswahl gilt das ganze Bild als ausgewählt.
        if mode == Combine::Subtract {
            n.invert();
        }
    }
    (!n.is_blank()).then_some(n)
}

pub fn rect(w: u32, h: u32, r: IRect) -> Mask {
    let mut m = Mask::new(w, h, 0);
    let r = r.intersect(&m.rect());
    for y in r.y0..r.y1 {
        let o = y as usize * w as usize;
        m.data[o + r.x0 as usize..o + r.x1 as usize].fill(255);
    }
    m
}

pub fn ellipse(w: u32, h: u32, x0: f32, y0: f32, x1: f32, y1: f32) -> Mask {
    let mut pb = tiny_skia::PathBuilder::new();
    if let Some(r) = tiny_skia::Rect::from_ltrb(x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)) {
        pb.push_oval(r);
    }
    from_path(w, h, pb.finish())
}

pub fn polygon(w: u32, h: u32, pts: &[[f32; 2]]) -> Mask {
    let mut pb = tiny_skia::PathBuilder::new();
    if let Some((f, rest)) = pts.split_first() {
        pb.move_to(f[0], f[1]);
        rest.iter().for_each(|p| pb.line_to(p[0], p[1]));
        pb.close();
    }
    from_path(w, h, pb.finish())
}

pub fn from_path(w: u32, h: u32, path: Option<tiny_skia::Path>) -> Mask {
    let mut out = Mask::new(w, h, 0);
    let (Some(p), Some(mut m)) = (path, tiny_skia::Mask::new(w, h)) else { return out };
    m.fill_path(&p, tiny_skia::FillRule::Winding, true, tiny_skia::Transform::identity());
    out.data.copy_from_slice(m.data());
    out
}

#[inline]
fn color_dist(a: [u8; 4], b: [u8; 4]) -> u32 {
    // Transparente Pixel unterscheiden sich nur in der Deckkraft.
    if a[3] == 0 && b[3] == 0 {
        return 0;
    }
    (0..4).map(|i| a[i].abs_diff(b[i]) as u32).max().unwrap_or(0)
}

/// Zauberstab und Füllwerkzeug: Bereich ähnlicher Farbe ab einem Startpunkt.
pub fn wand(img: &PixelBuf, x: i32, y: i32, tolerance: u32, contiguous: bool, antialias: bool) -> Mask {
    let mut m = Mask::new(img.w, img.h, 0);
    if !img.rect().contains(x, y) {
        return m;
    }
    let seed = img.get(x, y);
    let w = img.w as usize;
    let hit: Vec<bool> = img
        .data
        .par_chunks_exact(4)
        .with_min_len(8192)
        .map(|p| color_dist([p[0], p[1], p[2], p[3]], seed) <= tolerance)
        .collect();
    if contiguous {
        // Zeilenweises Füllen.
        let h = img.h as usize;
        let mut stack = vec![(x as usize, y as usize)];
        while let Some((x, y)) = stack.pop() {
            let row = y * w;
            if m.data[row + x] != 0 || !hit[row + x] {
                continue;
            }
            let mut a = x;
            while a > 0 && hit[row + a - 1] && m.data[row + a - 1] == 0 {
                a -= 1;
            }
            let mut b = x;
            while b + 1 < w && hit[row + b + 1] && m.data[row + b + 1] == 0 {
                b += 1;
            }
            m.data[row + a..=row + b].fill(255);
            for ny in [y.wrapping_sub(1), y + 1] {
                if ny >= h {
                    continue;
                }
                let r = ny * w;
                let mut open = false;
                for cx in a..=b {
                    let free = hit[r + cx] && m.data[r + cx] == 0;
                    if free && !open {
                        stack.push((cx, ny));
                    }
                    open = free;
                }
            }
        }
    } else {
        m.data.iter_mut().zip(&hit).for_each(|(o, h)| *o = if *h { 255 } else { 0 });
    }
    if antialias { smooth_edge(&m) } else { m }
}

/// Bereich zum Ausmalen von Zeichnungen: Lücken in den Linien bis `gap` Pixel halten die Farbe auf, danach reicht sie
/// `under` Pixel unter die Linien, damit an weichen Rändern kein heller Saum bleibt.
pub fn ink_area(img: &PixelBuf, x: i32, y: i32, tolerance: u32, gap: f32, under: f32) -> Mask {
    let all = wand(img, x, y, tolerance, true, false);
    let (w, h) = (img.w as usize, img.h as usize);
    if !img.rect().contains(x, y) {
        return all;
    }
    let mut m = all.clone();
    if gap >= 1.0 {
        // Abstand jeder freien Stelle zur nächsten Linie. Durch eine Lücke passt nur, wer weit genug weg bleibt.
        let room = distance_to(w, h, |i| all.data[i] == 0);
        let wide = gap / 2.0 + 0.5;
        // Von der angeklickten Stelle aus zur nächsten, an der genug Platz ist.
        let start = nearest(&all, &room, wide, x as usize, y as usize);
        if let Some(s) = start {
            let mut core = vec![false; w * h];
            let mut todo = vec![s];
            core[s] = true;
            while let Some(i) = todo.pop() {
                for n in around(i, w, h) {
                    if !core[n] && room[n] > wide {
                        core[n] = true;
                        todo.push(n);
                    }
                }
            }
            // Von dort wächst die Farbe zurück bis an die Linien. Räume hinter einer Lücke wachsen ihr entgegen, so
            // treffen sich beide in der Engstelle.
            let mut o: Vec<u8> = (0..w * h).map(|i| if core[i] { 255 } else { u8::from(all.data[i] != 0 && room[i] > wide) }).collect();
            let mut todo: std::collections::VecDeque<usize> = (0..w * h).filter(|i| o[*i] != 0).collect();
            while let Some(i) = todo.pop_front() {
                for n in around(i, w, h) {
                    if o[n] == 0 && all.data[n] != 0 {
                        o[n] = o[i];
                        todo.push_back(n);
                    }
                }
            }
            o.iter_mut().for_each(|v| *v = if *v == 255 { 255 } else { 0 });
            m.data = o.into();
        }
    }
    if under > 0.0 { grow(&m, under) } else { m }
}
fn around(i: usize, w: usize, h: usize) -> impl Iterator<Item = usize> {
    let (x, y) = (i % w, i / w);
    [(x > 0).then(|| i - 1), (x + 1 < w).then(|| i + 1), (y > 0).then(|| i - w), (y + 1 < h).then(|| i + w)].into_iter().flatten()
}
/// Nächste erreichbare Stelle mit genug Platz; keine, wenn die Fläche überall schmaler als die Lücke ist.
fn nearest(all: &Mask, room: &[f32], wide: f32, x: usize, y: usize) -> Option<usize> {
    let (w, h) = (all.w as usize, all.h as usize);
    let mut seen = vec![false; w * h];
    let mut todo = std::collections::VecDeque::from([y * w + x]);
    seen[y * w + x] = true;
    while let Some(i) = todo.pop_front() {
        if room[i] > wide {
            return Some(i);
        }
        for n in around(i, w, h) {
            if !seen[n] && all.data[n] != 0 {
                seen[n] = true;
                todo.push_back(n);
            }
        }
    }
    None
}
/// Linie um einen Bereich, die außen an ihm anliegt.
pub fn rim(m: &Mask, px: f32) -> Mask {
    let g = grow(m, px);
    Mask { w: m.w, h: m.h, data: g.data.iter().zip(&m.data).map(|(a, b)| a.saturating_sub(*b)).collect() }
}

/// Glättet nur die Treppenstufen am Rand.
fn smooth_edge(m: &Mask) -> Mask {
    let mut o = m.clone();
    for y in 0..m.h as i32 {
        for x in 0..m.w as i32 {
            let c = m.get(x, y);
            let n = [(1, 0), (-1, 0), (0, 1), (0, -1)].map(|(dx, dy)| m.get_or(x + dx, y + dy, c));
            if n.iter().any(|v| *v != c) {
                let s: u32 = n.iter().map(|v| *v as u32).sum::<u32>() + c as u32 * 4;
                o.set(x, y, (s / 8) as u8);
            }
        }
    }
    o
}

/// Farbbereich: weicher Übergang bis zur Toleranz.
pub fn color_range(img: &PixelBuf, c: [u8; 4], fuzz: f32) -> Mask {
    let f = fuzz.max(1.0);
    Mask {
        w: img.w,
        h: img.h,
        data: img
            .data
            .par_chunks_exact(4)
            .with_min_len(8192)
            .map(|p| {
                let d = ((p[0] as f32 - c[0] as f32).powi(2) + (p[1] as f32 - c[1] as f32).powi(2) + (p[2] as f32 - c[2] as f32).powi(2)).sqrt();
                let v = (1.5 - d / f).clamp(0.0, 1.0) * p[3] as f32;
                v as u8
            })
            .collect(),
    }
}

/// Schnellauswahl: wächst unter dem Pinsel in ähnliche, zusammenhängende Bereiche.
pub fn quick_select(img: &PixelBuf, cx: f32, cy: f32, radius: f32, tolerance: f32) -> Mask {
    let mut m = Mask::new(img.w, img.h, 0);
    let r = radius.max(1.0);
    let area = IRect::new((cx - r) as i32, (cy - r) as i32, (cx + r) as i32 + 1, (cy + r) as i32 + 1).intersect(&img.rect());
    let (mut sum, mut sq, mut n) = ([0f64; 3], [0f64; 3], 0f64);
    let mut stack = vec![];
    for y in area.y0..area.y1 {
        for x in area.x0..area.x1 {
            if (x as f32 - cx).hypot(y as f32 - cy) <= r * 0.6 {
                let p = img.get(x, y);
                for i in 0..3 {
                    sum[i] += p[i] as f64;
                    sq[i] += (p[i] as f64).powi(2);
                }
                n += 1.0;
                stack.push((x, y));
            }
        }
    }
    if n == 0.0 {
        return m;
    }
    let mean = sum.map(|v| v / n);
    let dev: Vec<f64> = (0..3).map(|i| (sq[i] / n - mean[i] * mean[i]).max(0.0).sqrt() + tolerance as f64 / 4.0).collect();
    let limit = r * 3.0;
    while let Some((x, y)) = stack.pop() {
        if !img.rect().contains(x, y) || m.get(x, y) != 0 {
            continue;
        }
        let d = (x as f32 - cx).hypot(y as f32 - cy);
        if d > limit {
            continue;
        }
        let p = img.get(x, y);
        let e = (0..3).map(|i| ((p[i] as f64 - mean[i]) / dev[i]).abs()).fold(0.0, f64::max);
        // Kanten bremsen das Wachstum.
        let q = img.get_clamped(x + 1, y);
        let s = img.get_clamped(x, y + 1);
        let edge = (0..3).map(|i| p[i].abs_diff(q[i]).max(p[i].abs_diff(s[i]))).max().unwrap_or(0) as f32;
        if d > r * 0.6 && (e > 2.2 || edge > tolerance * 1.5) {
            continue;
        }
        m.set(x, y, 255);
        stack.extend([(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)]);
    }
    // Kleine Löcher schließen.
    shrink(&grow(&m, 2.0), 2.0)
}

/// Euklidischer Abstand jedes Pixels zum nächsten Pixel, für den `f` gilt (Felzenszwalb und Huttenlocher).
pub fn distance_to(w: usize, h: usize, f: impl Fn(usize) -> bool + Sync) -> Vec<f32> {
    const INF: f32 = 1e12;
    if w == 0 || h == 0 {
        return vec![];
    }
    fn line(d: &mut [f32], v: &mut [usize], z: &mut [f32], src: &mut [f32]) {
        let n = d.len();
        src[..n].copy_from_slice(d);
        let (mut k, mut any) = (0usize, false);
        for q in 0..n {
            if src[q] >= INF {
                continue;
            }
            if !any {
                v[0] = q;
                z[0] = f32::NEG_INFINITY;
                z[1] = f32::INFINITY;
                any = true;
                continue;
            }
            loop {
                let p = v[k];
                let s = ((src[q] + (q * q) as f32) - (src[p] + (p * p) as f32)) / (2 * (q - p)) as f32;
                if s <= z[k] && k > 0 {
                    k -= 1;
                    continue;
                }
                if s <= z[k] {
                    v[0] = q;
                } else {
                    k += 1;
                    v[k] = q;
                    z[k] = s;
                }
                z[k + 1] = f32::INFINITY;
                break;
            }
        }
        if !any {
            return;
        }
        let mut k = 0;
        for (q, o) in d.iter_mut().enumerate() {
            while z[k + 1] < q as f32 {
                k += 1;
            }
            let dx = q as f32 - v[k] as f32;
            *o = dx * dx + src[v[k]];
        }
    }
    let run = |data: &mut Vec<f32>, w: usize| {
        data.par_chunks_mut(w).for_each_init(
            || (vec![0usize; w + 1], vec![0f32; w + 2], vec![0f32; w]),
            |(v, z, s), row| line(row, v, z, s),
        );
    };
    let mut a: Vec<f32> = (0..w * h).into_par_iter().map(|i| if f(i) { 0.0 } else { INF }).collect();
    run(&mut a, w);
    let mut t = transpose(&a, w, h);
    run(&mut t, h);
    let mut a = transpose(&t, h, w);
    a.par_iter_mut().for_each(|v| *v = v.sqrt());
    a
}

fn transpose(a: &[f32], w: usize, h: usize) -> Vec<f32> {
    let mut o = vec![0f32; a.len()];
    o.par_chunks_mut(h).enumerate().for_each(|(x, col)| {
        for (y, v) in col.iter_mut().enumerate() {
            *v = a[y * w + x];
        }
    });
    o
}

pub fn grow(m: &Mask, px: f32) -> Mask {
    let d = distance_to(m.w as usize, m.h as usize, |i| m.data[i] >= 128);
    Mask {
        w: m.w,
        h: m.h,
        data: d.iter().zip(&m.data).map(|(d, o)| ((px + 0.5 - d).clamp(0.0, 1.0) * 255.0).max(*o as f32) as u8).collect(),
    }
}
pub fn shrink(m: &Mask, px: f32) -> Mask {
    let d = distance_to(m.w as usize, m.h as usize, |i| m.data[i] < 128);
    Mask {
        w: m.w,
        h: m.h,
        data: d.iter().zip(&m.data).map(|(d, o)| ((d - px - 0.5).clamp(0.0, 1.0) * 255.0).min(*o as f32) as u8).collect(),
    }
}
pub fn border(m: &Mask, px: f32) -> Mask {
    let (g, s) = (grow(m, px / 2.0), shrink(m, px / 2.0));
    Mask { w: m.w, h: m.h, data: g.data.iter().zip(&s.data).map(|(a, b)| a.saturating_sub(*b)).collect() }
}
pub fn smooth(m: &Mask, px: f32) -> Mask {
    let mut b = m.blur(px);
    b.data.iter_mut().for_each(|v| *v = ((*v as f32 - 127.5) * 4.0 + 127.5).clamp(0.0, 255.0) as u8);
    b
}
/// Verbessert Kanten entlang der Bildfarben (geführter Filter), etwa für Haare.
pub fn refine_edge(m: &Mask, img: &PixelBuf, radius: f32) -> Mask {
    let (w, h) = (m.w as usize, m.h as usize);
    if img.w != m.w || img.h != m.h {
        return m.clone();
    }
    let g: Vec<f32> = img.data.chunks_exact(4).map(|p| crate::buffer::luma(p[0], p[1], p[2]) as f32 / 255.0).collect();
    let p: Vec<f32> = m.data.iter().map(|v| *v as f32 / 255.0).collect();
    let blur = |mut v: Vec<f32>| {
        crate::filters::box_blur_planes(&mut v, w, h, 1, radius.max(1.0));
        v
    };
    let mg = blur(g.clone());
    let mp = blur(p.clone());
    let gp = blur(g.iter().zip(&p).map(|(a, b)| a * b).collect());
    let gg = blur(g.iter().map(|a| a * a).collect());
    let a: Vec<f32> = (0..g.len()).map(|i| (gp[i] - mg[i] * mp[i]) / (gg[i] - mg[i] * mg[i] + 1e-4)).collect();
    let b: Vec<f32> = (0..g.len()).map(|i| mp[i] - a[i] * mg[i]).collect();
    let (a, b) = (blur(a), blur(b));
    Mask { w: m.w, h: m.h, data: (0..g.len()).map(|i| ((a[i] * g[i] + b[i]).clamp(0.0, 1.0) * 255.0) as u8).collect() }
}

/// Umriss der Auswahl als Liniensegmente für die Anzeige.
pub fn outline(m: &Mask) -> Vec<[[i32; 2]; 2]> {
    let mut out = vec![];
    let on = |x: i32, y: i32| m.get(x, y) >= 128;
    let b = m.bounds();
    for y in b.y0..=b.y1 {
        let mut start: Option<(i32, bool)> = None;
        for x in b.x0..=b.x1 {
            let (a, c) = (on(x, y - 1), on(x, y));
            let edge = (a != c && x < b.x1).then_some(c);
            if start.map(|s| s.1) != edge {
                if let Some((s, _)) = start {
                    out.push([[s, y], [x, y]]);
                }
                start = edge.map(|e| (x, e));
            }
        }
    }
    for x in b.x0..=b.x1 {
        let mut start: Option<(i32, bool)> = None;
        for y in b.y0..=b.y1 {
            let (a, c) = (on(x - 1, y), on(x, y));
            let edge = (a != c && y < b.y1).then_some(c);
            if start.map(|s| s.1) != edge {
                if let Some((s, _)) = start {
                    out.push([[x, s], [x, y]]);
                }
                start = edge.map(|e| (y, e));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Schwarze Kästen auf Weiß, mit einer Lücke in der Linie.
    fn sketch(gap: std::ops::Range<i32>) -> PixelBuf {
        let mut p = PixelBuf::filled(120, 60, [255; 4]);
        for y in 0..60 {
            for x in 0..120 {
                let edge = !(3..117).contains(&x) || !(3..57).contains(&y) || (58..62).contains(&x) && !gap.contains(&y);
                if edge {
                    p.set(x, y, [0, 0, 0, 255]);
                }
            }
        }
        p
    }
    #[test]
    fn gaps_in_the_lines_hold_the_color() {
        let p = sketch(26..32);
        let open = ink_area(&p, 20, 30, 32, 0.0, 0.0);
        assert!(open.get(100, 30) == 255, "ohne Lückenschluss läuft die Farbe durch");
        let m = ink_area(&p, 20, 30, 32, 8.0, 0.0);
        assert!(m.get(100, 30) == 0 && m.get(66, 29) == 0);
        // Bis in die Ecken und an die Linien gefüllt
        let hits = (3..57).flat_map(|y| (3..58).map(move |x| (x, y))).filter(|(x, y)| m.get(*x, *y) == 255).count();
        assert_eq!(hits, 54 * 55);
        // Größere Öffnungen sind Absicht.
        assert!(ink_area(&sketch(10..50), 20, 30, 32, 8.0, 0.0).get(100, 30) == 255);
        // Unter die Linie, aber nicht hindurch
        let m = ink_area(&p, 20, 30, 32, 8.0, 2.0);
        assert!(m.get(58, 10) == 255 && m.get(61, 10) == 0 && m.get(63, 10) == 0 && m.get(2, 30) == 255);
        // Eine Fläche, die überall schmaler als die Lücke ist, wird trotzdem gefüllt.
        assert!(ink_area(&sketch(0..0), 20, 30, 32, 200.0, 0.0).get(4, 4) == 255);
        let r = rim(&ink_area(&p, 20, 30, 32, 8.0, 0.0), 3.0);
        assert!(r.get(20, 30) == 0 && r.get(1, 30) == 255 && r.get(59, 10) == 255);
    }
}
