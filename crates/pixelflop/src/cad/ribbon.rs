//! Eigene Anordnung der Werkzeugleiste: Werkzeuge lassen sich im Aufklappmenü sortieren,
//! in die Leiste ziehen und dort umstellen. Gesichert wird sie je Gruppe in den Einstellungen.

use super::cmd::{CadCmd, Group, MAIN};
use crate::app::App;
use crate::lang::t;
use crate::theme::{semibold, tk};
use eframe::egui::*;
use serde::{Deserialize, Serialize};

/// Werkzeuge stehen mit ihrem Namen aus dem Programm, unbekannte werden übergangen.
#[derive(Clone, Default, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Strip {
    /// Offen in der Leiste, auch aus anderen Gruppen; ohne Wert gilt die Vorgabe.
    pub quick: Option<Vec<String>>,
    /// Reihenfolge im Menü; was fehlt, folgt am Ende.
    pub menu: Vec<String>,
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
    /// Rechtsklick auf ein Werkzeug der Leiste oder auf den Namen einer Gruppe.
    pub(super) fn ribbon_context(&mut self, ui: &mut Ui, g: Group, tool: Option<(CadCmd, &[CadCmd])>) {
        let item = |ui: &mut Ui, on: bool, n: &str| ui.add_enabled(on, Button::new(n).wrap_mode(TextWrapMode::Extend)).clicked();
        if let Some((c, quick)) = tool {
            if item(ui, true, t("Aus der Leiste nehmen", "Remove from Toolbar")) {
                self.ribbon_put(g, &quick.iter().copied().filter(|x| *x != c).collect::<Vec<_>>());
                ui.close();
            }
            ui.separator();
        }
        if item(ui, self.set.ribbon.contains_key(&key(g)), t("Gruppe zurücksetzen", "Reset Group")) {
            self.set.ribbon.remove(&key(g));
            self.set.save();
            ui.close();
        }
        if item(ui, !self.set.ribbon.is_empty(), t("Ganze Leiste zurücksetzen", "Reset Whole Toolbar")) {
            self.set.ribbon.clear();
            self.set.save();
            ui.close();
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
