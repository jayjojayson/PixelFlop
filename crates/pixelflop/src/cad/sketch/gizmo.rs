//! Pfeile und Ring zum Verschieben und Drehen der Auswahl und die Einträge des Rechtsklick-Menüs.

use super::*;

/// Woran beim Verschieben gezogen wird.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Grip {
    X,
    Y,
    Free,
    Turn,
}
/// Was das Rechtsklick-Menü einer Skizze auslöst, soweit es kein Werkzeug ist.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pen {
    /// Angefangene Form übernehmen oder verwerfen.
    Shape(bool),
    /// Skizze beenden oder verwerfen.
    End(bool),
    Undo(bool),
    /// Verschieben, auf Wunsch als Kopie.
    Move(bool),
    Delete,
    All,
    Leave,
}
const ARM: f32 = 62.0;
const RING: f32 = 44.0;

fn put(n: &mut Num, v: f64) {
    let v = (v * 1000.0).round() / 1000.0;
    *n = (if v == 0.0 { 0.0 } else { v }).into();
}

impl SketchEdit {
    fn shift(&self) -> V2 {
        [0, 1].map(|i| self.plan.d[i].get(&self.vars).unwrap_or(0.0))
    }
    /// Mitte der Pfeile in der Skizze und im Fenster, dazu die Richtungen der Achsen im Fenster.
    fn gizmo(&self, eye: &Eye) -> Option<(V2, Pos2, [Vec2; 2])> {
        if self.tool != CadCmd::Shift || self.sel.is_empty() {
            return None;
        }
        let c = add2(self.sk.middle(&self.sel), self.shift());
        let to = |q: V2| eye.to(self.frame.at(q));
        let o = to(c)?;
        let step = eye.px() * 50.0;
        let arm = |d: V2| -> Option<Vec2> { Some((to(add2(c, d))? - o).normalized()) };
        Some((c, o, [arm([step, 0.0])?, arm([0.0, step])?]))
    }
    pub(super) fn grip_at(&self, eye: &Eye, m: Pos2) -> Option<Grip> {
        let (_, o, [x, y]) = self.gizmo(eye)?;
        let near = |d: Vec2| screen_dist(o + d * 14.0, o + d * (ARM + 6.0), m) < 7.0;
        Some(if near(x) {
            Grip::X
        } else if near(y) {
            Grip::Y
        } else if (o.distance(m) - RING).abs() < 6.0 {
            Grip::Turn
        } else if o.distance(m) < 13.0 {
            Grip::Free
        } else {
            return None;
        })
    }
    /// Beginnt das Verschieben: an einem Griff oder irgendwo an der Auswahl.
    pub(super) fn grab(&mut self, eye: &Eye, m: Pos2) -> Option<Drag> {
        let at = eye.on(m, &self.frame)?;
        let grip = self.grip_at(eye, m).or_else(|| {
            let i = self.hit(eye, m, &[], false).filter(|i| *i > AXIS_Y)?;
            if self.sel.is_empty() {
                self.sel = if self.sk.curves.contains_key(&i) { self.sk.chain(i) } else { vec![i] };
            }
            self.sel.contains(&i).then_some(Grip::Free)
        })?;
        let turn = self.plan.turn.get(&self.vars).unwrap_or(0.0);
        self.typed = Default::default();
        Some(Drag::Plan(grip, at, self.shift(), turn))
    }
    pub(super) fn pull(&mut self, eye: &Eye, m: Pos2, (grip, from, d0, turn): (Grip, V2, V2, f64), free: bool) {
        let Some(at) = eye.on(m, &self.frame) else { return };
        let mid = self.sk.middle(&self.sel);
        if grip == Grip::Turn {
            let o = add2(self.plan.o.unwrap_or(mid), d0);
            let w = turn + (angle2(sub2(at, o)) - angle2(sub2(from, o))).to_degrees();
            let w = (w + 180.0).rem_euclid(360.0) - 180.0;
            let w15 = (w / 15.0).round() * 15.0;
            put(&mut self.plan.turn, if free { (w * 10.0).round() / 10.0 } else if (w - w15).abs() < 3.0 { w15 } else { w.round() });
            return;
        }
        let mut d = add2(d0, sub2(at, from));
        let g = nice(eye.px() * 5.0);
        self.aid = None;
        if !free {
            // Die Mitte der Auswahl rastet an anderen Punkten und ihren Hilfslinien ein, sonst zählt ein glatter Weg.
            let own = self.own(&self.sel);
            let s = eye.to(self.frame.at(add2(mid, d))).filter(|_| grip == Grip::Free).and_then(|q| self.snap(eye, q, &own, None, false));
            let held = |i: usize| s.filter(|s| s.to != To::Free || s.guide[i].is_some());
            for i in 0..2 {
                d[i] = held(i).map_or((d[i] / g).round() * g, |s| s.p[i] - mid[i]);
            }
            self.aid = s.filter(|_| held(0).or(held(1)).is_some());
        }
        for i in 0..2 {
            put(&mut self.plan.d[i], if matches!((grip, i), (Grip::X, 1) | (Grip::Y, 0)) { d0[i] } else { d[i] });
        }
    }
    /// Alles, was sich mit einer Auswahl bewegt: Kurven, ihre Punkte und was an diesen hängt.
    pub(super) fn own(&self, ids: &[Id]) -> Vec<Id> {
        let mut v: Vec<Id> = ids.iter().flat_map(|i| if self.sk.points.contains_key(i) { vec![*i] } else { self.sk.curve_points(*i) }).collect();
        v.extend(self.sk.curves.keys().copied().filter(|c| ids.contains(c) || self.sk.curve_points(*c).iter().any(|p| v.contains(p))).collect::<Vec<_>>());
        v
    }
    pub(super) fn gizmo_ui(&self, p: &Painter, eye: &Eye, mouse: Option<Pos2>) {
        let Some((_, o, [x, y])) = self.gizmo(eye) else { return };
        let on = if let Some(Drag::Plan(g, ..)) = &self.drag { Some(*g) } else { mouse.and_then(|m| self.grip_at(eye, m)) };
        let k = tk();
        let tone = |g: Grip, c: Color32| if on == Some(g) { k.accent2 } else { c };
        p.circle_stroke(o, RING, Stroke::new(if on == Some(Grip::Turn) { 3.0 } else { 1.6 }, tone(Grip::Turn, WARM)));
        for (g, d, c) in [(Grip::X, x, super::super::view::AXES[0]), (Grip::Y, y, super::super::view::AXES[1])] {
            let c = tone(g, c);
            p.line_segment([o + d * 14.0, o + d * ARM], Stroke::new(if on == Some(g) { 3.4 } else { 2.4 }, c));
            let n = d.rot90() * 5.5;
            p.add(Shape::convex_polygon(vec![o + d * (ARM + 9.0), o + d * (ARM - 3.0) + n, o + d * (ARM - 3.0) - n], c, Stroke::NONE));
        }
        let r = Rect::from_center_size(o, Vec2::splat(15.0));
        p.rect(r, 3.0, tone(Grip::Free, k.accent).gamma_multiply(0.35), Stroke::new(1.5, tone(Grip::Free, k.accent)), StrokeKind::Inside);
        if on.is_some() {
            p.ctx().set_cursor_icon(if on == Some(Grip::Turn) { CursorIcon::Alias } else { CursorIcon::Move });
        }
    }
    /// Platz der beiden Felder neben den Pfeilen.
    pub(super) fn gizmo_spot(&self, i: usize, eye: &Eye) -> Option<Pos2> {
        let (_, o, d) = self.gizmo(eye)?;
        Some(o + d[i] * (ARM + 14.0) + if i == 0 { vec2(d[i].x * 56.0, d[i].y * 16.0) } else { vec2(d[i].x * 56.0, d[i].y * 14.0) })
    }

    /// Rechtsklick auf ein Element wählt es, außer es gehört schon zur Auswahl oder es entsteht gerade eine Form.
    pub fn point_at(&mut self, eye: &Eye, m: Pos2) {
        if !self.pts.is_empty() || self.pending() {
            return;
        }
        let label = self.labels.iter().rev().find(|l| l.1.contains(m)).map(|l| l.0);
        let curve = || self.size_at(m).and_then(|i| self.sizes[i].curve);
        if let Some(i) = label.or_else(|| self.hit(eye, m, &[], false)).or_else(curve).filter(|i| !self.sel.contains(i)) {
            self.sel = vec![i];
        }
    }
    /// Läuft gerade etwas, das sich übernehmen oder verwerfen lässt?
    pub fn busy(&self) -> bool {
        !self.pts.is_empty() || self.pending()
    }
    /// Bedingungen, die zur Auswahl passen.
    pub fn fitting(&self) -> Vec<CadCmd> {
        CadCmd::ALL.iter().copied().filter(|c| c.group() == Group::Rule && self.rules(*c).is_some_and(|l| !l.is_empty() && l.iter().all(|r| self.sk.fits(r)))).collect()
    }
    pub fn picked_curves(&self) -> bool {
        self.sel.iter().any(|i| self.sk.curves.contains_key(i))
    }
    /// Lässt sich die Auswahl als Ganzes bewegen?
    pub fn movable(&self) -> bool {
        self.sel.iter().any(|i| *i > AXIS_Y && (self.sk.curves.contains_key(i) || self.sk.points.contains_key(i)))
    }
    pub fn dimmable(&self) -> bool {
        self.sel.len() < 3 && self.gauge([0.0; 2]).is_some()
    }
    pub fn tied(&self) -> bool {
        self.sel.iter().any(|i| self.sk.twins(*i).len() > 1)
    }
}

impl App {
    pub fn sketch_pen(&mut self, p: Pen) {
        if let Pen::End(ok) = p {
            return self.sketch_done(ok);
        }
        let Some(CadDoc { mode: Mode::Sketch(s), .. }) = self.mm() else { return };
        match p {
            Pen::Shape(ok) => s.enter(ok),
            Pen::Undo(back) => s.undo(back),
            Pen::Delete => s.delete(),
            Pen::All => {
                s.set_tool(CadCmd::DrawSelect);
                s.sel = s.sk.curves.keys().copied().collect();
            }
            Pen::Leave => s.leave(),
            Pen::Move(copy) => {
                s.set_tool(CadCmd::Shift);
                s.sel.retain(|i| s.sk.curves.contains_key(i) || s.sk.points.contains_key(i));
                s.plan.copy = copy;
            }
            Pen::End(_) => {}
        }
        self.sketch_tell();
    }
}
