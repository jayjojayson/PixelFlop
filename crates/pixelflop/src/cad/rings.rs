//! Ringe zum Drehen: drei Kreise um die Mitte der gewählten Körper, mit der Maus zu ziehen.

use super::form::Form;
use super::view::{AXES, Eye, tag};
use super::{CadDoc, Mode, num};
use crate::theme::tk;
use eframe::egui::*;
use pixelflop_cad::math::{Bounds, Map, V3, add, cross, dot, mad, sub};
use pixelflop_cad::model::{Kind, State, spun, spun_by};

/// Abstand der Ringe von der Mitte im Fenster.
pub const RADIUS: f64 = 78.0;
/// Aus dieser Nähe rastet die Drehung bei Vielfachen von 15 Grad ein.
const CATCH: f64 = 2.0;

/// Ring, der gerade gezogen wird.
pub struct Turn {
    axis: usize,
    /// Gedrehter Winkel in Grad, auch über eine volle Umdrehung hinaus, und die zuletzt gesehene Richtung.
    total: f64,
    last: f64,
    /// Drehung aus den Feldern und um die Drehachse vor dem Ziehen.
    was: Map,
    pre: Map,
}
struct Rings {
    o: V3,
    pre: Map,
    spin: Map,
}

fn unit(i: usize) -> V3 {
    std::array::from_fn(|k| f64::from(u8::from(i == k)))
}
/// Punkt auf Ring `i`; der Winkel zählt in Drehrichtung.
fn rim(o: V3, i: usize, r: f64, a: f64) -> V3 {
    mad(mad(o, unit((i + 1) % 3), r * a.cos()), unit((i + 2) % 3), r * a.sin())
}
fn rings(f: &Form, base: &State, v: &pixelflop_cad::expr::Vars) -> Option<Rings> {
    let Kind::Move { bodies, shift, axis, angle, spin, .. } = &f.kind else { return None };
    let mut b = Bounds::default();
    base.bodies.iter().filter(|x| bodies.contains(&x.id)).for_each(|x| b.join(&x.solid.bounds()));
    if b.is_empty() {
        return None;
    }
    let get = |n: &pixelflop_cad::expr::Num| n.get(v).unwrap_or(0.0);
    let (o, k) = base.axis(axis).ok()?;
    let pre = Map::turn(o, k, get(angle).to_radians());
    Some(Rings { o: add(pre.at(b.center()), shift.each_ref().map(get)), pre: Map { t: [0.0; 3], ..pre }, spin: spun(spin.each_ref().map(get)) })
}
/// Richtung des Zeigers auf der Ebene des Rings. Von der Seite gesehen zählt der Weg entlang des Rings.
fn heading(o: V3, i: usize, eye: &Eye, m: Pos2) -> Option<f64> {
    let (from, dir) = eye.ray(m);
    let n = unit(i);
    let k = dot(n, dir);
    if k.abs() > 0.2 {
        let p = sub(mad(from, dir, dot(sub(o, from), n) / k), o);
        return Some(dot(p, unit((i + 2) % 3)).atan2(dot(p, unit((i + 1) % 3))));
    }
    let c = eye.to(o)?;
    // Die Vorderkante läuft quer zum Blick.
    let t = cross(n, [-dir[0], -dir[1], -dir[2]]);
    let e = eye.to(mad(o, t, eye.px() * RADIUS))? - c;
    Some(((m - c).dot(e) / e.length_sq().max(1.0)) as f64)
}
/// Sichtbare Vorderhälfte und verdeckte Hälfte im Fenster.
fn arcs(o: V3, i: usize, eye: &Eye) -> [Vec<[Pos2; 2]>; 2] {
    let r = eye.px() * RADIUS;
    let n = 96;
    let mut out = [vec![], vec![]];
    let (_, dir) = eye.to(o).map_or((o, [0.0; 3]), |c| eye.ray(c));
    let at = |k: usize| rim(o, i, r, k as f64 / n as f64 * std::f64::consts::TAU);
    let flat = dot(unit(i), dir).abs() > 0.97;
    for k in 0..n {
        let (a, b) = (at(k), at(k + 1));
        let back = !flat && dot(sub(a, o), dir) > r * 0.02;
        if let (Some(a), Some(b)) = (eye.to(a), eye.to(b)) {
            out[usize::from(back)].push([a, b]);
        }
    }
    out
}
fn hit(o: V3, eye: &Eye, m: Pos2) -> Option<usize> {
    let far = |i: usize| {
        let f = |p: Pos2| [p.x as f64, p.y as f64];
        arcs(o, i, eye)[0].iter().map(|s| pixelflop_cad::sketch::seg_dist(f(s[0]), f(s[1]), f(m))).fold(f64::INFINITY, f64::min)
    };
    (0..3).map(|i| (i, far(i))).filter(|x| x.1 < 7.0).min_by(|a, b| a.1.total_cmp(&b.1)).map(|x| x.0)
}
/// Liegt der Zeiger auf einem Ring des offenen Schritts?
pub fn holds(d: &CadDoc, f: &Form, base: &State, eye: &Eye, m: Pos2) -> bool {
    f.turn.is_some() || rings(f, base, &d.design.vars).is_some_and(|r| hit(r.o, eye, m).is_some())
}
/// Zeichnet die Ringe und dreht beim Ziehen. `busy`: Der Zeiger gehört gerade einem Pfeil.
pub fn work(d: &mut CadDoc, base: &State, eye: &Eye, p: &Painter, resp: &Response, ui: &Ui, busy: bool) {
    let Mode::Form(f) = &mut d.mode else { return };
    let Some(r) = rings(f, base, &d.design.vars) else { return };
    let mouse = resp.interact_pointer_pos().or(resp.hover_pos());
    if resp.drag_started_by(PointerButton::Primary) && !busy {
        if let Some(from) = ui.input(|i| i.pointer.press_origin()) {
            f.turn = hit(r.o, eye, from).and_then(|axis| Some(Turn { axis, total: 0.0, last: heading(r.o, axis, eye, from)?, was: r.spin, pre: r.pre }));
        }
    }
    if !resp.dragged() {
        f.turn = None;
    }
    let mut shown = None;
    if let (Some(g), Some(m)) = (&mut f.turn, mouse) {
        if let Some(a) = heading(r.o, g.axis, eye, m) {
            g.total += ((a - g.last + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI).to_degrees();
            g.last = a;
        }
        let free = ui.input(|i| i.modifiers.command);
        let near = (g.total / 15.0).round() * 15.0;
        let w = if free { (g.total * 10.0).round() / 10.0 } else if (g.total - near).abs() < CATCH { near } else { g.total.round() };
        // Der Ring dreht um die feste Achse, auch wenn der Körper schon schief liegt.
        let to = g.was.then(&g.pre).then(&Map::turn([0.0; 3], unit(g.axis), w.to_radians())).then(&g.pre.back());
        let new = spun_by(&to).map(|v| (v * 1e4).round() / 1e4 + 0.0);
        if let Kind::Move { spin, .. } = &mut f.kind {
            let old = spin.each_ref().map(|n| n.get(&d.design.vars).unwrap_or(0.0));
            if (0..3).any(|i| (old[i] - new[i]).abs() > 1e-6) {
                *spin = new.map(Into::into);
                f.stale = true;
                ui.ctx().request_repaint();
            }
        }
        shown = Some((g.axis, w));
    }
    let hot = f.turn.as_ref().map(|g| g.axis).or_else(|| mouse.filter(|_| !busy).and_then(|m| hit(r.o, eye, m)));
    let k = tk();
    for (i, c) in AXES.iter().enumerate() {
        if shown.is_some_and(|s| s.0 != i) {
            continue;
        }
        let on = hot == Some(i);
        let [front, back] = arcs(r.o, i, eye);
        back.iter().for_each(|s| _ = p.line_segment(*s, Stroke::new(1.2, c.gamma_multiply(0.3))));
        front.iter().for_each(|s| _ = p.line_segment(*s, Stroke::new(if on { 4.0 } else { 2.4 }, if on { k.accent2 } else { *c })));
    }
    if hot.is_some() {
        ui.ctx().set_cursor_icon(if f.turn.is_some() { CursorIcon::Grabbing } else { CursorIcon::Grab });
    }
    if let (Some((_, w)), Some(m)) = (shown, mouse) {
        tag(p, m + vec2(0.0, -26.0), &format!("{}°", num(w)));
    }
}
/// Fensterpunkt auf der Vorderseite eines Rings, für Tests.
pub fn spot(app: &crate::app::App, i: usize, part: f32) -> Option<Pos2> {
    let d = app.m()?;
    let eye = &Eye { cam: d.cam, r: app.ui.canvas? };
    let Mode::Form(f) = &d.mode else { return None };
    let r = rings(f, &d.design.before(f.id), &d.design.vars)?;
    let v = &arcs(r.o, i, eye)[0];
    v.get((v.len() as f32 * part) as usize).map(|s| s[0])
}
