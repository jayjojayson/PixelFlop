//! Kleinere Handgriffe an Dokument, Ebenen und Auswahl.

use crate::blend::{BlendMode, blend};
use crate::buffer::{IRect, Mask, PixelBuf};
use crate::color::{lab_to_wide, wide_to_lab};
use crate::compose::Compositor;
use crate::document::{Document, FillSpec, Layer, LayerId, LayerKind, LayerMask, LayerStyle};
use crate::shape::{ShapeKind, ShapeSpec, SubPath, map_subs, subpaths};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Gemerkter Zustand aller Ebenen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayerComp {
    pub name: String,
    pub states: Vec<LayerState>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayerState {
    pub id: LayerId,
    pub visible: bool,
    pub opacity: f32,
    pub fill: f32,
    pub blend: BlendMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<Box<LayerStyle>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Matte {
    /// Ersetzt die Farbe des Randes durch die der Fläche dahinter.
    Defringe(u32),
    Black,
    White,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GuideGrid {
    pub cols: u32,
    pub rows: u32,
    pub gutter: f32,
    pub margin: f32,
}

type Px = [f32; 4];

impl Document {
    // ---- Ebenenkompositionen ----

    pub fn comp_states(&self) -> Vec<LayerState> {
        self.all_layers().iter().map(|l| LayerState { id: l.id, visible: l.visible, opacity: l.opacity, fill: l.fill, blend: l.blend, style: l.style.clone() }).collect()
    }
    /// Stellt Sichtbarkeit, Deckkraft, Mischmodus und Stil wieder her. Neuere Ebenen bleiben, wie sie sind.
    pub fn apply_comp(&mut self, i: usize) -> bool {
        let Some(c) = self.comps.get(i).cloned() else { return false };
        for s in c.states {
            if let Some(l) = self.layer_mut(s.id) {
                (l.visible, l.opacity, l.fill, l.blend, l.style) = (s.visible, s.opacity, s.fill, s.blend, s.style);
            }
        }
        true
    }

    // ---- Ebenen ----

    /// Kehrt die Reihenfolge der markierten Ebenen um. Sie müssen im selben Ordner liegen.
    pub fn reverse_selected(&mut self) -> bool {
        let ids = self.selected_roots();
        let paths: Vec<Vec<usize>> = ids.iter().filter_map(|i| self.path_of(*i)).collect();
        let Some((_, parent)) = paths.first().and_then(|p| p.split_last()) else { return false };
        let parent = parent.to_vec();
        if paths.len() < 2 || paths.iter().any(|p| p[..p.len() - 1] != parent[..]) {
            return false;
        }
        let at: Vec<usize> = paths.iter().filter_map(|p| p.last().copied()).collect();
        let Some(v) = self.siblings_mut(&parent) else { return false };
        for k in 0..at.len() / 2 {
            v.swap(at[k], at[at.len() - 1 - k]);
        }
        // Ganz unten gibt es nichts, woran sich eine Schnittmaske halten könnte.
        if let Some(l) = v.first_mut() {
            l.clip = false;
        }
        true
    }
    /// Entfernt Ebenen, auf die `f` zutrifft. Mindestens eine bleibt übrig.
    fn drop_layers(&mut self, f: &dyn Fn(&Layer) -> bool) -> usize {
        fn go(v: &mut Vec<Layer>, f: &dyn Fn(&Layer) -> bool, n: &mut usize) {
            v.retain_mut(|l| {
                if !f(l) {
                    if let Some(c) = l.children_mut() {
                        go(c, f, n);
                    }
                }
                let gone = f(l);
                *n += usize::from(gone);
                !gone
            });
        }
        let (keep, mut n) = (self.layers.clone(), 0);
        go(&mut self.layers, f, &mut n);
        if self.layers.is_empty() {
            self.layers = vec![keep[0].clone()];
            n -= 1;
        }
        let all: Vec<LayerId> = self.all_layers().iter().map(|l| l.id).collect();
        self.selected.retain(|i| all.contains(i));
        if !all.contains(&self.active) {
            let id = self.layers[self.layers.len() - 1].id;
            self.select_layer(id);
        }
        n
    }
    pub fn delete_hidden(&mut self) -> usize {
        self.drop_layers(&|l| !l.visible)
    }
    pub fn delete_empty(&mut self) -> usize {
        self.drop_layers(&|l| match &l.kind {
            LayerKind::Raster => l.pixels.content_bounds().is_empty(),
            LayerKind::Group { children, .. } => children.is_empty() && l.board.is_none(),
            _ => false,
        })
    }
    /// Macht aus der Durchsichtigkeit einer Ebene eine Maske.
    pub fn mask_from_alpha(&mut self) -> bool {
        let r = self.rect();
        let Some(l) = self.active_mut().filter(|l| l.is_raster() && l.pixels.w > 0) else { return false };
        l.ensure_covers(r);
        let mut m = LayerMask::new(Mask::from_alpha(&l.pixels));
        (m.x, m.y) = (l.x, l.y);
        l.mask = Some(m);
        Arc::make_mut(&mut l.pixels).map_alpha(&|_, _, a| if a > 0.0 { 255.0 } else { 0.0 });
        true
    }
    /// Säubert die Kanten einer freigestellten Ebene.
    pub fn matting(&mut self, how: Matte) -> bool {
        let Some(l) = self.active_mut().filter(|l| l.is_raster() && !l.lock_pixels && l.pixels.w > 0) else { return false };
        let p = l.pixels.clone();
        l.pixels = Arc::new(match how {
            Matte::Defringe(n) => defringe(&p, n.clamp(1, 200) as i32),
            _ => p.each(&|q| {
                let m = if how == Matte::White { 255.0 } else { 0.0 };
                crate::filters::per_px(q, |x, y| {
                    let c = q.px(x, y);
                    let a = c[3] / 255.0;
                    if a <= 0.0 || a >= 1.0 {
                        return c;
                    }
                    let f = |v: f32| ((v - m * (1.0 - a)) / a).clamp(0.0, 255.0);
                    [f(c[0]), f(c[1]), f(c[2]), c[3]]
                })
            }),
        });
        true
    }
    /// Mischt den Stand vor dem letzten Schritt wieder dazu.
    pub fn fade(&mut self, old: &Document, opacity: f32, mode: BlendMode) -> bool {
        let id = self.active;
        let Some(o) = old.layer(id).filter(|l| l.is_raster()).map(|l| (l.pixels.clone(), l.x, l.y)) else { return false };
        let Some(l) = self.active_mut().filter(|l| l.is_raster()) else { return false };
        if o.0.w == 0 || o.0.depth() != l.pixels.depth() || o.0.k.is_some() != l.pixels.k.is_some() || o.0.lab != l.pixels.lab {
            return false;
        }
        l.ensure_covers(IRect::from_size(o.1, o.2, o.0.w, o.0.h));
        let new = l.pixels.clone();
        let (dx, dy) = (l.x - o.1, l.y - o.2);
        let mix = |b: Px, s: Px| -> Px {
            let (ab, a) = (b[3] / 255.0, s[3] / 255.0);
            let n = |p: Px| [p[0] / 255.0, p[1] / 255.0, p[2] / 255.0];
            // Wo vorher nichts war, gibt es nichts zu verrechnen.
            let c = if mode == BlendMode::Normal || ab <= 0.0 { n(s) } else { blend(mode, n(b), n(s)) };
            let out = ab + (a - ab) * opacity;
            if out <= 0.0 {
                return [0.0; 4];
            }
            let (u, v) = (ab * (1.0 - opacity), a * opacity);
            let f = |i: usize| (n(b)[i] * u + c[i] * v) / (u + v).max(1e-6) * 255.0;
            [f(0), f(1), f(2), out * 255.0]
        };
        let one = |b: &PixelBuf, s: &PixelBuf| crate::filters::per_px(s, |x, y| mix(b.px(x + dx, y + dy), s.px(x, y)));
        let mut out = one(&o.0, &new);
        out.k = match (&o.0.k, &new.k) {
            (Some(b), Some(s)) => Some(Box::new(one(b, s))),
            _ => None,
        };
        l.pixels = Arc::new(out);
        true
    }
    /// Gleicht Farben und Kontrast der Ebene an ein anderes Bild an. `src` hat schon die Farben dieses Dokuments.
    pub fn match_color(&mut self, src: &PixelBuf, light: f32, color: f32, amount: f32) -> bool {
        let Some(from) = stats(src) else { return false };
        self.map_active(|p| {
            let Some(own) = stats(p) else { return p.clone() };
            let lab = p.lab;
            let mut o = crate::filters::per_px(p, |x, y| {
                let c = p.px(x, y);
                let mut v = to_lab(c, lab);
                let old = v;
                for i in 0..3 {
                    let k = if own.1[i] > 1e-4 { (from.1[i] / own.1[i]).clamp(0.2, 5.0) } else { 1.0 };
                    v[i] = (v[i] - own.0[i]) * k * if i == 0 { 1.0 } else { color } + from.0[i];
                }
                v[0] = old[0] + (v[0] - old[0]) * light;
                let v = [0, 1, 2].map(|i| old[i] + (v[i] - old[i]) * amount);
                let w = if lab { v } else { lab_to_wide(v) };
                let top = if p.fl.is_some() { f32::MAX } else { 255.0 };
                [(w[0] * 255.0).clamp(0.0, top), (w[1] * 255.0).clamp(0.0, top), (w[2] * 255.0).clamp(0.0, top), c[3]]
            });
            o.k = p.k.clone();
            o
        })
    }
    /// Text als Formebenen, eine je Farbe.
    pub fn text_to_shape(&mut self) -> bool {
        let (w, h) = (self.width as f32, self.height as f32);
        let Some(l) = self.active_mut() else { return false };
        let LayerKind::Text(t) = &l.kind else { return false };
        let mut parts = text_paths(t);
        if parts.is_empty() {
            return false;
        }
        let spec = |c: [u8; 4], subs: Vec<SubPath>| ShapeSpec {
            kind: ShapeKind::Path(subs),
            w,
            h,
            matrix: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            fill: Some(FillSpec::Solid(c)),
            stroke: None,
            stroke_width: 1.0,
            stroke_pos: crate::document::StrokePos::Center,
            dash: 0.0,
        };
        if parts.len() == 1 {
            let (c, s) = parts.remove(0);
            l.kind = LayerKind::Shape(spec(c, s));
        } else {
            let name = l.name.clone();
            l.kind = LayerKind::Group { open: false, children: parts.into_iter().map(|(c, s)| Layer::shape(name.clone(), spec(c, s))).collect() };
            l.blend = if l.blend == BlendMode::Normal { BlendMode::PassThrough } else { l.blend };
        }
        l.rerender();
        true
    }

    // ---- Hilfslinien ----

    pub fn guide_grid(&mut self, g: GuideGrid) {
        let line = |n: u32, len: f32| -> Vec<f32> {
            let mut v = vec![];
            if g.margin > 0.0 {
                v.extend([g.margin, len - g.margin]);
            }
            let n = n.clamp(1, 100);
            let each = (len - 2.0 * g.margin - g.gutter * (n - 1) as f32) / n as f32;
            if each > 0.0 {
                for i in 1..n {
                    let end = g.margin + i as f32 * each + (i - 1) as f32 * g.gutter;
                    v.push(end);
                    if g.gutter > 0.0 {
                        v.push(end + g.gutter);
                    }
                }
            }
            v
        };
        for (list, new) in [(&mut self.guides_v, line(g.cols, self.width as f32)), (&mut self.guides_h, line(g.rows, self.height as f32))] {
            for p in new {
                if !list.iter().any(|q| (q - p).abs() < 0.01) {
                    list.push(p);
                }
            }
        }
    }
    /// Hilfslinien an den Kanten und in der Mitte der markierten Ebenen.
    pub fn guides_from_layers(&mut self) -> bool {
        let r = self.selected_roots().iter().filter_map(|i| self.layer(*i)).fold(IRect::EMPTY, |r, l| r.union(&l.content_bounds()));
        if r.is_empty() {
            return false;
        }
        let f = |a: i32, b: i32| [a as f32, (a + b) as f32 / 2.0, b as f32];
        self.guides_v.extend(f(r.x0, r.x1));
        self.guides_h.extend(f(r.y0, r.y1));
        true
    }

    // ---- Auswahl ----

    /// Auswahl aus der Helligkeit des sichtbaren Bildes.
    pub fn luminosity(&self, c: &Compositor) -> Mask {
        Mask::from_luma(&c.view(self, self.rect(), &Default::default()))
    }
    /// Nimmt Farben dazu, die in der Auswahl vorkommen: nur angrenzende oder im ganzen Bild.
    pub fn grow_similar(&mut self, c: &Compositor, tolerance: u32, near: bool) -> bool {
        let Some(s) = self.selection.clone() else { return false };
        let img = c.view(self, self.rect(), &Default::default());
        self.selection = Some(Arc::new(similar(&img, &s, tolerance, near)));
        true
    }
}

/// Umrisse eines Textes in Dokumentkoordinaten, je Farbe.
pub fn text_paths(t: &crate::text::TextSpec) -> Vec<([u8; 4], Vec<SubPath>)> {
    let m = t.matrix;
    crate::text::outlines(t)
        .into_iter()
        .map(|(c, p)| {
            let mut s = subpaths(&p);
            map_subs(&mut s, &|p| [m[0] * p[0] + m[2] * p[1] + m[4], m[1] * p[0] + m[3] * p[1] + m[5]]);
            (c, s)
        })
        .collect()
}

fn to_lab(c: Px, lab: bool) -> [f32; 3] {
    let v = [c[0] / 255.0, c[1] / 255.0, c[2] / 255.0];
    if lab { v } else { wide_to_lab(v) }
}
/// Mittelwert und Streuung der deckenden Stellen in Lab.
fn stats(p: &PixelBuf) -> Option<([f32; 3], [f32; 3])> {
    let step = ((p.w as usize * p.h as usize) / 400_000).max(1);
    let (mut n, mut s, mut q) = (0f64, [0f64; 3], [0f64; 3]);
    for i in (0..p.w as usize * p.h as usize).step_by(step) {
        let c = p.at(i * 4);
        if c[3] < 128.0 {
            continue;
        }
        let v = to_lab(c, p.lab);
        n += 1.0;
        for k in 0..3 {
            s[k] += v[k] as f64;
            q[k] += (v[k] as f64).powi(2);
        }
    }
    if n == 0.0 {
        return None;
    }
    let mean = s.map(|v| v / n);
    Some((mean.map(|v| v as f32), [0, 1, 2].map(|k| (q[k] / n - mean[k] * mean[k]).max(0.0).sqrt() as f32)))
}

fn defringe(p: &PixelBuf, n: i32) -> PixelBuf {
    let (w, h) = (p.w as i32, p.h as i32);
    // Nächste Stelle, die sicher zur Fläche gehört: deckend und ein Stück vom Rand entfernt.
    let far = crate::selection::distance_to(w as usize, h as usize, |i| p.data[i * 4 + 3] < 250);
    let solid = |x: i32, y: i32| x >= 0 && y >= 0 && x < w && y < h && far[(y * w + x) as usize] > n as f32;
    let reach = 2 * n + 2;
    let find = |x: i32, y: i32| -> Option<(i32, i32)> {
        let mut best: Option<(i32, (i32, i32))> = None;
        for r in 1..=reach {
            if best.is_some_and(|b| b.0 <= r * r) {
                break;
            }
            for k in -r..=r {
                for (a, b) in [(x + k, y - r), (x + k, y + r), (x - r, y + k), (x + r, y + k)] {
                    let d = (a - x).pow(2) + (b - y).pow(2);
                    if best.is_none_or(|b| d < b.0) && solid(a, b) {
                        best = Some((d, (a, b)));
                    }
                }
            }
        }
        best.map(|b| b.1)
    };
    let edge = |x: i32, y: i32| p.data[p.idx(x as u32, y as u32) + 3] > 0 && !solid(x, y);
    p.each(&|q| {
        crate::filters::per_px(q, |x, y| {
            let c = q.px(x, y);
            match edge(x, y).then(|| find(x, y)).flatten() {
                Some((a, b)) => {
                    let o = q.px(a, b);
                    [o[0], o[1], o[2], c[3]]
                }
                None => c,
            }
        })
    })
}

fn similar(img: &PixelBuf, sel: &Mask, tolerance: u32, near: bool) -> Mask {
    // Farbwürfel mit 32 Stufen je Kanal, um die Toleranz aufgeweitet.
    const N: i32 = 32;
    let bin = |c: [u8; 4]| [c[0], c[1], c[2]].map(|v| (v >> 3) as i32);
    let at = |b: [i32; 3]| (b[0] * N * N + b[1] * N + b[2]) as usize;
    let n = (img.w * img.h) as usize;
    let px = |i: usize| [img.data[i * 4], img.data[i * 4 + 1], img.data[i * 4 + 2], img.data[i * 4 + 3]];
    let mut on = vec![false; (N * N * N) as usize];
    for i in (0..n).filter(|i| sel.data[*i] > 127 && img.data[*i * 4 + 3] > 0) {
        on[at(bin(px(i)))] = true;
    }
    let r = (tolerance as i32 + 4) / 8;
    for axis in 0..3 {
        let old = on.clone();
        for (i, v) in on.iter_mut().enumerate() {
            let i = i as i32;
            let b = [i / (N * N), i / N % N, i % N];
            *v = (-r..=r).any(|d| {
                let mut b = b;
                b[axis] += d;
                (0..N).contains(&b[axis]) && old[at(b)]
            });
        }
    }
    let hit = |i: usize| img.data[i * 4 + 3] > 0 && on[at(bin(px(i)))];
    let mut m = sel.clone();
    if !near {
        m.data.iter_mut().enumerate().filter(|(i, _)| hit(*i)).for_each(|(_, v)| *v = 255);
        return m;
    }
    let w = img.w as usize;
    let mut todo: Vec<usize> = (0..n).filter(|i| sel.data[*i] > 127).collect();
    let mut seen: Vec<bool> = sel.data.iter().map(|v| *v > 127).collect();
    while let Some(i) = todo.pop() {
        let x = i % w;
        let next = [(x > 0).then(|| i - 1), (x + 1 < w).then(|| i + 1), i.checked_sub(w), (i + w < n).then(|| i + w)];
        for j in next.into_iter().flatten() {
            if !seen[j] && hit(j) {
                seen[j] = true;
                m.data[j] = 255;
                todo.push(j);
            }
        }
    }
    m
}
