//! Auswahlrahmen in der 3D-Ansicht: Strg oder Cmd und mit links ziehen.
//! Nach rechts aufgezogen zählt nur, was ganz darin liegt, nach links alles, was der Rahmen berührt.

use super::form::{self, Want};
use super::sketch::crosses;
use super::view::{Eye, active_want, slab};
use super::{CadDoc, Mode, Pick};
use crate::theme::tk;
use eframe::egui::*;
use pixelflop_cad::math::{V3, dot, lerp, mad, sub};
use pixelflop_cad::model::{Body, State};
use pixelflop_cad::solid::ray_tri;
use rayon::prelude::*;

/// Lässt sich gerade etwas mit einem Rahmen wählen?
pub fn fits(d: &CadDoc, base: &State) -> bool {
    match &d.mode {
        Mode::Idle => true,
        Mode::Form(f) => !super::free::owns(f, base) && matches!(active_want(d), Some(Want::Body | Want::Item | Want::Edge | Want::Face | Want::Flat | Want::Round)),
        _ => false,
    }
}
fn inside(p: Pos2, [a, b, c]: [Pos2; 3]) -> bool {
    let s = |p1: Pos2, p2: Pos2| (p2.x - p1.x) * (p.y - p1.y) - (p2.y - p1.y) * (p.x - p1.x);
    let (x, y, z) = (s(a, b), s(b, c), s(c, a));
    (x >= 0.0 && y >= 0.0 && z >= 0.0) || (x <= 0.0 && y <= 0.0 && z <= 0.0)
}
struct Net<'a> {
    b: &'a Body,
    /// Ecken im Fenster, ohne die hinter der Kamera.
    at: Vec<Option<Pos2>>,
}
impl Net<'_> {
    fn tri(&self, i: usize, r: Rect, whole: bool) -> bool {
        let [Some(a), Some(b), Some(c)] = self.b.solid.tris[i].map(|v| self.at[v as usize]) else { return false };
        if whole { [a, b, c].iter().all(|p| r.contains(*p)) } else { crosses(r, a, b) || crosses(r, b, c) || crosses(r, c, a) || inside(r.center(), [a, b, c]) }
    }
}
/// Alles im Rahmen, passend zu dem, was gerade gefragt ist.
pub fn found(d: &CadDoc, st: &State, eye: &Eye, r: Rect, whole: bool) -> Vec<(Pick, V3)> {
    let want = active_want(d);
    let nets: Vec<Net> = st.bodies.iter().filter(|b| !d.hidden(b.id)).map(|b| Net { b, at: b.solid.verts.par_iter().map(|v| eye.to(*v)).collect() }).collect();
    let mut out = vec![];
    if matches!(want, None | Some(Want::Body | Want::Item)) {
        for n in &nets {
            let s = &n.b.solid;
            let hit = if whole { !n.at.is_empty() && n.at.iter().all(|p| p.is_some_and(|p| r.contains(p))) } else { (0..s.tris.len()).into_par_iter().any(|i| n.tri(i, r, false)) };
            if hit {
                out.push((Pick::Body(n.b.id), s.verts[0]));
            }
        }
    }
    if want.is_none() {
        for (id, s) in st.sketches.iter().filter(|s| d.design.model.step(*s.0).is_some_and(|x| !x.hidden)) {
            let l: Vec<Vec<V3>> = s.sketch.curves.keys().flat_map(|c| s.sketch.strokes(*c)).map(|l| l.iter().map(|p| s.frame.at(*p)).collect()).collect();
            let on = |v: &V3| eye.to(*v).is_some_and(|p| r.contains(p));
            let hit = if whole { l.iter().flatten().all(on) } else { l.iter().flat_map(|l| l.windows(2)).any(|w| matches!((eye.to(w[0]), eye.to(w[1])), (Some(a), Some(b)) if crosses(r, a, b))) };
            if let Some(p) = l.iter().flatten().next().filter(|_| hit) {
                out.push((Pick::Sketch(*id), *p));
            }
        }
    }
    if !out.is_empty() || matches!(want, Some(Want::Body | Want::Item)) {
        return out;
    }
    // Liegt kein ganzer Körper im Rahmen, sind seine Flächen gemeint, sonst seine Kanten. Verdecktes bleibt außen vor.
    let clip = slab(d);
    let seen = |w: V3| {
        let Some(p) = eye.to(w) else { return false };
        let (o, dir) = eye.ray(p);
        let far = dot(sub(w, o), dir) - eye.px() * 3.0;
        let cut = |v: V3| clip.is_some_and(|(n, h)| dot(n, v) > h + 1e-6);
        !cut(w) && !nets.iter().any(|n| {
            let s = &n.b.solid;
            (0..s.tris.len()).into_par_iter().with_min_len(4096).any(|i| ray_tri(o, dir, s.tri(i)).is_some_and(|t| t > 0.0 && t < far && !cut(mad(o, dir, t))))
        })
    };
    if want != Some(Want::Edge) {
        for n in &nets {
            let s = &n.b.solid;
            let mut of: Vec<(usize, Vec<usize>)> = vec![(0, vec![]); s.faces.len()];
            for (i, f) in s.of.iter().enumerate() {
                let x = &mut of[*f as usize];
                x.0 += 1;
                if n.tri(i, r, whole) {
                    x.1.push(i);
                }
            }
            for (f, (_, v)) in of.iter().enumerate().filter(|x| !x.1.1.is_empty() && (!whole || x.1.0 == x.1.1.len())) {
                let mid = |i: usize| s.tri(i).iter().fold([0.0; 3], |a, b| std::array::from_fn(|k| a[k] + b[k] / 3.0));
                if let Some(w) = v.iter().step_by(v.len().div_ceil(6)).map(|i| mid(*i)).find(|w| seen(*w)) {
                    out.push((Pick::Face(n.b.id, f as u32), w));
                }
            }
        }
    }
    if want == Some(Want::Edge) || (want.is_none() && out.is_empty()) {
        for n in &nets {
            for (i, e) in n.b.solid.edges().iter().enumerate().filter(|e| !e.1.smooth) {
                let l = n.b.solid.edge_pts(e);
                let hit = if whole { l.iter().all(|v| eye.to(*v).is_some_and(|p| r.contains(p))) } else { l.windows(2).any(|w| matches!((eye.to(w[0]), eye.to(w[1])), (Some(a), Some(b)) if crosses(r, a, b))) };
                if hit {
                    let mid = l.windows(2).step_by((l.len() / 6).max(1)).map(|w| lerp(w[0], w[1], 0.5));
                    if let Some(w) = mid.into_iter().find(|w| seen(*w)) {
                        out.push((Pick::Edge(n.b.id, i), w));
                    }
                }
            }
        }
    }
    out
}
/// Zeichnet den Rahmen und wählt beim Loslassen. Mit Umschalt kommt die Auswahl zur bisherigen dazu.
pub fn work(d: &mut CadDoc, base: &State, eye: &Eye, p: &Painter, resp: &Response) {
    let (Some(a), Some(m)) = (d.band, resp.interact_pointer_pos().or(resp.hover_pos())) else {
        d.band = None;
        return;
    };
    let r = Rect::from_two_pos(a, m);
    if resp.dragged_by(PointerButton::Primary) {
        let k = tk();
        p.rect(r, 0.0, k.accent.gamma_multiply(0.12), Stroke::new(1.0, k.accent), StrokeKind::Inside);
        return;
    }
    d.band = None;
    let v = found(d, base, eye, r, m.x >= a.x);
    if let Mode::Form(f) = &mut d.mode {
        let part = f.part;
        for (x, w) in v {
            if f.part == part && !form::held(&f.kind, part, base).contains(&x) {
                form::take(f, &x, w, base);
            }
        }
    } else {
        if !resp.ctx.input(|i| i.modifiers.shift) {
            d.sel.clear();
        }
        for x in v {
            if !d.sel.iter().any(|s| s.0 == x.0) {
                d.sel.push(x);
            }
        }
    }
}
