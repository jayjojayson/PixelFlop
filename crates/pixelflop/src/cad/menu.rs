//! Rechtsklick-Menüs des 3D-Bereichs, gleich für Browser, Ansicht und Zeitleiste, und die Befehle für ganze Körper.

use super::cmd::CadCmd;
use super::form::{Form, Part};
use super::panels::{Act, step_pick};
use super::sketch::{Pen, SketchEdit};
use super::{CadDoc, Mode, Pick, view};
use crate::app::App;
use crate::commands::{Cmd, keys_text};
use crate::icons::{self, BLUE, GREEN, Icon, ORANGE, VIOLET};
use crate::lang::{de, loc, t};
use crate::theme::tk;
use eframe::egui::containers::menu::{MenuState, SubMenu};
use eframe::egui::*;
use pixelflop_cad::body::Loose;
use pixelflop_cad::expr::Num;
use pixelflop_cad::math::{Bounds, V3};
use pixelflop_cad::model::{Kind, Look, MATERIALS};
use pixelflop_cad::refs::{AxisRef, BodyId, PlaneRef};
use pixelflop_cad::robot::Crash;
use pixelflop_cad::skin::{Finish, Grain, Skin};

/// Farben zum schnellen Wählen.
pub const PALETTE: [[u8; 3]; 9] = [super::COLOR, [235, 236, 240], [52, 56, 66], [224, 74, 74], [246, 153, 63], [250, 204, 21], [62, 180, 110], [79, 140, 255], [168, 85, 247]];
fn color_name(i: usize) -> &'static str {
    [t("Stahlgrau", "Steel gray"), t("Weiß", "White"), t("Anthrazit", "Charcoal"), t("Rot", "Red"), t("Orange", "Orange"), t("Gelb", "Yellow"), t("Grün", "Green"), t("Blau", "Blue"), t("Violett", "Violet")][i]
}
pub fn guarded() -> &'static str {
    t("Gesperrte Körper bleiben stehen. Entsperren geht mit einem Rechtsklick im Browser.", "Locked bodies stay. Right-click them in the browser to unlock.")
}

/// Kopierte Körper und das Modell, aus dem sie stammen.
#[derive(Clone)]
pub struct Clip {
    uid: u64,
    items: Vec<(BodyId, Loose)>,
}

/// Oberflächen, die mit einem Klick fertig sind.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Coat {
    /// So, wie der Werkstoff von sich aus aussieht.
    Usual,
    Matt,
    Satin,
    Gloss,
    Metal,
    Glass,
    Grain(Grain),
    Color([u8; 3]),
}
impl Coat {
    fn put(self, l: &mut Look) {
        let mut set = |g: f32, m: bool, c: f32| (l.gloss, l.metal, l.clear) = (Some(g), Some(m), Some(c));
        match self {
            Coat::Usual => l.dress(l.material),
            Coat::Matt => set(0.06, false, 0.0),
            Coat::Satin => set(0.4, false, 0.0),
            Coat::Gloss => set(0.95, false, 0.0),
            Coat::Metal => set(0.8, true, 0.0),
            Coat::Glass => set(0.95, false, 0.7),
            Coat::Grain(grain) => l.skin = Some(Skin { grain, size: l.skin.as_ref().map_or(grain.usual(), |s| s.size) }),
            Coat::Color(c) => l.color = Some(c),
        }
    }
}

/// Was ein Eintrag auslöst. Befehle für Körper gelten für alle gewählten.
#[derive(Clone, Debug, PartialEq)]
pub enum Job {
    Cmd(CadCmd),
    Material(usize),
    Coat(Coat),
    Tag(Option<[u8; 3]>),
    Props,
    Export,
    Cut,
    Copy,
    Paste,
    Delete,
    /// Körper samt den Schritten, die nur ihm dienen.
    Uproot,
    Rename,
    Seen,
    /// Durchsicht, 0 bis 1.
    Clear(f32),
    Lock,
    Bare,
    Solo,
    ShowAll,
    Zoom,
    Crash(Crash),
    Trace,
    Bake,
    /// Etwas anderes als einen Körper öffnen, umbenennen, ein- oder ausblenden, löschen.
    Open(Pick),
    Name(Pick),
    Toggle(Pick),
    Drop(Pick),
    Off(u32),
    To(usize),
    /// In der offenen Skizze.
    Pen(Pen),
}

#[derive(Clone)]
enum Mark {
    Icon(Icon, Color32),
    Dot(Option<[u8; 3]>),
}
#[derive(Clone)]
enum Then {
    Do(Job),
    More(Vec<Entry>),
}
/// Zeile eines Menüs. `pro` fehlt in der Anzeige „Einfach“.
#[derive(Clone)]
pub struct Item {
    mark: Mark,
    pub name: String,
    key: String,
    on: bool,
    able: bool,
    red: bool,
    pro: bool,
    then: Then,
}
#[derive(Clone)]
pub enum Entry {
    Line,
    Item(Box<Item>),
}
impl Item {
    fn new(mark: Mark, name: &str, then: Then) -> Item {
        Item { mark, name: name.into(), key: String::new(), on: false, able: true, red: false, pro: false, then }
    }
    fn job(icon: Icon, tone: Color32, name: &str, j: Job) -> Item {
        Item::new(Mark::Icon(icon, tone), name, Then::Do(j))
    }
    fn dot(c: Option<[u8; 3]>, name: &str, j: Job) -> Item {
        Item::new(Mark::Dot(c), name, Then::Do(j))
    }
    fn more(icon: Icon, tone: Color32, name: &str, l: Vec<Entry>) -> Item {
        Item::new(Mark::Icon(icon, tone), name, Then::More(l))
    }
    fn key(mut self, k: impl Into<String>) -> Item {
        self.key = k.into();
        self
    }
    fn on(mut self, on: bool) -> Item {
        self.on = on;
        self
    }
    fn able(mut self, able: bool) -> Item {
        self.able = able;
        self
    }
    fn red(mut self) -> Item {
        self.red = true;
        self
    }
    fn pro(mut self) -> Item {
        self.pro = true;
        self
    }
    fn put(self) -> Entry {
        Entry::Item(Box::new(self))
    }
}
fn cmd(c: CadCmd) -> Entry {
    let mut i = Item::job(c.icon(), c.tone(), c.name(), Job::Cmd(c)).key(c.key());
    i.pro = !c.simple();
    i.put()
}
fn cmds(l: &[CadCmd]) -> Vec<Entry> {
    l.iter().map(|c| cmd(*c)).collect()
}
fn delete_key() -> &'static str {
    if cfg!(target_os = "macos") { "⌫" } else { t("Entf", "Del") }
}

/// Einträge für das, worauf geklickt wurde.
pub fn list(d: &CadDoc, p: Option<&Pick>, clip: bool) -> Vec<Entry> {
    use CadCmd::*;
    let mut v = vec![];
    let hide = |on: bool, j: Job| if on { Item::job(Icon::EyeOff, BLUE, t("Ausblenden", "Hide"), j) } else { Item::job(Icon::Eye, BLUE, t("Einblenden", "Show"), j) }.key("V");
    let rename = |p: &Pick| Item::job(Icon::Text, BLUE, t("Umbenennen", "Rename"), Job::Name(p.clone())).put();
    let toss = |p: &Pick| Item::job(Icon::Trash, BLUE, t("Löschen", "Delete"), Job::Drop(p.clone())).key(delete_key()).red().put();
    let edit = |p: &Pick| Item::job(Icon::Pencil, ORANGE, t("Bearbeiten", "Edit"), Job::Open(p.clone())).put();
    match p {
        Some(Pick::Face(..)) => {
            v.extend(cmds(&[Sketch, PushPull, Hole]));
            v.push(Item::more(Icon::CadFaceCut, BLUE, t("Weitere für die Fläche", "More for This Face"), cmds(&[Shell, Fillet, Chamfer, DeleteFace, SplitFace, Emboss, PlaneOffset, SkinCopy, Joint, LayFlat, Alike, LookAt, Measure])).put());
            v.push(Entry::Line);
            v.extend(body(d, clip));
        }
        Some(Pick::Edge(..)) => {
            v.extend(cmds(&[Fillet, Chamfer]));
            v.push(Item::more(Icon::CadChain, BLUE, t("Weitere für die Kante", "More for This Edge"), cmds(&[Chain, Alike, SkinFill, SkinExtend, Joint, CadCmd::Axis, Measure])).put());
            v.push(Entry::Line);
            v.extend(body(d, clip));
        }
        Some(Pick::Body(_)) => v = body(d, clip),
        Some(p @ Pick::Comp(c)) => {
            v.extend(cmds(&[CompCopy, Joint, Contact, Bolts]));
            v.push(Entry::Line);
            v.push(Item::more(Icon::Export, BLUE, t("Exportieren", "Export"), cmds(&[ExportStl, Export3mf, ExportStep, ExportObj, ExportPly, ExportGlb, ExportUsd])).put());
            v.push(cmd(Send));
            v.push(Entry::Line);
            v.push(rename(p));
            v.push(hide(d.design.model.asm.comp(*c).is_some_and(|c| !c.hidden), Job::Toggle(p.clone())).key("").put());
            v.push(solo(d));
            v.push(zoom());
            v.push(Entry::Line);
            v.push(Item::job(Icon::Trash, BLUE, t("Bauteil auflösen", "Dissolve Component"), Job::Drop(p.clone())).key(delete_key()).red().put());
        }
        Some(p @ Pick::Joint(j)) => {
            let off = d.design.model.asm.joint(*j).is_some_and(|j| j.off);
            v.push(rename(p));
            v.push(Item::job(Icon::Pause, ORANGE, if off { t("Wieder einschalten", "Turn on again") } else { t("Aussetzen", "Suppress") }, Job::Toggle(p.clone())).put());
            v.push(Entry::Line);
            v.push(toss(p));
        }
        Some(p @ (Pick::View(_) | Pick::Set(_))) => v = vec![rename(p), Entry::Line, toss(p)],
        Some(Pick::Sketch(i) | Pick::Region(i, _) | Pick::Curve(i, _)) => {
            let p = Pick::Sketch(*i);
            v.extend([edit(&p), Entry::Line]);
            v.extend(cmds(&[Extrude, Revolve, Hole, SkinPull]));
            v.extend([Entry::Line, cmd(ExportSketch), Entry::Line, rename(&p)]);
            v.push(hide(d.seen(*i), Job::Toggle(p.clone())).key("").put());
            v.extend([Entry::Line, toss(&p)]);
        }
        Some(p @ (Pick::Plane(_) | Pick::Axis(_) | Pick::Step(_))) => {
            let own = if let Pick::Plane(PlaneRef::Made(i)) | Pick::Axis(AxisRef::Made(i)) | Pick::Step(i) = p { Some(*i) } else { None };
            if own.is_some() {
                v.push(edit(p));
            }
            if let Pick::Plane(_) = p {
                v.extend(cmds(&[Sketch, PlaneOffset, LookAt]));
            }
            if let Some(i) = own {
                v.extend([Entry::Line, rename(p)]);
                v.push(hide(d.seen(i), Job::Toggle(p.clone())).key("").put());
                v.extend([Entry::Line, toss(p)]);
            } else {
                v.extend([Entry::Line, cmd(Origin)]);
            }
        }
        _ => {
            v.extend(cmds(&[Sketch, Box, Cylinder]));
            v.extend([Entry::Line, paste(clip), Entry::Line]);
            v.extend(cmds(&[Fit, Home, Edges, Origin]));
            let any = !d.solo.is_empty() || d.design.state().bodies.iter().any(|b| d.hidden(b.id));
            v.push(Item::job(Icon::Eye, BLUE, t("Alle Körper einblenden", "Show All Bodies"), Job::ShowAll).able(any).put());
        }
    }
    v
}
/// Einträge beim Skizzieren: oben, was gerade ansteht, dann alles zur Auswahl, sonst die Werkzeuge.
pub fn drawn(s: &SketchEdit) -> Vec<Entry> {
    use CadCmd::*;
    let pen = |icon, tone, name: &str, p| Item::job(icon, tone, name, Job::Pen(p));
    // Alles, was man per Rechtsklick sucht, steht auch in der einfachen Anzeige.
    let plain = |c: CadCmd| Item::job(c.icon(), c.tone(), c.name(), Job::Cmd(c)).key(c.key()).put();
    let mut v = vec![];
    if s.busy() {
        v.push(pen(Icon::Check, GREEN, t("Form übernehmen", "Finish shape"), Pen::Shape(true)).key(t("Eingabe", "Enter")).put());
        v.push(pen(Icon::Close, ORANGE, t("Form verwerfen", "Discard shape"), Pen::Shape(false)).key("Esc").put());
        v.push(Entry::Line);
    }
    if let Some(c) = s.last.or(Some(s.tool)).filter(|c| !matches!(c, DrawSelect | Shift)) {
        v.push(Item::job(c.icon(), c.tone(), &t("Noch einmal: {}", "Repeat: {}").replace("{}", c.name()), Job::Cmd(c)).put());
        v.push(Entry::Line);
    }
    if s.sel.is_empty() || s.busy() {
        v.extend([DrawSelect, DrawLine, DrawRect, DrawCircle].map(plain));
        v.push(Item::more(Icon::Polygon, BLUE, t("Weitere Formen", "More shapes"), cmds(&[DrawRectMid, DrawRect3, DrawCircle2, DrawCircle3, DrawArc, DrawArcMid, DrawArcOn, DrawPolygon, DrawSlot, DrawEllipse, DrawSpline, DrawPoint, DrawText])).put());
        v.push(Entry::Line);
        v.extend([Dim, Trim, Round, Bevel, Project].map(plain));
        v.push(Entry::Line);
        v.push(pen(Icon::PathSelect, BLUE, t("Alles auswählen", "Select all"), Pen::All).able(!s.sk.curves.is_empty()).put());
    } else {
        if s.movable() {
            v.push(pen(Icon::Move, BLUE, t("Verschieben", "Move"), Pen::Move(false)).put());
            v.push(pen(Icon::Duplicate, BLUE, t("Kopieren und verschieben", "Copy and move"), Pen::Move(true)).put());
            v.push(Item::more(Icon::CadPatRect, BLUE, t("Vervielfältigen", "Repeat in a pattern"), vec![plain(GridCopy), plain(RingCopy)]).put());
            v.push(Entry::Line);
        }
        if s.dimmable() {
            v.push(plain(Dim));
        }
        if s.picked_curves() {
            v.push(plain(Offset));
            v.push(Item::job(Aux.icon(), Aux.tone(), Aux.name(), Job::Cmd(Aux)).on(s.sel.iter().filter_map(|i| s.sk.curves.get(i)).all(|c| c.aux)).put());
        }
        let l = s.fitting();
        if !l.is_empty() {
            v.push(Item::more(Icon::CadSame, ORANGE, t("Bedingungen", "Constraints"), l.into_iter().map(plain).collect()).put());
        }
        if s.tied() {
            v.push(pen(Icon::CadEqual, ORANGE, t("Aus Gruppe lösen", "Detach from group"), Pen::Leave).put());
        }
        v.push(Entry::Line);
        v.push(pen(Icon::PathSelect, BLUE, t("Alles auswählen", "Select all"), Pen::All).put());
        v.push(pen(Icon::Trash, BLUE, t("Löschen", "Delete"), Pen::Delete).key(delete_key()).red().put());
    }
    let (back, on) = s.can_undo();
    v.extend([
        Entry::Line,
        pen(Icon::Undo, BLUE, &Cmd::Undo.name(), Pen::Undo(true)).key(Cmd::Undo.shortcut_text()).able(back).put(),
        pen(Icon::Redo, BLUE, &Cmd::Redo.name(), Pen::Undo(false)).key(Cmd::Redo.shortcut_text()).able(on).put(),
        Entry::Line,
        pen(Icon::Check, GREEN, t("Skizze fertig", "Finish Sketch"), Pen::End(true)).put(),
    ]);
    v
}
fn paste(clip: bool) -> Entry {
    Item::job(Icon::Paste, BLUE, t("Einfügen", "Paste"), Job::Paste).key(Cmd::Paste.shortcut_text()).able(clip).put()
}
fn solo(d: &CadDoc) -> Entry {
    let name = if d.solo.is_empty() { t("Isolieren", "Isolate") } else { t("Isolieren beenden", "End Isolation") };
    Item::job(Icon::Solo, BLUE, name, Job::Solo).key(keys_text(Modifiers::COMMAND, Key::I)).on(!d.solo.is_empty()).put()
}
fn zoom() -> Entry {
    Item::job(Icon::CadFit, BLUE, t("Auf Auswahl zoomen", "Zoom to Selection"), Job::Zoom).put()
}
/// Alles, was mit den gewählten Körpern geht.
fn body(d: &CadDoc, clip: bool) -> Vec<Entry> {
    use CadCmd::*;
    let all = d.picked_bodies();
    let look = all.first().and_then(|b| d.look(*b)).cloned().unwrap_or_default();
    let finish = Finish::of(Some(&look));
    let tone = CadCmd::ExportStl.tone();
    let stuff = MATERIALS.iter().enumerate().map(|(i, m)| {
        let l = Look { material: i, ..Default::default() };
        Item::dot(Some(l.wears().unwrap_or(super::COLOR)), loc(if de() { m.0 } else { m.1 }), Job::Material(i)).on(look.material == i).put()
    });
    let coat = |icon, name, c| Item::job(icon, BLUE, name, Job::Coat(c)).put();
    let mut skin = vec![
        coat(Icon::Undo, t("Wie der Werkstoff", "Like the Material"), Coat::Usual),
        coat(Icon::CadSphere, t("Matt", "Matte"), Coat::Matt),
        coat(Icon::CadSphere, t("Seidenmatt", "Satin"), Coat::Satin),
        coat(Icon::CadRender, t("Hochglanz", "High Gloss"), Coat::Gloss),
        coat(Icon::CadRender, t("Metall", "Metal"), Coat::Metal),
        coat(Icon::Drop, t("Glas", "Glass"), Coat::Glass),
        Entry::Line,
        Item::more(Icon::PatternStamp, BLUE, t("Textur", "Texture"), Grain::ALL.iter().map(|g| Item::job(Icon::PatternStamp, BLUE, loc(g.name(de())), Job::Coat(Coat::Grain(*g))).on(look.skin.as_ref().is_some_and(|s| s.grain == *g)).put()).collect()).pro().put(),
        Item::more(Icon::Drop, BLUE, t("Farbe", "Color"), PALETTE.iter().enumerate().map(|(i, c)| Item::dot(Some(*c), color_name(i), Job::Coat(Coat::Color(*c))).on(look.color == Some(*c)).put()).collect()).put(),
        Entry::Line,
    ];
    skin.push(Item::job(Icon::CadCoats, BLUE, Coats.name(), Job::Cmd(Coats)).put());
    skin.push(Item::job(Icon::Settings, BLUE, t("Alle Regler", "All Controls"), Job::Props).key("A").put());
    let mut tags = vec![Item::dot(None, t("Ohne Kennfarbe", "No Color Label"), Job::Tag(None)).on(look.tag.is_none()).put(), Entry::Line];
    tags.extend(PALETTE.iter().enumerate().skip(3).map(|(i, c)| Item::dot(Some(*c), color_name(i), Job::Tag(Some(*c))).on(look.tag == Some(*c)).put()));
    let clear = [1.0f32, 0.75, 0.5, 0.25, 0.1].map(|v| Item::job(Icon::Drop, BLUE, &format!("{} %", (v * 100.0).round()), Job::Clear(1.0 - v)).on((finish.clear - (1.0 - v)).abs() < 0.01).put());
    let crash = Crash::ALL.map(|c| {
        let (icon, name) = match c {
            Crash::Mesh => (Icon::CadMesh, t("Genaues Netz", "Exact Mesh")),
            Crash::Hull => (Icon::CadHull, t("Umhüllende Form", "Convex Hull")),
            Crash::Box => (Icon::CadBox, t("Quader", "Box")),
            Crash::Cylinder => (Icon::CadCylinder, t("Zylinder", "Cylinder")),
            Crash::Sphere => (Icon::CadSphere, t("Kugel", "Sphere")),
            Crash::None => (Icon::Close, t("Keine", "None")),
        };
        Item::job(icon, BLUE, name, Job::Crash(c)).on(look.crash == c).put()
    });
    let seen = all.iter().any(|b| !d.hidden(*b));
    let locked = look.locked;
    vec![
        Item::job(Icon::Move, BLUE, t("Verschieben/Kopieren", "Move/Copy"), Job::Cmd(Move)).key(Move.key()).put(),
        Item::more(Icon::CadCombine, BLUE, t("Verändern", "Modify"), cmds(&[Combine, Shell, Split, Scale, Warp, Struts, Mirror, PatRect, PatCirc, Sculpt])).put(),
        Item::job(Icon::CadComp, BLUE, t("Bauteil aus Körper erstellen", "Create Component from Body"), Job::Cmd(Component)).pro().put(),
        Entry::Line,
        Item::more(Icon::Stuff, BLUE, t("Werkstoff", "Material"), stuff.collect()).put(),
        Item::more(Icon::CadRender, BLUE, t("Erscheinungsbild", "Appearance"), skin).key("A").put(),
        Item::more(Icon::Tag, ORANGE, t("Kennfarbe", "Color Label"), tags).pro().put(),
        Item::job(Icon::Info, BLUE, t("Eigenschaften", "Properties"), Job::Props).put(),
        Entry::Line,
        Item::more(Icon::CadMesh, BLUE, t("Als Netz speichern", "Save as Mesh"), cmds(&[ExportStl, Export3mf, ExportObj, ExportPly, ExportGlb, ExportUsd])).put(),
        Item::job(Icon::CadSend, tone, Send.name(), Job::Cmd(Send)).put(),
        Item::job(Icon::Export, BLUE, t("Exportieren …", "Export…"), Job::Export).put(),
        Entry::Line,
        Item::job(Icon::Scissors, BLUE, t("Ausschneiden", "Cut"), Job::Cut).key(Cmd::Cut.shortcut_text()).able(!locked).put(),
        Item::job(Icon::Duplicate, BLUE, t("Kopieren", "Copy"), Job::Copy).key(Cmd::Copy.shortcut_text()).put(),
        paste(clip),
        Item::job(Icon::Trash, BLUE, t("Löschen", "Delete"), Job::Delete).key(delete_key()).able(!locked).red().put(),
        Item::job(Icon::CadFaceDel, BLUE, t("Samt Schritten entfernen", "Remove with Its Steps"), Job::Uproot).able(!locked).red().pro().put(),
        Item::job(Icon::Text, BLUE, t("Umbenennen", "Rename"), Job::Rename).key("F2").put(),
        Entry::Line,
        if seen { Item::job(Icon::EyeOff, BLUE, t("Ausblenden", "Hide"), Job::Seen) } else { Item::job(Icon::Eye, BLUE, t("Einblenden", "Show"), Job::Seen) }.key("V").put(),
        Item::more(Icon::Drop, BLUE, t("Deckkraft", "Opacity"), clear.to_vec()).put(),
        Item::job(Icon::Lock, ORANGE, if locked { t("Entsperren", "Unlock") } else { t("Sperren", "Lock") }, Job::Lock).on(locked).put(),
        Item::job(Icon::CadEdges, BLUE, if look.bare { t("Kantenlinien einblenden", "Show Edge Lines") } else { t("Kantenlinien ausblenden", "Hide Edge Lines") }, Job::Bare).pro().put(),
        solo(d),
        zoom(),
        Item::more(Icon::CadClash, BLUE, t("Kollisionsgeometrie", "Collision Shape"), crash.to_vec()).pro().put(),
        Entry::Line,
        Item::job(Icon::Trace, BLUE, t("Im Verlauf suchen", "Find in Timeline"), Job::Trace).put(),
        Item::job(Icon::Bake, BLUE, t("Verlauf entfernen", "Remove History"), Job::Bake).able(!locked).pro().put(),
        Item::job(Icon::CadSet, VIOLET, t("Benannte Auswahl speichern", "Save Named Selection"), Job::Cmd(KeepSet)).pro().put(),
    ]
}
/// Einträge für einen Schritt der Zeitleiste.
pub fn step(d: &CadDoc, i: usize) -> Vec<Entry> {
    let Some(s) = d.design.model.steps.get(i) else { return vec![] };
    let p = Pick::Step(s.id);
    vec![
        Item::job(Icon::Pencil, ORANGE, t("Bearbeiten", "Edit"), Job::Open(p.clone())).put(),
        Item::job(if s.off { Icon::StepPlay } else { Icon::Pause }, ORANGE, if s.off { t("Wieder einschalten", "Turn on again") } else { t("Aussetzen", "Suppress") }, Job::Off(s.id)).put(),
        Item::job(Icon::StepLast, GREEN, t("Zeitmarke hierher", "Move marker here"), Job::To(i + 1)).put(),
        Entry::Line,
        Item::job(Icon::Trash, BLUE, t("Löschen", "Delete"), Job::Drop(p)).key(delete_key()).red().put(),
    ]
}

/// Zeichnet ein Menü. Ist es höher als das Fenster, lässt es sich rollen.
pub fn show(ui: &mut Ui, l: &[Entry], simple: bool, out: &mut Vec<Job>) {
    let mut v: Vec<&Entry> = vec![];
    for e in l {
        match e {
            Entry::Line if matches!(v.last(), None | Some(Entry::Line)) => {}
            Entry::Item(i) if simple && i.pro => {}
            e => v.push(e),
        }
    }
    if matches!(v.last(), Some(Entry::Line)) {
        v.pop();
    }
    let wide = |s: &str, n: f32| ui.painter().layout_no_wrap(s.into(), FontId::proportional(n), Color32::PLACEHOLDER).size().x;
    let (mut name, mut end) = (0.0f32, 0.0f32);
    for e in &v {
        if let Entry::Item(i) = e {
            name = name.max(wide(&i.name, 12.5));
            end = end.max(if i.key.is_empty() { 0.0 } else { wide(&i.key, 11.5) + 16.0 } + if matches!(i.then, Then::More(_)) { 16.0 } else { 0.0 });
        }
    }
    let w = (34.0 + name + end + 14.0).ceil().max(150.0);
    let all: f32 = v.iter().map(|e| if matches!(e, Entry::Line) { 7.0 } else { 24.0 }).sum();
    let high = (ui.ctx().content_rect().height() - 40.0).min(all);
    ui.set_width(w);
    ScrollArea::vertical().max_height(high).min_scrolled_height(high).show(ui, |ui| {
        ui.set_width(w);
        ui.spacing_mut().item_spacing.y = 0.0;
        for e in v {
            match e {
                Entry::Line => {
                    let (r, _) = ui.allocate_exact_size(vec2(w, 7.0), Sense::hover());
                    ui.painter().hline(r.x_range().shrink(6.0), r.center().y, Stroke::new(1.0, tk().border));
                }
                Entry::Item(i) => row(ui, i, w, simple, out),
            }
        }
    });
}
fn row(ui: &mut Ui, i: &Item, w: f32, simple: bool, out: &mut Vec<Job>) {
    let k = tk();
    let (r, x) = ui.allocate_exact_size(vec2(w, 24.0), if i.able { Sense::click() } else { Sense::hover() });
    x.widget_info(|| WidgetInfo::selected(Role::Button, i.able, i.on, &i.name));
    let open = MenuState::from_ui(ui, |s, _| s.open_item == Some(SubMenu::id_from_widget_id(x.id)));
    if i.able && (x.hovered() || x.has_focus() || open) {
        ui.painter().rect_filled(r, k.rad(0.6), if i.red { k.danger.gamma_multiply(0.16) } else { k.soft });
    }
    let fade = if i.able { 1.0 } else { 0.35 };
    let at = r.left_center() + vec2(16.0, 0.0);
    match i.mark {
        Mark::Icon(icon, tone) => icons::paint_color(ui.painter(), Rect::from_center_size(at, Vec2::splat(17.0)), icon, tone, fade),
        Mark::Dot(Some(c)) => _ = ui.painter().circle(at, 6.0, crate::widgets::rgb(c), Stroke::new(1.0, k.border2)),
        Mark::Dot(None) => _ = ui.painter().circle_stroke(at, 6.0, Stroke::new(1.4, k.muted)),
    }
    let col = if !i.able { k.muted.gamma_multiply(0.7) } else if i.red { k.danger } else { k.text };
    ui.painter().text(r.left_center() + vec2(32.0, 0.0), Align2::LEFT_CENTER, &i.name, FontId::proportional(12.5), col);
    let more = matches!(i.then, Then::More(_));
    let mut end = r.max.x - 8.0;
    if more {
        icons::paint(ui.painter(), Rect::from_center_size(pos2(end - 4.0, at.y), Vec2::splat(13.0)), Icon::Right, k.muted);
        end -= 16.0;
    } else if i.on {
        icons::paint(ui.painter(), Rect::from_center_size(pos2(end - 5.0, at.y), Vec2::splat(13.0)), Icon::Check, k.accent2);
        end -= 16.0;
    }
    ui.painter().text(pos2(end, at.y), Align2::RIGHT_CENTER, &i.key, FontId::proportional(11.5), k.muted.gamma_multiply(fade));
    match &i.then {
        Then::Do(j) => {
            if x.clicked() {
                out.push(j.clone());
                ui.close();
            }
        }
        Then::More(l) => _ = SubMenu::new().show(ui, &x, |ui| show(ui, l, simple, out)),
    }
}

impl App {
    /// Tasten für gewählte Körper. Gibt an, ob die Eingabe damit erledigt ist.
    pub fn body_key(&mut self, e: &Event) -> bool {
        let Some(d) = self.m() else { return false };
        let any = !d.picked_bodies().is_empty();
        let job = match e {
            Event::Copy if any => Job::Copy,
            Event::Cut if any => Job::Cut,
            Event::Paste(_) if self.cad.clip.is_some() => Job::Paste,
            Event::Key { key, pressed: true, modifiers: m, repeat: false, .. } if !m.alt && !m.shift => match (m.command, key) {
                (true, Key::I) if any || !d.solo.is_empty() => Job::Solo,
                (false, Key::V) if any => Job::Seen,
                (false, Key::A) if any => Job::Props,
                (false, Key::F2) if any => Job::Rename,
                _ => return false,
            },
            _ => return false,
        };
        self.cad_job(job);
        true
    }
    pub fn cad_job(&mut self, j: Job) {
        if let Job::Cmd(c) = j {
            return self.cad_run(c);
        }
        if let Job::Pen(p) = j {
            return self.sketch_pen(p);
        }
        if !matches!(self.m().map(|d| &d.mode), Some(Mode::Idle)) {
            return;
        }
        let list = self.m().map(CadDoc::picked_bodies).unwrap_or_default();
        let look = |a: &mut App, label: &str, f: &dyn Fn(&mut Look)| {
            let Some(d) = a.mm() else { return };
            let own: Vec<BodyId> = list.iter().map(|b| d.design.model.asm.source(*b)).collect();
            d.design.edit(label, |m| own.iter().for_each(|b| f(m.look_mut(*b))));
            d.touch();
        };
        match j {
            Job::Cmd(_) | Job::Pen(_) => {}
            Job::Open(p) => self.cad_do(Act::Open(p)),
            Job::Name(p) => self.cad_do(Act::Rename(p)),
            Job::Toggle(p) => self.cad_do(Act::Seen(p)),
            Job::Off(i) => self.cad_do(Act::Off(i)),
            Job::To(i) => self.cad_do(Act::To(i)),
            Job::Drop(Pick::Step(i) | Pick::Sketch(i) | Pick::Plane(PlaneRef::Made(i)) | Pick::Axis(AxisRef::Made(i))) => self.cad_do(Act::Del(i)),
            Job::Drop(p) => self.cad_do(Act::Drop(p)),
            Job::ShowAll => {
                let Some(d) = self.mm() else { return };
                d.solo.clear();
                if d.design.state().bodies.iter().any(|b| d.hidden(b.id)) {
                    d.design.edit(t("Sichtbarkeit", "Visibility"), |m| {
                        m.looks.iter_mut().for_each(|l| l.hidden = false);
                        m.asm.comps.iter_mut().for_each(|c| c.hidden = false);
                    });
                }
                d.touch();
            }
            Job::Solo => {
                let Some(d) = self.mm() else { return };
                if d.solo.is_empty() {
                    d.solo = d.here().bodies.iter().map(|b| b.id).filter(|b| !list.contains(b)).collect();
                } else {
                    d.solo.clear();
                }
                d.rev += 1;
                d.pose();
            }
            Job::Paste => self.body_paste(),
            _ if list.is_empty() => self.toast(t("Zuerst einen oder mehrere Körper wählen.", "Select one or more bodies first.")),
            Job::Material(i) => look(self, t("Werkstoff", "Material"), &|l| l.dress(i)),
            Job::Coat(c) => look(self, t("Erscheinungsbild", "Appearance"), &|l| c.put(l)),
            Job::Tag(c) => look(self, t("Kennfarbe", "Color Label"), &|l| l.tag = c),
            Job::Clear(v) => look(self, t("Deckkraft", "Opacity"), &|l| l.clear = Some(v)),
            Job::Crash(c) => look(self, t("Kollisionsgeometrie", "Collision Shape"), &|l| l.crash = c),
            Job::Bare => {
                let on = !self.m().and_then(|d| d.look(list[0])).is_some_and(|l| l.bare);
                look(self, t("Kantenlinien", "Edge lines"), &|l| l.bare = on);
            }
            Job::Lock => {
                let on = !self.m().is_some_and(|d| d.locked(list[0]));
                look(self, if on { t("Sperren", "Lock") } else { t("Entsperren", "Unlock") }, &|l| l.locked = on);
            }
            Job::Seen => {
                let Some(d) = self.mm() else { return };
                let h = list.iter().any(|b| !d.hidden(*b));
                d.solo.retain(|b| !list.contains(b));
                look(self, t("Sichtbarkeit", "Visibility"), &|l| l.hidden = h);
            }
            Job::Props => {
                if let Some(d) = self.mm() {
                    d.sel = list.into_iter().map(|b| (Pick::Body(b), [0.0; 3])).collect();
                    d.rev += 1;
                }
                self.cad.unfold = Some(0);
            }
            Job::Rename => {
                // Die Zeile muss im Browser zu sehen sein.
                self.cad.search.clear();
                self.ui.panels_hidden = false;
                self.ctx.data_mut(|d| {
                    d.insert_persisted(Id::unique(("cad-group", t("Körper", "Bodies"))), true);
                    d.insert_persisted(Id::unique(("cad-card", true, t("Browser", "Browser"))).with("open"), true);
                });
                self.cad_do(Act::Rename(Pick::Body(list[0])));
            }
            Job::Zoom => {
                let Some(d) = self.mm() else { return };
                let mut b = Bounds::default();
                d.here().bodies.iter().filter(|x| list.contains(&x.id)).for_each(|x| b.join(&x.solid.bounds()));
                let mut g = d.goal.unwrap_or(d.cam);
                g.fit(&b, 1.4);
                d.goal = Some(g);
            }
            Job::Export => self.cad_export_any(),
            Job::Copy => _ = self.body_copy(&list),
            Job::Cut => {
                if !self.held_back(&list) && self.body_copy(&list) {
                    self.run(Cmd::Clear);
                }
            }
            Job::Delete => self.run(Cmd::Clear),
            Job::Uproot => {
                if self.held_back(&list) {
                    return;
                }
                let Some(d) = self.mm() else { return };
                match d.design.without(&d.sources(&list)) {
                    Some(m) => {
                        d.sel.clear();
                        d.design.edit(t("Körper samt Schritten entfernt", "Body removed with its steps"), |x| *x = m);
                        d.touch();
                    }
                    None => self.toast(t("Andere Körper bauen auf diesen Schritten auf. „Löschen“ nimmt nur den Körper heraus.", "Other bodies are built on these steps. “Delete” takes out just the body.")),
                }
            }
            Job::Trace => {
                let Some(d) = self.mm() else { return };
                let v = d.design.traces(&d.sources(&list));
                let steps = &d.design.model.steps;
                d.sel = steps.iter().filter(|s| v.contains(&s.id)).map(|s| (step_pick(s.id, &s.kind), [0.0; 3])).collect();
                d.rev += 1;
                self.cad.seek = v.first().copied();
                self.toast(t("Schritte, aus denen der Körper entstanden ist: {}. Sie sind in der Zeitleiste markiert.", "Steps that made this body: {}. They are marked in the timeline.").replace("{}", &v.len().to_string()));
            }
            Job::Bake => self.body_bake(&list),
        }
    }
    /// Meldet gesperrte Körper, statt sie anzutasten.
    fn held_back(&mut self, l: &[BodyId]) -> bool {
        let no = self.m().is_some_and(|d| l.iter().any(|b| d.locked(*b)));
        if no {
            self.toast(guarded());
        }
        no
    }
    fn body_copy(&mut self, l: &[BodyId]) -> bool {
        let Some(d) = self.m() else { return false };
        // So, wie die Körper gerade stehen, auch in einem bewegten Bauteil.
        let st = d.world.state.clone();
        let items: Vec<(BodyId, Loose)> = l
            .iter()
            .filter_map(|b| {
                let src = d.design.model.asm.source(*b);
                let mut x = d.design.loose(src, d.body_name(*b))?;
                x.solid = st.body(*b).ok()?.solid.clone();
                (x.look.hidden, x.look.locked) = (false, false);
                Some((src, x))
            })
            .collect();
        if items.is_empty() {
            return false;
        }
        // Mit den Namen in der Zwischenablage des Systems meldet sich beim Einfügen auch das Fenster.
        self.ctx.copy_text(items.iter().map(|i| i.1.look.name.as_str()).collect::<Vec<_>>().join("\n"));
        self.cad.clip = Some(Clip { uid: d.uid, items });
        self.toast(t("Kopiert.", "Copied."));
        true
    }
    fn body_paste(&mut self) {
        let Some(c) = self.cad.clip.clone() else { return self.toast(t("Es ist noch kein Körper kopiert.", "No body has been copied yet.")) };
        let Some(d) = self.mm() else { return };
        let st = d.design.state();
        d.film_close();
        d.sel.clear();
        if c.uid == d.uid && c.items.iter().all(|i| st.body(i.0).is_ok()) {
            // Im selben Modell bleibt die Kopie mit dem Vorbild verbunden und lässt sich gleich an ihren Platz ziehen.
            let bodies: Vec<BodyId> = c.items.iter().map(|i| i.0).collect();
            let mut b = Bounds::default();
            st.bodies.iter().filter(|x| bodies.contains(&x.id)).for_each(|x| b.join(&x.solid.bounds()));
            let shift: [Num; 3] = [view::nice(b.size()[0].max(1.0) * 1.2), 0.0, 0.0].map(Num::from);
            let kind = Kind::Move { bodies, shift, axis: AxisRef::default(), angle: 0.0.into(), spin: [0.0; 3].map(Num::from), copy: true };
            let old = d.design.model.clone();
            let id = d.design.model.push(kind.clone());
            for (n, (_, x)) in c.items.iter().enumerate() {
                let name = format!("{} {}", x.look.name, t("Kopie", "copy"));
                d.design.model.looks.push(Look { body: BodyId(id, n as u32), name, ..x.look.clone() });
            }
            d.open_form(Form::new(id, true, kind, Part::Main, true, old));
            return;
        }
        let new = d.design.edit(t("Einfügen", "Paste"), |m| c.items.into_iter().map(|i| m.insert(i.1)).collect::<Vec<_>>());
        d.touch();
        d.sel = new.into_iter().map(|b| (Pick::Body(b), [0.0; 3])).collect();
        self.cad_job(Job::Zoom);
        self.toast(t("Als feste Form eingefügt.", "Pasted as a fixed shape."));
    }
    fn body_bake(&mut self, l: &[BodyId]) {
        if self.held_back(l) {
            return;
        }
        let Some(d) = self.mm() else { return };
        let own = d.sources(l);
        if own.iter().any(|b| d.design.model.asm.owner(*b).is_some()) {
            return self.toast(t("Der Körper gehört zu einem Bauteil. Löse es zuerst auf.", "The body belongs to a component. Dissolve it first."));
        }
        let named = own.iter().map(|b| (*b, d.body_name(*b))).collect::<Vec<_>>();
        let n = d.design.traces(&own).len();
        match d.design.bake(t("Verlauf entfernen", "Remove History"), &named) {
            Some(new) => {
                d.touch();
                d.sel = new.into_iter().map(|b| (Pick::Body(b), [0.0; 3])).collect();
                self.toast(t("{} Schritte sind jetzt eine feste Form. Rückgängig stellt sie wieder her.", "{} steps are now one fixed shape. Undo brings them back.").replace("{}", &n.to_string()));
            }
            None => self.toast(t("Andere Körper brauchen diese Schritte. Der Verlauf bleibt deshalb stehen.", "Other bodies need these steps, so the history stays.")),
        }
    }
}
impl CadDoc {
    fn sources(&self, l: &[BodyId]) -> Vec<BodyId> {
        let mut v: Vec<BodyId> = l.iter().map(|b| self.design.model.asm.source(*b)).collect();
        v.sort();
        v.dedup();
        v
    }
}
/// Auswahl ohne Stelle, etwa aus dem Browser.
pub fn plain(p: &Pick) -> (Pick, V3) {
    (p.clone(), [0.0; 3])
}
