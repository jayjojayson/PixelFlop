//! Fanghilfen beim Zeichnen, dazu Verschieben, Muster und die Angaben zu Kurven und Maßen am rechten Rand.

use super::*;
use pixelflop_cad::draw::Place;
use pixelflop_cad::sketch::{Flow, poly_hits};

/// Angaben für Verschieben und Muster.
pub struct Plan {
    pub d: [Num; 2],
    pub turn: Num,
    pub k: Num,
    pub copy: bool,
    pub n: [Num; 2],
    pub gap: [Num; 2],
    pub tilt: Num,
    pub count: Num,
    pub sweep: Num,
    /// Drehmitte; ohne Angabe die Mitte der Auswahl oder der Ursprung.
    pub o: Option<V2>,
}
impl Default for Plan {
    fn default() -> Self {
        let n = |s: &str| Num(s.into());
        Plan { d: [n("0"), n("0")], turn: n("0"), k: n("1"), copy: false, n: [n("3"), n("1")], gap: [n("20"), n("20")], tilt: n("0"), count: n("6"), sweep: n("360"), o: None }
    }
}
/// Werkzeuge, die erst eine Auswahl und dann Angaben brauchen.
pub fn plans(c: CadCmd) -> bool {
    matches!(c, CadCmd::Shift | CadCmd::GridCopy | CadCmd::RingCopy)
}
/// Werkzeuge, die auf Kurven statt auf Punkte zielen; `n` Klicks sind schon gesetzt.
fn wants_curve(c: CadCmd, n: usize) -> Option<bool> {
    match c {
        CadCmd::CircleTan2 if n < 2 => Some(true),
        CadCmd::CircleTan3 => Some(true),
        CadCmd::DrawBlend => Some(false),
        _ => None,
    }
}

impl SketchEdit {
    /// Fängt genau die Kurve, die ein Werkzeug braucht.
    pub(super) fn snap_curve(&self, eye: &Eye, at: Pos2, p: V2) -> Option<Snap> {
        let lines = wants_curve(self.tool, self.pts.len())?;
        let pts: Vec<Id> = self.sk.points.keys().copied().collect();
        let i = self.hit(eye, at, &pts, false).filter(|i| if lines { self.sk.line(*i).is_some() } else { self.sk.ends(*i).is_some() });
        Some(Snap { p, to: i.map_or(To::Free, To::Curve), ..Default::default() })
    }
    /// Kreuzung zweier Kurven unter dem Zeiger.
    pub(super) fn crossing(&self, eye: &Eye, at: Pos2, i: Id, skip: &[Id]) -> Option<Snap> {
        let l = self.sk.trace(i);
        self.sk
            .curves
            .keys()
            .filter(|j| **j != i && !skip.contains(j))
            .flat_map(|j| poly_hits(&l, self.sk.closed(i), &self.sk.trace(*j), self.sk.closed(*j)).into_iter().map(move |p| (p, *j)))
            .filter_map(|(p, j)| Some((eye.to(self.frame.at(p))?.distance(at), p, j)))
            .filter(|x| x.0 < 8.0)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, p, j)| Snap { p, to: To::Cross(i, j), ..Default::default() })
    }
    /// Richtet eine freie Stelle an vorhandenen Punkten und an der letzten Linie aus.
    pub(super) fn guide(&self, px: f64, raw: V2, mut s: Snap, skip: &[Id], from: Option<V2>) -> Snap {
        if !self.opt.guides {
            return s;
        }
        let near = px * 6.0;
        // Rechtwinklig oder in Verlängerung zur Linie, an der es weitergeht.
        if let (Some(f), CadCmd::DrawLine, None, false) = (from, self.tool, s.flat, self.bend) {
            let q = self.pts.last().and_then(|p| if let To::Point(i) = p.to { Some(i) } else { None });
            if let Some((i, dir)) = q.and_then(|q| self.sk.ending(q).and_then(|i| Some((i, self.sk.heading(i, q)?)))) {
                let d = sub2(raw, f);
                let (along, off) = (dot2(d, dir), cross2(dir, d));
                let g = if self.opt.grid { nice(px * 5.0) } else { 0.0 };
                let r = |v: f64| if g > 0.0 { (v / g).round() * g } else { v };
                if along.abs() < near && off.abs() > near * 2.0 && self.sk.line(i).is_some() {
                    return Snap { p: add2(f, mul2(perp(dir), r(off))), dir: Some((i, false)), ..s };
                }
                if off.abs() < near && along > near * 2.0 {
                    return Snap { p: add2(f, mul2(dir, r(along))), dir: Some((i, true)), ..s };
                }
            }
        }
        let mut best = [(near, None), (near, None)];
        for (i, p) in &self.sk.points {
            if skip.contains(i) || from.is_some_and(|f| dist2(f, *p) < 1e-9) {
                continue;
            }
            for k in 0..2 {
                let d = (p[k] - raw[k]).abs();
                if d < best[k].0 - 1e-9 {
                    best[k] = (d, Some(*p));
                }
            }
        }
        for k in 0..2 {
            // Waagerecht und senkrecht zum letzten Punkt geht vor.
            let held = s.flat.is_some_and(|h| h == (k == 1));
            if let (Some(p), false) = (best[k].1, held) {
                s.p[k] = p[k];
                s.guide[k] = Some(p);
            }
        }
        s
    }
    pub(super) fn guide_lines(&self, p: &Painter, eye: &Eye, s: &Snap) {
        let to = |q: V2| eye.to(self.frame.at(q));
        let line = |a: V2, b: V2| {
            if let (Some(a), Some(b)) = (to(a), to(b)) {
                let over = (b - a).normalized() * 14.0;
                p.extend(Shape::dashed_line(&[a, b + if over.is_finite() { over } else { Vec2::ZERO }], Stroke::new(1.0, WARM), 5.0, 4.0));
            }
        };
        for g in s.guide.iter().flatten() {
            line(*g, s.p);
            if let Some(q) = to(*g) {
                p.circle_stroke(q, 4.5, Stroke::new(1.2, WARM));
            }
        }
        if let (Some((_, on)), Some(a)) = (s.dir, self.pts.last()) {
            line(a.p, s.p);
            if let (Some(a), Some(b)) = (to(a.p), to(s.p)) {
                icons::paint(p, Rect::from_center_size(a.lerp(b, 0.5) + vec2(12.0, 12.0), Vec2::splat(13.0)), if on { Icon::CadCollinear } else { Icon::CadPerp }, WARM);
            }
        }
    }

    fn place_of(&self) -> Result<Vec<Place>, Error> {
        let (p, v) = (&self.plan, &self.vars);
        let get = |n: &Num| n.get(v);
        let count = |n: &Num| -> Result<usize, Error> {
            let n = n.get(v)?.round();
            if (1.0..=500.0).contains(&n) { Ok(n as usize) } else { Err(Error::Count) }
        };
        Ok(match self.tool {
            CadCmd::GridCopy => {
                let n = [count(&p.n[0])?, count(&p.n[1])?];
                if n[0] * n[1] > 500 {
                    return Err(Error::Count);
                }
                Sketch::grid(n, [get(&p.gap[0])?, get(&p.gap[1])?], get(&p.tilt)?)
            }
            CadCmd::RingCopy => Sketch::ring(p.o.unwrap_or_default(), count(&p.count)?, get(&p.sweep)?),
            _ => vec![Place { o: p.o.unwrap_or_else(|| self.sk.middle(&self.sel)), turn: get(&p.turn)?, k: get(&p.k)?, d: [get(&p.d[0])?, get(&p.d[1])?] }],
        })
    }
    /// Skizze nach dem Verschieben oder Mustern und die Kurven, die dabei entstehen oder sich bewegen.
    pub(super) fn plan_try(&self) -> Result<(Sketch, Vec<Id>), Error> {
        let at = self.place_of()?;
        let mut s = self.sk.clone();
        let ids = if self.tool == CadCmd::Shift && !self.plan.copy {
            s.transform(&self.sel, &at[0], &self.vars)?;
            self.sel.clone()
        } else {
            let v = s.repeat(&self.sel, &at)?;
            s.solve(&self.vars)?;
            v
        };
        Ok((s, ids))
    }
    pub fn plan_apply(&mut self) {
        if self.sel.is_empty() {
            self.fail = Some(Error::Pick);
            return;
        }
        let r = self.plan_try();
        let shift = self.tool == CadCmd::Shift;
        if self
            .change(|s, _| {
                *s = r?.0;
                Ok(())
            })
            .is_some()
        {
            let keep = Plan { copy: self.plan.copy, ..Default::default() };
            if shift {
                self.plan = keep;
            }
            self.tool = CadCmd::DrawSelect;
        }
    }
    pub(super) fn plan_click(&mut self, s: Snap, hit: Option<Id>) {
        match hit.filter(|i| self.sk.curves.contains_key(i) || (self.sel.is_empty() && *i > AXIS_Y)) {
            Some(i) if self.sel.is_empty() => self.sel = if self.sk.curves.contains_key(&i) { self.sk.chain(i) } else { vec![i] },
            Some(i) => flip(&mut self.sel, i),
            None if !self.sel.is_empty() => self.plan.o = Some(hit.map_or(s.p, |i| self.sk.pt(i))),
            None => {}
        }
    }
    pub(super) fn plan_ui(&mut self, ui: &mut Ui) {
        let mut none = false;
        if self.sel.is_empty() {
            hint(ui, t("Kurven anklicken, danach die Werte einstellen.", "Click curves, then set the values."));
            return;
        }
        ui.label(t("{} gewählt", "{} selected").replace("{}", &self.sel.len().to_string()));
        let (v, mm) = (self.vars.clone(), "mm");
        let mid = self.sk.middle(&self.sel);
        let p = &mut self.plan;
        let mut f = |ui: &mut Ui, n: &str, x: &mut Num, u: &str| _ = super::super::form::num_field(ui, n, x, &v, u, &mut none);
        match self.tool {
            CadCmd::GridCopy => {
                f(ui, t("Spalten", "Columns"), &mut p.n[0], "");
                f(ui, t("Abstand", "Offset"), &mut p.gap[0], mm);
                f(ui, t("Reihen", "Rows"), &mut p.n[1], "");
                f(ui, t("Reihenabstand", "Row spacing"), &mut p.gap[1], mm);
                f(ui, t("Winkel", "Angle"), &mut p.tilt, "°");
            }
            CadCmd::RingCopy => {
                f(ui, t("Anzahl", "Count"), &mut p.count, "");
                f(ui, t("Winkel", "Angle"), &mut p.sweep, "°");
            }
            _ => {
                f(ui, t("Nach rechts", "To the right"), &mut p.d[0], mm);
                f(ui, t("Nach oben", "Upward"), &mut p.d[1], mm);
                f(ui, t("Drehung", "Rotation"), &mut p.turn, "°");
                f(ui, t("Faktor", "Factor"), &mut p.k, "");
                ui.checkbox(&mut p.copy, t("Als Kopie", "As a copy"));
            }
        }
        if self.tool != CadCmd::GridCopy {
            let o = p.o.unwrap_or(if self.tool == CadCmd::RingCopy { [0.0; 2] } else { mid });
            hint(ui, &t("Drehmitte: {} – ein Klick auf eine freie Stelle oder einen Punkt verlegt sie.", "Center of rotation: {} – click an empty spot or a point to move it.").replace("{}", &format!("{}, {} mm", num(o[0]), num(o[1]))));
        }
        let bad = self.plan_try().err();
        if let Some(e) = &bad {
            ui.label(RichText::new(msg(e.message(de()))).size(12.0).color(tk().danger));
        }
        ui.add_space(4.0);
        ui.add_enabled_ui(bad.is_none(), |ui| {
            if crate::widgets::primary(ui, t("Anwenden", "Apply")).clicked() {
                self.plan_apply();
            }
        });
    }

    /// Angaben zu einem gewählten Maß: Wert, nur Anzeige und Toleranz.
    pub(super) fn dim_ui(&mut self, ui: &mut Ui, i: Id) {
        let Some(Rule::Dim { gauge, value, driven, tol, .. }) = self.sk.rules.get(&i).cloned() else { return };
        section(ui, t("Maß", "Dimension"));
        let unit = if matches!(gauge, Gauge::Angle(..)) { "°" } else { "mm" };
        if driven {
            ui.label(format!("({}) {unit}", num(self.sk.measure(&gauge))));
        } else {
            let mut n = value.clone();
            if super::super::form::num_field(ui, t("Wert", "Value"), &mut n, &self.vars, unit, &mut false) && n.get(&self.vars).is_ok() {
                self.set_dim(i, &n.0);
            }
        }
        let mut shown = driven;
        if ui.checkbox(&mut shown, t("Nur anzeigen, in Klammern", "Show only, in brackets")).changed() {
            self.set_driven(i, shown);
        }
        let mut mode = match tol {
            None => 0,
            Some([a, b]) if a == -b => 1,
            _ => 2,
        };
        let old = mode;
        ui.horizontal(|ui| {
            ui.label(t("Toleranz", "Tolerance"));
            for (k, n) in [t("Keine", "None"), "±", "+/−"].into_iter().enumerate() {
                ui.selectable_value(&mut mode, k, n);
            }
        });
        let mut new = match (mode, tol) {
            (0, _) => None,
            (_, None) => Some([0.1, -0.1]),
            (1, Some([a, _])) if old != 1 => Some([a.abs(), -a.abs()]),
            (_, x) => x,
        };
        if let Some([a, b]) = &mut new {
            ui.horizontal(|ui| {
                let field = |v: &mut f64, n: &str, ui: &mut Ui| {
                    ui.label(n);
                    ui.add(DragValue::new(v).speed(0.01).max_decimals(3).range(-100.0..=100.0).suffix(if unit == "°" { "°" } else { " mm" }));
                };
                if mode == 1 {
                    field(a, "±", ui);
                    *a = a.abs();
                    *b = -*a;
                } else {
                    field(a, t("Oben", "Upper"), ui);
                    field(b, t("Unten", "Lower"), ui);
                    // Getrennte Angaben bleiben getrennt, auch wenn sie gerade gleich sind.
                    if *a == -*b {
                        *b -= 1e-9;
                    }
                }
            });
            hint(ui, t("Die Toleranz steht nur am Maß, gebaut wird mit dem Nennmaß.", "The tolerance is only shown at the dimension, the nominal size is what gets built."));
        }
        if new != tol {
            let sel = self.sel.clone();
            self.change(|s, _| {
                if let Some(Rule::Dim { tol, .. }) = s.rules.get_mut(&i) {
                    *tol = new;
                }
                Ok(())
            });
            self.sel = sel;
        }
    }
    /// Macht aus einem Maß eine reine Anzeige oder umgekehrt.
    pub fn set_driven(&mut self, i: Id, on: bool) {
        let mut twice = false;
        let r = self.change(|s, v| {
            let Some(mut r) = s.rules.remove(&i) else { return Err(Error::Pick) };
            let now = if let Rule::Dim { gauge, .. } = &r { s.measure(gauge) } else { 0.0 };
            if let Rule::Dim { driven, value, quiet, .. } = &mut r {
                *driven = on;
                *quiet = false;
                if !on {
                    *value = ((now * 1e6).round() / 1e6).into();
                }
            }
            match s.constrain(r, v) {
                Err(Error::Redundant) => {
                    twice = true;
                    Err(Error::Redundant)
                }
                x => x,
            }
        });
        if let Some(n) = r {
            self.sel = vec![n];
        } else if twice {
            self.sel = vec![i];
        }
    }
    /// Angaben zu einer gewählten weichen Kurve oder einem Kegelschnitt.
    pub(super) fn soft_ui(&mut self, ui: &mut Ui, i: Id) {
        let mut act: Option<Result<Flow, f64>> = None;
        match self.sk.curves.get(&i).map(|c| &c.shape) {
            Some(Sk::Spline { flow, .. }) => {
                let mut f = *flow;
                for (x, n) in [(Flow::Through, t("Durch die Punkte", "Through the points")), (Flow::Handles, t("Mit Griffen", "With handles")), (Flow::Control, t("Mit Kontrollpunkten", "With control points"))] {
                    ui.radio_value(&mut f, x, n);
                }
                if f != *flow {
                    act = Some(Ok(f));
                }
            }
            Some(Sk::Conic { rho, .. }) => {
                let mut r = *rho;
                ui.horizontal(|ui| {
                    ui.label(t("Fülle", "Fullness"));
                    ui.add(Slider::new(&mut r, 0.05..=0.95).max_decimals(3));
                });
                hint(ui, if (r - 0.5).abs() < 5e-4 { t("Parabel", "Parabola") } else if r < 0.5 { t("Ellipsenbogen", "Elliptical arc") } else { t("Hyperbel", "Hyperbola") });
                if r != *rho {
                    act = Some(Err(r));
                }
            }
            _ => {}
        }
        if let Some(a) = act {
            let sel = self.sel.clone();
            self.change(|s, v| {
                match a {
                    Ok(f) => s.reflow(i, f)?,
                    Err(r) => {
                        if let Some(Sk::Conic { rho, .. }) = s.curves.get_mut(&i).map(|c| &mut c.shape) {
                            *rho = r;
                        }
                    }
                }
                s.solve(v)
            });
            self.sel = sel;
        }
    }
    /// Verbindungslinien zwischen Stützpunkten und Griffen.
    pub(super) fn frames(&self, p: &Painter, eye: &Eye) {
        let st = Stroke::new(1.0, tk().muted.gamma_multiply(0.7));
        let line = |a: Id, b: Id| {
            if let (Some(a), Some(b)) = (eye.to(self.frame.at(self.sk.pt(a))), eye.to(self.frame.at(self.sk.pt(b)))) {
                p.line_segment([a, b], st);
            }
        };
        for (i, c) in &self.sk.curves {
            // Nur dort, wo gerade gearbeitet wird, sonst wird es unübersichtlich.
            if !self.sel.contains(i) && self.hover != Some(*i) && !self.sk.curve_points(*i).iter().any(|q| self.sel.contains(q) || self.hover == Some(*q)) {
                continue;
            }
            match &c.shape {
                Sk::Spline { p: v, closed, flow: Flow::Handles } => {
                    let n = v.len();
                    for k in (0..n).step_by(3) {
                        if k + 1 < n {
                            line(v[k], v[k + 1]);
                        }
                        if k > 0 || *closed {
                            line(v[k], v[(k + n - 1) % n]);
                        }
                    }
                }
                Sk::Spline { p: v, closed, flow: Flow::Control } => {
                    v.windows(2).for_each(|w| line(w[0], w[1]));
                    if *closed {
                        line(v[v.len() - 1], v[0]);
                    }
                }
                Sk::Conic { a, b, k, .. } => {
                    line(*a, *k);
                    line(*k, *b);
                }
                _ => {}
            }
        }
    }
}
/// Toleranz als Text hinter einem Maß.
pub fn tol_text(tol: &Option<[f64; 2]>) -> String {
    let f = |v: f64| num((v * 1000.0).round() / 1000.0).replace('-', "−");
    match tol {
        None => String::new(),
        Some([a, b]) if *a == -*b => format!(" ±{}", f(*a)),
        Some([a, b]) => {
            let s = |v: f64| if (v * 1000.0).round() > 0.0 { format!("+{}", f(v)) } else { f(v) };
            format!(" {}/{}", s(*a), s(*b))
        }
    }
}
