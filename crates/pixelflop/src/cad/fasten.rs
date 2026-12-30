//! Zusammenbau prüfen: Schraubenverbindungen vorschlagen und Gelenke auf Berührungen durchfahren.

use super::assembly::axis_name;
use super::cmd::CadCmd;
use super::form::stock_name;
use super::looks::CadAsk;
use super::{CadDoc, Pick, num};
use crate::app::App;
use crate::dialogs::{Dialog, End, field, footer};
use crate::lang::t;
use crate::more::Ask;
use crate::theme::tk;
use crate::widgets::{choice, hint, section};
use eframe::egui::*;
use pixelflop_cad::asm::Asm;
use pixelflop_cad::bolts::{self, Bolt, Hold, Stack, Wish};
use pixelflop_cad::model::{Kind, MATERIALS, State};
use pixelflop_cad::parts::Stock;
use pixelflop_cad::refs::BodyId;
use pixelflop_cad::sweep::{Meet, Sweep, sweep};
use std::sync::Arc;

/// Vorschläge für Schraubenverbindungen.
pub struct BoltAsk {
    uid: u64,
    pub wish: Wish,
    pub thread: bool,
    done: Wish,
    pub list: Vec<(Stack, Option<Bolt>, bool)>,
}
/// Ein durchfahrenes Gelenk. Gilt, solange sich am Modell und an den Gelenken nichts ändert.
pub struct Swept {
    pub joint: u32,
    pub air: f64,
    pub list: Vec<Sweep>,
    asm: Asm,
    state: Arc<State>,
}

/// Kurz, was zu einer Stelle gehört: „M4 × 20, 2 Scheiben, Mutter“.
pub fn bolt_text(b: &Bolt) -> String {
    let mut s = format!("{} {} × {}", stock_name(b.head), b.size, num(b.len));
    match b.washers() {
        0 => {}
        1 => s += &format!(", {}", t("1 Scheibe", "1 washer")),
        n => s += &format!(", {n} {}", t("Scheiben", "washers")),
    }
    s += &format!(", {}", match b.hold {
        Hold::Nut => t("Mutter", "Nut"),
        Hold::Thread => t("im Gewinde", "into the thread"),
        Hold::Insert => t("Einpressmutter", "Heat-set insert"),
    });
    s
}
impl CadDoc {
    /// Stellen im Zusammenbau, bei einer Auswahl aus mehreren Körpern nur dort.
    pub fn bolt_spots(&self, only: &[BodyId]) -> Vec<Stack> {
        bolts::find(&self.world.state, &|b| self.hidden(b) || !only.is_empty() && !only.contains(&b))
    }
    /// Setzt die Teile als Schritte ein. Gibt ihre Nummern zurück.
    pub fn add_bolts(&mut self, list: &[Bolt], thread: bool) -> Vec<u32> {
        let new = bolts::steps(&self.design.model, &self.design.state(), &self.world.pose.maps, list, thread);
        let steel = MATERIALS.iter().position(|m| m.1 == "Steel").unwrap_or(0);
        let ids = self.design.edit(CadCmd::Bolts.name(), |m| {
            new.into_iter()
                .map(|(kind, comp)| {
                    let Kind::Part { kind: stock, size, len, spots, .. } = &kind else { unreachable!() };
                    let name = if stock.screw() { format!("{} {size} × {}", stock_name(*stock), num(len.plain().unwrap_or(0.0))) } else { format!("{} {size}", stock_name(*stock)) };
                    let n = if let pixelflop_cad::model::Spots::On { at, .. } = spots { at.len() as u32 } else { 0 };
                    let id = m.push(kind);
                    if let Some(s) = m.steps.iter_mut().find(|s| s.id == id) {
                        s.name = name.clone();
                    }
                    for i in 0..n {
                        let b = BodyId(id, 1000 + i);
                        let l = m.look_mut(b);
                        l.name = name.clone();
                        l.dress(steel);
                        if let Some(c) = comp.and_then(|c| m.asm.comp_mut(c)) {
                            c.bodies.push(b);
                        }
                    }
                    id
                })
                .collect::<Vec<_>>()
        });
        self.touch();
        ids
    }
    /// Das Ergebnis der letzten Fahrt, wenn es noch zum Modell passt.
    pub fn swept(&self, joint: u32) -> Option<&Swept> {
        self.swept.as_ref().filter(|s| s.joint == joint && Arc::ptr_eq(&s.state, &self.design.state()) && s.asm == self.design.model.asm)
    }
    pub fn keep_sweep(&mut self, joint: u32, air: f64, list: Vec<Sweep>) {
        self.swept = Some(Swept { joint, air, list, asm: self.design.model.asm.clone(), state: self.design.state() });
    }
    /// Fährt zu einer Fundstelle und wählt die beiden Körper.
    pub fn go_meet(&mut self, joint: u32, axis: usize, m: Meet) {
        self.drive(joint, axis, m.at);
        self.design.settle();
        if let Some(s) = &mut self.swept {
            (s.asm, s.state) = (self.design.model.asm.clone(), self.design.state());
        }
        self.mark = Some(m.p);
        self.sel = std::iter::once((Pick::Joint(joint), [0.0; 3])).chain(m.pair.map(|b| (Pick::Body(b), [0.0; 3]))).collect();
        self.rev += 1;
    }
    /// Macht den freien Bereich zu Grenzen des Gelenks.
    pub fn limit_joint(&mut self, joint: u32, list: &[(usize, [f64; 2])]) {
        self.design.edit(t("Grenzen", "Limits"), |m| {
            let Some(j) = m.asm.joint_mut(joint) else { return };
            for (i, r) in list {
                // Nach innen runden, damit die Grenze selbst noch frei ist.
                (j.min[*i], j.max[*i]) = (Some(((r[0] * 10.0).ceil() / 10.0).into()), Some(((r[1] * 10.0).floor() / 10.0).into()));
            }
        });
        self.touch();
    }
}

impl App {
    pub fn bolts_start(&mut self) {
        let Some(d) = self.mm() else { return };
        let mut only = d.picked_bodies();
        if only.len() < 2 {
            only.clear();
        }
        let d = &*d;
        let (uid, st) = (d.uid, d.world.state.clone());
        let hide: Vec<BodyId> = st.bodies.iter().map(|b| b.id).filter(|b| d.hidden(*b) || !only.is_empty() && !only.contains(b)).collect();
        self.spawn(t("Suche Schraubstellen", "Looking for bolt holes"), move || {
            let wish = Wish::default();
            let list: Vec<_> = bolts::find(&st, &|b| hide.contains(&b)).into_iter().map(|s| { let b = bolts::suit(&s, wish, &st); let on = b.as_ref().is_some_and(|b| !b.tight && !b.short); (s, b, on) }).collect();
            Box::new(move |a: &mut App| {
                if a.m().is_none_or(|d| d.uid != uid) {
                    return;
                }
                if list.is_empty() {
                    a.toast(t("Keine übereinander liegenden Löcher ohne Schraube gefunden.", "No aligned holes without a screw were found."));
                } else {
                    a.dialog = Some(Dialog::Ask(Ask::Cad(CadAsk::Bolts(Box::new(BoltAsk { uid, wish, thread: false, done: wish, list })))));
                }
            })
        });
    }
    pub fn bolts_ui(&mut self, ui: &mut Ui, a: &mut BoltAsk) -> End {
        let k = tk();
        let Some(d) = self.m().filter(|d| d.uid == a.uid) else { return End::Cancel };
        hint(ui, t("Hier liegen Löcher mehrerer Teile übereinander. Was angehakt ist, wird eingesetzt.", "Holes of several parts line up here. Whatever is ticked will be inserted."));
        field(ui, t("Kopfform", "Head"), |ui| _ = choice(ui, "bolt-head", &mut a.wish.head, &[Stock::Socket, Stock::Hex].map(|s| (s, stock_name(s))), 190.0));
        crate::widgets::tick(ui, &mut a.wish.washers, t("Unterlegscheiben, wo Platz ist", "Washers where there is room"));
        crate::widgets::tick(ui, &mut a.thread, t("Echtes Gewinde", "Real thread"));
        if a.wish != a.done {
            let st = &d.world.state;
            for (s, b, on) in &mut a.list {
                let had = b.is_some();
                *b = bolts::suit(s, a.wish, st);
                *on = b.is_some() && (*on || !had);
            }
            a.done = a.wish;
        }
        ui.add_space(6.0);
        ScrollArea::vertical().max_height(300.0).auto_shrink([false, true]).show(ui, |ui| {
            for (s, b, on) in &mut a.list {
                let names = s.bodies().iter().map(|b| d.body_name(*b)).collect::<Vec<_>>().join(" + ");
                match b {
                    Some(b) => {
                        crate::widgets::tick(ui, on, bolt_text(b));
                        ui.indent("bolt", |ui| {
                            ui.label(RichText::new(format!("{names} · {} {} mm · {} {} mm", t("Loch", "hole"), num(s.d()), t("Klemmlänge", "grip"), num(b.grip))).size(11.5).color(k.muted));
                            if b.tight {
                                ui.label(RichText::new(t("Kopf oder Mutter stoßen an ein Teil.", "The head or nut runs into a part.")).size(11.5).color(k.danger));
                            }
                            if b.short {
                                ui.label(RichText::new(t("Das Gewinde greift nur kurz.", "The thread engages only a little.")).size(11.5).color(k.danger));
                            }
                        });
                    }
                    None => {
                        ui.add_enabled(false, Checkbox::new(&mut false, t("Keine passende Schraube", "No matching screw")));
                        ui.indent("bolt", |ui| ui.label(RichText::new(format!("{names} · {} {} mm", t("Loch", "hole"), num(s.d()))).size(11.5).color(k.muted)));
                    }
                }
            }
        });
        footer(ui, t("Einsetzen", "Insert"), a.list.iter().any(|x| x.2))
    }
    pub fn bolts_done(&mut self, a: &BoltAsk) {
        let Some(d) = self.mm().filter(|d| d.uid == a.uid) else { return };
        let list: Vec<Bolt> = a.list.iter().filter(|x| x.2).filter_map(|x| x.1.clone()).collect();
        d.add_bolts(&list, a.thread);
        self.toast(format!("{} {}", list.len(), if list.len() == 1 { t("Verbindung eingesetzt.", "connection inserted.") } else { t("Verbindungen eingesetzt.", "connections inserted.") }));
    }

    /// Wählt ein Gelenk und durchfährt es.
    pub fn sweep_start(&mut self) {
        let Some(d) = self.mm() else { return };
        let can = |id: u32| d.design.model.asm.joint(id).is_some_and(|j| !j.off && j.follow.is_none() && !j.way.free().is_empty());
        let picked = d.sel.iter().find_map(|s| if let Pick::Joint(j) = s.0 { Some(j) } else { None });
        let all: Vec<u32> = d.design.model.asm.joints.iter().map(|j| j.id).filter(|j| can(*j)).collect();
        let Some(id) = picked.filter(|j| can(*j)).or(if all.len() == 1 { Some(all[0]) } else { None }) else {
            let s = if all.is_empty() { t("Dafür braucht es ein bewegliches Gelenk.", "This needs a movable joint.") } else { t("Zuerst im Verzeichnis ein bewegliches Gelenk wählen.", "Select a movable joint in the browser first.") };
            self.toast(s);
            return;
        };
        d.film_close();
        self.cad_select(Pick::Joint(id));
        self.sweep_run(id);
    }
    fn sweep_run(&mut self, id: u32) {
        let air = self.cad.air;
        let Some(d) = self.mm() else { return };
        let (uid, m, st, vars) = (d.uid, d.design.model.clone(), d.design.state(), d.design.vars.clone());
        let hide: Vec<BodyId> = d.world.state.bodies.iter().map(|b| b.id).filter(|b| d.hidden(*b)).collect();
        let n = m.asm.joint(id).map_or(0, |j| j.way.free().len());
        self.spawn(t("Durchfahre Gelenk", "Sweeping joint"), move || {
            let list: Vec<Sweep> = (0..n).filter_map(|i| sweep(&m, &st, &vars, id, i, None, air, &|b| hide.contains(&b), &|_| true)).collect();
            Box::new(move |a: &mut App| {
                let Some(d) = a.mm().filter(|d| d.uid == uid) else { return };
                // Inzwischen geändert: Das Ergebnis passt nicht mehr.
                if d.design.model.asm == m.asm && Arc::ptr_eq(&d.design.state(), &st) {
                    d.keep_sweep(id, air, list);
                }
            })
        });
    }
    /// Abschnitt im Gelenk: durchfahren, Fundstellen, freien Bereich übernehmen.
    pub fn sweep_ui(&mut self, ui: &mut Ui, id: u32) {
        let k = tk();
        section(ui, CadCmd::SweepJoint.name());
        field(ui, t("Mindestabstand", "Minimum Distance"), |ui| _ = ui.add_sized(vec2(90.0, 24.0), DragValue::new(&mut self.cad.air).range(0.0..=50.0).speed(0.05).max_decimals(2).suffix(" mm")));
        if crate::widgets::primary(ui, t("Durchfahren", "Sweep")).on_hover_text(t("Bewegt das Gelenk über seinen ganzen Bereich und meldet, wo sich Teile zuerst berühren oder zu nah kommen", "Moves the joint through its whole range and reports where parts first touch or come too close")).clicked() {
            self.sweep_run(id);
            return;
        }
        let Some(d) = self.mm() else { return };
        let Some(s) = d.swept(id) else { return };
        let Some(way) = d.design.model.asm.joint(id).map(|j| j.way) else { return };
        let (mut go, mut limit) = (None, None);
        for w in &s.list {
            let unit = if way.free()[w.axis] { "°" } else { " mm" };
            let at = |v: f64| format!("{}{unit}", num((v * 10.0).round() / 10.0));
            if s.list.len() > 1 {
                ui.label(RichText::new(axis_name(way, w.axis)).size(12.0).strong());
            }
            let mut none = true;
            for i in [0, 1] {
                for (m, what, c) in [(w.near[i], t("zu nah", "too close"), k.accent), (w.hit[i], t("Berührung", "contact"), k.danger)] {
                    let Some(m) = m else { continue };
                    none = false;
                    let gap = if m.gap > 0.0 { format!(" ({} mm)", num((m.gap * 100.0).round() / 100.0)) } else { String::new() };
                    let r = ui.add(Label::new(RichText::new(format!("{}: {what}{gap}", at(m.at))).size(12.5).color(c)).sense(Sense::click())).on_hover_cursor(CursorIcon::PointingHand).on_hover_text(t("Dorthin fahren und die Teile zeigen", "Go there and show the parts"));
                    ui.label(RichText::new(format!("{} ↔ {}", d.body_name(m.pair[0]), d.body_name(m.pair[1]))).size(11.5).color(k.muted));
                    if r.clicked() {
                        go = Some((w.axis, m));
                    }
                }
                if let Some(x) = w.stuck[i] {
                    none = false;
                    ui.label(RichText::new(format!("{}: {}", at(x), t("die Kette geht nicht weiter", "the chain goes no further"))).size(12.5));
                }
            }
            if none {
                hint(ui, &format!("{} {} … {}", t("Nichts berührt sich von", "Nothing touches from"), at(w.range[0]), at(w.range[1])));
            } else {
                let f = w.free(s.air > 0.0);
                hint(ui, &format!("{} {} … {}", t("Frei von", "Free from"), at(f[0]), at(f[1])));
            }
            if !w.base.is_empty() {
                hint(ui, t("Teile, die schon in der Ausgangslage ineinander stecken, zählen erst, wenn sie tiefer eindringen.", "Parts that already overlap in the starting position only count once they go deeper."));
            }
        }
        if s.list.iter().any(|w| w.free(true) != w.range) && ui.button(t("Als Grenzen übernehmen", "Use as Limits")).clicked() {
            limit = Some(s.list.iter().filter(|w| w.free(true) != w.range).map(|w| (w.axis, w.free(true))).collect::<Vec<_>>());
        }
        if let Some((i, m)) = go {
            d.go_meet(id, i, m);
        }
        if let Some(l) = limit {
            d.limit_joint(id, &l);
        }
    }
}
