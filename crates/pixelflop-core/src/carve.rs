//! Inhaltsbasiert skalieren: entfernt oder verdoppelt Pfade aus unauffälligen Pixeln.

use crate::buffer::{Mask, PixelBuf, lumaf};
use rayon::prelude::*;

/// Bild auf neue Größe bringen. Was in `keep` ausgewählt ist, bleibt möglichst unverändert.
pub fn carve(src: &PixelBuf, w: u32, h: u32, keep: Option<&Mask>) -> PixelBuf {
    if src.w < 3 || src.h < 3 || w == 0 || h == 0 {
        return src.clone();
    }
    let keep = keep.filter(|m| m.w == src.w && m.h == src.h).cloned();
    let (p, k) = width(src, keep, w.max(2));
    if h == p.h {
        return p;
    }
    // Zeilen gehen denselben Weg, nur mit vertauschten Achsen.
    let (p, _) = width(&turn(&p), k.map(|m| turn_mask(&m)), h.max(2));
    turn(&p)
}
fn turn(p: &PixelBuf) -> PixelBuf {
    p.rot90().flip_h()
}
fn turn_mask(m: &Mask) -> Mask {
    let mut o = Mask::new(m.h, m.w, 0);
    (0..m.h as i32).for_each(|y| (0..m.w as i32).for_each(|x| o.set(y, x, m.get(x, y))));
    o
}

fn width(src: &PixelBuf, mut keep: Option<Mask>, to: u32) -> (PixelBuf, Option<Mask>) {
    let mut p = src.clone();
    while p.w != to {
        // Beim Vergrößern in Schritten, damit nicht immer derselbe Pfad verdoppelt wird.
        let n = if to < p.w { p.w - to } else { (to - p.w).min((p.w / 3).max(1)) } as usize;
        let gone = seams(&p, keep.as_ref(), n);
        let (w, h) = (p.w as usize, p.h as usize);
        let nw = if to < p.w { w - n } else { w + n };
        let grow = nw > w;
        // Zu jeder Zielstelle die Spalte und ob mit der nächsten gemittelt wird.
        let mut from = vec![(0u32, false); nw * h];
        from.par_chunks_mut(nw).enumerate().for_each(|(y, row)| {
            let mut i = 0;
            for x in 0..w {
                let cut = gone[y * w + x];
                if !grow && cut {
                    continue;
                }
                row[i] = (x as u32, false);
                i += 1;
                if grow && cut {
                    row[i] = (x as u32, true);
                    i += 1;
                }
            }
        });
        let pick = |s: &PixelBuf| {
            let mut o = s.plane_like(nw as u32, h as u32);
            o.rows(|y, r| {
                for x in 0..nw {
                    let (c, mid) = from[y * nw + x];
                    let a = s.px(c as i32, y as i32);
                    r.put(x, if mid { crate::adjust::lerp_px(a, s.px_clamped(c as i32 + 1, y as i32), 0.5) } else { a });
                }
            });
            o
        };
        if let Some(m) = &mut keep {
            let mut o = Mask::new(nw as u32, h as u32, 0);
            o.data.iter_mut().zip(&from).enumerate().for_each(|(i, (v, f))| *v = m.data[i / nw * w + f.0 as usize]);
            *m = o;
        }
        p = p.each(&pick);
    }
    (p, keep)
}

/// Markiert je Zeile genau `n` Pixel, die am wenigsten auffallen.
fn seams(p: &PixelBuf, keep: Option<&Mask>, n: usize) -> Vec<bool> {
    let (w0, h) = (p.w as usize, p.h as usize);
    let mut lum: Vec<f32> = (0..w0 * h).into_par_iter().map(|i| {
        let v = p.at(i * 4);
        lumaf(v) * v[3] / 255.0
    }).collect();
    let mut extra: Vec<f32> = (0..w0 * h).map(|i| keep.map_or(0.0, |m| m.data[i] as f32 * 40.0) + if p.data[i * 4 + 3] == 0 { -5.0 } else { 0.0 }).collect();
    let mut col: Vec<u32> = (0..w0 * h).map(|i| (i % w0) as u32).collect();
    let mut gone = vec![false; w0 * h];
    let (mut w, mut left) = (w0, n);
    while left > 0 && w > 2 {
        // Kosten eines Pfads: welche Kanten entstehen, wenn das Pixel fehlt.
        let mut cost = vec![0f32; w * h];
        let mut back = vec![0i8; w * h];
        for y in 0..h {
            let (up, now) = cost.split_at_mut(y * w);
            let up = if y > 0 { &up[(y - 1) * w..] } else { &[][..] };
            let l = &lum[y * w..(y + 1) * w];
            let e = &extra[y * w..(y + 1) * w];
            let above = if y > 0 { Some(&lum[(y - 1) * w..y * w]) } else { None };
            let cell = |x: usize| {
                let (a, b) = (l[x.saturating_sub(1)], l[(x + 1).min(w - 1)]);
                let c = (a - b).abs() + 0.5 * ((l[x] - a).abs() + (l[x] - b).abs()) + e[x];
                let Some(q) = above else { return (c, 0) };
                let mut best = (up[x], 0);
                if x > 0 {
                    let v = up[x - 1] + (q[x] - a).abs();
                    if v < best.0 {
                        best = (v, -1);
                    }
                }
                if x + 1 < w {
                    let v = up[x + 1] + (q[x] - b).abs();
                    if v < best.0 {
                        best = (v, 1);
                    }
                }
                (best.0 + c, best.1)
            };
            let bk = &mut back[y * w..(y + 1) * w];
            now[..w].par_iter_mut().zip(bk).enumerate().with_min_len(1024).for_each(|(x, (c, b))| (*c, *b) = cell(x));
        }
        let mut ends: Vec<usize> = (0..w).collect();
        let last = &cost[(h - 1) * w..];
        ends.sort_unstable_by(|a, b| last[*a].total_cmp(&last[*b]));
        // Mehrere Pfade je Durchgang, solange sie sich nicht berühren.
        let mut hit = vec![false; w * h];
        let most = left.min((w / 24).max(1));
        let mut found = 0;
        let mut path = vec![0usize; h];
        for s in ends.into_iter().take(w / 3 + 1) {
            let mut x = s;
            let mut free = true;
            for y in (0..h).rev() {
                if hit[y * w + x] {
                    free = false;
                    break;
                }
                path[y] = x;
                x = (x as i32 + back[y * w + x] as i32) as usize;
            }
            if free {
                path.iter().enumerate().for_each(|(y, x)| hit[y * w + x] = true);
                found += 1;
                if found == most {
                    break;
                }
            }
        }
        for (i, _) in hit.iter().enumerate().filter(|(_, v)| **v) {
            gone[i / w * w0 + col[i] as usize] = true;
        }
        let mut it = hit.iter();
        lum.retain(|_| !it.next().copied().unwrap_or(false));
        let mut it = hit.iter();
        extra.retain(|_| !it.next().copied().unwrap_or(false));
        let mut it = hit.iter();
        col.retain(|_| !it.next().copied().unwrap_or(false));
        w -= found;
        left -= found;
    }
    gone
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Glatter Grund mit einem gemusterten Kasten.
    fn scene() -> PixelBuf {
        let mut b = PixelBuf::filled(200, 80, [120, 160, 200, 255]);
        for y in 20..60 {
            for x in 80..120 {
                b.set(x, y, if (x + y) % 4 < 2 { [250, 30, 30, 255] } else { [20, 20, 20, 255] });
            }
        }
        b
    }
    fn busy(b: &PixelBuf) -> usize {
        (0..b.w as i32).filter(|x| (0..b.h as i32).any(|y| b.get(*x, y)[2] < 100)).count()
    }
    #[test]
    fn objects_keep_their_width() {
        let b = scene();
        let s = carve(&b, 120, 80, None);
        assert_eq!((s.w, s.h, busy(&s)), (120, 80, 40));
        let g = carve(&b, 330, 80, None);
        assert_eq!((g.w, busy(&g)), (330, 40));
        let t = carve(&b, 200, 50, None);
        assert_eq!((t.w, t.h), (200, 50));
        assert_eq!((0..50).filter(|y| t.get(100, *y)[2] < 100).count(), 40);
    }
    #[test]
    fn protected_areas_stay() {
        let mut b = PixelBuf::filled(120, 40, [90, 90, 90, 255]);
        for y in 0..40 {
            for x in 0..60 {
                b.set(x, y, [if (x * 7 + y * 3) % 5 == 0 { 255 } else { 0 }, 0, 0, 255]);
            }
        }
        b.set(100, 20, [0, 0, 255, 255]);
        let keep = crate::selection::rect(120, 40, crate::buffer::IRect::new(60, 0, 120, 40));
        let s = carve(&b, 80, 40, Some(&keep));
        assert_eq!((0..80).filter(|x| s.get(*x, 5) == [90, 90, 90, 255]).count(), 60);
    }
}
