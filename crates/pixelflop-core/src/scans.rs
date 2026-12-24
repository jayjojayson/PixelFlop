//! Findet mehrere Fotos auf einem Scan, dreht sie gerade und schneidet sie aus.

use crate::buffer::PixelBuf;
use crate::selection::distance_to;
use crate::transform::{Resample, map, rect_to_quad, resample};

type Pt = [f32; 2];

/// Ecken der gefundenen Bilder in Lesereihenfolge.
pub fn find(img: &PixelBuf) -> Vec<[Pt; 4]> {
    let k = (900.0 / img.w.max(img.h) as f32).min(1.0);
    let (w, h) = (((img.w as f32 * k) as u32).max(1), ((img.h as f32 * k) as u32).max(1));
    let mut s = resample(img, w, h, Resample::Bilinear);
    s.set_depth(8);
    let (w, h) = (w as usize, h as usize);
    if w < 20 || h < 20 {
        return vec![];
    }
    // Der Grund ist die häufigste Farbe am Rand.
    let rim: Vec<[u8; 4]> = (0..w).flat_map(|x| [(x, 1), (x, h - 2)]).chain((0..h).flat_map(|y| [(1, y), (w - 2, y)])).map(|(x, y)| s.get(x as i32, y as i32)).collect();
    let mid = |c: usize| {
        let mut v: Vec<u8> = rim.iter().map(|p| p[c]).collect();
        v.sort_unstable();
        v[v.len() / 2] as i32
    };
    let bg = [mid(0), mid(1), mid(2), mid(3)];
    let differs = |i: usize| {
        let p = &s.data[i * 4..i * 4 + 4];
        (0..4).map(|c| (p[c] as i32 - bg[c]).abs()).max().unwrap_or(0) > 26
    };
    // Helle Stellen im Foto schließen, einzelne Staubkörner entfernen.
    let on: Vec<bool> = (0..w * h).map(differs).collect();
    let near = distance_to(w, h, |i| on[i]);
    let grown: Vec<bool> = near.iter().map(|d| *d <= 3.0).collect();
    let deep = distance_to(w, h, |i| !grown[i]);
    let on: Vec<bool> = deep.iter().map(|d| *d > 4.0).collect();
    let mut seen = vec![false; w * h];
    let mut out: Vec<[Pt; 4]> = vec![];
    for i in 0..w * h {
        if !on[i] || seen[i] {
            continue;
        }
        let (mut todo, mut edge) = (vec![i], vec![]);
        let mut n = 0;
        seen[i] = true;
        while let Some(p) = todo.pop() {
            n += 1;
            let (x, y) = (p % w, p / w);
            let mut rim = x == 0 || y == 0 || x + 1 == w || y + 1 == h;
            for (ok, q) in [(x > 0, p.wrapping_sub(1)), (x + 1 < w, p + 1), (y > 0, p.wrapping_sub(w)), (y + 1 < h, p + w)] {
                if ok && on[q] {
                    if !seen[q] {
                        seen[q] = true;
                        todo.push(q);
                    }
                } else if ok {
                    rim = true;
                }
            }
            if rim {
                edge.push([x as f32 + 0.5, y as f32 + 0.5]);
            }
        }
        if n * 120 < w * h {
            continue;
        }
        let q = tightest(&edge);
        let (a, b) = (dist(q[0], q[1]), dist(q[0], q[3]));
        if a.min(b) * 8.0 < a.max(b) || a.min(b) * 14.0 < w.min(h) as f32 {
            continue;
        }
        // Einen Hauch enger, damit kein Grund am Rand stehen bleibt.
        let c = [(q[0][0] + q[2][0]) / 2.0, (q[0][1] + q[2][1]) / 2.0];
        let f = (1.0 - 1.0 / a.min(b)).max(0.9);
        out.push(q.map(|p| [0, 1].map(|i| (c[i] + (p[i] - c[i]) * f) / k)));
    }
    let row = img.h as f32 / 6.0;
    out.sort_by(|a, b| {
        let (p, q) = (a[0][1].min(a[1][1]), b[0][1].min(b[1][1]));
        if (p - q).abs() > row { p.total_cmp(&q) } else { a[0][0].total_cmp(&b[0][0]) }
    });
    out
}
fn dist(a: Pt, b: Pt) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}
/// Kleinstes gedrehtes Rechteck um die Punkte, höchstens 45 Grad gedreht.
fn tightest(p: &[Pt]) -> [Pt; 4] {
    let at = |deg: f32| {
        let (s, c) = deg.to_radians().sin_cos();
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for v in p {
            let q = [v[0] * c + v[1] * s, v[1] * c - v[0] * s];
            for i in 0..2 {
                lo[i] = lo[i].min(q[i]);
                hi[i] = hi[i].max(q[i]);
            }
        }
        let back = |x: f32, y: f32| [x * c - y * s, x * s + y * c];
        ((hi[0] - lo[0]) * (hi[1] - lo[1]), [back(lo[0], lo[1]), back(hi[0], lo[1]), back(hi[0], hi[1]), back(lo[0], hi[1])])
    };
    let best = |v: &mut dyn Iterator<Item = f32>| v.min_by(|a, b| at(*a).0.total_cmp(&at(*b).0)).unwrap_or(0.0);
    let rough = best(&mut (-44..=45).map(|d| d as f32));
    at(best(&mut (-10..=10).map(|d| rough + d as f32 * 0.1))).1
}

/// Schneidet ein Viereck als rechteckiges Bild aus.
pub fn cut(img: &PixelBuf, q: &[Pt; 4]) -> PixelBuf {
    let (w, h) = (dist(q[0], q[1]).round().max(1.0) as u32, dist(q[0], q[3]).round().max(1.0) as u32);
    let m = rect_to_quad(w as f32, h as f32, q);
    img.each(&|s| {
        let mut o = s.plane_like(w, h);
        o.rows(|y, r| (0..r.len()).for_each(|x| {
            let p = map(&m, [x as f32 + 0.5, y as f32 + 0.5]);
            r.put(x, s.sample(p[0], p[1], true));
        }));
        o
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_tilted_photos_come_out_straight() {
        let mut b = PixelBuf::filled(1000, 700, [250, 250, 248, 255]);
        for (cx, cy, hw, hh, deg, c) in [(260.0, 300.0, 180.0, 120.0, 7f32, [180, 40, 40]), (720.0, 380.0, 130.0, 200.0, -4.0, [30, 60, 170])] {
            let (s, k) = deg.to_radians().sin_cos();
            for y in 0..700 {
                for x in 0..1000 {
                    let (u, v) = (x as f32 - cx, y as f32 - cy);
                    let (u, v) = (u * k + v * s, v * k - u * s);
                    if u.abs() < hw && v.abs() < hh {
                        // Heller Streifen, damit das Innere nicht nur aus einer Farbe besteht.
                        b.set(x, y, if v.abs() < 4.0 { [250, 250, 248, 255] } else { [c[0], c[1], c[2], 255] });
                    }
                }
            }
        }
        let q = find(&b);
        assert_eq!(q.len(), 2);
        let (l, r) = (cut(&b, &q[0]), cut(&b, &q[1]));
        assert!(l.w.abs_diff(360) < 8 && l.h.abs_diff(240) < 8 && r.w.abs_diff(260) < 8 && r.h.abs_diff(400) < 8, "{} {} {} {}", l.w, l.h, r.w, r.h);
        for (p, c) in [(&l, [180, 40, 40, 255]), (&r, [30, 60, 170, 255])] {
            for (x, y) in [(3, 3), (p.w as i32 - 4, 3), (3, p.h as i32 - 4), (p.w as i32 - 4, p.h as i32 - 4)] {
                assert_eq!(p.get(x, y), c);
            }
        }
    }
}
