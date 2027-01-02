//! Eigene Anordnung der Werkzeugleiste: Werkzeuge lassen sich im Aufklappmenü sortieren,
//! in die Leiste ziehen und dort umstellen. Gesichert wird sie je Gruppe in den Einstellungen.

use super::cmd::{CadCmd, Group, MAIN};
use super::form;
use super::looks::CadAsk;
use super::menu::{self, Entry, Job};
use crate::app::App;
use crate::dialogs::Dialog;
use crate::lang::t;
use crate::more::Ask;
use crate::theme::{semibold, tk};
use eframe::egui::*;
use pixelflop_cad::expr::Num;
use pixelflop_cad::model::Kind;
use pixelflop_cad::solid::Op;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Werkzeuge stehen mit ihrem Namen aus dem Programm, unbekannte werden übergangen.
#[derive(Clone, Default, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Strip {
    /// Offen in der Leiste, auch aus anderen Gruppen; ohne Wert gilt die Vorgabe.
    pub quick: Option<Vec<String>>,
    /// Reihenfolge im Menü; was fehlt, folgt am Ende.
    pub menu: Vec<String>,
}
/// Eigene Wünsche zu einzelnen Werkzeugen.
#[derive(Clone, Default, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Ways {
    /// Nur als Symbol in der Leiste.
    pub small: BTreeSet<String>,
    pub liked: Vec<String>,
    pub start: BTreeMap<String, Start>,
}
impl Ways {
    pub fn is_small(&self, c: CadCmd) -> bool {
        !self.small.is_empty() && self.small.contains(&name(c))
    }
}
/// Womit ein Werkzeug anfängt; ohne Wert gilt die Vorgabe.
#[derive(Clone, Default, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Start {
    /// Hauptmaß, etwa der Radius; auch ein Ausdruck mit Parametern.
    pub size: Option<String>,
    pub op: Option<Op>,
}
/// Einstellungen an einem Werkzeug aus seinem Rechtsklick-Menü.
#[derive(Clone, PartialEq, Debug)]
pub enum For {
    /// In der Leiste zeigen oder herausnehmen.
    Show(CadCmd, bool),
    Small(CadCmd),
    Like(CadCmd),
    Key(CadCmd),
    Size(CadCmd, Option<String>),
    /// Anderen Startwert eingeben.
    Ask(CadCmd),
    Op(CadCmd, Option<Op>),
    Reset(Group),
    ResetAll,
}
/// Werkzeuge, die oft stattdessen oder danach gebraucht werden.
fn related(c: CadCmd) -> &'static [CadCmd] {
    use CadCmd::*;
    const SETS: &[&[CadCmd]] = {
        &[
            &[Sketch, EditSketch, CutSketch, PlaneOffset],
            &[Extrude, Revolve, Sweep, Loft, PushPull, Rib],
            &[Box, Cylinder, Cone, Sphere, Torus, Prism, Wedge, Tube],
            &[Hole, Thread, Boss, Part, Bolts],
            &[Fillet, Chamfer, Corner, Draft, Dome],
            &[Shell, Split, SplitFit, SkinThick],
            &[Combine, Split, Remove, Hull],
            &[Move, Orient, LayFlat, Scale, Warp],
            &[PushPull, DeleteFace, ReplaceFace, SplitFace, Emboss],
            &[Cells, Struts, Hull, MeshFix],
            &[PatRect, PatCirc, PatPath, PatPoints, Grid, Mirror],
            &[PlaneOffset, PlaneAngle, PlaneMid, PlaneThrough, PlaneTangent, PlanePath],
            &[Axis, AxisPoints, AxisPlanes, Point],
            &[Gear, Pulley, Splined, Coil],
            &[Lip, SnapHook, Boss],
            &[Fingers, Tabs, Dogbone],
            &[Metal, Flange, Fold, Unfold, Route, Frame, Weld],
            &[Wall, Door, Window, Gap, Slab, Roof, Stairs, Furnish],
            &[Component, CompCopy, Joint, Contact, Explode],
            &[FreeForm, Sculpt, SkinFill, SkinThick, SkinStitch],
            &[SkinPull, SkinTurn, SkinSweep, SkinLoft, SkinFill, SkinCopy],
            &[SkinTrim, SkinExtend, SkinStitch, SkinThick],
            &[Measure, Section, Clash, Mass, PrintCheck],
            &[ExportStl, Export3mf, ExportStep, ExportObj, ExportGlb],
            &[Mill, Slice, Laser, Nest],
            &[Stress, Warm, Tune, Lighten],
            &[Render, Inked, ToImage, Drawing],
        ]
    };
    SETS.iter().find(|s| s.contains(&c)).copied().unwrap_or(&[])
}
/// Ein Werkzeug am Zeiger, aus der Leiste dieser Gruppe oder aus einem Menü.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Lift {
    pub tool: CadCmd,
    pub from: Option<Group>,
}
/// Wo Werkzeuge gerade abgelegt werden können.
#[derive(Default)]
pub struct Spots {
    pub rows: Vec<Row>,
    pub menu: Option<Menu>,
}
pub struct Row {
    pub group: Group,
    pub rect: Rect,
    /// Ränder zwischen den sichtbaren Werkzeugen.
    pub edges: Vec<f32>,
    pub quick: Vec<CadCmd>,
}
pub struct Menu {
    pub group: Group,
    pub rect: Rect,
    pub view: Rect,
    pub lines: Vec<Rect>,
    pub all: Vec<CadCmd>,
}

fn key(g: Group) -> String {
    format!("{g:?}")
}
fn name(c: CadCmd) -> String {
    format!("{c:?}")
}
fn names(v: &[CadCmd]) -> Vec<String> {
    v.iter().map(|c| format!("{c:?}")).collect()
}
fn tools(v: &[String]) -> Vec<CadCmd> {
    v.iter().filter_map(|n| CadCmd::ALL.iter().copied().find(|c| format!("{c:?}") == *n)).collect()
}
/// Setzt ein Werkzeug vor die Stelle `at`, auch wenn es schon in der Liste steht.
fn place(v: &mut Vec<CadCmd>, c: CadCmd, at: usize) {
    let mut at = at.min(v.len());
    if let Some(i) = v.iter().position(|x| *x == c) {
        v.remove(i);
        at -= usize::from(i < at);
    }
    v.insert(at, c);
}

impl App {
    /// Alle Werkzeuge einer Gruppe in der Reihenfolge ihres Menüs.
    pub(super) fn ribbon_menu(&self, g: Group) -> Vec<CadCmd> {
        let all = CadCmd::ALL.iter().copied().filter(|c| c.group() == g);
        let mut v: Vec<CadCmd> = self.set.ribbon.get(&key(g)).map(|s| tools(&s.menu)).unwrap_or_default();
        v.retain(|c| c.group() == g);
        let rest: Vec<CadCmd> = all.filter(|c| !v.contains(c)).collect();
        v.extend(rest);
        v.retain(|c| self.cad_shows(*c));
        v
    }
    /// Werkzeuge, die offen in der Leiste stehen, das wichtigste zuerst.
    pub(super) fn ribbon_quick(&self, g: Group, all: &[CadCmd]) -> Vec<CadCmd> {
        if let Some(q) = self.set.ribbon.get(&key(g)).and_then(|s| s.quick.as_ref()) {
            return tools(q).into_iter().filter(|c| self.cad_shows(*c)).collect();
        }
        let (a, b): (Vec<CadCmd>, Vec<CadCmd>) = CadCmd::ALL.iter().copied().filter(|c| all.contains(c)).partition(|c| MAIN.contains(c));
        [a, b].concat()
    }
    pub(super) fn ribbon_own(&self, g: Group) -> bool {
        self.set.ribbon.get(&key(g)).is_some_and(|s| s.quick.is_some())
    }
    pub(super) fn ribbon_moved(&self, g: Group) -> bool {
        self.set.ribbon.get(&key(g)).is_some_and(|s| !s.menu.is_empty())
    }
    fn ribbon_set(&mut self, g: Group, f: impl FnOnce(&mut Strip)) {
        let s = self.set.ribbon.entry(key(g)).or_default();
        f(s);
        if *s == Strip::default() {
            self.set.ribbon.remove(&key(g));
        }
        self.set.save();
    }
    pub(super) fn ribbon_reset_menu(&mut self, g: Group) {
        self.ribbon_set(g, |s| s.menu.clear());
    }
    fn ribbon_put(&mut self, g: Group, quick: &[CadCmd]) {
        // In der einfachen Ansicht ausgeblendete Werkzeuge bleiben am Ende erhalten.
        let hidden: Vec<CadCmd> = self.set.ribbon.get(&key(g)).and_then(|s| s.quick.as_ref()).map(|q| tools(q)).unwrap_or_default().into_iter().filter(|c| !self.cad_shows(*c) && !quick.contains(c)).collect();
        self.ribbon_set(g, |s| s.quick = Some(names(&[quick, &hidden].concat())));
    }
    /// Rechtsklick auf ein Werkzeug oder auf den Namen einer Gruppe.
    pub(super) fn ribbon_context(&mut self, ui: &mut Ui, g: Group, tool: Option<(CadCmd, &[CadCmd])>) {
        let mut jobs = vec![];
        let l = self.tool_entries(Some(g), tool.map(|t| t.0), tool.is_some_and(|t| t.1.contains(&t.0)));
        menu::show(ui, &l, self.set.simple, &mut jobs);
        for j in jobs {
            match (j, tool) {
                (Job::Tool(For::Show(c, on)), Some((_, quick))) => {
                    let mut v: Vec<CadCmd> = quick.iter().copied().filter(|x| *x != c).collect();
                    if on {
                        v.push(c);
                    }
                    self.ribbon_put(g, &v);
                }
                (j, _) => self.cad_job(j),
            }
        }
    }
    /// Was sich an einem Werkzeug einstellen lässt.
    fn tool_entries(&self, g: Option<Group>, tool: Option<CadCmd>, shown: bool) -> Vec<Entry> {
        let w = &self.set.ways;
        let mut v = vec![];
        if let Some(c) = tool {
            let start = w.start.get(&name(c)).cloned().unwrap_or_default();
            let mut kind = self.m().and_then(|d| form::fresh(c, &d.design.state()));
            if let Some((n, num, unit)) = kind.as_mut().and_then(form::main_size) {
                let now = start.size.clone().unwrap_or_else(|| num.0.clone());
                v.push(menu::start(c, n, &now, unit, start.size.is_some()));
            }
            if kind.as_ref().and_then(form::op_of).is_some() {
                v.push(menu::ops(c, start.op));
            }
            let near: Vec<CadCmd> = related(c).iter().copied().filter(|c| self.cad_shows(*c)).collect();
            if !near.is_empty() {
                v.push(menu::near(&near));
            }
            v.push(Entry::Line);
            v.extend(menu::place(c, g.map(|_| shown), w.is_small(c), w.liked.contains(&name(c))));
            v.push(Entry::Line);
        }
        if let Some(g) = g {
            v.extend(menu::resets(g, self.set.ribbon.contains_key(&key(g)), !self.set.ribbon.is_empty() || !w.small.is_empty()));
        }
        v
    }
    pub fn tool_do(&mut self, a: For) {
        match a {
            // Ohne Gruppe gibt es keine Leiste, in die es gehört.
            For::Show(..) => {}
            For::Small(c) => {
                let n = name(c);
                if !self.set.ways.small.remove(&n) {
                    self.set.ways.small.insert(n);
                }
            }
            For::Like(c) => {
                let (n, l) = (name(c), &mut self.set.ways.liked);
                match l.iter().position(|x| *x == n) {
                    Some(i) => _ = l.remove(i),
                    None => l.push(n),
                }
            }
            For::Key(c) => {
                self.open_prefs(crate::prefs::Page::Keys);
                self.cust.q = crate::custom::cad_title(c);
                self.cust.rec = Some(crate::custom::cad_id(c));
                return;
            }
            For::Size(c, v) => self.start_set(c, |s| s.size = v),
            For::Ask(c) => {
                let preset = || form::main_size(&mut form::fresh(c, &self.m()?.design.state())?).map(|x| x.1.0.clone());
                let now = self.set.ways.start.get(&name(c)).and_then(|s| s.size.clone()).or_else(preset).unwrap_or_default();
                self.dialog = Some(Dialog::Ask(Ask::Cad(CadAsk::Start { tool: c, size: now })));
                return;
            }
            For::Op(c, o) => self.start_set(c, |s| s.op = o),
            For::Reset(g) => _ = self.set.ribbon.remove(&key(g)),
            For::ResetAll => {
                self.set.ribbon.clear();
                self.set.ways.small.clear();
            }
        }
        self.set.save();
    }
    fn start_set(&mut self, c: CadCmd, f: impl FnOnce(&mut Start)) {
        let s = self.set.ways.start.entry(name(c)).or_default();
        f(s);
        if *s == Start::default() {
            self.set.ways.start.remove(&name(c));
        }
    }
    pub(super) fn liked(&self) -> Vec<CadCmd> {
        tools(&self.set.ways.liked).into_iter().filter(|c| self.cad_shows(*c)).collect()
    }
    /// Favoriten stehen in jedem Reiter ganz links, je zwei untereinander.
    pub(super) fn liked_group(&mut self, ui: &mut Ui, all: &[CadCmd], h: f32, go: &mut Option<CadCmd>) {
        let k = tk();
        let foot = 20.0;
        let title = ui.painter().layout_no_wrap(t("Favoriten", "Favorites").into(), FontId::proportional(11.0), k.muted);
        let cell = (h - foot - 5.0) / 2.0;
        let cols = all.len().div_ceil(2);
        let w = (cols as f32 * cell.max(28.0)).max(title.size().x + 6.0);
        let (area, _) = ui.allocate_exact_size(vec2(w + 13.0, h), Sense::hover());
        let x0 = area.min.x + (w - cols as f32 * cell.max(28.0)) / 2.0;
        for (i, c) in all.iter().enumerate() {
            let r = Rect::from_min_size(pos2(x0 + (i / 2) as f32 * cell.max(28.0), area.min.y + 3.0 + (i % 2) as f32 * cell), vec2(cell.max(28.0), cell));
            let x = ui.interact(r, Id::unique(("cad-liked", *c)), Sense::click());
            x.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{}: {}", t("Favorit", "Favorite"), c.name())));
            if x.hovered() {
                ui.painter().rect_filled(r.shrink(1.0), k.rad(0.7), k.panel3);
            }
            c.paint(ui.painter(), Rect::from_center_size(r.center(), Vec2::splat(19.0)), 1.0);
            let x = x.on_hover_ui(c.hover());
            if x.clicked() {
                *go = Some(*c);
            }
            Popup::context_menu(&x).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                let mut jobs = vec![];
                menu::show(ui, &self.tool_entries(None, Some(*c), false), self.set.simple, &mut jobs);
                jobs.into_iter().for_each(|j| self.cad_job(j));
            });
        }
        ui.painter().galley(pos2(area.min.x + (w - title.size().x) / 2.0, area.max.y - foot / 2.0 - title.size().y / 2.0 - 1.0), title, k.muted);
        ui.painter().vline(area.max.x - 6.5, (area.min.y + 8.0)..=(area.max.y - 6.0), Stroke::new(1.0, k.border));
    }
    /// Setzt eigene Startwerte in einen neuen Schritt ein. Gibt an, ob auch die Verknüpfung feststeht.
    pub(super) fn start_with(&self, c: CadCmd, k: &mut Kind, bodies: bool) -> bool {
        let Some(s) = self.set.ways.start.get(&name(c)) else { return false };
        if let (Some(v), Some((_, n, _)), Some(d)) = (&s.size, form::main_size(k), self.m()) {
            // Parameter aus einem anderen Modell fehlen hier vielleicht.
            if Num::from(v.as_str()).get(&d.design.vars).is_ok() {
                n.0 = v.clone();
            }
        }
        match (s.op, form::op_mut(k)) {
            (Some(o), Some(x)) if bodies || o == Op::New => {
                *x = o;
                true
            }
            _ => false,
        }
    }
    /// Zeigt das gezogene Werkzeug mit seinem Ziel und legt es beim Loslassen ab.
    pub(super) fn ribbon_drag(&mut self, ctx: &Context, spots: &Spots) {
        let Some(Lift { tool, from }) = self.cad.lift else { return };
        let k = tk();
        let (at, up, stop) = ctx.input(|i| (i.pointer.latest_pos(), !i.pointer.any_down(), i.key_pressed(Key::Escape)));
        let Some(at) = at.filter(|_| !stop) else {
            self.cad.lift = None;
            return;
        };
        let p = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::unique("ribbon-lift")));
        let line = |a: Pos2, b: Pos2| _ = p.line_segment([a, b], Stroke::new(2.5, k.accent));
        let mut say = None;
        // Ein offenes Menü liegt über der Leiste.
        let menu = spots.menu.as_ref().filter(|m| m.rect.contains(at));
        if let (Some(m), None) = (menu, from) {
            if tool.group() == m.group {
                let i = m.lines.iter().filter(|l| l.center().y < at.y).count();
                let y = m.lines.get(i).map_or(m.view.max.y, |l| l.min.y).clamp(m.view.min.y, m.view.max.y);
                line(pos2(m.view.min.x + 4.0, y), pos2(m.view.max.x - 4.0, y));
                if up {
                    let mut v = m.all.clone();
                    place(&mut v, tool, i);
                    let hidden: Vec<CadCmd> = CadCmd::ALL.iter().copied().filter(|c| c.group() == m.group && !v.contains(c)).collect();
                    self.ribbon_set(m.group, |s| s.menu = names(&[v, hidden].concat()));
                }
            }
        } else if let Some(r) = spots.rows.iter().find(|r| menu.is_none() && r.rect.contains(at)) {
            let i = r.edges.windows(2).filter(|e| (e[0] + e[1]) / 2.0 < at.x).count();
            line(pos2(r.edges[i], r.rect.min.y + 4.0), pos2(r.edges[i], r.rect.max.y - 4.0));
            if up {
                if let Some(o) = spots.rows.iter().find(|o| Some(o.group) == from && o.group != r.group) {
                    self.ribbon_put(o.group, &o.quick.iter().copied().filter(|c| *c != tool).collect::<Vec<_>>());
                }
                let mut v = r.quick.clone();
                place(&mut v, tool, i);
                self.ribbon_put(r.group, &v);
            }
        } else if let Some(r) = from.and_then(|g| spots.rows.iter().find(|r| r.group == g)).filter(|r| menu.is_some() || at.y > r.rect.max.y) {
            say = Some(t("Aus der Leiste nehmen", "Remove from Toolbar"));
            if up {
                self.ribbon_put(r.group, &r.quick.iter().copied().filter(|c| *c != tool).collect::<Vec<_>>());
            }
        }
        let g = p.layout_no_wrap(tool.name().into(), semibold(12.0), k.text);
        let note = say.map(|s| p.layout_no_wrap(s.into(), FontId::proportional(11.0), k.muted));
        let size = vec2(g.size().x.max(note.as_ref().map_or(0.0, |n| n.size().x)) + 42.0, g.size().y + note.as_ref().map_or(0.0, |n| n.size().y + 1.0) + 12.0);
        let r = Rect::from_min_size(at + vec2(12.0, 8.0), size);
        p.rect(r, k.rad(0.6), k.panel2, Stroke::new(1.0, k.border2), StrokeKind::Inside);
        tool.paint(&p, Rect::from_center_size(r.left_center() + vec2(17.0, 0.0), Vec2::splat(18.0)), 1.0);
        let y = r.min.y + 6.0 + g.size().y + 1.0;
        p.galley(r.min + vec2(32.0, 6.0), g, k.text);
        if let Some(n) = note {
            p.galley(pos2(r.min.x + 32.0, y), n, k.muted);
        }
        ctx.set_cursor_icon(CursorIcon::Grabbing);
        if up {
            self.cad.lift = None;
        }
        ctx.request_repaint();
    }
}
