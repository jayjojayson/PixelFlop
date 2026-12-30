//! Skizzieren: Werkzeuge, Fangen, Maße und Bedingungen direkt in der Ansicht.

mod entry;
mod gizmo;
mod guide;
mod many;
mod plan;
mod sizes;

use super::cmd::{CadCmd, Group};
use super::form::{Want, adapt};
use super::view::{Eye, fill_region, hits, nice, tag_in};
use super::{CadDoc, Mode, Pick, num};
use crate::app::App;
use crate::icons::{self, Icon};
use crate::lang::{de, msg, t};
use crate::mouse;
use crate::theme::{semibold, tk};
use crate::widgets::{hint, section};
use eframe::egui::*;
use pixelflop_cad::Error;
use pixelflop_cad::expr::{Num, Vars, show};
use pixelflop_cad::make::Region;
use pixelflop_cad::math::{self, Frame, V2, add2, angle2, cross2, dist2, dot2, len2, lerp2, mul2, perp, polar, sub2, unit2};
use pixelflop_cad::model::{Kind, Model, project};
use pixelflop_cad::outline;
use pixelflop_cad::refs::{EdgeRef, PlaneRef};
use pixelflop_cad::sketch::{AXIS_X, AXIS_Y, At, Flow, Gauge, Id, ORIGIN, Rule, Shape as Sk, Sketch, line_line, seg_dist};
use pixelflop_cad::solve::Freedom;
use pixelflop_cad::view::Camera;
pub use gizmo::Pen;
use gizmo::Grip;
use plan::{Plan, plans, tol_text};
pub use sizes::Of;
use sizes::Size;

/// Farbe für Fangpunkte und übernommene Kanten.
const WARM: Color32 = Color32::from_rgb(0xff, 0x9f, 0x43);

/// Woran ein Punkt gefangen wurde.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum To {
    #[default]
    Free,
    Point(Id),
    Mid(Id),
    Curve(Id),
    /// Kreuzung zweier Kurven.
    Cross(Id, Id),
}
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Snap {
    pub p: V2,
    pub to: To,
    /// Waagerecht oder senkrecht zum vorigen Punkt.
    flat: Option<bool>,
    /// Punkte, an denen x oder y ausgerichtet ist.
    guide: [Option<V2>; 2],
    /// In Verlängerung (`true`) oder rechtwinklig zu dieser Kurve.
    dir: Option<(Id, bool)>,
    /// Verlängerung einer Geraden: der Punkt, an dem sie endet.
    ray: Option<V2>,
}
enum Drag {
    /// Punkte mit ihrem Anfang; dazu der einzelne Teil, an dem die Form größer gezogen wird.
    Points(Vec<(Id, V2)>, V2, Option<Id>),
    Radius(Id),
    Label(Id, V2),
    Box(Pos2),
    /// Mit gedrückter Taste zeichnen.
    Draw(Pos2),
    /// Noch offen, ob die nächste Mitte nur angeklickt oder eine neue Form aufgezogen wird.
    Spot(Pos2),
    /// Stutzen entlang des Zeigers; merkt sich die letzte Stelle.
    Cut(V2),
    /// Auswahl an den Pfeilen verschieben oder drehen: Griff, Anfang, Weg und Winkel davor.
    Plan(Grip, V2, V2, f64),
}
/// Einstellungen der Werkzeuge.
pub struct Opts {
    pub sides: usize,
    pub flat: bool,
    pub size: Num,
    pub text: String,
    pub font: String,
    pub high: f64,
    pub bold: bool,
    pub italic: bool,
    pub grid: bool,
    /// Ausrichtungslinien zu vorhandenen Punkten.
    pub guides: bool,
    /// Längen, Durchmesser und Winkel an allen Linien zeigen.
    pub sizes: bool,
    /// Bei Kreis, Vieleck und Rechteck um eine Mitte setzt jeder Klick eine weitere Mitte.
    pub many: bool,
}

pub struct SketchEdit {
    /// Vorhandener Schritt oder eine neue Skizze.
    pub id: Option<u32>,
    pub frame: Frame,
    pub sk: Sketch,
    pub tool: CadCmd,
    pub old: Model,
    pub opt: Opts,
    pub sel: Vec<Id>,
    pub free: Freedom,
    pub plan: Plan,
    /// Der Linienzug geht als Bogen ohne Knick weiter.
    bend: bool,
    first: Sketch,
    back: Camera,
    pts: Vec<Snap>,
    cur: Option<Snap>,
    hover: Option<Id>,
    regions: Vec<Region>,
    undo: Vec<Sketch>,
    redo: Vec<Sketch>,
    vars: Vars,
    typed: [String; 2],
    field: usize,
    /// Getippte Länge des ersten Abschnitts bei Formen aus drei Klicks.
    kept: String,
    edit: Option<(Of, String, bool)>,
    drag: Option<Drag>,
    labels: Vec<(Id, Rect)>,
    /// Zahlen an den Linien, die nur beim Skizzieren zu sehen sind.
    pub sizes: Vec<Size>,
    fail: Option<Error>,
    note: Option<&'static str>,
    /// Aufgezogene Form steht fest und wartet auf Werte oder die Bestätigung.
    pin: bool,
    /// Weitere Mitten, die dieselbe Größe bekommen; die letzte steht in `pts`.
    more: Vec<Snap>,
    /// Fangpunkt für die nächste Mitte.
    next: Option<Snap>,
    /// Zuletzt benutzte Größe, für runde Formen und für Rechtecke.
    reach: [V2; 2],
    /// Eingabefelder in der Ansicht und ob sie an der Form stehen statt am Zeiger.
    boxes: Vec<(Rect, bool)>,
    /// Was rechts gerade getippt wird.
    draft: Option<(String, String)>,
    /// Zuletzt berührte Stellen; von ihnen gehen Hilfslinien aus.
    touch: Vec<(To, V2)>,
    /// Hilfslinien beim Ziehen.
    aid: Option<Snap>,
    /// Das Rechtsklick-Menü war gerade offen; der Klick, der es schließt, zeichnet nichts.
    pub menu: bool,
    pub last: Option<CadCmd>,
}

/// Was beim Bauen einer Form entsteht: Kurven und die Maße zu getippten Werten.
type Made = (Vec<Id>, Vec<(Gauge, usize)>);

impl SketchEdit {
    fn new(id: Option<u32>, frame: Frame, sk: Sketch, old: Model, back: Camera, vars: Vars) -> Self {
        let tool = if sk.is_empty() { CadCmd::DrawLine } else { CadCmd::DrawSelect };
        let opt = Opts { sides: 6, flat: true, size: "3".into(), text: "PixelFlop".into(), font: "Noto Sans".into(), high: 10.0, bold: true, italic: false, grid: true, guides: true, sizes: true, many: true };
        let mut s = Self {
            id,
            frame,
            first: sk.clone(),
            sk,
            tool,
            old,
            opt,
            sel: vec![],
            free: Freedom::default(),
            plan: Plan::default(),
            bend: false,
            back,
            pts: vec![],
            cur: None,
            hover: None,
            regions: vec![],
            undo: vec![],
            redo: vec![],
            vars,
            typed: Default::default(),
            field: 0,
            kept: String::new(),
            edit: None,
            drag: None,
            labels: vec![],
            sizes: vec![],
            fail: None,
            note: None,
            pin: false,
            more: vec![],
            next: None,
            reach: [[5.0, 0.0], [10.0, 6.0]],
            boxes: vec![],
            draft: None,
            touch: vec![],
            aid: None,
            menu: false,
            last: None,
        };
        s.fresh();
        s
    }
    pub fn changed(&self) -> bool {
        self.sk != self.first
    }
    /// Schreibt die Skizze in ein Modell.
    pub fn store(&self, m: &mut Model) -> u32 {
        let kind = Kind::Sketch { sketch: self.sk.clone() };
        match self.id.and_then(|i| m.step_mut(i)) {
            Some(s) => {
                s.kind = kind;
                s.id
            }
            None => m.push(kind),
        }
    }
    fn fresh(&mut self) {
        self.free = self.sk.freedom(&self.vars);
        self.regions = self.sk.regions();
        let sk = &self.sk;
        self.sel.retain(|i| *i <= AXIS_Y || sk.points.contains_key(i) || sk.curves.contains_key(i) || sk.rules.contains_key(i));
        self.hover = None;
    }
    fn mark(&mut self, old: Sketch) {
        self.undo.push(old);
        self.redo.clear();
        if self.undo.len() > 200 {
            self.undo.remove(0);
        }
    }
    /// Änderung mit Rückgängig; bei einem Fehler bleibt alles, wie es war.
    pub fn change<T>(&mut self, f: impl FnOnce(&mut Sketch, &Vars) -> Result<T, Error>) -> Option<T> {
        let old = self.sk.clone();
        match f(&mut self.sk, &self.vars) {
            Ok(v) => {
                if self.sk != old {
                    self.mark(old);
                    self.fresh();
                }
                Some(v)
            }
            Err(e) => {
                self.sk = old;
                self.fail = Some(e);
                None
            }
        }
    }
    pub fn can_undo(&self) -> (bool, bool) {
        (!self.undo.is_empty() || self.pin || self.collects(), !self.redo.is_empty())
    }
    pub fn undo(&mut self, back: bool) {
        // Von mehreren Mitten geht die letzte zuerst.
        if let (true, true, Some(p)) = (back, self.collects(), self.more.pop()) {
            return self.move_to(p);
        }
        // Eine aufgezogene Form, die noch offen steht, ist der letzte Schritt.
        if (std::mem::take(&mut self.pin) || self.collects()) && back {
            return self.reset();
        }
        self.reset();
        let (from, to) = if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        if let Some(s) = from.pop() {
            to.push(std::mem::replace(&mut self.sk, s));
            self.fresh();
        }
    }
    pub fn delete(&mut self) {
        let ids = std::mem::take(&mut self.sel);
        self.reset();
        self.change(|s, _| {
            s.rules.retain(|i, _| !ids.contains(i));
            s.delete(&ids);
            Ok(())
        });
    }
    /// Bricht die angefangene Form ab.
    fn reset(&mut self) {
        self.pts.clear();
        self.typed = Default::default();
        self.field = 0;
        self.kept.clear();
        self.edit = None;
        self.drag = None;
        self.bend = false;
        self.pin = false;
        self.more.clear();
        self.next = None;
        self.draft = None;
        self.aid = None;
        self.plan = Plan { copy: false, ..self.plan.rest() };
    }
    pub fn set_tool(&mut self, c: CadCmd) {
        self.settle();
        self.reset();
        self.touch.clear();
        if self.tool != c && !matches!(self.tool, CadCmd::DrawSelect | CadCmd::Shift) {
            self.last = Some(self.tool);
        }
        self.tool = c;
    }
    pub fn enter(&mut self, ok: bool) {
        let held = std::mem::take(&mut self.pin);
        if ok {
            if self.corners() && !self.sel.is_empty() {
                self.corner_apply();
            } else if plans(self.tool) {
                self.plan_apply();
            } else if self.soft() && self.pts.len() > 1 {
                self.finish_spline(false);
            } else if let Some(c) = self.cur.filter(|_| !self.pts.is_empty() || matches!(self.tool, CadCmd::Offset)) {
                self.click(c, None);
                // Passt ein Wert nicht, bleibt die Form mit ihren Feldern stehen.
                self.pin = held && self.fail.is_some() && !self.pts.is_empty();
            }
        } else if self.corners() && !self.sel.is_empty() {
            self.sel.clear();
            self.typed = Default::default();
        } else if self.soft() && self.pts.len() > 1 {
            self.finish_spline(false);
        } else if !self.pts.is_empty() || self.typed.iter().any(|t| !t.is_empty()) {
            self.reset();
        } else if self.tool != CadCmd::DrawSelect {
            self.set_tool(CadCmd::DrawSelect);
            self.sel.clear();
        } else {
            self.sel.clear();
        }
    }

    /// Zeichnet das Werkzeug eine Kurve mit beliebig vielen Punkten?
    fn soft(&self) -> bool {
        matches!(self.tool, CadCmd::DrawSpline | CadCmd::DrawHandles | CadCmd::DrawControl)
    }
    /// Übernimmt geänderte Parameter.
    pub fn renew(&mut self, vars: Vars) {
        self.vars = vars;
        let v = self.vars.clone();
        if let Err(e) = self.sk.solve(&v) {
            self.fail = Some(e);
        }
        self.fresh();
    }
    pub fn rename(&mut self, from: &str, to: &str) {
        for s in [&mut self.sk, &mut self.first].into_iter().chain(&mut self.undo).chain(&mut self.redo) {
            if let Some(n) = pixelflop_cad::expr::renamed(&*s, from, to) {
                *s = n;
            }
        }
    }
    /// So viele Klicks braucht ein Werkzeug.
    fn needs(&self) -> usize {
        use CadCmd::*;
        match self.tool {
            DrawPoint | DrawText => 1,
            DrawLine | DrawRect | DrawRectMid | DrawCircle | DrawCircle2 | DrawPolygon | DrawArcOn | PolygonSide | DrawBlend => 2,
            DrawRect3 | DrawCircle3 | DrawArc | DrawArcMid | DrawSlot | DrawEllipse | CircleTan2 | CircleTan3 => 3,
            SlotArc | DrawConic => 4,
            DrawSpline | DrawHandles | DrawControl => usize::MAX,
            _ => 0,
        }
    }
    /// Felder, die sich gerade tippen lassen.
    fn fields(&self) -> Vec<&'static str> {
        use CadCmd::*;
        let (len, w) = (t("Länge", "Length"), t("Winkel", "Angle"));
        match (self.tool, self.pts.len()) {
            (Round, _) => vec![t("Radius", "Radius")],
            (Bevel, _) => vec![t("Breite", "Width")],
            (Offset, _) => vec![t("Abstand", "Offset")],
            (Shift, _) if !self.sel.is_empty() => vec![t("Nach rechts", "To the right"), t("Nach oben", "Upward")],
            (_, 0) => vec![],
            (DrawLine, _) if self.bend => vec![],
            (DrawLine | PolygonSide, _) | (DrawRect3 | DrawArc | DrawArcMid | DrawSlot | DrawEllipse | SlotArc | DrawConic, 1) => vec![len, w],
            (CircleTan2, 2) => vec![t("Durchmesser", "Diameter")],
            (SlotArc, 3) => vec![t("Breite", "Width")],
            (DrawConic, 3) => vec![t("Fülle", "Fullness")],
            (DrawRect | DrawRectMid, _) => vec![t("Breite", "Width"), t("Höhe", "Height")],
            (DrawCircle | DrawCircle2 | DrawPolygon, _) => vec![t("Durchmesser", "Diameter")],
            (DrawRect3, _) => vec![t("Höhe", "Height")],
            (DrawSlot | DrawEllipse, _) => vec![t("Breite", "Width")],
            _ => vec![],
        }
    }
    fn val(&self, i: usize) -> Option<f64> {
        Num(self.typed[i].clone()).get(&self.vars).ok().filter(|_| !self.typed[i].is_empty())
    }
    /// Verschiebt den Zeiger dorthin, wo die getippten Werte ihn haben wollen.
    fn aim(&self, s: Snap) -> Snap {
        use CadCmd::*;
        let (a, b) = (self.val(0), self.val(1));
        let Some(p) = self.pts.last().map(|p| p.p).filter(|_| a.is_some() || b.is_some()) else { return s };
        let d = sub2(s.p, p);
        let sg = |v: f64| if v < 0.0 { -1.0 } else { 1.0 };
        let dir = if len2(d) > 1e-9 { angle2(d) } else { 0.0 };
        let q = match self.tool {
            DrawRect | DrawRectMid => {
                let k = if self.tool == DrawRect { 1.0 } else { 0.5 };
                [a.map_or(s.p[0], |a| p[0] + a.abs() * k * sg(d[0])), b.map_or(s.p[1], |b| p[1] + b.abs() * k * sg(d[1]))]
            }
            DrawCircle | DrawPolygon => polar(p, a.unwrap_or(0.0).abs() / 2.0, dir),
            DrawCircle2 => polar(p, a.unwrap_or(0.0).abs(), dir),
            DrawRect3 | DrawSlot | DrawEllipse if self.pts.len() == 2 => {
                let o = self.pts[0].p;
                let n = perp(unit2(sub2(p, o)));
                let k = if self.tool == DrawRect3 { 1.0 } else { 0.5 };
                add2(if self.tool == DrawEllipse { o } else { lerp2(o, p, 0.5) }, mul2(n, a.unwrap_or(0.0).abs() * k * sg(dot2(n, sub2(s.p, o)))))
            }
            // Diese Werte wertet erst das Bauen aus.
            CircleTan2 | DrawConic if self.pts.len() > 1 => s.p,
            SlotArc if self.pts.len() == 3 => {
                let c = self.pts[0].p;
                polar(c, dist2(c, self.pts[1].p) + a.unwrap_or(0.0).abs() / 2.0, angle2(sub2(s.p, c)))
            }
            _ => polar(p, a.unwrap_or(len2(d)), b.map_or(dir, f64::to_radians)),
        };
        Snap { p: q, to: To::Free, flat: s.flat.filter(|_| b.is_none() && self.tool == DrawLine), dir: s.dir.filter(|_| b.is_none()), ..Default::default() }
    }

    fn place(sk: &mut Sketch, s: &Snap) -> Id {
        match s.to {
            To::Point(i) => i,
            To::Free => sk.point(s.p),
            To::Mid(l) => {
                let i = sk.point(s.p);
                sk.rule(Rule::Middle(i, l));
                i
            }
            To::Cross(a, b) => {
                let i = sk.point(s.p);
                for c in [a, b] {
                    if sk.line(c).is_some() || matches!(sk.curves.get(&c).map(|c| &c.shape), Some(Sk::Circle { .. } | Sk::Arc { .. })) {
                        sk.rule(Rule::On(i, c));
                    }
                }
                i
            }
            To::Curve(c) => {
                let i = sk.point(s.p);
                if sk.line(c).is_some() || matches!(sk.curves.get(&c).map(|c| &c.shape), Some(Sk::Circle { .. } | Sk::Arc { .. })) {
                    sk.rule(Rule::On(i, c));
                }
                i
            }
        }
    }
    /// Baut die Form des Werkzeugs aus den Klicks; dieselbe Arbeit für Vorschau und Ergebnis.
    fn build(&self, sk: &mut Sketch, pts: &[Snap]) -> Result<Made, Error> {
        use CadCmd::*;
        // Die Vorschau fragt schon, bevor alle Klicks da sind.
        if !self.soft() && pts.len() < self.needs().max(1) {
            return Err(Error::Pick);
        }
        let p = |i: usize| pts[i].p;
        if pts.len() > 1 && dist2(p(0), p(1)) < 1e-6 && !matches!(self.tool, DrawBlend) {
            return Err(Error::Size);
        }
        // Randpunkt eines Kreises, der an einem vorhandenen Punkt hängt.
        let on = |s: &Snap| if let To::Curve(c) = s.to { Ok(c) } else { Err(Error::Pick) };
        let bend = |sk: &mut pixelflop_cad::sketch::Sketch| -> Result<Made, Error> {
            let To::Point(q) = pts[0].to else { return Err(Error::Pick) };
            let i = sk.ending(q).ok_or(Error::Pick)?;
            let e = Self::place(sk, &pts[1]);
            Ok((vec![sk.add_arc_on(i, q, At::Old(e))?], vec![]))
        };
        let rim = |sk: &mut pixelflop_cad::sketch::Sketch, s: &Snap, c: Id| {
            if let To::Point(i) = s.to {
                sk.rule(Rule::On(i, c));
            }
        };
        Ok(match self.tool {
            DrawPoint => {
                Self::place(sk, &pts[0]);
                (vec![], vec![])
            }
            DrawText => {
                let at = Self::place(sk, &pts[0]);
                let o = &self.opt;
                (vec![sk.add(Sk::Text { at, text: o.text.clone(), font: o.font.clone(), size: o.high, bold: o.bold, italic: o.italic, angle: 0.0 })], vec![])
            }
            DrawArcOn => bend(sk)?,
            DrawLine if self.bend => bend(sk)?,
            CircleTan2 => {
                let k = sk.add_circle_on2(on(&pts[0])?, on(&pts[1])?, p(2), self.val(0).map(|d| d.abs() / 2.0))?;
                (vec![k], vec![(Gauge::Diameter(k), 0)])
            }
            CircleTan3 => (vec![sk.add_circle_on3([on(&pts[0])?, on(&pts[1])?, on(&pts[2])?], [p(0), p(1), p(2)])?], vec![]),
            DrawBlend => (vec![sk.add_blend(on(&pts[0])?, p(0), on(&pts[1])?, p(1))?], vec![]),
            PolygonSide => {
                let (a, b) = (Self::place(sk, &pts[0]), Self::place(sk, &pts[1]));
                let v = sk.add_ngon_side(At::Old(a), At::Old(b), self.opt.sides)?;
                let l = v[0];
                (v, vec![(Gauge::Dist(a, b), 0), (Gauge::Angle(l, AXIS_X, false), 1)])
            }
            SlotArc => {
                let (c, a) = (Self::place(sk, &pts[0]), Self::place(sk, &pts[1]));
                let ccw = cross2(sub2(p(1), p(0)), sub2(p(2), p(0))) >= 0.0;
                let v = sk.add_slot_arc(At::Old(c), At::Old(a), p(2), ccw, (dist2(p(3), p(0)) - dist2(p(1), p(0))).abs() * 2.0)?;
                (v.to_vec(), vec![(Gauge::Diameter(v[2]), 0), (Gauge::Dist(c, a), 2)])
            }
            DrawConic => {
                let (a, b, k) = (Self::place(sk, &pts[0]), Self::place(sk, &pts[1]), Self::place(sk, &pts[2]));
                let m = lerp2(p(0), p(1), 0.5);
                let d = sub2(p(2), m);
                let rho = self.val(0).unwrap_or(dot2(sub2(p(3), m), d) / dot2(d, d).max(1e-12)).clamp(0.05, 0.95);
                (vec![sk.add_conic(At::Old(a), At::Old(b), At::Old(k), (rho * 1e3).round() / 1e3)?], vec![])
            }
            DrawLine => {
                let (a, b) = (Self::place(sk, &pts[0]), Self::place(sk, &pts[1]));
                let l = sk.add(Sk::Line { a, b });
                (vec![l], vec![(Gauge::Dist(a, b), 0), (Gauge::Angle(l, AXIS_X, false), 1)])
            }
            DrawRect => {
                if (p(0)[0] - p(1)[0]).abs() < 1e-6 || (p(0)[1] - p(1)[1]).abs() < 1e-6 {
                    return Err(Error::Size);
                }
                let (a, b) = (Self::place(sk, &pts[0]), Self::place(sk, &pts[1]));
                let v = sk.add_rect(At::Old(a), At::Old(b));
                (v.to_vec(), sides(sk, &v))
            }
            DrawRectMid => {
                if (p(0)[0] - p(1)[0]).abs() < 1e-6 || (p(0)[1] - p(1)[1]).abs() < 1e-6 {
                    return Err(Error::Size);
                }
                let c = Self::place(sk, &pts[0]);
                let v = sk.add_rect_center(At::Old(c), p(1));
                let mut all = vec![v];
                for m in &self.more {
                    let c = Self::place(sk, m);
                    all.push(sk.add_rect_center(At::Old(c), add2(m.p, sub2(p(1), p(0)))));
                }
                (0..2).for_each(|i| sk.tie(&all.iter().map(|v| v[i]).collect::<Vec<_>>()));
                (all.concat(), sides(sk, &v))
            }
            DrawRect3 => {
                let (a, b) = (Self::place(sk, &pts[0]), Self::place(sk, &pts[1]));
                if seg_dist(p(0), p(1), p(2)) < 1e-6 {
                    return Err(Error::Size);
                }
                let v = sk.add_rect_turned(At::Old(a), At::Old(b), p(2));
                let e = sk.ends(v[1]).ok_or(Error::Size)?;
                (v, vec![(Gauge::Dist(e[0], e[1]), 0), (Gauge::Dist(a, b), 2)])
            }
            DrawCircle => {
                let c = Self::place(sk, &pts[0]);
                let k = sk.add_circle(At::Old(c), dist2(p(0), p(1)));
                rim(sk, &pts[1], k);
                let mut v = vec![k];
                for m in &self.more {
                    let c = Self::place(sk, m);
                    v.push(sk.add_circle(At::Old(c), dist2(p(0), p(1))));
                }
                sk.tie(&v);
                (v, vec![(Gauge::Diameter(k), 0)])
            }
            DrawCircle2 => {
                let k = sk.add_circle(lerp2(p(0), p(1), 0.5), dist2(p(0), p(1)) / 2.0);
                rim(sk, &pts[0], k);
                rim(sk, &pts[1], k);
                (vec![k], vec![(Gauge::Diameter(k), 0)])
            }
            DrawCircle3 => {
                let (c, r) = pixelflop_cad::sketch::circle3(p(0), p(1), p(2)).ok_or(Error::Size)?;
                let k = sk.add_circle(c, r);
                pts.iter().for_each(|s| rim(sk, s, k));
                (vec![k], vec![])
            }
            DrawArc => {
                let (a, b) = (Self::place(sk, &pts[0]), Self::place(sk, &pts[1]));
                (vec![sk.add_arc3(At::Old(a), At::Old(b), p(2))?], vec![(Gauge::Dist(a, b), 2)])
            }
            DrawArcMid => {
                let (c, a) = (Self::place(sk, &pts[0]), Self::place(sk, &pts[1]));
                let ccw = cross2(sub2(p(1), p(0)), sub2(p(2), p(0))) >= 0.0;
                let k = sk.add_arc(At::Old(c), At::Old(a), p(2), ccw);
                (vec![k], vec![(Gauge::Radius(k), 2)])
            }
            DrawPolygon => {
                let (mut all, mut rims) = (vec![], vec![]);
                for m in pts[..1].iter().chain(&self.more) {
                    let c = Self::place(sk, m);
                    all.extend(sk.add_ngon(At::Old(c), add2(m.p, sub2(p(1), p(0))), self.opt.sides, self.opt.flat));
                    rims.extend(sk.curves.keys().next_back().copied());
                }
                sk.tie(&rims);
                let k = rims[0];
                all.extend(rims);
                (all, vec![(Gauge::Diameter(k), 0)])
            }
            DrawSlot => {
                let (a, b) = (Self::place(sk, &pts[0]), Self::place(sk, &pts[1]));
                let v = sk.add_slot(At::Old(a), At::Old(b), seg_dist(p(0), p(1), p(2)) * 2.0)?;
                (v.to_vec(), vec![(Gauge::Diameter(v[1]), 0), (Gauge::Dist(a, b), 2)])
            }
            DrawEllipse => {
                let (c, a) = (Self::place(sk, &pts[0]), Self::place(sk, &pts[1]));
                let r = cross2(unit2(sub2(p(1), p(0))), sub2(p(2), p(0))).abs();
                if r < 1e-6 {
                    return Err(Error::Size);
                }
                (vec![sk.add(Sk::Ellipse { c, a, r })], vec![(Gauge::Dist(c, a), 2)])
            }
            DrawSpline | DrawHandles | DrawControl => {
                let v: Vec<Id> = pts.iter().map(|s| Self::place(sk, s)).collect();
                let closed = v.len() > 3 && v.first() == v.last();
                let v = if closed { v[..v.len() - 1].to_vec() } else { v };
                let flow = if self.tool == DrawControl { Flow::Control } else { Flow::Through };
                let i = if self.tool == DrawHandles { sk.add_handles(&v.iter().map(|i| At::Old(*i)).collect::<Vec<_>>(), closed)? } else { sk.add(Sk::Spline { p: v, closed, flow }) };
                (vec![i], vec![])
            }
            _ => return Err(Error::Pick),
        })
    }
    fn finish(&mut self, pts: &[Snap]) -> Option<Vec<Id>> {
        let mut sk = self.sk.clone();
        let made = self.build(&mut sk, pts);
        let (typed, kept) = (self.typed.clone(), self.kept.clone());
        let line = self.tool == CadCmd::DrawLine && !self.bend;
        let (flat, dir) = pts.last().map_or((None, None), |p| (p.flat, p.dir));
        let r = self.change(|s, v| {
            let (ids, dims) = made?;
            *s = sk;
            s.solve(v)?;
            if let (true, Some(h)) = (line, flat) {
                // Schon festgelegte Richtungen brauchen keine zweite Regel.
                let _ = s.constrain(if h { Rule::Horizontal(ids[0]) } else { Rule::Vertical(ids[0]) }, v);
            }
            if let (true, Some((i, on))) = (line, dir) {
                // Hinter einem Bogen heißt Verlängern: ohne Knick anschließen.
                let r = if !on { Rule::Perpendicular(i, ids[0]) } else if s.line(i).is_some() { Rule::Parallel(i, ids[0]) } else { Rule::Tangent(i, ids[0]) };
                if s.fits(&r) {
                    let _ = s.constrain(r, v);
                }
            }
            for (g, i) in dims {
                let e = [&typed[0], &typed[1], &kept][i];
                if e.is_empty() {
                    continue;
                }
                let mut value = Num(e.clone());
                let x = value.get(v)?;
                if let Gauge::Angle(l, ..) = g {
                    let w = x.rem_euclid(360.0);
                    if w % 90.0 == 0.0 {
                        let _ = s.constrain(if w % 180.0 == 0.0 { Rule::Horizontal(l) } else { Rule::Vertical(l) }, v);
                        continue;
                    }
                    if w > 180.0 || w != x {
                        value = (if w > 180.0 { 360.0 - w } else { w }).into();
                    }
                } else if x < 0.0 {
                    value = x.abs().into();
                }
                let at = s.label_spot(&g);
                match s.constrain(Rule::quiet(g, value, at), v) {
                    Ok(_) | Err(Error::Redundant) => {}
                    Err(e) => return Err(e),
                }
            }
            Ok(ids)
        });
        if r.is_some() {
            self.typed = Default::default();
            self.field = 0;
            self.kept.clear();
            self.more.clear();
        }
        r
    }
    /// Kann der Linienzug gerade als Bogen weitergehen?
    fn can_bend(&self) -> bool {
        self.tool == CadCmd::DrawLine && matches!(self.pts.last(), Some(Snap { to: To::Point(q), .. }) if self.sk.ending(*q).is_some())
    }
    fn finish_spline(&mut self, closed: bool) {
        let mut p = std::mem::take(&mut self.pts);
        p.dedup_by(|a, b| dist2(a.p, b.p) < 1e-6);
        if closed {
            p.extend(p.first().copied());
        }
        if p.len() > 1 {
            self.finish(&p);
        }
    }

    /// Ein Klick des Werkzeugs an einer gefangenen Stelle.
    fn click(&mut self, s: Snap, hit: Option<Id>) {
        use CadCmd::*;
        let n = self.needs();
        if n > 0 {
            let s = self.aim(s);
            if self.pts.last().is_some_and(|p| dist2(p.p, s.p) < 1e-9) {
                return;
            }
            if self.soft() {
                // Zurück am Anfang schließt sich die Kurve.
                if self.pts.len() > 2 && dist2(self.pts[0].p, s.p) < 1e-6 {
                    self.finish_spline(true);
                } else {
                    self.pts.push(s);
                }
                return;
            }
            self.pts.push(s);
            if self.pts.len() < n {
                if self.pts.len() == 2 && !matches!(self.tool, DrawConic | CircleTan2) {
                    self.kept = std::mem::take(&mut self.typed[0]);
                    self.typed = Default::default();
                    self.field = 0;
                }
                if self.collects() {
                    self.seat();
                }
                return;
            }
            if self.gathers() {
                self.reach[usize::from(self.tool == DrawRectMid)] = sub2(self.pts[1].p, self.pts[0].p);
            }
            let pts = std::mem::take(&mut self.pts);
            let ended = matches!(pts[pts.len() - 1].to, To::Point(_));
            let r = self.finish(&pts);
            match (r, self.tool) {
                // Der Linienzug geht am Ende der letzten Linie weiter, bis er an etwas anschließt.
                (Some(ids), DrawLine | DrawArcOn) if !ended => {
                    self.bend = false;
                    let start = if let To::Point(q) = pts[0].to { q } else { 0 };
                    if let Some([a, b]) = self.sk.ends(ids[0]) {
                        let b = if b == start { a } else { b };
                        self.pts = vec![Snap { p: self.sk.pt(b), to: To::Point(b), ..Default::default() }];
                    }
                }
                (Some(ids), DrawText) => {
                    self.tool = DrawSelect;
                    self.sel = ids;
                }
                (Some(_), DrawLine) => self.bend = false,
                (None, _) => {
                    self.pts = pts;
                    self.pts.pop();

                }
                _ => {}
            }
            return;
        }
        match self.tool {
            Trim | Extend | Break => {
                if let Some(c) = hit.filter(|c| self.sk.curves.contains_key(c)) {
                    let tool = self.tool;
                    self.change(|k, _| match tool {
                        Trim => k.trim(c, s.p),
                        Extend => k.extend(c, s.p),
                        _ => k.split(c, s.p).map(|_| ()),
                    });
                }
            }
            Round | Bevel => self.corner(hit),
            Shift | GridCopy | RingCopy => self.plan_click(s, hit),
            Offset => {
                if self.sel.is_empty() {
                    if let Some(c) = hit.filter(|c| self.sk.curves.contains_key(c)) {
                        self.sel = self.sk.chain(c);
                    }
                } else if let Some((sk, _)) = self.offset_try(s.p) {
                    self.change(|k, _| {
                        *k = sk;
                        Ok(())
                    });
                    self.sel.clear();
                    self.typed = Default::default();
                } else {
                    self.fail = Some(Error::Size);
                }
            }
            Aux => {
                if let Some(c) = hit {
                    self.toggle_aux(&[c]);
                }
            }
            Dim => self.dim_click(s.p, hit),
            _ if self.tool.group() == Group::Rule || self.tool == Flip => match hit {
                Some(i) => {
                    flip(&mut self.sel, i);
                    self.apply(false);
                }
                None => self.sel.clear(),
            },
            _ => {}
        }
    }
    /// Versetzte Kopie der Auswahl auf der Seite des Zeigers.
    fn offset_try(&self, p: V2) -> Option<(Sketch, Vec<Id>)> {
        let far = self.sel.iter().map(|c| self.sk.near(*c, p)).fold(f64::INFINITY, f64::min);
        let d = self.val(0).map(f64::abs).unwrap_or((far * 10.0).round() / 10.0);
        if d < 1e-6 || !d.is_finite() {
            return None;
        }
        [d, -d]
            .into_iter()
            .filter_map(|d| {
                let mut s = self.sk.clone();
                let v = s.offset(&self.sel, d).ok()?;
                let near = v.iter().map(|c| s.near(*c, p)).fold(f64::INFINITY, f64::min);
                Some((near, s, v))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|x| (x.1, x.2))
    }
    fn toggle_aux(&mut self, ids: &[Id]) {
        let on = ids.iter().any(|i| self.sk.curves.get(i).is_some_and(|c| !c.aux));
        self.change(|s, _| {
            s.set_aux(ids, on);
            Ok(())
        });
    }
    /// Regeln, die ein Befehl aus der Auswahl macht; `None`, solange noch etwas fehlt.
    fn rules(&self, c: CadCmd) -> Option<Vec<Rule>> {
        use CadCmd::*;
        let s = &self.sk;
        let pt = |i: &Id| s.points.contains_key(i);
        let v = &self.sel;
        Some(match (c, v.as_slice()) {
            (RuleFlat, l) if !l.is_empty() && l.iter().all(|i| s.line(*i).is_some()) => l
                .iter()
                .filter_map(|i| {
                    let (a, b) = s.line(*i)?;
                    let d = sub2(b, a);
                    Some(if d[0].abs() >= d[1].abs() { Rule::Horizontal(*i) } else { Rule::Vertical(*i) })
                })
                .collect(),
            (RuleFlat, [a, b]) if pt(a) && pt(b) => {
                let d = sub2(s.pt(*a), s.pt(*b));
                vec![if d[0].abs() >= d[1].abs() { Rule::Level(*a, *b) } else { Rule::Plumb(*a, *b) }]
            }
            (RuleFix, l) if !l.is_empty() => {
                let mut p: Vec<Id> = l.iter().flat_map(|i| if pt(i) { vec![*i] } else { s.curve_points(*i) }).filter(|i| *i != ORIGIN).collect();
                p.sort_unstable();
                p.dedup();
                p.into_iter().map(|i| Rule::Fix(i, s.pt(i))).collect()
            }
            (_, [a, b]) => {
                // Der Punkt steht in der Regel immer vorn.
                let (p, q) = if pt(b) && !pt(a) { (*b, *a) } else { (*a, *b) };
                match c {
                    RuleSame if pt(&p) && pt(&q) => vec![Rule::Same(p, q)],
                    RuleSame => vec![Rule::On(p, q)],
                    RuleParallel => vec![Rule::Parallel(p, q)],
                    RulePerp => vec![Rule::Perpendicular(p, q)],
                    RuleTangent => vec![Rule::Tangent(p, q)],
                    RuleEqual => vec![Rule::Equal(p, q)],
                    RuleMiddle => vec![Rule::Middle(p, q)],
                    RuleConc => vec![Rule::Concentric(p, q)],
                    RuleCol => vec![Rule::Collinear(p, q)],
                    RuleSym if s.line(p).is_some() || !pt(&q) => return None,
                    _ => return None,
                }
            }
            (RuleEqual, l) if l.len() > 2 => l[1..].iter().map(|i| Rule::Equal(l[0], *i)).collect(),
            (RuleSym, [a, b, c]) => {
                let mut l = [*a, *b, *c];
                l.sort_by_key(|i| s.line(*i).is_some());
                vec![Rule::Symmetric(l[0], l[1], l[2])]
            }
            _ => return None,
        })
    }
    /// Wendet Bedingung oder Spiegeln auf die Auswahl an. `now` heißt, dass der Befehl gerade erst gewählt wurde.
    fn apply(&mut self, now: bool) -> bool {
        if self.tool == CadCmd::Flip {
            let Some((axis, ids)) = self.sel.split_last().filter(|(a, l)| !l.is_empty() && self.sk.line(**a).is_some()).map(|(a, l)| (*a, l.to_vec())) else { return false };
            if !now {
                return false;
            }
            self.change(|s, v| {
                let out = s.mirror(&ids, axis)?;
                s.solve(v)?;
                Ok(out)
            });
            self.sel.clear();
            return true;
        }
        let Some(r) = self.rules(self.tool) else { return false };
        let many = r.len() > 1;
        self.change(|s, v| {
            for r in r {
                match s.constrain(r, v) {
                    Err(Error::Redundant) if many => {}
                    x => _ = x?,
                }
            }
            Ok(())
        });
        self.sel.clear();
        true
    }

    /// Maß, das zur Auswahl und zur Lage der Maßzahl passt.
    fn gauge(&self, at: V2) -> Option<Gauge> {
        let s = &self.sk;
        let pair = |a: Id, b: Id| {
            let (p, q) = (s.pt(a), s.pt(b));
            let d = sub2(p, q);
            let inside = |i: usize| at[i] >= p[i].min(q[i]) && at[i] <= p[i].max(q[i]);
            if d[0].abs() < 1e-6 || d[1].abs() < 1e-6 || inside(0) == inside(1) {
                Gauge::Dist(a, b)
            } else if inside(0) {
                Gauge::DistX(a, b)
            } else {
                Gauge::DistY(a, b)
            }
        };
        let pt = |i: &Id| s.points.contains_key(i);
        // Statt eines Kreises zählt beim Abstand seine Mitte.
        let mid = |i: &Id| if pt(i) { Some(*i) } else if s.round(*i).is_some() { s.curve_points(*i).first().copied() } else { None };
        match self.sel.as_slice() {
            [a] => match s.curves.get(a).map(|c| &c.shape)? {
                Sk::Line { a, b } => Some(pair(*a, *b)),
                Sk::Circle { .. } => Some(Gauge::Diameter(*a)),
                Sk::Arc { .. } => Some(Gauge::Radius(*a)),
                _ => None,
            },
            [a, b] => match (mid(a), mid(b), s.line(*a), s.line(*b)) {
                (Some(p), Some(q), ..) if p != q => Some(pair(p, q)),
                (Some(p), _, _, Some(_)) => Some(Gauge::ToLine(p, *b)),
                (_, Some(p), Some(_), _) => Some(Gauge::ToLine(p, *a)),
                (_, _, Some(l), Some(m)) => {
                    let (u, v) = (unit2(sub2(l.1, l.0)), unit2(sub2(m.1, m.0)));
                    if cross2(u, v).abs() < 1e-6 {
                        let (a, b) = if *a <= AXIS_Y { (*b, *a) } else { (*a, *b) };
                        return Some(Gauge::ToLine(s.ends(a)?[0], b));
                    }
                    // Der Winkel, in dem die Maßzahl steht.
                    let o = line_line(l, m)?;
                    let w = sub2(at, o);
                    let k = cross2(u, v);
                    let (i, j) = (cross2(w, v) / k, cross2(u, w) / k);
                    Some(Gauge::Angle(*a, *b, i * j < 0.0))
                }
                _ => None,
            },
            _ => None,
        }
    }
    fn dim_click(&mut self, at: V2, hit: Option<Id>) {
        if let Some(i) = hit.filter(|i| self.sel.len() < 2 && !self.sel.contains(i)) {
            self.sel.push(i);
            if self.sel.len() > 1 && self.gauge(at).is_none() {
                self.sel = vec![i];
            }
            return;
        }
        let Some(g) = self.gauge(at) else {
            self.sel.clear();
            return;
        };
        self.add_dim(g, at);
        self.sel.clear();
    }
    fn add_dim(&mut self, g: Gauge, at: V2) {
        let x = self.sk.measure(&g);
        let value: Num = ((x * 1e4).round() / 1e4).into();
        let mut twice = false;
        let id = self.change(|s, v| {
            let r = Rule::dim(g, x, at);
            match s.constrain(r, v) {
                Err(Error::Redundant) => {
                    twice = true;
                    s.constrain(Rule::Dim { gauge: g, value, driven: true, at, tol: None, quiet: false }, v)
                }
                x => x,
            }
        });
        if twice {
            self.note = Some(t("Schon festgelegt, das Maß zeigt nur an.", "Already determined, this dimension only shows the value."));
        } else if let Some(i) = id {
            self.edit = Some((Of::Rule(i), show((x * 1000.0).round() / 1000.0), true));
        }
    }
    pub fn set_dim(&mut self, i: Id, text: &str) {
        let n = Num(text.trim().to_string());
        self.change(|s, v| {
            let x = n.get(v)?;
            if let Some(Rule::Dim { gauge, value, driven: false, .. }) = s.rules.get_mut(&i) {
                if x < 0.0 || (x == 0.0 && !matches!(gauge, Gauge::ToLine(..) | Gauge::DistX(..) | Gauge::DistY(..))) {
                    return Err(Error::Size);
                }
                *value = n;
            }
            s.solve(v)
        });
    }

    fn seen(&self, i: Id, eye: &Eye) -> Vec<Vec<Pos2>> {
        self.sk.strokes(i).iter().map(|l| l.iter().filter_map(|p| eye.to(self.frame.at(*p))).collect()).collect()
    }
    fn hit(&self, eye: &Eye, at: Pos2, skip: &[Id], axes: bool) -> Option<Id> {
        let p = self.sk.points.iter().filter(|(i, _)| !skip.contains(i)).filter_map(|(i, p)| Some((eye.to(self.frame.at(*p))?.distance(at), *i))).filter(|x| x.0 < 8.0).min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some(p) = p {
            return Some(p.1);
        }
        let c = self
            .sk
            .curves
            .iter()
            .filter(|(i, _)| !skip.contains(i))
            .map(|(i, c)| {
                let l = self.seen(*i, eye);
                let d = l.iter().flat_map(|l| l.windows(2)).map(|w| screen_dist(w[0], w[1], at)).fold(f32::INFINITY, f32::min);
                let inside = matches!(c.shape, Sk::Text { .. }) && Rect::from_points(&l.concat()).contains(at);
                (if inside { d.min(5.0) } else { d }, *i)
            })
            .filter(|x| x.0 < 7.0)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some(c) = c {
            return Some(c.1);
        }
        let far = eye.cam.span * 2.0;
        [(AXIS_X, [far, 0.0]), (AXIS_Y, [0.0, far])].into_iter().filter(|_| axes).find(|(_, d)| matches!((eye.to(self.frame.at(mul2(*d, -1.0))), eye.to(self.frame.at(*d))), (Some(a), Some(b)) if screen_dist(a, b, at) < 5.0)).map(|x| x.0)
    }
    fn snap(&self, eye: &Eye, at: Pos2, skip: &[Id], from: Option<V2>, free: bool) -> Option<Snap> {
        let p = eye.on(at, &self.frame)?;
        if let Some(s) = self.snap_curve(eye, at, p) {
            return Some(s);
        }
        if free {
            return Some(Snap { p, ..Default::default() });
        }
        if let Some(i) = self.hit(eye, at, skip, false) {
            if self.sk.points.contains_key(&i) {
                return Some(Snap { p: self.sk.pt(i), to: To::Point(i), ..Default::default() });
            }
            if let Some(s) = self.crossing(eye, at, i, skip) {
                return Some(s);
            }
            if let Some((a, b)) = self.sk.line(i) {
                let m = lerp2(a, b, 0.5);
                if eye.to(self.frame.at(m)).is_some_and(|q| q.distance(at) < 8.0) {
                    return Some(Snap { p: m, to: To::Mid(i), ..Default::default() });
                }
                let d = unit2(sub2(b, a));
                return Some(Snap { p: add2(a, mul2(d, dot2(sub2(p, a), d))), to: To::Curve(i), ..Default::default() });
            }
            if let Some((c, r)) = self.sk.round(i) {
                let w = angle2(sub2(p, c));
                // Oben, unten, links und rechts rastet der Rand ein.
                let q = polar(c, r, (w / math::PI * 2.0).round() * math::PI / 2.0);
                let near = eye.to(self.frame.at(q)).is_some_and(|q| q.distance(at) < 7.0);
                return Some(Snap { p: if near { q } else { polar(c, r, w) }, to: To::Curve(i), ..Default::default() });
            }
        }
        let px = eye.px();
        let r = self.step(px);
        let mut q = [r(p[0]), r(p[1])];
        let mut flat = None;
        if let Some(f) = from {
            let d = sub2(p, f);
            let near = |a: f64, b: f64| a.abs() < px * 7.0 && b.abs() > px * 14.0;
            if near(d[1], d[0]) {
                (q[1], flat) = (f[1], Some(true));
            } else if near(d[0], d[1]) {
                (q[0], flat) = (f[0], Some(false));
            }
        }
        Some(self.guide(px, p, Snap { p: q, flat, ..Default::default() }, skip, from))
    }

    pub fn hint(&self) -> String {
        use CadCmd::*;
        let n = self.pts.len();
        let s = match (self.tool, n) {
            _ if self.collects() => return t("{} gewählt: weitere Stellen anklicken, Größe tippen oder am Rand ziehen, Eingabetaste übernimmt", "{} picked: click more places, type the size or drag the rim, Enter applies").replace("{}", &self.centers().to_string()),
            _ if self.pin => t("Werte tippen, Tab wechselt das Feld, Eingabetaste oder ein Klick übernimmt, Esc verwirft", "Type values, Tab switches the field, Enter or a click finishes, Esc discards"),
            (DrawCircle | DrawPolygon, 1) if !self.more.is_empty() => return t("{} Mitten gewählt: weitere Punkte anklicken, dann Durchmesser tippen und Eingabetaste", "{} centers picked: click more points, then type the diameter and press Enter").replace("{}", &self.centers().to_string()),
            (DrawCircle, 1) => t("Durchmesser tippen oder Rand klicken, weitere Punkte werden gleich große Kreise", "Type the diameter or click the rim, more points become circles of the same size"),
            (Shift, _) if !self.sel.is_empty() => t("Auswahl oder Pfeile ziehen oder Werte tippen, Eingabetaste übernimmt", "Drag the selection or the arrows or type values, Enter applies"),
            (Round | Bevel, _) if !self.sel.is_empty() => t("Weitere Ecken anklicken oder Maß tippen, Eingabetaste übernimmt", "Click more corners or type the size, Enter applies"),
            (DrawSelect, _) if self.sk.is_empty() => t("Ein Werkzeug wählen und losziehen", "Choose a tool and start drawing"),
            (DrawSelect, _) => t("Klicken wählt, Ziehen an einer Seite ändert die Größe, Doppelklick wählt die ganze Form zum Verschieben", "Click selects, dragging a side resizes, double-click selects the whole shape to move it"),
            (DrawLine | DrawSpline | DrawHandles | DrawControl | PolygonSide | DrawConic | DrawSlot | DrawArc | DrawRect3 | DrawCircle2 | DrawCircle3, 0) => t("Ersten Punkt klicken", "Click the first point"),
            (DrawLine, _) if self.bend => t("Ende des Bogens klicken, A wechselt zurück zur Linie", "Click the end of the arc, A switches back to a line"),
            (DrawLine, _) if self.can_bend() => t("Nächsten Punkt klicken oder Länge tippen, A oder Ziehen vom Endpunkt macht einen Bogen", "Click the next point or type a length, A or dragging from the end point makes an arc"),
            (DrawLine, _) => t("Nächsten Punkt klicken oder Länge tippen, Esc beendet", "Click the next point or type a length, Esc ends"),
            (DrawArcOn, 0) => t("Ende einer Linie oder eines Bogens anklicken", "Click the end of a line or arc"),
            (DrawArcOn, _) => t("Ende des Bogens klicken", "Click the end of the arc"),
            (CircleTan2 | CircleTan3, 0) => t("Erste Linie anklicken", "Click the first line"),
            (CircleTan2, 2) => t("Größe klicken oder Durchmesser tippen", "Click the size or type the diameter"),
            (CircleTan2 | CircleTan3, _) => t("Nächste Linie anklicken", "Click the next line"),
            (DrawBlend, 0) => t("Erste Kurve nahe an ihrem Ende anklicken", "Click the first curve near its end"),
            (DrawBlend, _) => t("Zweite Kurve nahe an ihrem Ende anklicken", "Click the second curve near its end"),
            (SlotArc, 0) => t("Mitte klicken", "Click the center"),
            (SlotArc, 2) => t("Ende des Bogens klicken", "Click the end of the arc"),
            (SlotArc, 3) => t("Breite klicken oder tippen", "Click or type the width"),
            (DrawConic, 2) => t("Ecke klicken, auf die beide Enden zulaufen", "Click the corner both ends head for"),
            (DrawConic, 3) => t("Fülle klicken oder zwischen 0 und 1 tippen", "Click the fullness or type a value from 0 to 1"),
            (Trim, _) => t("Stück anklicken oder mit gedrückter Taste über mehrere Linien ziehen", "Click a piece or drag across several lines"),
            (c, _) if plans(c) && self.sel.is_empty() => t("Kurven anklicken, danach die Werte einstellen.", "Click curves, then set the values."),
            (DrawSpline | DrawHandles | DrawControl, _) if n > 0 => t("Weitere Punkte klicken, Eingabetaste beendet", "Click more points, Enter ends the curve"),
            (DrawRect, 0) => t("Erste Ecke klicken", "Click the first corner"),
            (DrawRect | DrawRectMid, 1) => t("Ecke klicken oder Breite tippen, Tab wechselt zur Höhe", "Click a corner or type the width, Tab switches to height"),
            (DrawRectMid | DrawCircle | DrawPolygon | DrawEllipse | DrawArcMid, 0) => t("Mitte klicken", "Click the center"),
            (DrawCircle | DrawPolygon | DrawCircle2, _) => t("Rand klicken oder Durchmesser tippen", "Click the rim or type the diameter"),
            (DrawSlot | DrawEllipse, 2) => t("Breite klicken oder tippen", "Click or type the width"),
            (DrawRect3, 2) => t("Höhe klicken oder tippen", "Click or type the height"),
            (DrawArc, 2) => t("Punkt auf dem Bogen klicken", "Click a point on the arc"),
            (DrawArcMid, 2) => t("Ende des Bogens klicken", "Click the end of the arc"),
            (DrawSlot | DrawArc | DrawRect3 | DrawEllipse | DrawArcMid | DrawCircle3 | SlotArc | DrawConic | PolygonSide, _) => t("Nächsten Punkt klicken oder Länge tippen", "Click the next point or type a length"),
            (Dim, _) if self.sel.is_empty() => t("Linie, Kreis oder zwei Punkte anklicken", "Click a line, a circle or two points"),
            (Dim, _) => t("Platz für die Maßzahl klicken oder zweites Element wählen", "Click a spot for the dimension or pick a second element"),
            (Offset, _) if !self.sel.is_empty() => t("Seite klicken oder Abstand tippen", "Click a side or type the distance"),
            (Flip, _) => t("Erst die Kurven, zuletzt die Spiegellinie wählen und Eingabetaste drücken", "Pick the curves, then the mirror line, and press Enter"),
            _ => self.tool.tip(),
        };
        s.into()
    }
}
fn sides(sk: &Sketch, v: &[Id]) -> Vec<(Gauge, usize)> {
    [(v[0], 0), (v[1], 1)].into_iter().filter_map(|(l, i)| sk.ends(l).map(|e| (Gauge::Dist(e[0], e[1]), i))).collect()
}
fn flip(v: &mut Vec<Id>, i: Id) {
    match v.iter().position(|x| *x == i) {
        Some(p) => _ = v.remove(p),
        None => v.push(i),
    }
}
fn screen_dist(a: Pos2, b: Pos2, p: Pos2) -> f32 {
    let f = |p: Pos2| [p.x as f64, p.y as f64];
    seg_dist(f(a), f(b), f(p)) as f32
}
fn glyph(r: &Rule) -> Option<Icon> {
    Some(match r {
        Rule::Horizontal(_) | Rule::Level(..) => Icon::Minus,
        Rule::Vertical(_) | Rule::Plumb(..) => Icon::CadVert,
        Rule::Parallel(..) => Icon::CadParallel,
        Rule::Perpendicular(..) => Icon::CadPerp,
        Rule::Tangent(..) => Icon::CadTangent,
        Rule::Equal(..) => Icon::CadEqual,
        Rule::Middle(..) => Icon::CadMiddle,
        // Gehört zur Kurve und braucht kein Zeichen.
        Rule::Straight(..) => return None,
        Rule::Concentric(..) => Icon::CadRings,
        Rule::Collinear(..) => Icon::CadCollinear,
        Rule::Symmetric(..) => Icon::CadMirror,
        Rule::Fix(..) => Icon::Lock,
        Rule::On(..) => Icon::CadSame,
        Rule::Same(..) | Rule::Dim { .. } => return None,
    })
}

impl App {
    pub fn sketch_new(&mut self, on: PlaneRef) {
        let Some(d) = self.mm() else { return };
        match d.design.state().plane(&on) {
            Ok(f) => {
                let old = d.design.model.clone();
                d.open_sketch(None, f, Sketch::new(on), old);
            }
            Err(e) => self.cad_fail(&e),
        }
    }
    pub fn sketch_edit(&mut self, id: u32) {
        let Some(d) = self.mm() else { return };
        let Some(i) = d.design.model.steps.iter().position(|s| s.id == id) else { return };
        let Kind::Sketch { sketch } = d.design.model.steps[i].kind.clone() else { return };
        let st = d.design.before(id);
        // Fehlt die Unterlage, bleibt die Skizze wenigstens an ihrer letzten Stelle bearbeitbar.
        let f = st.plane(&sketch.on).ok().or_else(|| d.design.state().sketches.get(&id).map(|s| s.frame)).unwrap_or(Frame::XY);
        let old = d.design.model.clone();
        d.design.model.upto = Some(i);
        d.design.update();
        d.open_sketch(Some(id), f, sketch, old);
    }
    pub fn sketch_done(&mut self, ok: bool) {
        let Some(d) = self.mm() else { return };
        let Mode::Sketch(mut s) = std::mem::take(&mut d.mode) else { return };
        if ok {
            s.settle();
        }
        d.goal = Some(s.back);
        let keep = ok && s.changed() && !(s.id.is_none() && s.sk.is_empty());
        let mut m = s.old.clone();
        let mut id = s.id;
        if keep {
            id = Some(s.store(&mut m));
        }
        d.design.model = m;
        if keep {
            d.design.record(t("Skizze", "Sketch"), s.old);
        }
        d.design.update();
        d.sel = id.filter(|_| ok).map(|i| (Pick::Sketch(i), [0.0; 3])).into_iter().collect();
        d.touch();
        let bad = d.design.errors.iter().filter(|e| e.is_some()).count();
        if keep && s.id.is_some() && bad > 0 {
            self.toast(t("Spätere Schritte passen nicht mehr dazu. In der Zeitleiste sind sie rot markiert.", "Later steps no longer fit. They are marked red in the timeline."));
        }
    }
    /// Umriss der sichtbaren Körper auf der Ebene der offenen Skizze übernehmen.
    pub fn sketch_cut(&mut self) {
        let tol = self.cad.trace;
        let Some(d) = self.mm() else { return };
        let Mode::Sketch(s) = &d.mode else { return };
        let st = d.design.state();
        let loops: Vec<Vec<V2>> = st.bodies.iter().filter(|b| !d.hidden(b.id)).flat_map(|b| outline::cut(&b.solid, &s.frame)).collect();
        let size = st.bodies.iter().fold(0.0, |m: f64, b| b.solid.bounds().size().into_iter().fold(m, f64::max));
        let Mode::Sketch(s) = &mut d.mode else { return };
        let old = s.sk.clone();
        let made = s.sk.add_outline(&loops, if tol > 0.0 { tol } else { outline::fine(size) }, &s.vars);
        if made.is_empty() {
            return self.cad_fail(&Error::NoSection);
        }
        s.mark(old);
        s.fresh();
        s.sel.clear();
        s.tool = CadCmd::DrawSelect;
        let n = |f: fn(&Sk) -> bool| made.iter().filter(|i| s.sk.curves.get(i).is_some_and(|c| f(&c.shape))).count();
        let text = t("Übernommen: {} Linien, {} Bögen, {} Kreise", "Taken over: {} lines, {} arcs, {} circles");
        let text = [n(|s| matches!(s, Sk::Line { .. })), n(|s| matches!(s, Sk::Arc { .. })), n(|s| matches!(s, Sk::Circle { .. }))].iter().fold(text.to_string(), |s, n| s.replacen("{}", &n.to_string(), 1));
        self.toast(text);
    }
    pub fn sketch_cmd(&mut self, c: CadCmd) {
        if c == CadCmd::TakeCut {
            return self.sketch_cut();
        }
        let Some(CadDoc { mode: Mode::Sketch(s), .. }) = self.mm() else { return };
        // Punkte können die Mitten schon vor dem Werkzeug vorgeben.
        let ready = !s.sel.is_empty() && !s.pending();
        s.set_tool(c);
        let done = match c {
            CadCmd::Aux if ready => {
                let v: Vec<Id> = s.sel.iter().copied().filter(|i| s.sk.curves.contains_key(i)).collect();
                s.toggle_aux(&v);
                true
            }
            CadCmd::Flip => ready && s.apply(true),
            c if c.group() == Group::Rule => ready && s.apply(true),
            CadCmd::Offset => {
                s.sel.retain(|i| s.sk.curves.contains_key(i));
                false
            }
            CadCmd::DrawSelect => false,
            c if plans(c) => {
                s.sel.retain(|i| s.sk.curves.contains_key(i) || s.sk.points.contains_key(i));
                false
            }
            CadCmd::Dim if ready && s.dimmable() => false,
            CadCmd::DrawCircle | CadCmd::DrawPolygon | CadCmd::DrawRectMid => {
                let v = std::mem::take(&mut s.sel);
                s.start_at(&v);
                false
            }
            CadCmd::Round | CadCmd::Bevel => {
                for i in std::mem::take(&mut s.sel) {
                    if s.sk.line(i).is_some() || SketchEdit::meet(&s.sk, i).is_some() {
                        s.corner(Some(i));
                    }
                }
                false
            }
            _ => {
                s.sel.clear();
                false
            }
        };
        if done {
            s.tool = CadCmd::DrawSelect;
        }
        self.sketch_tell();
    }
    /// Meldungen der Skizze anzeigen.
    fn sketch_tell(&mut self) {
        let Some(CadDoc { mode: Mode::Sketch(s), .. }) = self.mm() else { return };
        let (e, n) = (s.fail.take(), s.note.take());
        if let Some(e) = e {
            self.toast(msg(e.message(de())));
        }
        if let Some(n) = n {
            self.toast(n);
        }
    }
    /// Tippen beim Zeichnen: Zahlen landen in den Maßfeldern statt bei den Tasten.
    pub fn sketch_typed(&mut self, e: &Event) -> bool {
        let Some(CadDoc { mode: Mode::Sketch(s), .. }) = self.mm() else { return false };
        if s.edit.is_some() {
            return false;
        }
        if s.tool == CadCmd::Flip && matches!(e, Event::Key { key: Key::Enter, pressed: true, .. }) {
            if s.apply(true) {
                s.tool = CadCmd::DrawSelect;
            }
            return true;
        }
        if let (Event::Key { key: Key::A, pressed, modifiers, .. }, true) = (e, s.typed.iter().all(String::is_empty) && (s.bend || s.can_bend())) {
            if !modifiers.command {
                s.bend ^= *pressed;
                return true;
            }
        }
        let n = s.fields().len();
        if n == 0 {
            return false;
        }
        let i = s.field.min(n - 1);
        let open = !s.typed[i].is_empty();
        let own = s.typed.clone();
        let used = match e {
            Event::Paste(x) => {
                let x = x.trim();
                let ok = !x.is_empty() && x.len() < 40 && Num(x.into()).get(&s.vars).is_ok();
                if ok {
                    s.typed[i] = x.into();
                }
                ok
            }
            Event::Text(x) => {
                let ok = x.chars().all(|c| c.is_ascii_digit() || ".,-(".contains(c) || (open && !c.is_control() && c != ' '));
                if ok {
                    s.typed[i].push_str(x);
                }
                ok
            }
            Event::Key { key: Key::Tab, pressed: true, modifiers, .. } => {
                s.field = (i + if modifiers.shift { n - 1 } else { 1 }) % n;
                true
            }
            Event::Key { key: Key::Backspace, pressed: true, .. } if open => {
                s.typed[i].pop();
                true
            }
            // Buchstaben gehören zur Formel, sobald etwas im Feld steht.
            Event::Key { key, modifiers, .. } if !modifiers.command => {
                let c = key.symbol_or_name();
                c.len() == 1 && (c.chars().all(|c| c.is_ascii_digit()) || open)
            }
            _ => false,
        };
        if s.tool == CadCmd::Shift && s.typed != own {
            s.plan.d[i] = if s.typed[i].is_empty() { "0".into() } else { Num(s.typed[i].clone()) };
        }
        used
    }

    /// Bedienung und Zeichnung der offenen Skizze über dem Modell.
    pub fn sketch_view(&mut self, ui: &mut Ui, resp: &Response, eye: &Eye, moving: bool) {
        let k = tk();
        let Some(d) = self.mm() else { return };
        let state = d.design.state();
        let cube = Rect::from_min_size(pos2(eye.r.max.x - 112.0, eye.r.min.y + 12.0), Vec2::splat(100.0));
        let project_hit = match (&d.mode, resp.hover_pos()) {
            (Mode::Sketch(s), Some(p)) if s.tool == CadCmd::Project && !moving => hits(d, &state, eye, p).into_iter().find(|h| adapt(&h.0, Want::Edge, &state).is_some()).map(|h| h.0),
            _ => None,
        };
        let Mode::Sketch(s) = &mut d.mode else { return };
        let mouse = resp.interact_pointer_pos().or(resp.hover_pos()).filter(|p| !cube.contains(*p));
        let (more, free) = ui.input(|i| (i.modifiers.shift, i.modifiers.command));
        let select = s.tool == CadCmd::DrawSelect;
        let picks = !select && s.needs() == 0;
        let label = mouse.filter(|_| select || s.tool == CadCmd::Dim).and_then(|m| s.labels.iter().rev().find(|l| l.1.contains(m)).map(|l| l.0));
        let axes = matches!(s.tool, CadCmd::Dim | CadCmd::Flip) || s.tool.group() == Group::Rule;
        let live = !moving && !mouse::taken(ui.ctx(), mouse::Place::Model);
        // Der Klick, der das Rechtsklick-Menü schließt, soll nichts zeichnen.
        let quiet = std::mem::take(&mut s.menu);
        // Über einem Eingabefeld bleibt die Form stehen, ein Klick wählt das Feld.
        let field = mouse.filter(|_| live && s.drag.is_none()).and_then(|m| s.box_at(m, eye));
        // Während eine Form entsteht, gehört der Klick der Form.
        let size = mouse.filter(|_| live && label.is_none() && s.drag.is_none() && (select || s.needs() > 0 && s.pts.is_empty())).and_then(|m| s.size_at(m));

        // Ziehen
        if resp.drag_started_by(PointerButton::Primary) && live && size.is_none() && !quiet {
            if let Some(from) = ui.input(|i| i.pointer.press_origin()).filter(|p| !cube.contains(*p) && s.box_at(*p, eye).is_none()) {
                let at = eye.on(from, &s.frame).unwrap_or_default();
                let rim = s.collects() && s.on_rim(eye, from);
                // Die nächste Form beginnt, also ist die vorige fertig.
                if s.pin && !s.collects() {
                    s.settle();
                }
                let over = s.labels.iter().rev().find(|l| l.1.contains(from)).map(|l| l.0);
                s.drag = if s.tool == CadCmd::Trim {
                    s.mark(s.sk.clone());
                    Some(Drag::Cut(at))
                } else if rim {
                    // Der Rand gibt die Größe vor, getippte Werte gelten nicht mehr.
                    s.pin = false;
                    s.typed = Default::default();
                    Some(Drag::Draw(from))
                } else if s.collects() {
                    Some(Drag::Spot(from))
                } else if s.needs() > 0 && !s.soft() {
                    // Vom Ende der letzten Linie weggezogen entsteht ein Bogen.
                    let end = s.pts.last().and_then(|p| eye.to(s.frame.at(p.p)));
                    if s.can_bend() && end.is_some_and(|q| q.distance(from) < 10.0) {
                        s.bend = true;
                    }
                    if s.pts.is_empty() {
                        if let Some(p) = s.snap(eye, from, &[], None, free) {
                            s.click(p, None);
                        }
                    }
                    Some(Drag::Draw(from))
                } else if s.tool == CadCmd::Shift {
                    s.grab(eye, from)
                } else if !select {
                    None
                } else if let Some((i, Some(Rule::Dim { at: spot, .. }))) = over.map(|i| (i, s.sk.rules.get(&i))) {
                    let off = sub2(*spot, at);
                    s.mark(s.sk.clone());
                    Some(Drag::Label(i, off))
                } else {
                    match s.hit(eye, from, &[], false) {
                        Some(i) if i != ORIGIN => {
                            s.mark(s.sk.clone());
                            let line = matches!(s.sk.curves.get(&i).map(|c| &c.shape), Some(Sk::Circle { .. }));
                            if line {
                                Some(Drag::Radius(i))
                            } else {
                                // Gehört der Punkt zu einer Auswahl, bewegt sich alles gemeinsam.
                                let ids = if s.sel.contains(&i) { s.sel.clone() } else { vec![i] };
                                let mut v: Vec<Id> = ids.iter().flat_map(|i| if s.sk.points.contains_key(i) { vec![*i] } else { s.sk.curve_points(*i) }).filter(|i| *i != ORIGIN).collect();
                                v.sort_unstable();
                                v.dedup();
                                Some(Drag::Points(v.into_iter().map(|i| (i, s.sk.pt(i))).collect(), at, (ids.len() == 1).then_some(i)))
                            }
                        }
                        _ => Some(Drag::Box(from)),
                    }
                };
            }
        }
        if let (Some(m), Some(drag)) = (mouse, &s.drag) {
            let at = eye.on(m, &s.frame);
            match drag {
                Drag::Points(v, from, one) => {
                    // Der Punkt, der dem Griff am nächsten liegt, rastet ein, alles andere folgt ihm.
                    let ids: Vec<Id> = v.iter().map(|x| x.0).collect();
                    let lead = v.iter().min_by(|a, b| dist2(a.1, *from).total_cmp(&dist2(b.1, *from))).copied();
                    let skip = if v.len() == 1 { [&ids[..], &s.sk.curves.keys().copied().collect::<Vec<_>>()].concat() } else { s.own(&ids) };
                    let goal = lead.zip(at).and_then(|((_, p), at)| {
                        let aim = if v.len() == 1 { Some(m) } else { eye.to(s.frame.at(add2(p, sub2(at, *from)))) };
                        s.snap(eye, aim?, &skip, None, free).map(|q| (q, sub2(q.p, p)))
                    });
                    let to = goal.map(|(_, d)| v.iter().map(|(i, p)| (*i, add2(*p, d))).collect::<Vec<_>>());
                    s.aid = goal.map(|g| g.0);
                    if let Some(to) = to {
                        // Immer vom Anfang aus gerechnet, damit der Rückweg wieder zur alten Form führt.
                        let grown = one.zip(goal).zip(s.undo.last()).and_then(|((i, g), old)| old.pull(i, *from, g.1, &s.vars));
                        match grown {
                            Some(k) => s.sk = k,
                            None => _ = s.sk.drag(&to, &s.vars),
                        }
                        s.regions = s.sk.regions();
                    }
                }
                Drag::Radius(c) => {
                    if let (Some(at), Some((o, _))) = (at, s.sk.round(*c)) {
                        let g = nice(eye.px() * 5.0);
                        let c = *c;
                        let r = ((dist2(at, o) / g).round() * g).max(g);
                        match s.undo.last().and_then(|old| old.pull_radius(c, r, &s.vars)) {
                            Some(k) => s.sk = k,
                            None => _ = s.sk.drag_radius(c, r, &s.vars),
                        }
                        s.regions = s.sk.regions();
                    }
                }
                Drag::Plan(g, from, d, w) => {
                    let g = (*g, *from, *d, *w);
                    s.pull(eye, m, g, free);
                }
                Drag::Spot(from) => {
                    let from = *from;
                    if m.distance(from) > 14.0 {
                        s.settle();
                        if let Some(p) = s.snap(eye, from, &[], None, free) {
                            s.click(p, None);
                        }
                        s.drag = Some(Drag::Draw(from));
                    }
                }
                Drag::Cut(last) => {
                    let last = *last;
                    if let Some(p) = at.filter(|p| dist2(*p, last) > eye.px() * 2.0) {
                        if s.sk.trim_path(&[last, p]) > 0 {
                            s.fresh();
                        }
                        s.drag = Some(Drag::Cut(p));
                    }
                }
                Drag::Label(i, off) => {
                    if let (Some(p), Some(Rule::Dim { at, .. })) = (at, s.sk.rules.get_mut(i)) {
                        *at = add2(p, *off);
                    }
                }
                _ => {}
            }
        }
        if resp.drag_stopped_by(PointerButton::Primary) {
            s.aid = None;
            match s.drag.take() {
                Some(Drag::Points(v, _, _)) => {
                    // Auf einem anderen Punkt losgelassen: beide gehören jetzt zusammen.
                    if let ([(i, _)], Some(m)) = (v.as_slice(), mouse) {
                        if let Some(j) = s.hit(eye, m, &[*i], false).filter(|j| s.sk.points.contains_key(j) && !free) {
                            let _ = s.sk.constrain(Rule::Same(*i, j), &s.vars);
                        }
                    }
                    s.fresh();
                }
                Some(Drag::Radius(_) | Drag::Label(..)) => s.fresh(),
                Some(Drag::Cut(_)) => {
                    // Nichts getroffen, nichts rückgängig zu machen.
                    if s.undo.last() == Some(&s.sk) {
                        s.undo.pop();
                    }
                    let vars = s.vars.clone();
                    let _ = s.sk.solve(&vars);
                    s.fresh();
                }
                Some(Drag::Box(a)) => {
                    if let Some(m) = mouse {
                        let r = Rect::from_two_pos(a, m);
                        // Nach rechts aufgezogen zählt nur, was ganz darin liegt.
                        let whole = m.x >= a.x;
                        let v: Vec<Id> = s
                            .sk
                            .curves
                            .keys()
                            .copied()
                            .filter(|i| {
                                let l = s.seen(*i, eye).concat();
                                if whole { !l.is_empty() && l.iter().all(|p| r.contains(*p)) } else { l.windows(2).any(|w| crosses(r, w[0], w[1])) }
                            })
                            .collect();
                        if !more {
                            s.sel.clear();
                        }
                        v.into_iter().for_each(|i| if !s.sel.contains(&i) { s.sel.push(i) });
                    }
                }
                Some(Drag::Draw(a)) => {
                    if let Some(m) = mouse.filter(|m| m.distance(a) > 8.0 && !s.pts.is_empty()) {
                        let from = s.pts.last().map(|p| p.p);
                        if let Some(p) = s.snap(eye, m, &[], from, free) {
                            s.hold(p);
                        }
                    } else if s.collects() {
                        // Nur gewackelt: Es bleibt bei der angeklickten Mitte.
                        s.seat();
                    }
                }
                Some(Drag::Spot(a)) => {
                    if let Some(p) = s.snap(eye, a, &[], None, free) {
                        s.gather(p, true);
                    }
                }
                Some(Drag::Plan(..)) | None => {}
            }
        }

        // Zeiger und Klick
        let held = s.collects() && !matches!(s.drag, Some(Drag::Draw(_)));
        let from = s.pts.last().map(|p| p.p).filter(|_| !held);
        let cur = mouse.filter(|_| live).and_then(|m| if picks { eye.on(m, &s.frame).map(|p| Snap { p, ..Default::default() }) } else { s.snap(eye, m, &[], from, free) });
        // Verlässt die Maus die Ansicht oder steht sie auf einem Feld, bleibt die Form, wie sie ist.
        s.next = cur.filter(|_| held && field.is_none());
        if held {
            // Die Größe steht fest, der Zeiger sucht die nächste Mitte.
            if s.cur.is_none() {
                s.seat();
            }
            if let Some(c) = s.next {
                s.touched(&c);
            }
        } else if !(s.pin || field.is_some() || cur.is_none() && s.keeps()) {
            s.cur = cur;
            if let Some(c) = cur.filter(|_| s.needs() > 0) {
                s.touched(&c);
            }
        }
        s.hover = mouse.filter(|_| live && s.drag.is_none() && label.is_none() && (select || picks)).and_then(|m| s.hit(eye, m, &[], axes));
        if plans(s.tool) {
            // Die Drehmitte darf an Punkten einrasten.
            s.cur = mouse.filter(|_| live).and_then(|m| s.snap(eye, m, &[], None, free));
            s.hover = s.hover.filter(|i| s.sel.is_empty() || s.sk.curves.contains_key(i));
        }
        if matches!(s.tool, CadCmd::Trim | CadCmd::Extend | CadCmd::Break | CadCmd::Aux) {
            // Diese Werkzeuge meinen immer die Kurve, nicht ihren Endpunkt.
            let pts: Vec<Id> = s.sk.points.keys().copied().collect();
            s.hover = mouse.filter(|_| live).and_then(|m| s.hit(eye, m, &pts, false));
        }
        if size.is_some() {
            (s.cur, s.hover) = (None, size.and_then(|i| s.sizes[i].curve));
            ui.ctx().set_cursor_icon(CursorIcon::Text);
        } else if resp.contains_pointer() && live && !select {
            ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
        }
        if field.is_some() {
            s.hover = None;
            ui.ctx().set_cursor_icon(CursorIcon::Text);
        }
        let open = s.edit.is_some();
        let tapped = resp.clicked_by(PointerButton::Primary) && live;
        if quiet {
            // Nichts tun.
        } else if let (Some(i), true) = (field, tapped) {
            s.field = i;
        } else if tapped && s.pin && !open && !s.collects() {
            s.settle();
        } else if let (Some(i), true) = (size, resp.clicked_by(PointerButton::Primary) && !open) {
            s.size_edit(i);
        } else if s.collects() && resp.double_clicked_by(PointerButton::Primary) {
            s.enter(true);
        } else if let (Some(m), true) = (mouse, resp.double_clicked_by(PointerButton::Primary)) {
            match (label, s.tool) {
                (Some(i), _) => {
                    if let Some(Rule::Dim { value, driven: false, .. }) = s.sk.rules.get(&i) {
                        s.edit = Some((Of::Rule(i), value.0.clone(), true));
                    }
                }
                (_, CadCmd::DrawLine) => s.reset(),
                (_, CadCmd::DrawSpline | CadCmd::DrawHandles | CadCmd::DrawControl) => s.finish_spline(false),
                (_, CadCmd::DrawSelect) => {
                    if let Some(c) = s.hit(eye, m, &[], false).filter(|c| s.sk.curves.contains_key(c)) {
                        s.sel = s.sk.chain(c);
                    }
                }
                _ => {}
            }
        } else if resp.clicked_by(PointerButton::Primary) && live && mouse.is_some() && !open {
            if select {
                let hit = label.or(s.hover);
                if !more && !free {
                    s.sel.clear();
                }
                if let Some(i) = hit {
                    flip(&mut s.sel, i);
                }
            } else if let (CadCmd::Project, Some(p)) = (s.tool, &project_hit) {
                let (b, list) = match p {
                    Pick::Edge(b, e) => (*b, vec![*e]),
                    Pick::Face(b, f) => (*b, state.body(*b).map_or(vec![], |x| x.solid.edges().iter().enumerate().filter(|e| e.1.faces.contains(f) && !e.1.smooth).map(|e| e.0).collect())),
                    _ => (Default::default(), vec![]),
                };
                if let Ok(body) = state.body(b) {
                    let f = s.frame;
                    s.change(|k, _| {
                        for e in list {
                            let (p, closed, arc) = project(&body.solid, e, &f);
                            if p.len() > 1 {
                                k.add(Sk::Fixed { p, closed, arc, link: Some(EdgeRef::to(b, &body.solid, &body.solid.edges()[e])) });
                            }
                        }
                        Ok(())
                    });
                }
            } else if let (Some(i), CadCmd::Dim, true) = (label, s.tool, s.sel.is_empty()) {
                if let Some(Rule::Dim { value, driven: false, .. }) = s.sk.rules.get(&i) {
                    s.edit = Some((Of::Rule(i), value.0.clone(), true));
                }
            } else if let Some(c) = if s.collects() { s.next } else { s.cur } {
                let h = s.hover;
                if !s.gather(c, more) {
                    s.click(c, h);
                }
            }
        }

        // Zeichnen
        let p = ui.painter().with_clip_rect(eye.r);
        for r in &s.regions {
            fill_region(&p, eye, &s.frame, r, k.accent.gamma_multiply(0.13));
        }
        let loose = k.accent;
        let done = k.text;
        for (i, c) in &s.sk.curves {
            let hot = s.sel.contains(i);
            let over = s.hover == Some(*i);
            let col = if hot || over { k.accent2 } else if matches!(c.shape, Sk::Fixed { .. }) { WARM } else if s.free.fixed.contains(i) { done } else { loose };
            let w: f32 = if hot { 3.0 } else if over { 2.6 } else { 1.8 };
            for l in s.seen(*i, eye) {
                if c.aux {
                    p.extend(Shape::dashed_line(&l, Stroke::new(w.min(2.2) - 0.4, col.gamma_multiply(0.8)), 7.0, 4.0));
                } else {
                    p.add(Shape::line(l, Stroke::new(w, col)));
                }
            }
        }
        s.frames(&p, eye);
        for (i, q) in &s.sk.points {
            let Some(q) = eye.to(s.frame.at(*q)) else { continue };
            let hot = s.sel.contains(i) || s.hover == Some(*i);
            let c = if hot { k.accent2 } else if s.free.fixed.contains(i) { done } else { loose };
            if *i == ORIGIN {
                p.circle_stroke(q, 5.0, Stroke::new(1.5, c));
            }
            p.circle(q, if hot { 4.5 } else { 3.0 }, if s.free.fixed.contains(i) || hot { c } else { k.panel }, Stroke::new(1.4, c));
        }
        s.marks(&p, eye);
        s.show_sizes(&p, eye, size);
        s.boxes = s.preview(&p, eye);
        s.gizmo_ui(&p, eye, mouse.filter(|_| live));
        if let (Some(Drag::Box(a)), Some(m)) = (&s.drag, mouse) {
            p.rect(Rect::from_two_pos(*a, m), 0.0, k.accent.gamma_multiply(0.12), Stroke::new(1.0, k.accent), StrokeKind::Inside);
        }
        if let Some(Pick::Edge(b, e)) = &project_hit {
            if let Ok(b) = state.body(*b) {
                let l: Vec<Pos2> = b.solid.edge_pts(&b.solid.edges()[*e]).iter().filter_map(|q| eye.to(*q)).collect();
                p.add(Shape::line(l, Stroke::new(3.0, k.accent2)));
            }
        }
        if let Some((i, text, first)) = &mut s.edit {
            let i = *i;
            let at = match i {
                Of::Rule(i) => s.labels.iter().find(|l| l.0 == i).map(|l| l.1.center()),
                Of::Size(g) => s.sizes.iter().find(|x| x.gauge == g).map(|x| x.rect.center()),
            };
            let at = at.unwrap_or(eye.r.center()).clamp(eye.r.min + vec2(56.0, 20.0), eye.r.max - vec2(56.0, 20.0));
            let mut end = None;
            let gauge = match i {
                Of::Rule(i) => if let Some(Rule::Dim { gauge, .. }) = s.sk.rules.get(&i) { Some(*gauge) } else { None },
                Of::Size(g) => Some(g),
            };
            let unit = if let Some(Gauge::Angle(..)) = gauge { "°" } else { "mm" };
            Area::new(eframe::egui::Id::unique("cad-dim").with(format!("{i:?}"))).order(Order::Foreground).fixed_pos(at - vec2(48.0, 14.0)).show(ui.ctx(), |ui| {
                let o = TextEdit::singleline(text).desired_width(84.0).font(FontId::proportional(13.0)).show(ui);
                o.response.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, t("Maß", "Dimension")));
                if std::mem::take(first) {
                    let mut st = o.state;
                    st.cursor.set_char_range(Some(text::CCursorRange::two(text::CCursor::new(0), text::CCursor::new(text.chars().count()))));
                    st.store(ui.ctx(), o.response.id);
                    o.response.request_focus();
                } else if ui.input(|i| i.key_pressed(Key::Escape)) {
                    end = Some(false);
                } else if o.response.lost_focus() {
                    end = Some(true);
                }
                // Die Einheit steht neben dem Feld, getippt wird nur die Zahl.
                let r = o.response.rect;
                let g = ui.painter().layout_no_wrap(unit.into(), FontId::proportional(13.0), k.ok);
                let b = Rect::from_min_size(pos2(r.max.x + 3.0, r.min.y), vec2(g.size().x + 10.0, r.height()));
                ui.painter().rect_filled(b, k.rad(0.6), k.panel2);
                ui.painter().galley(b.center() - g.size() / 2.0, g, k.ok);
            });
            if let Some(ok) = end {
                let text = std::mem::take(text);
                s.edit = None;
                match (i, text.trim().is_empty()) {
                    (Of::Rule(i), false) if ok => s.set_dim(i, &text),
                    (Of::Size(g), empty) if ok => s.set_size(g, if empty { "" } else { &text }),
                    _ => {}
                }
            }
        }
        self.sketch_tell();
    }

    /// Einstellungen rechts neben der Ansicht.
    pub fn sketch_ui(&mut self, ui: &mut Ui) {
        let fonts = pixelflop_core::text::families();
        let k = tk();
        let Some(CadDoc { mode: Mode::Sketch(s), .. }) = self.mm() else { return };
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.label(RichText::new(if s.id.is_some() { t("Skizze bearbeiten", "Edit Sketch") } else { t("Neue Skizze", "New Sketch") }).font(semibold(14.5)));
        let (text, col) = match s.free.dof {
            0 if s.sk.curves.is_empty() => (t("Noch leer", "Still empty").to_string(), k.muted),
            0 => (t("Vollständig bestimmt", "Fully constrained").to_string(), k.ok),
            n => (t("Noch {} Freiheitsgrade", "{} degrees of freedom left").replace("{}", &n.to_string()), k.muted),
        };
        ui.label(RichText::new(text).size(12.0).color(col));
        hint(ui, t("Blau ist noch beweglich. Ein Profil entsteht, wo Linien eine Fläche umschließen.", "Blue can still move. A profile appears where lines enclose an area."));
        crate::widgets::tick(ui, &mut s.opt.grid, t("Am Raster fangen", "Snap to grid"));
        crate::widgets::tick(ui, &mut s.opt.guides, t("Ausrichtungslinien", "Alignment lines"));
        crate::widgets::tick(ui, &mut s.opt.sizes, t("Maße an den Linien", "Sizes on the lines")).on_hover_text(t("Anklicken ändert die Zahl. Diese Maße stehen nur in der Skizze, für Zeichnung und Ausgabe zählt das Werkzeug „Bemaßen“.", "Click a number to change it. These sizes only appear in the sketch, drawings and exports use the Dimension tool."));
        section(ui, s.tool.name());
        match s.tool {
            CadCmd::DrawPolygon => {
                ui.horizontal(|ui| {
                    ui.label(t("Ecken", "Sides"));
                    ui.add(DragValue::new(&mut s.opt.sides).range(3..=64));
                });
                crate::widgets::tick(ui, &mut s.opt.flat, t("Maß über die Seiten statt über die Ecken", "Measure across sides instead of corners"));
            }
            CadCmd::PolygonSide => {
                ui.horizontal(|ui| {
                    ui.label(t("Ecken", "Sides"));
                    ui.add(DragValue::new(&mut s.opt.sides).range(3..=64));
                });
                hint(ui, s.tool.tip());
            }
            c if plans(c) => s.plan_ui(ui),
            CadCmd::Round | CadCmd::Bevel => s.corner_ui(ui),
            CadCmd::DrawText => {
                let o = &mut s.opt;
                text_ui(ui, &mut o.text, &mut o.font, &mut o.high, &mut o.bold, &mut o.italic, fonts);
            }
            _ => hint(ui, s.tool.tip()),
        }
        if s.gathers() {
            let was = s.opt.many;
            crate::widgets::tick(ui, &mut s.opt.many, t("Mehrere Stellen anklicken", "Click several places")).on_hover_text(t("Jeder Klick setzt eine weitere Mitte, alle bekommen dieselbe Größe. Ohne Haken bestimmt der zweite Klick die Größe.", "Each click adds another center, all get the same size. When off, the second click sets the size."));
            if s.opt.many != was {
                s.reset();
            }
            match s.centers() {
                0 if s.opt.many => hint(ui, t("Die gewünschten Stellen nacheinander anklicken, danach die Größe hier eintragen. Ein zweiter Klick nimmt eine Stelle wieder heraus.", "Click the places one after another, then enter the size here. A second click removes a place again.")),
                0 => hint(ui, t("Mehrere vorhandene Punkte anklicken, dann gilt eine Größe für alle.", "Click several existing points, then one size applies to all of them.")),
                n => _ = ui.label(t("{} Mitten gewählt", "{} centers picked").replace("{}", &n.to_string())),
            }
        }
        s.fields_ui(ui);
        if s.sel.len() > 1 && !plans(s.tool) && !s.corners() && s.picked_curves() {
            section(ui, t("Auswahl", "Selection"));
            ui.label(t("{} gewählt", "{} selected").replace("{}", &s.sel.len().to_string()));
            s.sizes_ui(ui);
            let v: Vec<Id> = s.sel.iter().copied().filter(|i| s.sk.curves.contains_key(i)).collect();
            let mut aux = v.iter().all(|i| s.sk.curves[i].aux);
            if crate::widgets::tick(ui, &mut aux, t("Hilfslinie", "Construction Line")).changed() {
                s.toggle_aux(&v);
            }
        }
        if let (&[i], false) = (&s.sel[..], plans(s.tool)) {
            s.dim_ui(ui, i);
            if let Some(Sk::Text { text, font, size, bold, italic, angle, .. }) = s.sk.curves.get(&i).map(|c| c.shape.clone()) {
                section(ui, t("Gewählter Text", "Selected Text"));
                let (mut a, mut b, mut c, mut d, mut e, mut w) = (text, font, size, bold, italic, angle);
                text_ui(ui, &mut a, &mut b, &mut c, &mut d, &mut e, fonts);
                ui.horizontal(|ui| {
                    ui.label(t("Drehung", "Rotation"));
                    ui.add(DragValue::new(&mut w).suffix("°").speed(1.0));
                });
                let old = s.sk.clone();
                if let Some(c0) = s.sk.curves.get_mut(&i) {
                    if let Sk::Text { text, font, size, bold, italic, angle, .. } = &mut c0.shape {
                        (*text, *font, *size, *bold, *italic, *angle) = (a, b, c, d, e, w);
                    }
                }
                if s.sk != old {
                    s.mark(old);
                    let sel = s.sel.clone();
                    s.fresh();
                    s.sel = sel;
                }
            } else if let Some(c) = s.sk.curves.get(&i) {
                section(ui, t("Auswahl", "Selection"));
                let mut aux = c.aux;
                s.sizes_ui(ui);
                if crate::widgets::tick(ui, &mut aux, t("Hilfslinie", "Construction Line")).changed() {
                    s.toggle_aux(&[i]);
                }
                let quiet = s.sk.lengths().into_iter().find(|l| l.0 == i).and_then(|l| s.sk.sized(&l.1)).filter(|r| matches!(s.sk.rules[r], Rule::Dim { quiet: true, .. }));
                if let Some(r) = quiet {
                    if crate::widgets::primary(ui, t("Als Bemaßung übernehmen", "Turn into a dimension")).clicked() {
                        s.change(|k, _| {
                            if let Some(Rule::Dim { quiet, .. }) = k.rules.get_mut(&r) {
                                *quiet = false;
                            }
                            Ok(())
                        });
                    }
                }
                s.soft_ui(ui, i);
            }
        }
    }
}
fn text_ui(ui: &mut Ui, text: &mut String, font: &mut String, size: &mut f64, bold: &mut bool, italic: &mut bool, fonts: &[String]) {
    ui.add(TextEdit::multiline(text).desired_rows(2).desired_width(f32::INFINITY)).widget_info(|| WidgetInfo::labeled(Role::TextInput, true, t("Text", "Text")));
    if let Some(f) = crate::widgets::font_button(ui, "cad-font", font, 190.0, None, fonts) {
        *font = f;
    }
    ui.horizontal(|ui| {
        ui.add(DragValue::new(size).range(0.5..=1000.0).suffix(" mm").speed(0.2));
        crate::widgets::tick(ui, bold, t("Fett", "Bold"));
        crate::widgets::tick(ui, italic, t("Kursiv", "Italic"));
    });
}
impl CadDoc {
    fn open_sketch(&mut self, id: Option<u32>, f: Frame, sk: Sketch, old: Model) {
        let mut g = self.cam;
        g.face(&f);
        let mut b = self.bounds();
        for c in sk.curves.keys() {
            sk.trace(*c).iter().for_each(|p| b.add(f.at(*p)));
        }
        g.fit(&b, 1.4);
        // Die Skizze soll in der Mitte liegen, auch wenn ihre Ebene nicht durch die Körper geht.
        g.target = f.at(f.to2(g.target));
        g.span = g.span.max(60.0);
        let vars = self.design.vars.clone();
        self.mode = Mode::Sketch(Box::new(SketchEdit::new(id, f, sk, old, self.cam, vars)));
        self.goal = Some(g);
        self.sel.clear();
        self.hover = None;
        self.rev += 1;
    }
}

impl SketchEdit {
    /// Maße und Zeichen der Bedingungen.
    fn marks(&mut self, p: &Painter, eye: &Eye) {
        let k = tk();
        let mut out = vec![];
        let to = |q: V2| eye.to(self.frame.at(q));
        let mut many: std::collections::HashMap<Id, usize> = Default::default();
        let hubs = self.sk.hubs();
        for (i, r) in &self.sk.rules {
            let hot = self.sel.contains(i);
            if matches!(r, Rule::Dim { quiet: true, .. }) {
                continue;
            }
            if let Rule::Dim { gauge, value, driven, at, tol, .. } = r {
                let c = if hot { k.accent2 } else { k.muted };
                let st = Stroke::new(1.0, c);
                let line = |a: V2, b: V2| {
                    if let (Some(a), Some(b)) = (to(a), to(b)) {
                        p.line_segment([a, b], st);
                    }
                };
                dim_lines(&self.sk, gauge, *at, &line, eye.px());
                let Some(q) = to(*at) else { continue };
                let v = self.sk.measure(gauge);
                let tol = tol_text(tol);
                let v = if matches!(gauge, Gauge::Angle(..)) { format!("{}°{tol}", num(v)) } else { format!("{}{tol} mm", num(v)) };
                let sign = match gauge {
                    Gauge::Diameter(_) => "⌀",
                    Gauge::Radius(_) => "R",
                    _ => "",
                };
                // Maße aus Formeln sind mit einem Gleichheitszeichen erkennbar.
                let eq = if value.plain().is_none() { "= " } else { "" };
                let mut s = format!("{eq}{sign}{v}");
                if *driven {
                    s = format!("({s})");
                }
                if self.edit.as_ref().is_none_or(|e| e.0 != Of::Rule(*i)) {
                    let r = tag_in(p, q, &s, k.ok);
                    if hot {
                        p.rect_stroke(r, k.rad(0.6), Stroke::new(1.5, k.accent2), StrokeKind::Inside);
                    }
                    out.push((*i, r));
                } else {
                    out.push((*i, Rect::from_center_size(q, vec2(40.0, 20.0))));
                }
                continue;
            }
            let Some(g) = glyph(r) else { continue };
            let host = r.uses()[0];
            let n = many.entry(host).or_default();
            if *n >= 3 {
                continue;
            }
            let base = if self.sk.points.contains_key(&host) {
                to(self.sk.pt(host)).map(|q| q + vec2(12.0, -12.0))
            } else {
                let l = self.sk.trace(host);
                (l.len() > 1).then(|| (lerp2(l[(l.len() - 1) / 2], l[(l.len() - 1) / 2 + 1], 0.5), sub2(l[(l.len() - 1) / 2 + 1], l[(l.len() - 1) / 2]))).and_then(|(m, d)| {
                    let (a, b) = (to(m)?, to(add2(m, unit2(d)))?);
                    let v = (b - a).normalized();
                    // Außen steht das Maß, die Zeichen der Bedingungen rücken nach innen.
                    Some(a + self.outward(host, &hubs, eye).map_or(vec2(-v.y, v.x), |n| -n) * 13.0)
                })
            };
            let Some(q) = base else { continue };
            let r = Rect::from_center_size(q + vec2(*n as f32 * 16.0, 0.0), Vec2::splat(14.0));
            *n += 1;
            p.rect_filled(r, 3.0, k.panel2.gamma_multiply(0.85));
            icons::paint(p, r.shrink(1.0), g, if hot { k.accent2 } else { k.muted });
            out.push((*i, r));
        }
        self.labels = out;
    }
    /// Angefangene Form, Fangpunkt und Maßfelder am Zeiger.
    fn preview(&self, p: &Painter, eye: &Eye) -> Vec<(Rect, bool)> {
        let k = tk();
        let to = |q: V2| eye.to(self.frame.at(q));
        let show = |sk: &Sketch, ids: &[Id]| {
            for i in ids {
                for l in sk.strokes(*i) {
                    p.add(Shape::line(l.iter().filter_map(|q| to(*q)).collect(), Stroke::new(1.8, k.accent2)));
                }
            }
        };
        for (to_, q) in &self.touch {
            // Ein kleines Kreuz zeigt, von wo Hilfslinien ausgehen.
            if let Some(q) = to(self.touch_at(to_, *q)).filter(|_| self.needs() > 0 && self.opt.guides) {
                p.line_segment([q - vec2(4.0, 0.0), q + vec2(4.0, 0.0)], Stroke::new(1.4, WARM));
                p.line_segment([q - vec2(0.0, 4.0), q + vec2(0.0, 4.0)], Stroke::new(1.4, WARM));
            }
        }
        if let Some(a) = &self.aid {
            self.guide_lines(p, eye, a);
        }
        let raw = match self.cur {
            Some(c) => c,
            None if plans(self.tool) || self.corners() => Snap::default(),
            None => return vec![],
        };
        let c = self.aim(raw);
        let n = self.needs();
        if n > 0 {
            let spot = self.next.unwrap_or(raw);
            if let (Some(q), true) = (to(spot.p), spot.to != To::Free) {
                match spot.to {
                    To::Cross(..) => {
                        p.circle_stroke(q, 7.0, Stroke::new(1.6, WARM));
                        p.line_segment([q - vec2(5.0, 5.0), q + vec2(5.0, 5.0)], Stroke::new(1.6, WARM));
                        p.line_segment([q + vec2(-5.0, 5.0), q + vec2(5.0, -5.0)], Stroke::new(1.6, WARM));
                    }
                    To::Mid(_) => _ = p.add(Shape::closed_line(vec![q + vec2(0.0, -7.0), q + vec2(7.0, 5.0), q + vec2(-7.0, 5.0)], Stroke::new(1.6, WARM))),
                    To::Curve(_) => {
                        p.line_segment([q - vec2(5.0, 5.0), q + vec2(5.0, 5.0)], Stroke::new(1.6, WARM));
                        p.line_segment([q + vec2(-5.0, 5.0), q + vec2(5.0, -5.0)], Stroke::new(1.6, WARM));
                    }
                    _ => _ = p.rect_stroke(Rect::from_center_size(q, Vec2::splat(13.0)), 0.0, Stroke::new(1.6, WARM), StrokeKind::Middle),
                }
            }
            if self.next.is_some() || self.val(0).or(self.val(1)).is_none() && !self.pin {
                self.guide_lines(p, eye, &spot);
            }
            let mut pts = self.pts.clone();
            pts.push(c);
            if !self.pts.is_empty() || n == 1 {
                let mut sk = self.sk.clone();
                match self.build(&mut sk, &pts) {
                    Ok((ids, _)) if pts.len() == n || self.soft() => show(&sk, &ids),
                    _ => {
                        let l: Vec<Pos2> = pts.iter().filter_map(|s| to(s.p)).collect();
                        p.add(Shape::line(l, Stroke::new(1.2, k.accent2)));
                    }
                }
            }
            for q in self.pts.iter().chain(&self.more) {
                if let Some(q) = to(q.p) {
                    p.circle_filled(q, 3.5, k.accent2);
                }
            }
            if let (Some(h), Some(a), Some(b)) = (c.flat, self.pts.last().and_then(|a| to(a.p)), to(c.p)) {
                icons::paint(p, Rect::from_center_size(a.lerp(b, 0.5) + vec2(12.0, 12.0), Vec2::splat(13.0)), if h { Icon::Minus } else { Icon::CadVert }, WARM);
            }
        }
        if plans(self.tool) && !self.sel.is_empty() {
            if let Ok((sk, ids)) = self.plan_try() {
                show(&sk, &ids);
            }
            let o = self.plan.o.unwrap_or(if self.tool == CadCmd::RingCopy { [0.0; 2] } else { self.sk.middle(&self.sel) });
            if let (Some(q), true) = (to(o), self.tool != CadCmd::GridCopy) {
                p.circle_stroke(q, 6.0, Stroke::new(1.6, WARM));
                p.circle_filled(q, 1.8, WARM);
            }
        }
        if self.corners() && !self.sel.is_empty() {
            for i in &self.sel {
                if let Some(q) = self.sk.points.get(i).and_then(|q| to(*q)) {
                    p.circle_stroke(q, 7.0, Stroke::new(1.6, WARM));
                }
            }
            if let Ok((sk, ids)) = self.corner_try() {
                show(&sk, &ids);
            }
        }
        if self.tool == CadCmd::Offset && !self.sel.is_empty() {
            if let Some((sk, ids)) = self.offset_try(c.p) {
                show(&sk, &ids);
            }
        }
        if self.tool == CadCmd::Dim && !self.sel.is_empty() {
            if let Some(g) = self.gauge(c.p) {
                let line = |a: V2, b: V2| {
                    if let (Some(a), Some(b)) = (to(a), to(b)) {
                        p.line_segment([a, b], Stroke::new(1.0, k.accent2));
                    }
                };
                dim_lines(&self.sk, &g, c.p, &line, eye.px());
                if let Some(q) = to(c.p) {
                    tag_in(p, q, &sizes::text(&self.sk, &g), k.ok);
                }
            }
        }
        // Werte neben dem Zeiger
        let f = self.fields();
        let (Some(q), false) = (to(raw.p), f.is_empty()) else { return vec![] };
        if self.tool == CadCmd::Offset && self.sel.is_empty() || self.corners() && self.sel.is_empty() && self.cur.is_none() {
            return vec![];
        }
        let mut out = vec![];
        for (i, name) in f.iter().enumerate() {
            let on = i == self.field.min(f.len() - 1);
            let mut v = if self.typed[i].is_empty() { num((self.live(i, &c) * 100.0).round() / 100.0) } else { self.typed[i].clone() };
            // Eine getippte Formel oder eigene Einheit bleibt, wie sie ist.
            if v.ends_with(|c: char| c.is_ascii_digit()) {
                v += match self.unit(name) {
                    "mm" => " mm",
                    u => u,
                };
            }
            let mut job = text::LayoutJob::simple_singleline(format!("{name}  "), FontId::proportional(12.0), k.muted);
            // Im aktiven Feld ist der Wert markiert, bis getippt wird: Die erste Ziffer ersetzt ihn.
            let fresh = self.typed[i].is_empty();
            let mut style = TextFormat::simple(FontId::proportional(13.0), if fresh { k.ok } else { k.text });
            if on && fresh {
                (style.background, style.color) = (k.accent.gamma_multiply(0.45), k.text);
            }
            job.append(&v, 0.0, style);
            let g = p.layout_job(job);
            let size = g.size() + vec2(14.0, 8.0);
            let spot = self.field_spot(i, c.p, eye);
            let r = match spot {
                Some(m) => Rect::from_center_size(m, size),
                None => Rect::from_min_size(q + vec2(18.0, 16.0 + i as f32 * 25.0), size),
            };
            p.rect(r, k.rad(0.6), k.panel2.gamma_multiply(0.95), Stroke::new(if on { 1.6 } else { 1.0 }, if on { k.accent } else { k.border2 }), StrokeKind::Inside);
            p.galley(r.min + vec2(7.0, 4.0), g, k.text);
            if on && !fresh {
                // Schreibmarke hinter dem Getippten, vor der Einheit.
                let part = |s: &str, n: f32| p.layout_no_wrap(s.into(), FontId::proportional(n), k.text).size().x;
                let x = r.min.x + 7.0 + part(&format!("{name}  "), 12.0) + part(&self.typed[i], 13.0) + 0.5;
                p.vline(x, r.y_range().shrink(4.0), Stroke::new(1.4, k.accent2));
            }
            out.push((r, spot.is_some()));
        }
        out
    }
    /// Wert eines Felds, solange nichts getippt ist.
    fn live(&self, i: usize, c: &Snap) -> f64 {
        use CadCmd::*;
        let last = self.pts.last().map(|p| p.p).unwrap_or(c.p);
        let d = sub2(c.p, last);
        match (self.tool, i) {
            (Round | Bevel, _) => self.opt.size.get(&self.vars).unwrap_or(0.0),
            (Shift, i) => self.plan.d[i].get(&self.vars).unwrap_or(0.0),
            (Offset, _) => self.sel.iter().map(|x| self.sk.near(*x, c.p)).fold(f64::INFINITY, f64::min).min(1e6),
            (DrawRect, i) => d[i].abs(),
            (DrawRectMid, i) => d[i].abs() * 2.0,
            (DrawCircle | DrawPolygon, _) => len2(d) * 2.0,
            (DrawRect3 | DrawSlot | DrawEllipse, _) if self.pts.len() == 2 => {
                let h = cross2(unit2(sub2(last, self.pts[0].p)), sub2(c.p, self.pts[0].p)).abs();
                if self.tool == DrawRect3 { h } else { h * 2.0 }
            }
            (CircleTan2, _) if self.pts.len() > 1 => {
                let l = |i: usize| if let To::Curve(c) = self.pts[i].to { self.sk.line(c) } else { None };
                l(0).zip(l(1)).and_then(|(a, b)| pixelflop_cad::draw::circle_lines2(a, b, c.p, None)).map_or(0.0, |x| x.1 * 2.0)
            }
            (SlotArc, _) if self.pts.len() == 3 => (dist2(c.p, self.pts[0].p) - dist2(self.pts[1].p, self.pts[0].p)).abs() * 2.0,
            (DrawConic, _) if self.pts.len() == 3 => {
                let m = lerp2(self.pts[0].p, self.pts[1].p, 0.5);
                let e = sub2(self.pts[2].p, m);
                (dot2(sub2(c.p, m), e) / dot2(e, e).max(1e-12)).clamp(0.05, 0.95)
            }
            (_, 1) => angle2(d).to_degrees(),
            _ => len2(d),
        }
    }
    /// Fensterpunkt einer Skizzenstelle, für Tests.
    pub fn spot(&self, app: &App, p: V2) -> Option<Pos2> {
        super::view::screen(app, self.frame.at(p))
    }
}
/// Maßlinien und Hilfslinien eines Maßes.
fn dim_lines(s: &Sketch, g: &Gauge, at: V2, line: &dyn Fn(V2, V2), px: f64) {
    let tick = px * 5.0;
    // Maßlinie in Richtung `u` durch die Maßzahl, mit Loten zu den beiden Punkten.
    let along = |a: V2, b: V2, u: V2| {
        let n = perp(u);
        let foot = |p: V2| add2(p, mul2(n, dot2(sub2(at, p), n)));
        let (p, q) = (foot(a), foot(b));
        line(a, p);
        line(b, q);
        line(p, q);
        let t = dot2(sub2(at, p), u);
        let l = dot2(sub2(q, p), u);
        if t < 0.0_f64.min(l) || t > 0.0_f64.max(l) {
            line(if (t - l).abs() < t.abs() { q } else { p }, at);
        }
        for (e, k) in [(p, 1.0), (q, -1.0)] {
            let d = mul2(unit2(sub2(q, p)), k * tick);
            line(e, add2(add2(e, d), mul2(n, tick * 0.45)));
            line(e, sub2(add2(e, d), mul2(n, tick * 0.45)));
        }
    };
    match *g {
        Gauge::Dist(a, b) => along(s.pt(a), s.pt(b), unit2(sub2(s.pt(b), s.pt(a)))),
        Gauge::DistX(a, b) => along(s.pt(a), s.pt(b), [1.0, 0.0]),
        Gauge::DistY(a, b) => along(s.pt(a), s.pt(b), [0.0, 1.0]),
        Gauge::ToLine(p, l) => {
            if let Some((a, b)) = s.line(l) {
                let u = unit2(sub2(b, a));
                let q = add2(a, mul2(u, dot2(sub2(s.pt(p), a), u)));
                if dist2(q, s.pt(p)) > 1e-9 {
                    along(s.pt(p), q, unit2(sub2(q, s.pt(p))));
                }
            }
        }
        Gauge::Radius(c) | Gauge::Diameter(c) => {
            if let Some((m, r)) = s.round(c) {
                let u = unit2(sub2(at, m));
                let e = add2(m, mul2(u, r));
                line(if matches!(g, Gauge::Diameter(_)) { sub2(m, mul2(u, r)) } else { m }, if dist2(at, m) > r { at } else { e });
            }
        }
        Gauge::Angle(l, m, _) => {
            if let (Some(l), Some(m)) = (s.line(l), s.line(m)) {
                let Some(o) = line_line(l, m) else { return };
                let r = dist2(at, o);
                let w = angle2(sub2(at, o));
                // Die beiden Schenkel, zwischen denen die Zahl steht.
                let dirs: Vec<f64> = [l, m].iter().map(|x| angle2(sub2(x.1, x.0))).flat_map(|a| [a, a + math::PI]).collect();
                let turn = |a: f64| (a - w).rem_euclid(math::TAU);
                let up = dirs.iter().map(|a| turn(*a)).fold(f64::INFINITY, f64::min);
                let down = dirs.iter().map(|a| math::TAU - turn(*a)).fold(f64::INFINITY, f64::min);
                let n = 24;
                let v: Vec<V2> = (0..=n).map(|i| polar(o, r, w - down + (up + down) * i as f64 / n as f64)).collect();
                v.windows(2).for_each(|q| line(q[0], q[1]));
            }
        }
    }
}
/// Berührt eine Strecke das Rechteck?
pub fn crosses(r: Rect, a: Pos2, b: Pos2) -> bool {
    if r.contains(a) || r.contains(b) {
        return true;
    }
    let side = |p: Pos2, q: Pos2, x: Pos2| (q.x - p.x) * (x.y - p.y) - (q.y - p.y) * (x.x - p.x);
    let cut = |p: Pos2, q: Pos2| side(a, b, p) * side(a, b, q) <= 0.0 && side(p, q, a) * side(p, q, b) <= 0.0;
    cut(r.left_top(), r.right_bottom()) || cut(r.right_top(), r.left_bottom())
}
