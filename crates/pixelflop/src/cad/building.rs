//! Geschosse, Raumliste und die Auswahl der Möbel.

use super::form::num_field;
use super::CadDoc;
use crate::app::App;
use crate::icons::Icon;
use crate::lang::{de, loc, t};
use crate::theme::{semibold, tk};
use crate::widgets::{choice, hint, icon_button, primary, tick};
use eframe::egui::*;
use pixelflop_cad::expr::Num;
use pixelflop_cad::furnish::{Piece, Room, Stuff};
use pixelflop_cad::house::{FIRST, Label, Sign, Storey};
use pixelflop_cad::make::inside;
use pixelflop_cad::math::{Bounds, Frame as Base, V3};
use pixelflop_cad::model::{Kind, Look, Model, PlaneDef, State, Step};
use pixelflop_cad::refs::{BodyId, PlaneRef};
use pixelflop_cad::skin::Finish;
use pixelflop_cad::trace::{Part, Shot, render};
use pixelflop_cad::view::{Camera, Item};
use std::sync::Arc;

/// Ein Geschoss mit allem, was darin steht.
#[derive(Clone, Debug, PartialEq)]
pub struct Floor {
    /// Schritt der Ebene; 0 ist das Erdgeschoss.
    pub plane: u32,
    pub name: String,
    pub z: f64,
    pub bodies: Vec<BodyId>,
}
/// Zeile der Raumliste. Längen in mm, Fläche in mm².
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub wall: u32,
    pub at: V3,
    pub name: String,
    pub area: f64,
    pub round: f64,
    pub h: f64,
    /// Nummer des Geschosses.
    pub floor: usize,
}
/// Angaben für ein neues Geschoss.
#[derive(Clone)]
pub struct Plan {
    pub slab: bool,
    pub t: Num,
    pub copy: bool,
}
impl Default for Plan {
    fn default() -> Self {
        Plan { slab: true, t: "200".into(), copy: true }
    }
}
fn walls(m: &Model, b: BodyId) -> bool {
    b.1 == 0 && matches!(m.step(b.0), Some(Step { kind: Kind::Wall { .. }, .. }))
}
fn slab(m: &Model, b: BodyId) -> bool {
    matches!(m.step(b.0), Some(Step { kind: Kind::Slab { .. }, .. }))
}
/// Räume mit den Namen aus dem Modell.
pub fn signs(m: &Model, st: &State) -> Vec<Sign> {
    let mut list = st.signs.clone();
    for s in &mut list {
        if let Sign::Room { wall, room, name } = s {
            let Some(Step { kind: Kind::Wall { sketch, .. }, .. }) = m.step(wall.0) else { continue };
            let Some(f) = st.sketches.get(sketch).map(|s| s.frame) else { continue };
            *name = m.rooms.iter().find(|l| l.wall == wall.0 && inside(&room.rim, f.to2(l.at))).map(|l| l.name.clone()).unwrap_or_default();
        }
    }
    list
}
impl CadDoc {
    /// Geschosse von unten nach oben.
    pub fn floors(&self) -> Vec<Floor> {
        let m = &self.design.model;
        let st = self.design.state();
        let mut l: Vec<Floor> = m.storeys.iter().filter(|s| s.plane != 0).filter_map(|s| Some(Floor { plane: s.plane, name: s.name.clone(), z: st.planes.get(&s.plane)?.o[2], bodies: vec![] })).collect();
        let own = m.storeys.iter().find(|s| s.plane == 0).map(|s| s.name.clone()).unwrap_or_default();
        l.push(Floor { plane: 0, name: own, z: 0.0, bodies: vec![] });
        l.sort_by(|a, b| a.z.total_cmp(&b.z));
        let ground = l.iter().position(|f| f.plane == 0).unwrap_or(0);
        for (i, f) in l.iter_mut().enumerate().filter(|f| f.1.name.is_empty()) {
            f.name = match i as isize - ground as isize {
                0 => t("Erdgeschoss", "Ground Floor").into(),
                n if n < 0 => t("Untergeschoss", "Basement").into(),
                n if de() => format!("{n}. Obergeschoss"),
                n => format!("{} {}", t("Obergeschoss", "Upper Floor"), n),
            };
        }
        for b in &st.bodies {
            let z = b.solid.bounds().center()[2];
            let i = l.iter().rposition(|f| f.z <= z + 1.0).unwrap_or(0);
            l[i].bodies.push(b.id);
        }
        l
    }
    /// Alle Räume, nach Geschoss und Größe.
    pub fn rooms(&self) -> Vec<Row> {
        let st = self.design.state();
        let floors = self.floors();
        let mut l: Vec<Row> = signs(&self.design.model, &st)
            .into_iter()
            .filter_map(|s| match s {
                Sign::Room { wall, room, name } if st.body(wall).is_ok() => Some(Row { wall: wall.0, at: room.at, name, area: room.area, round: room.round, h: room.h, floor: floors.iter().rposition(|f| f.z <= room.at[2] + 1.0).unwrap_or(0) }),
                _ => None,
            })
            .collect();
        l.sort_by(|a, b| a.floor.cmp(&b.floor).then(b.area.total_cmp(&a.area)));
        l
    }
    /// Stelle im Raum, in der Ebene der Skizze dieser Wände.
    pub fn room_spot(&self, wall: u32, p: V3) -> [f64; 2] {
        let st = self.design.state();
        let Some(Step { kind: Kind::Wall { sketch, .. }, .. }) = self.design.model.step(wall) else { return [f64::NAN; 2] };
        st.sketches.get(sketch).map_or([f64::NAN; 2], |s| s.frame.to2(p))
    }
    pub fn room_name(&mut self, row: &Row, name: &str) {
        let st = self.design.state();
        let Some(Step { kind: Kind::Wall { sketch, .. }, .. }) = self.design.model.step(row.wall) else { return };
        let Some(f) = st.sketches.get(sketch).map(|s| s.frame) else { return };
        let rim = st.signs.iter().find_map(|s| match s {
            Sign::Room { wall, room, .. } if wall.0 == row.wall && room.at == row.at => Some(room.rim.clone()),
            _ => None,
        });
        let Some(rim) = rim else { return };
        self.design.edit(t("Raum benannt", "Room named"), |m| {
            m.rooms.retain(|l| l.wall != row.wall || !inside(&rim, f.to2(l.at)));
            if !name.trim().is_empty() {
                m.rooms.push(Label { wall: row.wall, at: row.at, name: name.trim().into() });
            }
        });
    }
    pub fn floor_name(&mut self, plane: u32, name: &str) {
        self.design.edit(t("Geschoss benannt", "Storey named"), |m| match m.storeys.iter_mut().find(|s| s.plane == plane) {
            Some(s) => s.name = name.trim().into(),
            None => m.storeys.push(Storey { plane, name: name.trim().into() }),
        });
    }
    /// Setzt ein Geschoss auf die obersten Wände und gibt dessen Ebene zurück.
    pub fn floor_add(&mut self, plan: &Plan) -> Result<u32, pixelflop_cad::Error> {
        let st = self.design.state();
        let t_ = plan.t.get(&self.design.vars)?;
        let m = &self.design.model;
        let top = |f: fn(&Model, BodyId) -> bool| st.bodies.iter().filter(|b| f(m, b.id)).map(|b| b.solid.bounds().max[2]).fold(f64::NEG_INFINITY, f64::max);
        let (high, deck) = (top(walls), top(slab));
        if !high.is_finite() {
            return Err(pixelflop_cad::Error::NoWalls);
        }
        // Liegt schon eine Decke auf den Wänden, kommt keine zweite.
        let need = deck <= high + 1.0;
        let z = if need && plan.slab { high + t_ } else { high.max(deck) };
        let last: Vec<u32> = st.bodies.iter().filter(|b| walls(m, b.id) && b.solid.bounds().max[2] > high - 1.0).map(|b| b.id.0).collect();
        let old = self.design.model.clone();
        let id = self.design.edit(t("Neues Geschoss", "New storey"), |m| {
            if need && plan.slab {
                m.push(Kind::Slab { walls: vec![], t: plan.t.clone(), over: "0".into(), below: false });
            }
            let plane = m.push(Kind::Plane { def: PlaneDef::Offset(PlaneRef::Xy, Num::from(z)) });
            if let Some(s) = m.steps.iter_mut().find(|s| s.id == plane) {
                s.hidden = true;
            }
            m.storeys.push(Storey { plane, name: String::new() });
            for w in last.iter().filter(|_| plan.copy) {
                let Some(Kind::Wall { sketch, curves, t, h, side }) = m.step(*w).map(|s| s.kind.clone()) else { continue };
                let Some(Kind::Sketch { sketch: mut s }) = m.step(sketch).map(|s| s.kind.clone()) else { continue };
                // Liegt die Skizze gerade auf dem Boden, folgt sie der neuen Ebene; sonst bleibt nur ihre Lage im Raum.
                let Some(f) = st.sketches.get(&sketch).map(|s| s.frame).filter(|f| f.n()[2] > 0.999) else { continue };
                let straight = f.x[0] > 1.0 - 1e-9 && f.o[0].abs() < 1e-9 && f.o[1].abs() < 1e-9;
                s.on = if straight { PlaneRef::Made(plane) } else { PlaneRef::Free(Base { o: [f.o[0], f.o[1], z], ..f }) };
                let sketch = m.push(Kind::Sketch { sketch: s });
                m.push(Kind::Wall { sketch, curves, t, h, side });
            }
            plane
        });
        let bad = self.design.model.steps.iter().filter(|s| old.step(s.id).is_none()).find_map(|s| self.design.error(s.id).cloned());
        if let Some(e) = bad {
            self.design.undo();
            return Err(e);
        }
        self.floor = id;
        self.touch();
        Ok(id)
    }
    /// Nur dieses Geschoss zeigen, beim zweiten Mal wieder alles.
    pub fn floor_solo(&mut self, plane: u32) {
        let other = self.floor_hides(plane);
        self.solo = if self.solo == other { vec![] } else { other };
        self.touch();
    }
    /// Was für den Blick in ein Geschoss verschwindet: die übrigen Geschosse, dazu Decke und Dach darüber.
    pub fn floor_hides(&self, plane: u32) -> Vec<BodyId> {
        let st = self.design.state();
        let m = &self.design.model;
        let lid = |b: &BodyId, z: f64| match m.step(b.0).map(|s| &s.kind) {
            Some(Kind::Roof { .. }) => true,
            Some(Kind::Slab { .. }) => st.body(*b).is_ok_and(|b| b.solid.bounds().min[2] > z + 1000.0),
            _ => false,
        };
        self.floors().iter().flat_map(|f| f.bodies.iter().filter(|b| f.plane != plane || lid(b, f.z)).copied().collect::<Vec<_>>()).collect()
    }
    /// Lage für Neues: das gewählte Geschoss und die Höhe bis zum nächsten.
    pub(super) fn seat_new(&self, k: &mut Kind) {
        let floors = self.floors();
        let Some(i) = floors.iter().position(|f| f.plane == self.floor) else { return };
        let on_floor = |on: &mut PlaneRef| {
            if *on == PlaneRef::Xy && self.floor != 0 {
                *on = PlaneRef::Made(self.floor);
            }
        };
        match k {
            Kind::Furnish { on, .. } => on_floor(on),
            Kind::Stairs { on, rise, .. } => {
                on_floor(on);
                let st = self.design.state();
                let m = &self.design.model;
                let over = st.bodies.iter().filter(|b| slab(m, b.id)).map(|b| b.solid.bounds().max[2]).filter(|z| *z > floors[i].z + 1000.0).fold(f64::INFINITY, f64::min);
                let z = floors.get(i + 1).map_or(over, |f| f.z.min(over));
                if z.is_finite() {
                    *rise = Num::from(z - floors[i].z);
                }
            }
            _ => {}
        }
    }
}
/// Stellt etwas mit dem Rücken an eine senkrechte Fläche: Lage und Drehung in der Ebene `f`.
pub(super) fn lean(f: &Base, p: V3, n: V3) -> ([f64; 2], f64) {
    let q = f.to2(p);
    let n = f.to2([f.o[0] + n[0], f.o[1] + n[1], f.o[2] + n[2]]);
    (q, n[0].atan2(-n[1]).to_degrees())
}
/// Nächste Wand neben einer Stelle: Punkt und Richtung aus der Wand heraus.
pub(super) fn beside(st: &State, m: &Model, p: V3) -> Option<(V3, V3)> {
    use pixelflop_cad::math::{dot, len, mad};
    use pixelflop_cad::solid::Surf;
    let p = [p[0], p[1], p[2] + 50.0];
    let mut best: Option<(f64, V3, V3)> = None;
    for b in st.bodies.iter().filter(|b| walls(m, b.id)) {
        for (i, x) in b.solid.faces.iter().enumerate() {
            let Surf::Plane { n, .. } = x.surf else { continue };
            let Some((q, n)) = b.solid.face_point(i as u32).map(|q| (q.0, if dot(q.1, n) < 0.0 { q.1 } else { n })).filter(|x| x.1[2].abs() < 0.02) else { continue };
            // Nur Flächen, vor denen die Stelle liegt.
            let d = dot([p[0] - q[0], p[1] - q[1], p[2] - q[2]], n);
            let foot = mad(p, n, -d);
            if d > -300.0 && b.solid.face_dist(i as u32, foot) < 1.0 && best.as_ref().is_none_or(|b| d.abs() < b.0) {
                best = Some((d.abs(), foot, n));
            }
        }
    }
    best.filter(|b| len(b.1).is_finite()).map(|b| (b.1, b.2))
}
fn meters(mm: f64, digits: usize) -> String {
    let s = format!("{mm:.digits$}");
    if de() { s.replace('.', ",") } else { s }
}
fn rooms_csv(rows: &[Row], floors: &[Floor]) -> String {
    let head = [t("Geschoss", "Storey"), t("Raum", "Room"), "m²", t("Umfang in m", "Perimeter in m"), t("Höhe in m", "Height in m"), "m³"].join(";");
    let cell = |s: &str| if s.contains([';', '"', '\n']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() };
    let mut out = format!("\u{feff}{head}\n");
    for (i, r) in rows.iter().enumerate() {
        let name = if r.name.is_empty() { format!("{} {}", t("Raum", "Room"), i + 1) } else { r.name.clone() };
        out += &format!("{};{};{};{};{};{}\n", cell(&floors[r.floor].name), cell(&name), meters(r.area / 1e6, 2), meters(r.round / 1e3, 2), meters(r.h / 1e3, 2), meters(r.area * r.h / 1e9, 2));
    }
    out += &format!("{};;{};;;{}\n", t("Summe", "Total"), meters(rows.iter().map(|r| r.area).sum::<f64>() / 1e6, 2), meters(rows.iter().map(|r| r.area * r.h).sum::<f64>() / 1e9, 2));
    out
}
/// Gerendertes Bildchen eines Möbels.
fn sample(p: Piece) -> Option<ColorImage> {
    const SIDE: usize = 128;
    let parts = p.build(p.size(), &Base::XY, 1).ok()?;
    let mut b = Bounds::default();
    let m = Model { steps: vec![Step { id: 1, name: String::new(), off: false, hidden: false, group: None, tag: None, kind: Kind::Furnish { piece: p, on: PlaneRef::Xy, at: [0.0; 3].map(Num::from), turn: 0.0.into(), size: p.size().map(Num::from) } }], ..Default::default() };
    let parts: Vec<Part> = parts
        .into_iter()
        .map(|(k, s)| {
            b.join(&s.bounds());
            let l: Option<&Look> = m.look(BodyId(1, FIRST + k as u32));
            let c = l.and_then(|l| l.color.or(l.wears())).unwrap_or(super::COLOR);
            let mut item = Item::new(Arc::new(s), c.map(|v| f32::from(v) / 255.0));
            let f = Finish::of(l);
            (item.gloss, item.metal, item.clear) = (f.gloss, f.metal, f.clear);
            Part { item, finish: f }
        })
        .collect();
    let mut cam = Camera { persp: true, yaw: 0.6, pitch: 0.4, ..Default::default() };
    cam.fit(&b, 1.0);
    cam.span *= 0.95;
    let shot = Shot { w: SIDE, h: SIDE, rays: 24, floor: false, transparent: true, ..Default::default() };
    Some(ColorImage::from_rgba_unmultiplied([SIDE, SIDE], &render(&parts, &cam, &shot, &|_| true)?))
}
/// Auswahl der Möbel mit Bildchen. Gibt ein neu gewähltes Stück zurück.
pub(super) fn pieces_ui(ui: &mut Ui, now: Piece) -> Option<Piece> {
    let k = tk();
    let id = Id::unique("cad-room");
    let mut room = ui.data(|d| d.get_temp::<Room>(id)).unwrap_or(now.room());
    let list: Vec<(Room, &str)> = Room::ALL.iter().map(|r| (*r, loc(r.name(de())))).collect();
    choice(ui, "furnish-room", &mut room, &list, 220.0);
    ui.data_mut(|d| d.insert_temp(id, room));
    let all: Vec<Piece> = Piece::ALL.iter().copied().filter(|p| p.room() == room).collect();
    let (mut made, mut got) = (false, None);
    let w = ui.available_width().min(260.0);
    let cell = vec2(w / 3.0, w / 3.0 + 14.0);
    for row in all.chunks(3) {
        let (line, _) = ui.allocate_exact_size(vec2(w, cell.y), Sense::hover());
        for (x, p) in row.iter().enumerate() {
            let name = loc(p.name(de()));
            let r = Rect::from_min_size(line.min + vec2(x as f32 * cell.x, 0.0), cell).shrink(1.5);
            let resp = ui.interact(r, Id::unique(("cad-piece", *p as usize)), Sense::click());
            let on = *p == now;
            resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on, name));
            if resp.hovered() || on {
                ui.painter().rect(r, k.rad(0.5), if on { k.accent.gamma_multiply(0.25) } else { k.panel3 }, if on { Stroke::new(1.0, k.accent) } else { Stroke::NONE }, StrokeKind::Inside);
            }
            let q = Rect::from_min_size(r.min, Vec2::splat(r.width())).shrink(4.0);
            let pic = Id::unique(("cad-piece-pic", *p as usize));
            match ui.data(|d| d.get_temp::<TextureHandle>(pic)) {
                Some(t) => _ = ui.painter().image(t.id(), q, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE),
                // Ein Bild je Durchgang, damit das Öffnen nicht stockt.
                None if !made => {
                    made = true;
                    if let Some(c) = sample(*p) {
                        let t = ui.ctx().load_texture("cad-piece", c, TextureOptions::LINEAR);
                        ui.data_mut(|d| d.insert_temp(pic, t));
                    }
                    ui.ctx().request_repaint();
                }
                None => {}
            }
            let mut job = text::LayoutJob::simple_singleline(name.into(), FontId::proportional(10.5), if on { k.text } else { k.muted });
            job.wrap = text::TextWrapping::truncate_at_width(r.width() - 4.0);
            let g = ui.fonts_mut(|f| f.layout_job(job));
            ui.painter().galley(pos2(r.center().x - g.size().x / 2.0, r.max.y - 16.0), g, k.text);
            if resp.on_hover_text(name).clicked() {
                got = Some(*p);
            }
        }
    }
    got.filter(|p| *p != now)
}
/// Name eines Teils der Einrichtung.
pub(super) fn part_name(p: Piece, i: u32) -> String {
    let name = loc(p.name(de()));
    match Stuff::ALL.get(i as usize) {
        Some(s) => format!("{name}: {}", loc(s.name(de()))),
        None => name.into(),
    }
}
impl App {
    /// Box mit Geschossen und Räumen.
    pub(super) fn building_ui(&mut self, ui: &mut Ui) {
        let k = tk();
        let Some(d) = self.m() else { return };
        let (floors, rows) = (d.floors(), d.rooms());
        let (now, vars) = (d.floor, d.design.vars.clone());
        let any = d.design.state().bodies.iter().any(|b| walls(&d.design.model, b.id));
        let solo = d.solo.clone();
        let hides: std::collections::HashMap<u32, Vec<BodyId>> = if solo.is_empty() { Default::default() } else { floors.iter().map(|f| (f.plane, d.floor_hides(f.plane))).collect() };
        let mut plan = self.cad.shelf.plan.clone();
        enum Do {
            Pick(u32),
            Name(u32, String),
            Solo(u32),
            Draw(u32),
            Add,
            Room(Row, String),
            Csv,
        }
        let mut job = None;
        ScrollArea::vertical().id_salt("cad-building").auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 5.0;
            let w = ui.available_width() - 6.0;
            ui.label(RichText::new(t("Geschosse", "Storeys")).font(semibold(12.0)));
            for f in floors.iter().rev() {
                let on = f.plane == now;
                let alone = !solo.is_empty() && solo == hides[&f.plane];
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if icon_button(ui, Icon::Eye, 22.0, alone, t("Nur dieses Geschoss zeigen", "Show only this storey")).clicked() {
                        job = Some(Do::Solo(f.plane));
                    }
                    if let Some(n) = name_field(ui, ("floor", f.plane as u64), &f.name, "", w - 44.0) {
                        job = Some(Do::Name(f.plane, n));
                    }
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    if ui.selectable_label(on, t("Hier bauen", "Work here")).on_hover_text(t("Treppen und Möbel kommen auf dieses Geschoss", "Stairs and furniture go on this storey")).clicked() {
                        job = Some(Do::Pick(f.plane));
                    }
                    if ui.button(t("Skizze", "Sketch")).on_hover_text(t("Grundriss auf dieser Höhe zeichnen", "Draw the floor plan at this height")).clicked() {
                        job = Some(Do::Draw(f.plane));
                    }
                    ui.label(RichText::new(format!("{} m", meters(f.z / 1e3, 2))).color(k.muted).size(11.5)).on_hover_text(t("Höhe des Bodens", "Height of the floor"));
                });
            }
            ui.add_space(4.0);
            if any {
                tick(ui, &mut plan.slab, t("Decke dazwischen, falls keine da ist", "Slab in between if there is none"));
                if plan.slab {
                    num_field(ui, t("Dicke", "Thickness"), &mut plan.t, &vars, "mm", &mut false);
                }
                tick(ui, &mut plan.copy, t("Wände übernehmen", "Copy the walls"));
                if primary(ui, t("Geschoss darüber", "Storey Above")).clicked() {
                    job = Some(Do::Add);
                }
            } else {
                hint(ui, t("Mit Wänden aus einer Skizze geht es los. Danach lassen sich Geschosse aufsetzen.", "Start with walls from a sketch. Then storeys can be added on top."));
            }
            ui.add_space(6.0);
            ui.label(RichText::new(t("Räume", "Rooms")).font(semibold(12.0)));
            if rows.is_empty() {
                hint(ui, t("Räume erscheinen hier, sobald Wände sie rundum einschließen.", "Rooms appear here once walls enclose them."));
            }
            for (i, r) in rows.iter().enumerate() {
                if i == 0 || rows[i - 1].floor != r.floor {
                    let sum: f64 = rows.iter().filter(|x| x.floor == r.floor).map(|x| x.area).sum();
                    ui.label(RichText::new(format!("{} · {} m²", floors[r.floor].name, meters(sum / 1e6, 2))).color(k.muted).size(11.5));
                }
                ui.horizontal(|ui| {
                    let gray = format!("{} {}", t("Raum", "Room"), i + 1);
                    if let Some(n) = name_field(ui, ("room", i as u64 ^ (u64::from(r.wall) << 20)), &r.name, &gray, w - 76.0) {
                        job = Some(Do::Room(r.clone(), n));
                    }
                    ui.label(format!("{} m²", meters(r.area / 1e6, 2))).on_hover_text(format!("{}: {} m\n{}: {} m\n{} m³", t("Umfang", "Perimeter"), meters(r.round / 1e3, 2), t("Höhe", "Height"), meters(r.h / 1e3, 2), meters(r.area * r.h / 1e9, 1)));
                });
            }
            if !rows.is_empty() && ui.button(t("Raumliste speichern …", "Save Room List…")).clicked() {
                job = Some(Do::Csv);
            }
        });
        self.cad.shelf.plan = plan.clone();
        let Some(d) = self.mm() else { return };
        match job {
            Some(Do::Pick(p)) => d.floor = p,
            Some(Do::Name(p, n)) => d.floor_name(p, &n),
            Some(Do::Solo(p)) => d.floor_solo(p),
            Some(Do::Room(r, n)) => d.room_name(&r, &n),
            Some(Do::Draw(p)) => {
                d.floor = p;
                self.cad_rest();
                self.sketch_new(if p == 0 { PlaneRef::Xy } else { PlaneRef::Made(p) });
            }
            Some(Do::Add) => {
                if let Err(e) = d.floor_add(&plan) {
                    self.cad_fail(&e);
                }
            }
            Some(Do::Csv) => {
                let (csv, name) = (rooms_csv(&rows, &floors), format!("{} {}.csv", super::cad_stem(&d.title), t("Raumliste", "Room List")));
                self.save_text(csv, &name, "csv");
            }
            None => {}
        }
    }
}
/// Textfeld, das erst beim Verlassen übernimmt.
fn name_field(ui: &mut Ui, id: (&str, u64), now: &str, gray: &str, w: f32) -> Option<String> {
    let id = Id::unique(id);
    let mut text = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| now.to_string());
    let r = ui.add(TextEdit::singleline(&mut text).id(id.with("edit")).hint_text(gray).desired_width(w.max(50.0)));
    if r.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, text));
        return None;
    }
    ui.data_mut(|d| d.remove::<String>(id));
    (r.lost_focus() && text != now).then_some(text)
}
