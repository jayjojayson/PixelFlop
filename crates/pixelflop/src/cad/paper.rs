//! Technische Zeichnungen: Blatt zeigen, Ansichten legen, bemaßen und ausgeben.

use super::cmd::CadCmd;
use super::panels::toggle;
use super::{CadDoc, Mode, cad_stem};
use crate::app::App;
use crate::files::{file_name, with_ext};
use crate::icons::Icon;
use crate::lang::{de, loc, t};
use crate::mcp::{merge, read};
use crate::mouse::{self, Place};
use crate::remote::Res;
use crate::theme::{semibold, tk};
use crate::widgets::{choice, hint, section};
use eframe::egui::*;
use pixelflop_cad::Error;
use pixelflop_cad::math::{self, V2, add2, mul2, sub2};
use pixelflop_cad::refs::{BodyId, EdgeRef, FaceRef};
use pixelflop_cad::sheet::pick::{Hit, letters};
use pixelflop_cad::sheet::{self, Auto, Block, Border, Facts, Fields, Geo, Ink, Item, Look, Mark, Owner, PAPERS, Path, Rough, SCALES, Seam, Setup, Sheet, Shown, Spot, Style, Text, Tol, View, Way, What, marks, out, page, scale_name};
use pixelflop_cad::solid::Solid;
use pixelflop_core::io::{self, write_atomic};
use serde::Deserialize;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

type Bodies = Vec<(BodyId, Arc<Solid>)>;
/// Ab so vielen Dreiecken rechnet eine Ansicht im Hintergrund.
const LARGE: usize = 60_000;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Thing {
    View(u32),
    Mark(u32),
}
struct Seen {
    key: String,
    shown: Arc<Shown>,
    points: Arc<Vec<(V2, Spot)>>,
}
type Job = (u32, String, u64, Option<Shown>);
/// Zustand beim Arbeiten auf einem Blatt.
pub struct SheetEdit {
    pub id: u32,
    /// Bildpunkte je Millimeter und Mitte des Ausschnitts; 0 zeigt das ganze Blatt.
    pub zoom: f32,
    mid: V2,
    pub tool: Option<CadCmd>,
    pub sel: Option<Thing>,
    /// Ansicht, in der das Werkzeug gerade arbeitet, und was darin schon gewählt ist.
    view: u32,
    hits: Vec<Hit>,
    line: Vec<V2>,
    /// Der Schnittverlauf ist fertig, es fehlt nur noch der Platz.
    ready: bool,
    drag: Option<(Thing, V2)>,
    seen: BTreeMap<u32, Seen>,
    bodies: Bodies,
    /// Zählt Änderungen an den Körpern.
    turn: u64,
    waits: HashMap<u32, String>,
    tx: Sender<Job>,
    rx: Receiver<Job>,
    /// Name für eine neue Vorlage.
    save: String,
    desk: Option<Desk>,
}
impl SheetEdit {
    pub fn new(id: u32) -> Self {
        let (tx, rx) = channel();
        SheetEdit { id, zoom: 0.0, mid: [0.0; 2], tool: None, sel: None, view: 0, hits: vec![], line: vec![], ready: false, drag: None, seen: BTreeMap::new(), bodies: vec![], turn: 0, waits: HashMap::new(), tx, rx, save: String::new(), desk: None }
    }
    /// Bildschirmpunkt zu einem Punkt auf dem Papier.
    pub fn screen(&self, p: V2) -> Option<Pos2> {
        Some(self.desk?.to(p))
    }
    fn reset(&mut self) {
        self.hits.clear();
        self.line.clear();
        (self.view, self.ready) = (0, false);
    }
    fn started(&self) -> bool {
        self.view != 0 || !self.hits.is_empty() || !self.line.is_empty()
    }
    /// Eingabetaste beendet einen Schnittverlauf, Escape geht einen Schritt zurück.
    pub fn enter(&mut self, ok: bool) {
        if ok {
            self.ready = self.tool == Some(CadCmd::ViewCut) && self.line.len() > 1;
        } else if self.started() {
            self.reset();
        } else if self.tool.take().is_none() {
            self.sel = None;
        }
    }
    /// Rechnet Ansichten neu, die sich geändert haben.
    fn refresh(&mut self, s: &Sheet, bodies: Bodies, wait: bool, ctx: Option<&Context>) {
        if self.bodies.len() != bodies.len() || self.bodies.iter().zip(&bodies).any(|(a, b)| a.0 != b.0 || !Arc::ptr_eq(&a.1, &b.1)) {
            self.bodies = bodies;
            self.turn += 1;
            self.waits.clear();
        }
        while let Ok((id, key, turn, shown)) = self.rx.try_recv() {
            if turn == self.turn && self.waits.get(&id) == Some(&key) {
                self.waits.remove(&id);
                self.keep(id, key, shown);
            }
        }
        self.seen.retain(|id, _| s.view(*id).is_some());
        let large = !wait && self.bodies.iter().map(|b| b.1.tris.len()).sum::<usize>() > LARGE;
        for v in &s.views {
            let Some(key) = s.show_key(v.id).map(|k| format!("{}{k}", self.turn)) else { continue };
            if self.seen.get(&v.id).is_some_and(|x| x.key == key) || self.waits.get(&v.id) == Some(&key) {
                continue;
            }
            if !large {
                self.keep(v.id, key, s.show(v.id, &self.bodies));
                continue;
            }
            self.waits.insert(v.id, key.clone());
            let (s, b, tx, id, turn, ctx) = (s.clone(), self.bodies.clone(), self.tx.clone(), v.id, self.turn, ctx.cloned());
            std::thread::spawn(move || {
                let r = s.show(id, &b);
                _ = tx.send((id, key, turn, r));
                if let Some(c) = ctx {
                    c.request_repaint();
                }
            });
        }
    }
    fn keep(&mut self, id: u32, key: String, shown: Option<Shown>) {
        match shown {
            Some(s) => {
                let points = Arc::new(s.points());
                self.seen.insert(id, Seen { key, shown: Arc::new(s), points });
            }
            None => _ = self.seen.remove(&id),
        }
    }
    fn shown(&self) -> BTreeMap<u32, Arc<Shown>> {
        self.seen.iter().map(|(i, s)| (*i, s.shown.clone())).collect()
    }
}

pub fn show_all(d: &CadDoc, s: &Sheet) -> BTreeMap<u32, Arc<Shown>> {
    let b = d.bodies();
    s.views.iter().filter_map(|v| Some((v.id, Arc::new(s.show(v.id, &b)?)))).collect()
}
/// Angaben zum Modell für Schriftfeld und Stückliste.
pub fn facts(d: &CadDoc, id: u32) -> Facts {
    let list = super::assembly::parts_list(d);
    let mut mats: Vec<&str> = list.iter().map(|l| l.material.as_str()).collect();
    mats.sort_unstable();
    mats.dedup();
    let all = &d.design.model.sheets;
    Facts {
        title: cad_stem(&d.title),
        date: String::new(),
        material: if let [m] = mats[..] { m.into() } else { String::new() },
        grams: list.iter().map(|l| l.weight * l.count as f64).sum(),
        page: [all.iter().position(|s| s.id == id).map_or(1, |i| i + 1), all.len()],
        parts: list.into_iter().map(|l| Item { name: l.name, count: l.count, material: l.material, grams: l.weight, bodies: l.at.into_iter().flatten().collect() }).collect(),
        words: page::WORDS.iter().map(|w| loc(if de() { w.0 } else { w.1 }).to_string()).collect(),
        comma: de(),
        signs: super::building::signs(&d.design.model, &d.design.state()),
    }
}
/// Heutiges Datum, im Deutschen mit Punkten.
fn today() -> String {
    let z = (crate::update::now() / 86400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (day, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + i64::from(m <= 2);
    if de() { format!("{day:02}.{m:02}.{y}") } else { format!("{y}-{m:02}-{day:02}") }
}
/// Neues Blatt mit den üblichen vier Ansichten.
pub fn sheet_new(d: &mut CadDoc, setup: &Setup, scale: Option<f64>) -> u32 {
    let mut b = math::Bounds::default();
    d.bodies().iter().for_each(|x| b.join(&x.1.bounds()));
    let mut setup = setup.clone();
    setup.fields.date = today();
    let several = super::assembly::parts_list(d).len() > 1;
    let name = format!("{} {}", t("Blatt", "Sheet"), d.design.model.sheets.len() + 1);
    let id = d.design.edit(t("Neues Blatt", "New Sheet"), |m| {
        let id = m.id();
        let views = page::start(&mut setup, &b, scale, || m.id());
        m.sheets.push(Sheet { id, name, setup, center: b.center(), views, marks: vec![], table: several });
        id
    });
    d.paper_touch();
    id
}
/// Ein Blatt mit Grundriss je Geschoss, in 1 m Höhe geschnitten. Gibt das unterste zurück.
pub fn sheet_floor(d: &mut CadDoc, setup: &Setup) -> u32 {
    let floors = d.floors();
    let several = floors.iter().filter(|f| !f.bodies.is_empty()).count() > 1;
    let mut first = None;
    for f in floors.iter().filter(|f| !several || !f.bodies.is_empty()) {
        let only = if several { f.bodies.clone() } else { vec![] };
        let mut b = math::Bounds::default();
        d.bodies().iter().filter(|x| only.is_empty() || only.contains(&x.0)).for_each(|x| b.join(&x.1.bounds()));
        if b.is_empty() && several {
            continue;
        }
        let mut setup = setup.clone();
        setup.fields.date = today();
        let base = CadCmd::FloorPlan.name().to_string();
        let name = if several { format!("{base}: {}", f.name) } else { base };
        // Die Höhe zählt ab dem Boden des Geschosses, nicht ab der Platte darunter.
        let foot = (f.z - b.min[2]).clamp(0.0, 1000.0);
        let id = d.design.edit(CadCmd::FloorPlan.name(), |m| {
            let id = m.id();
            let v = m.id();
            let mut view = page::floor(&mut setup, &b, foot + ((b.size()[2] - foot) * 0.45).min(1000.0), v);
            view.only = only;
            m.sheets.push(Sheet { id, name, setup, center: b.center(), views: vec![view], marks: vec![], table: false });
            id
        });
        d.paper_touch();
        if let Some(s) = d.design.model.sheets.iter().find(|s| s.id == id).cloned() {
            let shown = show_all(d, &s);
            auto_marks(d, id, None, &[Auto::Size], &shown);
        }
        first = first.or(Some(id));
    }
    first.unwrap_or(0)
}
/// Neues Blatt mit allen Maßen, die von selbst entstehen.
pub fn sheet_ready(d: &mut CadDoc) {
    let id = sheet_new(d, &Setup::default(), None);
    let Some(s) = d.design.model.sheets.iter().find(|s| s.id == id).cloned() else { return };
    let shown = show_all(d, &s);
    auto_marks(d, id, None, &[Auto::Size, Auto::Middle, Auto::Holes], &shown);
    if s.table {
        auto_marks(d, id, None, &[Auto::Balloons], &shown);
    }
}
pub fn sheet_gone(d: &mut CadDoc, id: u32) {
    d.design.edit(t("Blatt gelöscht", "Sheet deleted"), |m| m.sheets.retain(|s| s.id != id));
    d.paper_touch();
}
/// Setzt von selbst, was fehlt. Ohne Ansicht gelten alle geraden Ansichten und Schnitte.
pub fn auto_marks(d: &mut CadDoc, id: u32, view: Option<u32>, what: &[Auto], shown: &BTreeMap<u32, Arc<Shown>>) -> usize {
    let f = facts(d, id);
    let Some(s) = d.design.model.sheets.iter().find(|s| s.id == id) else { return 0 };
    let balloons = what == [Auto::Balloons];
    // Schrägbilder tragen keine Maße, dafür am besten die Nummern der Teile.
    let slanted = |v: &View| matches!(v.look, Look::Plain { x, y } if [x, y].iter().any(|d| d.iter().filter(|c| c.abs() > 1e-6).count() > 1));
    let list: Vec<u32> = match view {
        Some(v) => vec![v],
        None if balloons => s.views.iter().find(|v| slanted(v)).or(s.views.first()).map(|v| v.id).into_iter().collect(),
        None => s.views.iter().filter(|v| !slanted(v) && !matches!(v.look, Look::Detail { .. })).map(|v| v.id).collect(),
    };
    let (mut s, mut new) = (s.clone(), vec![]);
    for v in list {
        let Some(x) = shown.get(&v) else { continue };
        for w in what {
            for (at, what) in marks::marks_auto(&s, v, x, &f, *w) {
                // Was die Ansicht nebenan schon zeigt, steht nicht noch einmal da.
                let tie = s.view(v).and_then(|v| v.tie).filter(|_| view.is_none()).map(|t| t.1);
                if *w == Auto::Size && matches!((&what, tie), (What::Length { way: Way::Flat, .. }, Some(0)) | (What::Length { way: Way::Upright, .. }, Some(1))) {
                    continue;
                }
                s.marks.push(Mark { id: 0, view: v, at, what: what.clone() });
                new.push(Mark { id: 0, view: v, at, what });
            }
        }
    }
    let n = new.len();
    d.design.edit(t("Automatisch bemaßen", "Dimension Automatically"), |m| {
        for mut k in new {
            k.id = m.id();
            if let Some(s) = m.sheets.iter_mut().find(|s| s.id == id) {
                s.marks.push(k);
            }
        }
    });
    d.paper_touch();
    n
}
/// Ein Blatt als SVG oder DXF, oder alle angegebenen zusammen als PDF.
pub fn encode(d: &CadDoc, ids: &[u32], ext: &str) -> Result<Vec<u8>, Error> {
    let list: Vec<(&Sheet, Vec<Ink>)> = d.design.model.sheets.iter().filter(|s| ids.contains(&s.id)).map(|s| (s, page::ink(s, &show_all(d, s), &facts(d, s.id)).0)).collect();
    let (s, ink) = list.first().ok_or(Error::NoBody)?;
    Ok(match ext {
        "svg" => out::svg(s, ink).into_bytes(),
        "dxf" => out::dxf(s, ink).into_bytes(),
        _ => out::pdf(&list)?,
    })
}
impl CadDoc {
    /// Sichtbare Körper an ihrem Platz.
    pub fn bodies(&self) -> Bodies {
        let st = if self.flat() { self.design.state() } else { self.world.state.clone() };
        st.bodies.iter().filter(|b| !self.hidden(b.id)).map(|b| (b.id, b.solid.clone())).collect()
    }
    /// Nach Änderungen an einem Blatt. Das Modell bleibt dabei, wie es ist.
    pub fn paper_touch(&mut self) {
        self.rev += 1;
        self.dirty = *self.settled() != self.saved;
    }
    pub fn sheet(&self) -> Option<&Sheet> {
        let Mode::Sheet(e) = &self.mode else { return None };
        self.design.model.sheets.iter().find(|s| s.id == e.id)
    }
}

// ---- Zeichnen ----

/// Lage des Blatts im Fenster.
#[derive(Clone, Copy)]
struct Desk {
    r: Rect,
    zoom: f32,
    mid: V2,
}
impl Desk {
    fn to(&self, p: V2) -> Pos2 {
        self.r.center() + vec2((p[0] - self.mid[0]) as f32, (self.mid[1] - p[1]) as f32) * self.zoom
    }
    fn from(&self, p: Pos2) -> V2 {
        let v = (p - self.r.center()) / self.zoom;
        [self.mid[0] + v.x as f64, self.mid[1] - v.y as f64]
    }
    fn mm(&self, px: f32) -> f64 {
        (px / self.zoom) as f64
    }
}
type Glyphs = Rc<(Vec<V2>, Vec<[u32; 3]>, f64)>;
fn glyphs(text: &str, bold: bool) -> Glyphs {
    thread_local!(static SEEN: RefCell<HashMap<(String, bool), Glyphs>> = RefCell::default());
    SEEN.with(|s| {
        let mut s = s.borrow_mut();
        if s.len() > 3000 {
            s.clear();
        }
        s.entry((text.into(), bold))
            .or_insert_with(|| {
                let (p, t) = letters(text, bold);
                let w = p.iter().map(|p| p[0]).fold(0.0, f64::max);
                Rc::new((p, t, w))
            })
            .clone()
    })
}
fn paint(p: &Painter, k: &Desk, thick: f64, ink: &[Ink], color: &dyn Fn(&Ink) -> Color32) {
    let view = p.clip_rect().expand(4.0);
    for i in ink {
        let c = color(i);
        match &i.shape {
            sheet::Shape::Line(l, pen) => {
                let w = (pen.width(thick) as f32 * k.zoom).max(if pen.width(thick) > thick * 0.8 { 1.3 } else { 0.7 });
                if l.full() {
                    if let (Path::Arc { c: o, r, .. }, true) = (l, pen.dash(thick).is_empty()) {
                        p.circle_stroke(k.to(*o), *r as f32 * k.zoom, Stroke::new(w, c));
                        continue;
                    }
                }
                let pts: Vec<Pos2> = l.points(k.mm(0.2)).into_iter().map(|q| k.to(q)).collect();
                if !Rect::from_points(&pts).expand(w).intersects(view) {
                    continue;
                }
                let d: Vec<f32> = pen.dash(thick).iter().map(|v| (*v as f32 * k.zoom).max(1.2)).collect();
                if d.is_empty() {
                    p.add(Shape::line(pts, Stroke::new(w, c)));
                } else {
                    let (a, b): (Vec<f32>, Vec<f32>) = d.chunks_exact(2).map(|v| (v[0], v[1])).unzip();
                    p.extend(Shape::dashed_line_with_offset(&pts, Stroke::new(w, c), &a, &b, 0.0));
                }
            }
            sheet::Shape::Fill(l) => _ = p.add(Shape::convex_polygon(l.iter().map(|q| k.to(*q)).collect(), c, Stroke::NONE)),
            sheet::Shape::Text { at, text, size, angle, align, bold } => {
                let g = glyphs(text, *bold);
                let (s, o) = angle.sin_cos();
                let pos = |q: V2| {
                    let q = [(q[0] - g.2 * (align + 1) as f64 / 2.0) * size, q[1] * size];
                    k.to([at[0] + q[0] * o - q[1] * s, at[1] + q[0] * s + q[1] * o])
                };
                let r = Rect::from_points(&[pos([0.0, 0.0]), pos([g.2, 1.0]), pos([0.0, 1.0]), pos([g.2, 0.0])]).expand(2.0);
                if !r.intersects(view) {
                    continue;
                }
                if *size as f32 * k.zoom < 2.5 {
                    // Zu klein zum Lesen
                    p.line_segment([pos([0.0, 0.5]), pos([g.2, 0.5])], Stroke::new(1.0, c.gamma_multiply(0.35)));
                    continue;
                }
                let mut m = Mesh::default();
                g.0.iter().for_each(|q| m.colored_vertex(pos(*q), c));
                g.1.iter().for_each(|t| m.add_triangle(t[0], t[1], t[2]));
                // Ein feiner Rand glättet die Kanten der Dreiecke.
                let mut sides: HashMap<(u32, u32), ()> = HashMap::new();
                for t in &g.1 {
                    for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                        if sides.remove(&(b, a)).is_none() {
                            sides.insert((a, b), ());
                        }
                    }
                }
                let v: Vec<Pos2> = m.vertices.iter().map(|v| v.pos).collect();
                p.add(m);
                p.extend(sides.keys().map(|(a, b)| Shape::line_segment([v[*a as usize], v[*b as usize]], Stroke::new(0.6, c.gamma_multiply(0.5)))));
            }
        }
    }
}
/// Rechteck um einen Text auf dem Papier.
fn text_dist(i: &sheet::Shape, p: V2) -> Option<f64> {
    let sheet::Shape::Text { at, text, size, angle, align, .. } = i else { return None };
    let w = marks::wide(text) * size;
    let d = sub2(p, *at);
    let (s, c) = angle.sin_cos();
    let q = [d[0] * c + d[1] * s + w * (align + 1) as f64 / 2.0, d[1] * c - d[0] * s];
    let out = [(-q[0]).max(q[0] - w).max(0.0), (-q[1]).max(q[1] - size).max(0.0)];
    Some(math::len2(out))
}
fn thing_at(ink: &[Ink], s: &Sheet, seen: &BTreeMap<u32, Seen>, p: V2, r: f64) -> Option<Thing> {
    let mark = ink
        .iter()
        .filter_map(|i| {
            let Owner::Mark(m) = i.of else { return None };
            let d = match &i.shape {
                sheet::Shape::Line(l, _) => l.dist(p),
                sheet::Shape::Fill(l) => l.iter().map(|q| math::dist2(*q, p)).fold(f64::INFINITY, f64::min),
                x => text_dist(x, p)?,
            };
            (d < r).then_some((d, m))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0));
    if let Some((_, m)) = mark {
        return Some(Thing::Mark(m));
    }
    view_at(s, seen, p, r * 2.0).map(Thing::View)
}
/// Rahmen einer Ansicht auf dem Papier.
fn frame_of(s: &Sheet, v: &View, x: &Shown) -> [V2; 2] {
    let (k, d) = s.map(v.id);
    let (lo, hi) = if let Look::Detail { at, r, .. } = v.look { (sub2(at, [r, r]), add2(at, [r, r])) } else { (x.lo, x.hi) };
    [add2(mul2(lo, k), d), add2(mul2(hi, k), d)]
}
fn view_at(s: &Sheet, seen: &BTreeMap<u32, Seen>, p: V2, r: f64) -> Option<u32> {
    let size = |f: &[V2; 2]| (f[1][0] - f[0][0]) * (f[1][1] - f[0][1]);
    s.views
        .iter()
        .filter_map(|v| Some((v.id, frame_of(s, v, &seen.get(&v.id)?.shown))))
        .filter(|(_, [a, b])| p[0] > a[0] - r && p[1] > a[1] - r && p[0] < b[0] + r && p[1] < b[1] + r)
        .min_by(|a, b| size(&a.1).total_cmp(&size(&b.1)))
        .map(|v| v.0)
}

/// Was ein Klick bewirkt.
enum Step {
    Mark(u32, V2, What),
    View(View),
}
/// Runde Fläche an einer Kante.
fn round_face(x: &Shown, e: &EdgeRef) -> Option<FaceRef> {
    let (b, i) = x.state.edge(e).ok()?;
    let (id, s) = (x.state.bodies[b].id, &x.state.bodies[b].solid);
    s.edges()[i].faces.iter().filter(|f| s.faces[**f as usize].surf.axis().is_some()).filter_map(|f| FaceRef::to(id, s, *f)).find(|f| x.axis(f).is_ok())
}
/// Zeichen eines Werkzeugs für die gewählten Stellen; `q` ist die Lage des Textes in der Ansicht.
fn mark_for(tool: CadCmd, x: &Shown, hits: &[Hit], letter: String, q: V2) -> Option<What> {
    if tool == CadCmd::SheetDim {
        return x.dim(hits, q);
    }
    let Some(Hit::Spot(to)) = hits.first().cloned() else { return None };
    Some(match tool {
        CadCmd::SheetText => What::Note { to: Some(to), text: t("Hinweis", "Note").into() },
        CadCmd::SheetRough => What::Rough { to, sort: Rough::Cut, text: if de() { "Ra 3,2" } else { "Ra 3.2" }.into() },
        CadCmd::SheetWeld => What::Weld { to, seam: Seam::Fillet, size: "a3".into(), long: String::new(), tail: String::new(), both: false, around: false, site: false },
        CadCmd::SheetFrame => What::Shape { to, sort: Geo::Position, value: if de() { "0,1" } else { "0.1" }.into(), round: true, datums: vec!["A".into()] },
        CadCmd::SheetDatum => What::Datum { to, letter },
        CadCmd::SheetBalloon => What::Balloon { to },
        CadCmd::SheetCross => What::Middle { a: to, b: hits.get(1).and_then(|h| if let Hit::Spot(s) = h { Some(s.clone()) } else { None })? },
        _ => return None,
    })
}
fn plain(x: math::V3, y: math::V3, at: V2) -> View {
    View { id: 0, look: Look::Plain { x, y }, at, scale: None, tie: None, hidden: false, soft: false, label: String::new(), only: vec![] }
}
impl SheetEdit {
    /// Zeiger in den Millimetern der Ansicht, an der er hängt, auf Punkte und Richtungen gezogen.
    fn snapped(&self, s: &Sheet, id: u32, p: V2, r: f64) -> V2 {
        let (k, d) = s.map(id);
        let (q, r) = (mul2(sub2(p, d), 1.0 / k), r / k);
        let Some(x) = self.seen.get(&id) else { return q };
        if let Some(p) = x.points.iter().find(|p| math::dist2(p.0, q) < r) {
            return p.0;
        }
        let mut o = q;
        if let Some(l) = self.line.last() {
            for k in 0..2 {
                let (a, b) = ((q[k] - l[k]).abs(), (q[1 - k] - l[1 - k]).abs());
                if a < b * 0.1 {
                    o[k] = l[k];
                    return o;
                }
            }
        }
        for k in 0..2 {
            if let Some(p) = x.points.iter().map(|p| p.0[k]).filter(|v| (v - q[k]).abs() < r).min_by(|a, b| (a - q[k]).abs().total_cmp(&(b - q[k]).abs())) {
                o[k] = p;
            }
        }
        o
    }
    /// Zeichen, das beim nächsten Klick auf `p` entsteht.
    fn pending(&self, s: &Sheet, p: V2) -> Option<(u32, V2, What)> {
        let tool = self.tool?;
        if tool == CadCmd::SheetText && self.view == 0 {
            return None;
        }
        let x = self.seen.get(&self.view)?;
        let (k, d) = s.map(self.view);
        let at = sub2(p, s.place(self.view));
        let q = mul2(sub2(p, d), 1.0 / k);
        let what = mark_for(tool, &x.shown, &self.hits, s.letter(), q)?;
        Some((self.view, at, what))
    }
    /// Ansicht, die beim nächsten Klick auf `p` entsteht.
    fn coming(&self, s: &Sheet, p: V2) -> Option<View> {
        let k = s.map(self.view).0;
        Some(match self.tool? {
            CadCmd::ViewBase => {
                let [x, y] = sheet::named(if s.views.is_empty() { "front" } else { "iso" })?;
                plain(x, y, p)
            }
            CadCmd::ViewSide if self.view != 0 => {
                let of = s.view(self.view)?;
                let to = sub2(p, s.place(self.view));
                if math::len2(to) < 3.0 {
                    return None;
                }
                let (look, tie) = page::derive(s, self.view, to)?;
                View { look, tie, scale: of.scale, hidden: tie.is_some() && of.hidden, only: of.only.clone(), ..plain([0.0; 3], [0.0; 3], p) }
            }
            CadCmd::ViewCut if self.ready => {
                let l = &self.line;
                let u = math::unit2(sub2(l[1], l[0]));
                let mid = add2(mul2(add2(l[0], l[l.len() - 1]), 0.5 * k), s.map(self.view).1);
                // Der Schnitt liegt dort, wohin man schaut; bei der anderen Anordnung gegenüber.
                let to = math::dot2(sub2(p, mid), math::perp(u)) > 0.0;
                let of = s.view(self.view)?;
                let tie = if u[1].abs() < 1e-6 { Some((self.view, 0)) } else if u[0].abs() < 1e-6 { Some((self.view, 1)) } else { None };
                View { look: Look::Section { of: self.view, line: l.clone(), flip: to != s.setup.first }, label: s.letter(), tie, scale: of.scale, only: of.only.clone(), ..plain([0.0; 3], [0.0; 3], p) }
            }
            CadCmd::ViewZoom if self.line.len() == 2 => {
                let next = SCALES.iter().rev().copied().find(|v| *v >= k * 1.99).unwrap_or(k * 2.0);
                let r = math::dist2(self.line[0], self.line[1]);
                View { look: Look::Detail { of: self.view, at: self.line[0], r }, label: s.letter(), scale: Some(next), hidden: false, ..plain([0.0; 3], [0.0; 3], p) }
            }
            _ => return None,
        })
    }
    /// Verarbeitet einen Klick auf dem Papier.
    fn click(&mut self, s: &Sheet, p: V2, r: f64, double: bool) -> Option<Step> {
        let tool = self.tool?;
        if tool == CadCmd::ViewCut && self.view != 0 && !self.ready {
            let q = self.snapped(s, self.view, p, r);
            if double || self.line.last().is_some_and(|l| math::dist2(*l, q) * s.map(self.view).0 < r * 0.5) {
                self.ready = self.line.len() > 1;
            } else {
                self.line.push(q);
            }
            return None;
        }
        if tool == CadCmd::ViewZoom && self.view != 0 && self.line.len() == 1 {
            let (k, o) = s.map(self.view);
            let q = mul2(sub2(p, o), 1.0 / k);
            if math::dist2(q, self.line[0]) > 1e-3 {
                self.line.push(q);
            }
            return None;
        }
        if let Some(v) = self.coming(s, p) {
            return Some(Step::View(v));
        }
        let id = if self.view != 0 { self.view } else { view_at(s, &self.seen, p, r * 8.0).unwrap_or(0) };
        if matches!(tool, CadCmd::ViewSide | CadCmd::ViewCut | CadCmd::ViewZoom) {
            if id == 0 || matches!(s.view(id)?.look, Look::Detail { .. }) {
                return None;
            }
            if tool != CadCmd::ViewSide {
                self.line = vec![self.snapped(s, id, p, r)];
            }
            self.view = id;
            return None;
        }
        let (k, o) = s.map(id);
        let q = mul2(sub2(p, o), 1.0 / k);
        let found = self.seen.get(&id).and_then(|x| match tool {
            CadCmd::SheetDim | CadCmd::SheetCross => x.shown.near(&x.points, q, r / k),
            _ if self.hits.is_empty() => x.shown.touch(&x.points, q, r / k).map(Hit::Spot),
            _ => None,
        });
        match tool {
            CadCmd::SheetDim => {
                let more = found.filter(|h| self.hits.len() < 2 && !self.hits.contains(h));
                if let Some(h) = more {
                    let mut l = self.hits.clone();
                    l.push(h);
                    let x = self.seen.get(&id)?;
                    // Passt die zweite Stelle nicht dazu, bleibt es bei der ersten.
                    if l.len() == 1 || x.shown.dim(&l, q).is_some() {
                        (self.hits, self.view) = (l, id);
                        return None;
                    }
                }
                self.pending(s, p).map(|(v, at, w)| Step::Mark(v, at, w))
            }
            CadCmd::SheetCross => {
                let x = &self.seen.get(&id)?.shown;
                match found? {
                    Hit::Round(e, _) if self.hits.is_empty() => Some(Step::Mark(id, [0.0; 2], What::Cross { edge: e })),
                    Hit::Side(e) | Hit::Curve(e) if self.hits.is_empty() => round_face(x, &e).map(|face| Step::Mark(id, [0.0; 2], What::Axis { face })),
                    Hit::Spot(s) => {
                        self.view = id;
                        match self.hits.first() {
                            Some(Hit::Spot(a)) if *a != s => return Some(Step::Mark(id, [0.0; 2], What::Middle { a: a.clone(), b: s })),
                            Some(_) => {}
                            None => self.hits.push(Hit::Spot(s)),
                        }
                        None
                    }
                    _ => None,
                }
            }
            _ => {
                if let Some(x) = self.pending(s, p) {
                    return Some(Step::Mark(x.0, x.1, x.2));
                }
                match found {
                    Some(h) => {
                        (self.view, self.hits) = (id, vec![h]);
                        None
                    }
                    None if tool == CadCmd::SheetText => Some(Step::Mark(0, p, What::Note { to: None, text: t("Hinweis", "Note").into() })),
                    None => None,
                }
            }
        }
    }
    fn hint(&self) -> Option<&'static str> {
        let n = self.hits.len();
        Some(match self.tool? {
            CadCmd::ViewBase => t("Platz für die Ansicht anklicken", "Click where the view should go"),
            CadCmd::ViewSide if self.view == 0 => t("Ansicht anklicken, von der abgeleitet wird", "Click the view to project from"),
            CadCmd::ViewSide => t("Zur Seite ziehen und klicken, schräg ergibt ein räumliches Bild", "Move to a side and click, diagonal gives a pictorial view"),
            CadCmd::ViewCut if self.view == 0 => t("Anfang der Schnittlinie in einer Ansicht anklicken", "Click the start of the section line in a view"),
            CadCmd::ViewCut if !self.ready => t("Weitere Punkte anklicken, Doppelklick oder Eingabetaste beendet die Linie", "Click more points, double-click or Enter ends the line"),
            CadCmd::ViewCut => t("Platz für den Schnitt anklicken, die Seite bestimmt die Blickrichtung", "Click where the section should go, the side sets the viewing direction"),
            CadCmd::ViewZoom if self.view == 0 => t("Mitte der Stelle anklicken", "Click the center of the area"),
            CadCmd::ViewZoom if self.line.len() < 2 => t("Größe des Kreises anklicken", "Click the size of the circle"),
            CadCmd::ViewZoom => t("Platz für die Einzelheit anklicken", "Click where the detail should go"),
            CadCmd::SheetDim if n == 0 => t("Kante, Kreis oder Punkt anklicken", "Click an edge, circle or point"),
            CadCmd::SheetDim if n == 1 => t("Zweite Stelle anklicken oder das Maß ablegen", "Click a second spot or place the dimension"),
            CadCmd::SheetDim => t("Maß ablegen", "Place the dimension"),
            CadCmd::SheetCross if n == 0 => t("Kreis, runde Fläche oder ersten Punkt anklicken", "Click a circle, a round face or the first point"),
            CadCmd::SheetCross => t("Zweiten Punkt anklicken", "Click the second point"),
            CadCmd::SheetText if n == 0 => t("Stelle am Teil oder eine freie Stelle anklicken", "Click a spot on the part or an empty area"),
            _ if n == 0 => t("Kante oder Fläche anklicken", "Click an edge or face"),
            _ => t("Platz anklicken", "Click where it should go"),
        })
    }
}

impl App {
    pub fn paper_run(&mut self, c: CadCmd) {
        let open = matches!(self.m().map(|d| &d.mode), Some(Mode::Sheet(_)));
        if !open {
            self.cad_rest();
            let setup = self.set.sheet.clone().unwrap_or_default();
            let Some(d) = self.mm() else { return };
            if d.bodies().is_empty() {
                self.toast(t("Es gibt noch keinen Körper.", "There is no body yet."));
                return;
            }
            d.ground();
            let id = match d.design.model.sheets.last() {
                Some(s) if !matches!(c, CadCmd::SheetNew | CadCmd::FloorPlan) => s.id,
                _ if c == CadCmd::FloorPlan => sheet_floor(d, &setup),
                _ => sheet_new(d, &setup, None),
            };
            d.mode = Mode::Sheet(Box::new(SheetEdit::new(id)));
            d.rev += 1;
            if matches!(c, CadCmd::Drawing | CadCmd::SheetNew | CadCmd::FloorPlan) {
                return;
            }
        }
        let setup = self.m().and_then(|d| d.sheet()).map(|s| s.setup.clone());
        let Some(d) = self.mm() else { return };
        let list = d.bodies();
        let Some(s) = d.sheet().cloned() else { return };
        let Mode::Sheet(e) = &mut d.mode else { return };
        e.reset();
        match c {
            CadCmd::Drawing => self.cad_rest(),
            CadCmd::Fit => e.zoom = 0.0,
            CadCmd::SheetNew | CadCmd::FloorPlan => {
                let mut x = setup.unwrap_or_default();
                (x.fields.title, x.fields.number) = Default::default();
                let id = if c == CadCmd::FloorPlan { sheet_floor(d, &x) } else { sheet_new(d, &x, None) };
                d.mode = Mode::Sheet(Box::new(SheetEdit::new(id)));
            }
            CadCmd::SheetTable => self.sheet_edit(CadCmd::SheetTable.name(), |s| s.table = !s.table),
            CadCmd::SheetOut => self.sheet_out(),
            CadCmd::SheetAuto | CadCmd::SheetBalloons => {
                e.tool = None;
                e.refresh(&s, list, true, None);
                let (view, shown) = (if let Some(Thing::View(v)) = e.sel { Some(v) } else { None }, e.shown());
                let what: &[Auto] = if c == CadCmd::SheetAuto { &[Auto::Size, Auto::Middle, Auto::Holes] } else { &[Auto::Balloons] };
                if auto_marks(d, s.id, view, what, &shown) == 0 {
                    self.toast(t("Es gibt nichts zu ergänzen.", "There is nothing to add."));
                }
            }
            c => {
                (e.tool, e.sel) = ((e.tool != Some(c)).then_some(c), None);
            }
        }
    }
    /// Ändert das offene Blatt mit einem Eintrag zum Rückgängigmachen.
    fn sheet_edit(&mut self, label: &str, f: impl FnOnce(&mut Sheet)) {
        let Some(d) = self.mm() else { return };
        let Mode::Sheet(e) = &d.mode else { return };
        let id = e.id;
        d.design.edit(label, |m| {
            if let Some(s) = m.sheets.iter_mut().find(|s| s.id == id) {
                f(s);
            }
        });
        d.paper_touch();
    }
    /// Wie [`App::sheet_edit`], fasst aber gleiche Änderungen hintereinander zusammen.
    fn sheet_tweak(&mut self, label: &str, f: impl FnOnce(&mut Sheet)) {
        let Some(d) = self.mm() else { return };
        let Mode::Sheet(e) = &d.mode else { return };
        let id = e.id;
        d.design.tweak(label, |m| {
            if let Some(s) = m.sheets.iter_mut().find(|s| s.id == id) {
                f(s);
            }
        });
        d.paper_touch();
    }
    pub fn paper_delete(&mut self) {
        let Some(d) = self.mm() else { return };
        let Mode::Sheet(e) = &mut d.mode else { return };
        match e.sel.take() {
            Some(Thing::View(v)) => self.sheet_edit(t("Ansicht gelöscht", "View deleted"), |s| s.remove_view(v)),
            Some(Thing::Mark(m)) => self.sheet_edit(t("Zeichen gelöscht", "Mark deleted"), |s| s.marks.retain(|x| x.id != m)),
            None => {}
        }
    }
    fn sheet_drop(&mut self, id: u32) {
        let Some(d) = self.mm() else { return };
        sheet_gone(d, id);
        d.mode = d.design.model.sheets.last().map_or(Mode::Idle, |s| Mode::Sheet(Box::new(SheetEdit::new(s.id))));
    }
    fn sheet_out(&mut self) {
        let Some(d) = self.m() else { return };
        let Some(s) = d.sheet() else { return };
        let (id, name) = (s.id, format!("{}.pdf", cad_stem(&d.title)));
        let f = self.picker().set_title(CadCmd::SheetOut.name()).add_filter(t("PDF mit allen Blättern", "PDF with all sheets"), &["pdf"]).add_filter("DXF", &["dxf"]).add_filter("SVG", &["svg"]);
        let Some(p) = f.set_file_name(name).save_file() else { return };
        let ext = io::extension(&p);
        let (p, ext) = if ["pdf", "dxf", "svg"].contains(&ext.as_str()) { (p, ext) } else { (with_ext(p, "pdf"), "pdf".into()) };
        self.sheet_save(id, &p, &ext);
    }
    /// Schreibt das Blatt, als PDF alle zusammen.
    pub fn sheet_save(&mut self, id: u32, p: &std::path::Path, ext: &str) {
        let Some(d) = self.m() else { return };
        let ids: Vec<u32> = if ext == "pdf" { d.design.model.sheets.iter().map(|s| s.id).collect() } else { vec![id] };
        match encode(d, &ids, ext).and_then(|b| write_atomic(p, &b).map_err(|e| Error::File(e.message(de())))) {
            Ok(()) => self.toast(format!("{} {}", t("Exportiert:", "Exported:"), file_name(p))),
            Err(e) => self.cad_fail(&e),
        }
    }

    // ---- Blatt ----

    pub fn sheet_view(&mut self, ui: &mut Ui, resp: &Response, r: Rect) {
        let k = tk();
        let free = self.free_rect(r);
        let on_card = ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| self.cad.cards.iter().any(|c| c.contains(p)));
        let blocked = self.dialog.is_some();
        let Some(d) = self.mm() else { return };
        let Mode::Sheet(mut e) = std::mem::take(&mut d.mode) else { return };
        let Some(s) = d.design.model.sheets.iter().find(|s| s.id == e.id).cloned() else {
            // Das Blatt ist weg, etwa durch Rückgängig.
            if let Some(s) = d.design.model.sheets.last() {
                d.mode = Mode::Sheet(Box::new(SheetEdit::new(s.id)));
            }
            ui.ctx().request_repaint();
            return;
        };
        e.refresh(&s, d.bodies(), false, Some(ui.ctx()));
        if match e.sel {
            Some(Thing::View(v)) => s.view(v).is_none(),
            Some(Thing::Mark(m)) => !s.marks.iter().any(|x| x.id == m),
            None => false,
        } {
            e.sel = None;
        }
        // Ausschnitt
        let [pw, ph] = s.setup.paper;
        let area = free.shrink(26.0);
        let fit = (area.width() / pw as f32).min(area.height() / ph as f32).max(0.05);
        let home = Desk { r, zoom: fit, mid: [0.0; 2] };
        let center = home.from(r.center() + (r.center() - free.center()));
        if e.zoom <= 0.0 {
            (e.zoom, e.mid) = (fit, add2([pw / 2.0, ph / 2.0], center));
        }
        e.zoom = e.zoom.clamp(fit * 0.2, 200.0);
        let mut desk = Desk { r, zoom: e.zoom, mid: e.mid };
        let mouse = resp.hover_pos().filter(|_| !on_card && !blocked);
        if let (Some(p), false) = (mouse, blocked) {
            let (mut f, by) = mouse::wheel(ui, Place::Sheet);
            if e.drag.is_none() && mouse::drag(ui, resp, Place::Sheet, false, None) == Some(mouse::Job::Zoom) {
                f *= mouse::pull(ui.input(|i| i.pointer.delta()));
            }
            if by != Vec2::ZERO {
                e.mid = add2(e.mid, [-desk.mm(by.x), desk.mm(by.y)]);
                desk.mid = e.mid;
            }
            if (f - 1.0).abs() > 1e-4 {
                let at = desk.from(p);
                e.zoom = (e.zoom * f).clamp(fit * 0.2, 200.0);
                desk.zoom = e.zoom;
                e.mid = add2(e.mid, sub2(at, desk.from(p)));
                desk.mid = e.mid;
            }
        }
        let grip = 6.0;
        e.desk = Some(desk);
        let facts = facts(d, s.id);
        // Beim Ziehen zeigt das Blatt schon die neue Lage.
        let mut now = s.clone();
        let mut acts: Vec<Box<dyn FnOnce(&mut App)>> = vec![];
        if resp.drag_started_by(PointerButton::Primary) && !mouse::taken(ui.ctx(), Place::Sheet) && e.tool.is_none() {
            let from = ui.input(|i| i.pointer.press_origin()).unwrap_or_default();
            let (ink, _) = page::ink(&s, &e.shown(), &facts);
            e.drag = thing_at(&ink, &s, &e.seen, desk.from(from), desk.mm(grip)).map(|x| (x, [0.0; 2]));
            if let Some(x) = e.drag {
                e.sel = Some(x.0);
            }
        }
        let delta = ui.input(|i| i.pointer.delta());
        if let Some((_, m)) = e.drag.as_mut().filter(|_| resp.dragged_by(PointerButton::Primary)) {
            if let Some((a, b)) = ui.input(|i| Some((i.pointer.press_origin()?, i.pointer.latest_pos()?))) {
                *m = sub2(desk.from(b), desk.from(a));
            }
        } else if mouse::drag(ui, resp, Place::Sheet, false, None) == Some(mouse::Job::Pan) {
            e.mid = add2(e.mid, [-desk.mm(delta.x), desk.mm(delta.y)]);
            desk.mid = e.mid;
        }
        if let Some((x, m)) = e.drag {
            let shift = move |s: &mut Sheet| match x {
                Thing::View(v) => _ = s.view_mut(v).map(|v| v.at = add2(v.at, m)),
                Thing::Mark(k) => _ = s.mark_mut(k).map(|k| k.at = add2(k.at, m)),
            };
            if resp.drag_stopped() {
                e.drag = None;
                acts.push(Box::new(move |a| a.sheet_edit(t("Verschieben", "Move"), shift)));
            }
            shift(&mut now);
        }
        let (ink, lost) = page::ink(&now, &e.shown(), &facts);
        let at = mouse.map(|p| desk.from(p));
        let hover = at.filter(|_| e.tool.is_none() && e.drag.is_none()).and_then(|p| thing_at(&ink, &now, &e.seen, p, desk.mm(grip)));

        // Papier
        let p = ui.painter().with_clip_rect(r);
        let sheet = Rect::from_two_pos(desk.to([0.0, 0.0]), desk.to([pw, ph]));
        p.add(Shadow { offset: [0, 4], blur: 18, spread: 0, color: Color32::from_black_alpha(90) }.as_shape(sheet, 1.0));
        p.rect_filled(sheet, 0.0, Color32::WHITE);
        let (sel, over) = (e.sel, hover);
        let accent = k.accent;
        paint(&p, &desk, now.setup.line, &ink, &|i| {
            let me = match i.of {
                Owner::Mark(m) => Some(Thing::Mark(m)),
                _ => None,
            };
            if me.is_some() && me == sel {
                accent
            } else if me.is_some() && me == over {
                accent.gamma_multiply(0.8)
            } else {
                Color32::from_gray(18)
            }
        });
        for (v, strong) in [(sel, true), (over.filter(|o| Some(*o) != sel), false)] {
            let Some(Thing::View(id)) = v else { continue };
            if let (Some(v), Some(x)) = (now.view(id), e.seen.get(&id)) {
                let [a, b] = frame_of(&now, v, &x.shown);
                let f = Rect::from_two_pos(desk.to(a), desk.to(b)).expand(7.0);
                let pts = [f.left_top(), f.right_top(), f.right_bottom(), f.left_bottom(), f.left_top()];
                p.extend(Shape::dashed_line(&pts, Stroke::new(if strong { 1.6 } else { 1.0 }, accent), 6.0, 4.0));
            }
        }
        for v in now.views.iter().filter(|v| e.waits.contains_key(&v.id)) {
            super::view::tag(&p, desk.to(now.place(v.id)), t("Wird berechnet …", "Calculating…"));
        }

        // Werkzeug
        if let Some(q) = at.filter(|_| e.tool.is_some() && !resp.dragged()) {
            ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
            let reach = desk.mm(8.0);
            let tool = e.tool.unwrap_or(CadCmd::SheetDim);
            let (id, h) = (if e.view != 0 { e.view } else { view_at(&s, &e.seen, q, reach * 8.0).unwrap_or(0) }, s.setup.text);
            let (m, o) = s.map(id);
            let to = |v: V2| desk.to(add2(mul2(v, m), o));
            if let Some(x) = e.seen.get(&id) {
                let v = mul2(sub2(q, o), 1.0 / m);
                // Was ein Klick treffen würde
                if tool == CadCmd::SheetDim && e.hits.len() < 2 || tool == CadCmd::SheetCross || tool.paper() && e.hits.is_empty() && !matches!(tool, CadCmd::ViewBase | CadCmd::ViewSide | CadCmd::ViewCut | CadCmd::ViewZoom) {
                    let hit = x.shown.near(&x.points, v, reach / m);
                    glow(&p, &x.shown, &to, hit.as_ref(), accent);
                }
                if matches!(tool, CadCmd::ViewCut | CadCmd::ViewZoom) && !e.ready && e.line.len() < 2 || tool == CadCmd::ViewCut && !e.ready {
                    p.circle_filled(to(e.snapped(&s, id, q, reach)), 4.0, accent);
                }
                e.hits.iter().for_each(|h| glow(&p, &x.shown, &to, Some(h), accent));
            }
            let mut extra = vec![];
            if let Some((view, at, what)) = e.pending(&s, q) {
                extra = page::mark(&Mark { id: 0, view, at, what }, &s, e.seen.get(&view).map(|x| &*x.shown), &facts);
            }
            if tool == CadCmd::ViewCut && !e.line.is_empty() {
                let mut l = e.line.clone();
                if !e.ready {
                    l.push(e.snapped(&s, e.view, q, reach));
                }
                let flip = matches!(e.coming(&s, q).map(|v| v.look), Some(Look::Section { flip: true, .. }));
                extra = page::cut_line(&l.iter().map(|v| add2(mul2(*v, m), o)).collect::<Vec<_>>(), flip, h, &s.letter());
            }
            if tool == CadCmd::ViewZoom && !e.line.is_empty() {
                let rim = e.line.get(1).copied().unwrap_or(mul2(sub2(q, o), 1.0 / m));
                p.circle_stroke(to(e.line[0]), (math::dist2(rim, e.line[0]) * m) as f32 * desk.zoom, Stroke::new(1.4, accent));
            }
            paint(&p, &desk, s.setup.line, &extra, &|_| accent);
            if let Some(v) = e.coming(&s, q) {
                ghost(&p, &desk, &s, v, &e.bodies, accent);
            }
        }
        let double = resp.double_clicked_by(PointerButton::Primary);
        if let Some(q) = at.filter(|_| resp.clicked_by(PointerButton::Primary)) {
            if e.tool.is_none() {
                e.sel = hover;
                d.design.settle();
            } else if let Some(x) = e.click(&s, q, desk.mm(8.0), double) {
                e.reset();
                let id = d.design.model.id();
                match x {
                    Step::Mark(view, at, what) => {
                        e.sel = Some(Thing::Mark(id));
                        acts.push(Box::new(move |a| a.sheet_edit(t("Zeichen gesetzt", "Mark added"), |s| s.marks.push(Mark { id, view, at, what }))));
                    }
                    Step::View(v) => {
                        (e.sel, e.tool) = (Some(Thing::View(id)), None);
                        acts.push(Box::new(move |a| a.sheet_edit(t("Ansicht eingefügt", "View added"), |s| s.views.push(View { id, ..v }))));
                    }
                }
            }
        }

        // Hinweis oben, Zoom unten
        let text = e.hint().map(String::from).or_else(|| (!lost.is_empty()).then(|| t("Zeichen ohne Bezug im Modell: {}", "Marks without a reference in the model: {}").replace("{}", &lost.len().to_string())));
        if let Some(h) = text {
            let g = ui.painter().layout(h, FontId::proportional(12.5), k.text, (free.width() - 60.0).max(120.0));
            let b = Rect::from_center_size(pos2(free.center().x, r.min.y + 26.0), g.size() + vec2(24.0, 12.0));
            ui.painter().rect(b, k.rad(1.2), k.panel2.gamma_multiply(0.94), Stroke::new(1.0, k.border2), StrokeKind::Inside);
            ui.painter().galley(b.min + vec2(12.0, 6.0), g, k.text);
        }
        if let Some(d) = self.mm() {
            d.mode = Mode::Sheet(e);
        }
        acts.into_iter().for_each(|f| f(self));
    }

    // ---- Linke Box ----

    pub fn sheet_list(&mut self, ui: &mut Ui) {
        let Some(d) = self.mm() else { return };
        let list = &d.design.model.sheets;
        let Mode::Sheet(e) = &mut d.mode else { return };
        let mut open = None;
        ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            for s in list {
                let on = s.id == e.id;
                if row(ui, CadCmd::Drawing, &s.name, on && e.sel.is_none(), 0.0) {
                    if on { e.sel = None } else { open = Some(s.id) }
                }
                for v in s.views.iter().filter(|_| on) {
                    let icon = match v.look {
                        Look::Plain { .. } => CadCmd::ViewBase,
                        Look::Section { .. } => CadCmd::ViewCut,
                        Look::Detail { .. } => CadCmd::ViewZoom,
                        Look::Plan { .. } => CadCmd::FloorPlan,
                    };
                    if row(ui, icon, &view_name(v), e.sel == Some(Thing::View(v.id)), 16.0) {
                        (e.sel, e.tool) = (Some(Thing::View(v.id)), None);
                        e.reset();
                    }
                }
            }
        });
        ui.add_space(6.0);
        let mut add = false;
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            add = toggle(ui, Icon::Plus, CadCmd::SheetNew.name(), false);
        });
        if let Some(i) = open {
            d.mode = Mode::Sheet(Box::new(SheetEdit::new(i)));
        }
        if add {
            self.cad_run(CadCmd::SheetNew);
        }
    }

    // ---- Rechte Box ----

    pub fn sheet_props(&mut self, ui: &mut Ui) {
        let Some(d) = self.m() else { return };
        let Mode::Sheet(e) = &d.mode else { return };
        let sel = e.sel;
        let Some(s) = d.sheet().cloned() else { return };
        match sel {
            Some(Thing::View(v)) => self.view_props(ui, &s, v),
            Some(Thing::Mark(m)) => self.mark_props(ui, &s, m),
            None => self.page_props(ui, &s),
        }
    }
    fn view_props(&mut self, ui: &mut Ui, s: &Sheet, id: u32) {
        let Some(old) = s.view(id) else { return };
        let mut v = old.clone();
        section(ui, &view_name(&v));
        let named = !matches!(v.look, Look::Plain { .. } | Look::Plan { .. });
        line(ui, if named { t("Buchstabe", "Letter") } else { t("Beschriftung", "Caption") }, |ui| edit(ui, &mut v.label, 120.0));
        let mut k = v.scale;
        line(ui, t("Maßstab", "Scale"), |ui| scale_ui(ui, "view-scale", &mut k, Some(s.setup.scale)));
        v.scale = k;
        if let Look::Plain { x, y } = &mut v.look {
            let list = [("front", t("Von vorn", "From the Front")), ("back", t("Von hinten", "From the Back")), ("left", t("Von links", "From the Left")), ("right", t("Von rechts", "From the Right")), ("top", t("Von oben", "From Above")), ("bottom", t("Von unten", "From Below")), ("iso", t("Schräg", "Isometric")), ("cam", t("Wie die 3D-Ansicht", "As in the 3D View"))];
            let cur = list.iter().find(|n| sheet::named(n.0).is_some_and(|d| math::dist(d[0], *x) < 1e-6 && math::dist(d[1], *y) < 1e-6)).map_or("", |n| n.0);
            let mut to = cur;
            line(ui, t("Richtung", "Direction"), |ui| _ = choice(ui, "view-dir", &mut to, &list, 120.0));
            if to != cur {
                let cam = self.m().map(|d| d.cam.axes());
                if let Some([a, b]) = sheet::named(to).or(cam.map(|c| [c[0], c[1]])) {
                    (*x, *y) = (a, b);
                    v.tie = None;
                }
            }
        }
        if let Look::Section { flip, .. } = &mut v.look {
            crate::widgets::tick(ui, flip, t("Andere Blickrichtung", "Other viewing direction"));
        }
        if let Look::Plan { h } = &mut v.look {
            line(ui, t("Schnitthöhe", "Cut height"), |ui| _ = ui.add(DragValue::new(h).range(0.1..=1e6).speed(5.0).suffix(" mm").max_decimals(1)));
        }
        if let Look::Detail { r, .. } = &mut v.look {
            line(ui, t("Halbmesser", "Radius"), |ui| _ = ui.add(DragValue::new(r).range(0.01..=1e5).speed(0.1).suffix(" mm").max_decimals(2)));
        } else {
            crate::widgets::tick(ui, &mut v.hidden, t("Verdeckte Kanten", "Hidden edges"));
            crate::widgets::tick(ui, &mut v.soft, t("Weiche Übergänge", "Tangent edges"));
        }
        if old.tie.is_some() {
            let mut on = true;
            if crate::widgets::tick(ui, &mut on, t("In einer Flucht halten", "Keep aligned")).changed() {
                v.at = s.place(id);
                v.tie = None;
            }
        }
        if v != *old {
            self.sheet_tweak(t("Ansicht ändern", "Change view"), |s| _ = s.view_mut(id).map(|x| *x = v));
        }
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for c in [CadCmd::ViewSide, CadCmd::ViewCut, CadCmd::ViewZoom, CadCmd::SheetAuto, CadCmd::SheetBalloons] {
                if toggle(ui, c.icon(), c.name(), false) {
                    self.cad_run(c);
                }
            }
        });
        if ui.button(t("Löschen", "Delete")).clicked() {
            self.paper_delete();
        }
    }
    fn page_props(&mut self, ui: &mut Ui, s: &Sheet) {
        let mut n = s.clone();
        let u = &mut n.setup;
        line(ui, t("Name", "Name"), |ui| edit(ui, &mut n.name, 150.0));
        let wide = u.paper[0] > u.paper[1];
        let up = [u.paper[0].min(u.paper[1]), u.paper[0].max(u.paper[1])];
        let own = PAPERS.len();
        let cur = PAPERS.iter().position(|p| math::dist2(p.1, up) < 0.5).unwrap_or(own);
        let (mut to, mut flat) = (cur, wide);
        let mut list: Vec<(usize, &str)> = PAPERS.iter().enumerate().map(|(i, p)| (i, p.0)).collect();
        list.push((own, t("Eigene Größe", "Custom size")));
        line(ui, t("Papier", "Paper"), |ui| _ = choice(ui, "sheet-paper", &mut to, &list, 120.0));
        if to == own {
            line(ui, t("Größe", "Size"), |ui| {
                for v in u.paper.iter_mut().rev() {
                    ui.add(DragValue::new(v).range(50.0..=3000.0).max_decimals(1).suffix(" mm"));
                }
            });
            if cur != own {
                u.paper[0] += 1.0;
            }
        } else {
            line(ui, t("Lage", "Orientation"), |ui| _ = choice(ui, "sheet-flat", &mut flat, &[(true, t("Querformat", "Landscape")), (false, t("Hochformat", "Portrait"))], 120.0));
            if to != cur || flat != wide {
                let p = PAPERS[to].1;
                u.paper = if flat { [p[1], p[0]] } else { p };
            }
        }
        let mut k = Some(u.scale);
        line(ui, t("Maßstab", "Scale"), |ui| scale_ui(ui, "sheet-scale", &mut k, None));
        u.scale = k.unwrap_or(u.scale);
        line(ui, t("Anordnung", "Projection"), |ui| _ = choice(ui, "sheet-first", &mut u.first, &[(true, t("Europäisch", "First angle")), (false, t("Amerikanisch", "Third angle"))], 120.0));
        line(ui, t("Rahmen", "Border"), |ui| _ = choice(ui, "sheet-border", &mut u.border, &[(Border::Fields, t("Mit Feldern", "With zones")), (Border::Plain, t("Einfach", "Plain")), (Border::None, t("Ohne", "None"))], 120.0));
        line(ui, t("Schriftfeld", "Title Block"), |ui| _ = choice(ui, "sheet-block", &mut u.block, &[(Block::Full, t("Ausführlich", "Full")), (Block::Small, t("Klein", "Small")), (Block::None, t("Ohne", "None"))], 120.0));
        crate::widgets::tick(ui, &mut n.table, CadCmd::SheetTable.name());
        section(ui, t("Schriftfeld", "Title Block"));
        let f = &mut u.fields;
        let title = self.m().map_or_else(String::new, |d| cad_stem(&d.title));
        for (name, v, ghost) in [
            (t("Titel", "Title"), &mut f.title, title.as_str()),
            (t("Nummer", "Number"), &mut f.number, ""),
            (t("Firma", "Company"), &mut f.company, ""),
            (t("Erstellt", "Drawn"), &mut f.author, ""),
            (t("Geprüft", "Checked"), &mut f.checked, ""),
            (t("Datum", "Date"), &mut f.date, ""),
            (t("Werkstoff", "Material"), &mut f.material, t("Aus dem Modell", "From the model")),
            (t("Änderung", "Revision"), &mut f.revision, ""),
            (t("Toleranzen", "Tolerances"), &mut f.general, ""),
            (t("Oberfläche", "Surface"), &mut f.surface, ""),
        ] {
            line(ui, name, |ui| edit_hint(ui, v, 150.0, ghost));
        }
        section(ui, t("Schrift und Linien", "Text and Lines"));
        line(ui, t("Schrifthöhe", "Text height"), |ui| _ = ui.add(DragValue::new(&mut u.text).range(1.0..=20.0).speed(0.05).max_decimals(1).suffix(" mm")));
        line(ui, t("Breite Linien", "Thick lines"), |ui| _ = ui.add(DragValue::new(&mut u.line).range(0.13..=2.0).speed(0.01).max_decimals(2).suffix(" mm")));
        line(ui, t("Nachkommastellen", "Decimal places"), |ui| _ = ui.add(DragValue::new(&mut u.digits).range(0..=4).speed(0.05)));
        // Vorlagen
        section(ui, t("Vorlagen", "Templates"));
        let mut to = usize::MAX;
        let list: Vec<(usize, &str)> = self.set.sheets.iter().enumerate().map(|(i, s)| (i, s.0.as_str())).collect();
        if !list.is_empty() {
            line(ui, t("Anwenden", "Apply"), |ui| _ = choice(ui, "sheet-style", &mut to, &list, 120.0));
        }
        if let Some((_, x)) = self.set.sheets.get(to) {
            let (old, scale) = (std::mem::take(&mut u.fields), u.scale);
            *u = Setup { scale, ..x.clone() };
            // Was zu diesem Blatt gehört, bleibt stehen.
            (u.fields.title, u.fields.number, u.fields.date, u.fields.revision) = (old.title, old.number, old.date, old.revision);
        }
        let paper = std::mem::replace(&mut n.setup.paper, s.setup.paper);
        n.set_paper(paper);
        let changed = n != *s;
        let clean = |s: &Setup| Setup { fields: Fields { title: String::new(), number: String::new(), date: String::new(), revision: String::new(), ..s.fields.clone() }, ..s.clone() };
        let mut save = self.mm().and_then(|d| if let Mode::Sheet(e) = &mut d.mode { Some(std::mem::take(&mut e.save)) } else { None }).unwrap_or_default();
        ui.horizontal(|ui| {
            edit_hint(ui, &mut save, 130.0, t("Name der Vorlage", "Template name"));
            if ui.add_enabled_ui(!save.trim().is_empty(), |ui| crate::widgets::primary(ui, t("Sichern", "Save"))).inner.clicked() {
                let name = save.trim().to_string();
                self.set.sheets.retain(|s| s.0 != name);
                self.set.sheets.push((name, clean(&s.setup)));
                self.set.save();
                save.clear();
            }
        });
        if let Some(Mode::Sheet(e)) = self.mm().map(|d| &mut d.mode) {
            e.save = save;
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button(t("Als Vorgabe für neue Blätter", "Use for new sheets")).clicked() {
                self.set.sheet = Some(clean(&s.setup));
                self.set.save();
                self.toast(t("Neue Blätter beginnen jetzt so.", "New sheets now start like this."));
            }
            if !self.set.sheets.is_empty() && ui.button(t("Vorlagen leeren", "Clear templates")).clicked() {
                self.set.sheets.clear();
                self.set.save();
            }
        });
        if changed {
            self.sheet_tweak(t("Blatt ändern", "Change sheet"), |s| *s = n);
        }
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if toggle(ui, CadCmd::SheetOut.icon(), CadCmd::SheetOut.name(), false) {
                self.cad_run(CadCmd::SheetOut);
            }
            if ui.button(t("Blatt löschen", "Delete Sheet")).clicked() {
                self.sheet_drop(s.id);
            }
        });
    }
    fn mark_props(&mut self, ui: &mut Ui, s: &Sheet, id: u32) {
        let Some(old) = s.marks.iter().find(|m| m.id == id) else { return };
        let mut m = old.clone();
        match &mut m.what {
            What::Length { way, round, text, .. } => {
                section(ui, t("Längenmaß", "Linear Dimension"));
                line(ui, t("Richtung", "Direction"), |ui| _ = choice(ui, "dim-way", way, &[(Way::Flat, t("Waagerecht", "Horizontal")), (Way::Upright, t("Senkrecht", "Vertical")), (Way::Along, t("Schräg", "Aligned"))], 120.0));
                crate::widgets::tick(ui, round, t("Durchmesserzeichen", "Diameter sign"));
                text_ui(ui, text);
            }
            What::Round { radius, text, .. } => {
                section(ui, t("Kreismaß", "Circular Dimension"));
                line(ui, t("Angabe", "Shown as"), |ui| _ = choice(ui, "dim-round", radius, &[(false, t("Durchmesser", "Diameter")), (true, t("Halbmesser", "Radius"))], 120.0));
                text_ui(ui, text);
            }
            What::Angle { text, .. } => {
                section(ui, t("Winkelmaß", "Angular Dimension"));
                text_ui(ui, text);
            }
            What::Cross { .. } | What::Axis { .. } | What::Middle { .. } => section(ui, CadCmd::SheetCross.name()),
            What::Note { text, .. } => {
                section(ui, CadCmd::SheetText.name());
                let r = ui.add(TextEdit::multiline(text).desired_rows(3).desired_width(ui.available_width() - 14.0));
                r.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, CadCmd::SheetText.name()));
            }
            What::Rough { sort, text, .. } => {
                section(ui, CadCmd::SheetRough.name());
                line(ui, t("Bearbeitung", "Process"), |ui| _ = choice(ui, "mark-rough", sort, &[(Rough::Any, t("Beliebig", "Any")), (Rough::Cut, t("Abtragend", "Material removed")), (Rough::Raw, t("Unbearbeitet", "Not removed"))], 130.0));
                line(ui, t("Angabe", "Value"), |ui| edit(ui, text, 120.0));
            }
            What::Weld { seam, size, long, tail, both, around, site, .. } => {
                section(ui, CadCmd::SheetWeld.name());
                let list = Seam::ALL.map(|s| (s, seam_name(s)));
                line(ui, t("Naht", "Seam"), |ui| _ = choice(ui, "mark-seam", seam, &list, 130.0));
                line(ui, t("Dicke", "Size"), |ui| edit(ui, size, 120.0));
                line(ui, t("Länge", "Length"), |ui| edit(ui, long, 120.0));
                line(ui, t("Verfahren", "Process number"), |ui| edit(ui, tail, 120.0));
                crate::widgets::tick(ui, both, t("Auf beiden Seiten", "Both sides"));
                crate::widgets::tick(ui, around, t("Ringsum", "All around"));
                crate::widgets::tick(ui, site, t("Auf der Baustelle", "Field weld"));
            }
            What::Shape { sort, value, round, datums, .. } => {
                section(ui, CadCmd::SheetFrame.name());
                let list = Geo::ALL.map(|g| (g, geo_name(g)));
                line(ui, t("Eigenschaft", "Property"), |ui| _ = choice(ui, "mark-geo", sort, &list, 150.0));
                line(ui, t("Wert", "Value"), |ui| edit(ui, value, 90.0));
                crate::widgets::tick(ui, round, t("Runde Toleranzzone", "Round tolerance zone"));
                datums.resize(3, String::new());
                line(ui, t("Bezüge", "Datums"), |ui| datums.iter_mut().rev().for_each(|d| edit(ui, d, 26.0)));
                datums.truncate(3 - datums.iter().rev().take_while(|d| d.is_empty()).count());
            }
            What::Datum { letter, .. } => {
                section(ui, CadCmd::SheetDatum.name());
                line(ui, t("Buchstabe", "Letter"), |ui| edit(ui, letter, 60.0));
            }
            What::Balloon { .. } => {
                section(ui, CadCmd::SheetBalloon.name());
                hint(ui, t("Die Nummer kommt aus der Stückliste und ändert sich mit ihr.", "The number comes from the parts list and changes with it."));
            }
        }
        if m != *old {
            self.sheet_tweak(t("Zeichen ändern", "Change mark"), |s| _ = s.mark_mut(id).map(|x| *x = m));
        }
        ui.add_space(4.0);
        if ui.button(t("Löschen", "Delete")).clicked() {
            self.paper_delete();
        }
    }
}

/// Hebt eine getroffene Stelle hervor.
fn glow(p: &Painter, x: &Shown, to: &dyn Fn(V2) -> Pos2, h: Option<&Hit>, c: Color32) {
    match h {
        Some(Hit::Spot(s)) => {
            if let Ok(q) = x.spot(s) {
                p.circle(to(q), 5.0, c.gamma_multiply(0.35), Stroke::new(1.6, c));
            }
        }
        Some(h) => {
            let Some((b, i)) = h.edge().and_then(|e| x.state.edge(&e).ok()) else { return };
            let s = &x.state.bodies[b].solid;
            p.line(s.edge_pts(&s.edges()[i]).into_iter().map(|q| to(x.frame.to2(q))).collect(), Stroke::new(3.0, c));
        }
        None => {}
    }
}
/// Umriss einer Ansicht, die gerade an der Maus hängt.
fn ghost(p: &Painter, k: &Desk, s: &Sheet, v: View, list: &Bodies, c: Color32) {
    let mut n = s.clone();
    let id = u32::MAX;
    n.views.push(View { id, ..v });
    let mut b = math::Bounds::default();
    list.iter().for_each(|x| b.join(&x.1.bounds()));
    let at = n.place(id);
    let scale = n.view(id).map_or(1.0, |v| n.scale_of(v));
    let half = match n.view(id).map(|v| &v.look) {
        Some(Look::Detail { r, .. }) => {
            p.circle_stroke(k.to(at), (r * scale) as f32 * k.zoom, Stroke::new(1.4, c));
            return;
        }
        _ => match n.axes_of(id) {
            Some([x, y]) => [x, y].map(|a| (0..3).map(|i| (a[i] * b.size()[i]).abs()).sum::<f64>() * scale / 2.0),
            None => return,
        },
    };
    let r = Rect::from_two_pos(k.to(sub2(at, half)), k.to(add2(at, half)));
    p.rect(r, 2.0, c.gamma_multiply(0.12), Stroke::new(1.4, c), StrokeKind::Middle);
}
fn row(ui: &mut Ui, icon: CadCmd, name: &str, on: bool, indent: f32) -> bool {
    let k = tk();
    let (r, x) = ui.allocate_exact_size(vec2(ui.available_width(), 25.0), Sense::click());
    x.widget_info(|| WidgetInfo::selected(Role::Button, true, on, name));
    if on || x.hovered() {
        ui.painter().rect_filled(r.shrink2(vec2(6.0, 0.5)), k.rad(0.6), if on { k.soft } else { k.panel3 });
    }
    icon.paint(ui.painter(), Rect::from_center_size(r.left_center() + vec2(20.0 + indent, 0.0), Vec2::splat(16.0)), 1.0);
    let font = if indent > 0.0 { FontId::proportional(12.5) } else { semibold(12.5) };
    ui.painter().with_clip_rect(r.shrink2(vec2(8.0, 0.0))).text(r.left_center() + vec2(34.0 + indent, 0.0), Align2::LEFT_CENTER, name, font, k.text);
    x.clicked()
}
/// Zeile mit Namen links und Eingabe rechts.
fn line(ui: &mut Ui, name: &str, f: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(name).color(tk().muted));
        ui.with_layout(Layout::right_to_left(Align::Center), f);
    });
}
fn edit(ui: &mut Ui, s: &mut String, w: f32) {
    edit_hint(ui, s, w, "");
}
fn edit_hint(ui: &mut Ui, s: &mut String, w: f32, ghost: &str) {
    ui.add(TextEdit::singleline(s).desired_width(w).hint_text(ghost).margin(Margin::symmetric(6, 3)));
}
/// Maßstab aus der Liste oder frei; ohne Wert gilt der des Blatts.
fn scale_ui(ui: &mut Ui, id: &str, v: &mut Option<f64>, page: Option<f64>) {
    let names: Vec<String> = SCALES.iter().map(|k| scale_name(*k)).collect();
    let mut to = match *v {
        None => usize::MAX,
        Some(k) => SCALES.iter().position(|s| (s - k).abs() < 1e-9).unwrap_or(usize::MAX - 1),
    };
    let (sheet, own) = (page.map(|p| format!("{} ({})", t("Wie Blatt", "As sheet"), scale_name(p))), v.map_or_else(String::new, scale_name));
    let mut list: Vec<(usize, &str)> = names.iter().enumerate().map(|(i, n)| (i, n.as_str())).collect();
    if let Some(s) = &sheet {
        list.insert(0, (usize::MAX, s));
    }
    if to == usize::MAX - 1 {
        list.insert(0, (to, &own));
    }
    if choice(ui, id, &mut to, &list, 120.0) {
        *v = SCALES.get(to).copied();
    }
}
/// Zusätze und Toleranz eines Maßes.
fn text_ui(ui: &mut Ui, x: &mut Text) {
    line(ui, t("Davor", "Before"), |ui| edit(ui, &mut x.before, 90.0));
    line(ui, t("Dahinter", "After"), |ui| edit(ui, &mut x.after, 90.0));
    line(ui, t("Darstellung", "Style"), |ui| _ = choice(ui, "dim-style", &mut x.style, &[(Style::Plain, t("Normal", "Normal")), (Style::Extra, t("Hilfsmaß (…)", "Reference (…)")), (Style::Exact, t("Genau, im Rahmen", "Exact, boxed"))], 130.0));
    let kind = match x.tol {
        Tol::None => 0,
        Tol::Even(_) => 1,
        Tol::Limits(..) => 2,
        Tol::Fit(_) => 3,
    };
    let mut to = kind;
    line(ui, t("Toleranz", "Tolerance"), |ui| _ = choice(ui, "dim-tol", &mut to, &[(0, t("Ohne", "None")), (1, "±"), (2, t("Zwei Abmaße", "Two limits")), (3, t("Passung", "Fit"))], 130.0));
    if to != kind {
        x.tol = [Tol::None, Tol::Even(0.1), Tol::Limits(0.1, -0.1), Tol::Fit("H7".into())][to].clone();
    }
    let num = |ui: &mut Ui, v: &mut f64| _ = ui.add(DragValue::new(v).speed(0.01).max_decimals(3).suffix(" mm"));
    match &mut x.tol {
        Tol::None => {}
        Tol::Even(v) => line(ui, "±", |ui| num(ui, v)),
        Tol::Limits(a, b) => {
            line(ui, t("Oberes Abmaß", "Upper limit"), |ui| num(ui, a));
            line(ui, t("Unteres Abmaß", "Lower limit"), |ui| num(ui, b));
        }
        Tol::Fit(s) => line(ui, t("Passung", "Fit"), |ui| edit(ui, s, 60.0)),
    }
}
fn view_name(v: &View) -> String {
    match &v.look {
        Look::Section { .. } => format!("{} {}–{}", t("Schnitt", "Section"), v.label, v.label),
        Look::Detail { .. } => format!("{} {}", t("Einzelheit", "Detail"), v.label),
        Look::Plain { .. } | Look::Plan { .. } if !v.label.is_empty() => v.label.clone(),
        Look::Plan { .. } => CadCmd::FloorPlan.name().into(),
        Look::Plain { x, y } => ["front", "back", "left", "right", "top", "bottom", "iso"]
            .into_iter()
            .zip([t("Von vorn", "From the Front"), t("Von hinten", "From the Back"), t("Von links", "From the Left"), t("Von rechts", "From the Right"), t("Von oben", "From Above"), t("Von unten", "From Below"), t("Schräg", "Isometric")])
            .find(|n| sheet::named(n.0).is_some_and(|d| math::dist(d[0], *x) < 1e-6 && math::dist(d[1], *y) < 1e-6))
            .map_or(t("Ansicht", "View"), |n| n.1)
            .into(),
    }
}
fn seam_name(s: Seam) -> &'static str {
    match s {
        Seam::Fillet => t("Kehlnaht", "Fillet weld"),
        Seam::Square => t("I-Naht", "Square butt weld"),
        Seam::V => t("V-Naht", "V butt weld"),
        Seam::HalfV => t("HV-Naht", "Bevel butt weld"),
        Seam::Y => t("Y-Naht", "Y butt weld"),
        Seam::U => t("U-Naht", "U butt weld"),
        Seam::Spot => t("Punktnaht", "Spot weld"),
        Seam::Plug => t("Lochnaht", "Plug weld"),
    }
}
fn geo_name(g: Geo) -> &'static str {
    match g {
        Geo::Straight => t("Geradheit", "Straightness"),
        Geo::Flat => t("Ebenheit", "Flatness"),
        Geo::Round => t("Rundheit", "Roundness"),
        Geo::Cylinder => t("Zylinderform", "Cylindricity"),
        Geo::Line => t("Linienform", "Line profile"),
        Geo::Surface => t("Flächenform", "Surface profile"),
        Geo::Parallel => t("Parallelität", "Parallelism"),
        Geo::Square => t("Rechtwinkligkeit", "Perpendicularity"),
        Geo::Angle => t("Neigung", "Angularity"),
        Geo::Position => t("Position", "Position"),
        Geo::Concentric => t("Konzentrizität", "Concentricity"),
        Geo::Symmetry => t("Symmetrie", "Symmetry"),
        Geo::Runout => t("Rundlauf", "Circular runout"),
        Geo::TotalRunout => t("Gesamtlauf", "Total runout"),
    }
}

// ---- Werkzeuge für Assistent, Skripte und MCP ----

pub const MARKS: [&str; 8] = ["dimension", "center_line", "note", "roughness", "weld", "tolerance", "datum", "balloon"];
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewView {
    direction: Option<String>,
    from: Option<u32>,
    plan: Option<f64>,
    section: Option<u32>,
    line: Option<Vec<V2>>,
    #[serde(default)]
    flip: bool,
    detail: Option<u32>,
    center: Option<V2>,
    radius: Option<f64>,
    at: V2,
    scale: Option<Value>,
    label: Option<String>,
    #[serde(default)]
    hidden_lines: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OldView {
    view: u32,
    at: Option<V2>,
    scale: Option<Value>,
    label: Option<String>,
    hidden_lines: Option<bool>,
    smooth_lines: Option<bool>,
    #[serde(default)]
    delete: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewMark {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    view: u32,
    #[serde(default)]
    on: Vec<V2>,
    #[serde(default)]
    at: V2,
    values: Option<Value>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OldMark {
    mark: u32,
    at: Option<V2>,
    values: Option<Value>,
    #[serde(default)]
    delete: bool,
}
/// Alles, was `edit_drawing` ändern kann.
#[derive(Default)]
pub struct Edits {
    pub name: Option<String>,
    pub setup: Option<Value>,
    pub table: Option<bool>,
    pub views: Vec<Value>,
    pub marks: Vec<Value>,
    pub auto: Vec<String>,
}
/// Maßstab als Zahl oder in der Form `1:2`.
fn scale_in(v: &Value) -> Res<f64> {
    let k = match v {
        Value::String(s) => s.split_once(':').and_then(|(a, b)| Some(a.trim().parse::<f64>().ok()? / b.trim().parse::<f64>().ok()?)),
        v => v.as_f64(),
    };
    k.filter(|k| (1e-4..=1e4).contains(k)).ok_or_else(|| format!("Not a scale: {v}. Use a form such as 1:2."))
}
pub fn setup_in(old: &Setup, mut v: Value) -> Res<Setup> {
    if let Some(x) = v.get_mut("scale") {
        *x = scale_in(x)?.into();
    }
    if let Some(x) = v.get_mut("paper") {
        if let Some(s) = x.as_str() {
            let mut w = s.split_whitespace();
            let name = w.next().unwrap_or_default();
            let p = PAPERS.iter().find(|p| p.0.eq_ignore_ascii_case(name)).ok_or_else(|| format!("Unknown paper {s}. Known: {}", PAPERS.map(|p| p.0).join(", ")))?.1;
            *x = json!(if w.next() == Some("portrait") { p } else { [p[1], p[0]] });
        }
    }
    let mut base = serde_json::to_value(old).unwrap_or_default();
    merge(&mut base, v)?;
    let s: Setup = read(base)?;
    if s.paper.iter().any(|p| !(50.0..=3000.0).contains(p)) || !(1.0..=20.0).contains(&s.text) || !(0.1..=2.0).contains(&s.line) || s.digits > 4 {
        return Err("The paper size, text height, line width or number of digits is out of range.".into());
    }
    Ok(s)
}
fn what_in(w: &What, v: Value) -> Res<What> {
    let mut base = serde_json::to_value(w).unwrap_or_default();
    if v.pointer("/text/tol").is_some() {
        base["text"]["tol"] = "none".into();
    }
    if v.get("type").is_some() {
        return Err("The type of a mark cannot be changed.".into());
    }
    merge(&mut base, v)?;
    read(base)
}
/// Nullpunkt des Modells in einer Ansicht. Von außen gelten überall die Maße des Modells.
fn zero(x: &Shown) -> V2 {
    let f = &x.frame;
    [math::dot(f.o, f.x), math::dot(f.o, f.y)]
}
/// Ändert ein Blatt. Bei einem Fehler bleibt alles, wie es war.
pub fn sheet_change(d: &mut CadDoc, id: u32, e: Edits) -> Res<()> {
    let mut s = d.design.model.sheets.iter().find(|s| s.id == id).cloned().ok_or_else(|| format!("There is no drawing with the number {id}."))?;
    let model = &mut d.design.model;
    let ids: Vec<u32> = (0..e.views.len() + e.marks.len()).map(|_| model.id()).collect();
    let mut ids = ids.into_iter();
    let mut new = || ids.next().unwrap_or_default();
    if let Some(n) = e.name {
        s.name = n;
    }
    if let Some(v) = e.setup {
        let x = setup_in(&s.setup, v)?;
        s.set_paper(x.paper);
        s.setup = x;
    }
    s.table = e.table.unwrap_or(s.table);
    let list = d.bodies();
    let inner = |s: &Sheet, v: u32, p: V2| s.show(v, &list).map_or(p, |x| sub2(p, zero(&x)));
    let is = |s: &Sheet, v: u32| s.view(v).is_some().then_some(v).ok_or_else(|| format!("There is no view with the number {v}."));
    for v in e.views {
        if v.get("view").is_some() {
            let o: OldView = read(v)?;
            is(&s, o.view)?;
            if o.delete {
                s.remove_view(o.view);
                continue;
            }
            let k = o.scale.as_ref().map(scale_in).transpose()?;
            if let Some(v) = s.view_mut(o.view) {
                v.at = o.at.unwrap_or(v.at);
                v.scale = k.or(v.scale);
                v.label = o.label.unwrap_or(std::mem::take(&mut v.label));
                v.hidden = o.hidden_lines.unwrap_or(v.hidden);
                v.soft = o.smooth_lines.unwrap_or(v.soft);
            }
            continue;
        }
        let n: NewView = read(v)?;
        let mut v = plain([0.0; 3], [0.0; 3], n.at);
        (v.id, v.hidden) = (new(), n.hidden_lines);
        if let Some(name) = &n.direction {
            let [x, y] = sheet::named(name).ok_or("Unknown direction. Known: front, back, left, right, top, bottom, iso")?;
            v.look = Look::Plain { x, y };
        } else if let Some(of) = n.from {
            let to = sub2(n.at, s.place(is(&s, of)?));
            (v.look, v.tie) = page::derive(&s, of, to).ok_or("No view can be projected from this one.")?;
        } else if let Some(h) = n.plan {
            v.look = Look::Plan { h };
        } else if let Some(of) = n.section {
            let line = n.line.filter(|l| l.len() > 1 && l.windows(2).all(|w| math::dist2(w[0], w[1]) > 1e-6)).ok_or("A section needs a line with two or more points in the source view.")?;
            let u = math::unit2(sub2(line[1], line[0]));
            v.tie = if u[1].abs() < 1e-6 { Some((of, 0)) } else if u[0].abs() < 1e-6 { Some((of, 1)) } else { None };
            let line = line.into_iter().map(|p| inner(&s, of, p)).collect();
            (v.look, v.label) = (Look::Section { of: is(&s, of)?, line, flip: n.flip }, s.letter());
        } else if let Some(of) = n.detail {
            let (Some(at), Some(r)) = (n.center, n.radius.filter(|r| *r > 1e-3)) else { return Err("A detail needs a center and a radius in the source view.".into()) };
            let k = s.map(is(&s, of)?).0;
            let at = inner(&s, of, at);
            (v.look, v.label, v.scale) = (Look::Detail { of, at, r }, s.letter(), Some(SCALES.iter().rev().copied().find(|x| *x >= k * 1.99).unwrap_or(k * 2.0)));
        } else {
            return Err("A new view needs direction, from, plan, section or detail.".into());
        }
        if let Some(k) = &n.scale {
            v.scale = Some(scale_in(k)?);
        }
        v.label = n.label.unwrap_or(v.label);
        s.views.push(v);
    }
    let shown = show_all(d, &s);
    for v in e.marks {
        if v.get("mark").is_some() {
            let o: OldMark = read(v)?;
            let i = s.marks.iter().position(|m| m.id == o.mark).ok_or_else(|| format!("There is no mark with the number {}.", o.mark))?;
            if o.delete {
                s.marks.remove(i);
                continue;
            }
            if let Some(v) = o.values {
                s.marks[i].what = what_in(&s.marks[i].what, v)?;
            }
            s.marks[i].at = o.at.unwrap_or(s.marks[i].at);
            continue;
        }
        let n: NewMark = read(v)?;
        let i = MARKS.iter().position(|m| *m == n.kind).ok_or_else(|| format!("Unknown mark {}. Known: {}", n.kind, MARKS.join(", ")))?;
        let tool = [CadCmd::SheetDim, CadCmd::SheetCross, CadCmd::SheetText, CadCmd::SheetRough, CadCmd::SheetWeld, CadCmd::SheetFrame, CadCmd::SheetDatum, CadCmd::SheetBalloon][i];
        let what = if n.view == 0 && tool == CadCmd::SheetText {
            What::Note { to: None, text: String::new() }
        } else {
            let x = shown.get(&is(&s, n.view)?).ok_or("This view is empty.")?;
            let points = x.points();
            let reach = math::dist2(x.lo, x.hi) * 0.03;
            let mut hits = vec![];
            for on in &n.on {
                let p = &sub2(*on, zero(x));
                let h = if i < 2 { x.near(&points, *p, reach) } else { x.touch(&points, *p, reach).map(Hit::Spot) };
                hits.push(h.ok_or_else(|| format!("There is no edge or point near {on:?} in view {}. See describe_drawing.", n.view))?);
            }
            // Der Text eines Maßes entscheidet über seine Richtung.
            let (k, o) = s.map(n.view);
            let q = mul2(sub2(add2(n.at, s.place(n.view)), o), 1.0 / k);
            let round = match (&hits[..], i) {
                ([Hit::Round(e, _)], 1) => Some(What::Cross { edge: *e }),
                ([Hit::Side(e) | Hit::Curve(e)], 1) => round_face(x, e).map(|face| What::Axis { face }),
                _ => None,
            };
            round.or_else(|| mark_for(tool, x, &hits, s.letter(), q)).ok_or("These spots do not fit this kind of mark.")?
        };
        let what = if let Some(v) = n.values { what_in(&what, v)? } else { what };
        s.marks.push(Mark { id: new(), view: n.view, at: n.at, what });
    }
    let auto = e.auto.iter().map(|a| Ok(match a.as_str() {
        "sizes" => Auto::Size,
        "center_lines" => Auto::Middle,
        "holes" => Auto::Holes,
        "balloons" => Auto::Balloons,
        a => return Err(format!("Unknown value {a}. Known: sizes, center_lines, holes, balloons")),
    })).collect::<Res<Vec<_>>>()?;
    d.design.edit(t("Zeichnung ändern", "Change drawing"), |m| {
        if let Some(x) = m.sheets.iter_mut().find(|x| x.id == id) {
            *x = s;
        }
    });
    d.paper_touch();
    let (many, rest): (Vec<Auto>, Vec<Auto>) = auto.into_iter().partition(|a| *a == Auto::Balloons);
    for w in [rest, many].iter().filter(|w| !w.is_empty()) {
        auto_marks(d, id, None, w, &shown);
    }
    Ok(())
}
/// Beschreibung eines Blatts mit allem, was sich ändern lässt.
pub fn sheet_json(d: &CadDoc, id: u32) -> Res<Value> {
    let s = d.design.model.sheets.iter().find(|s| s.id == id).ok_or_else(|| format!("There is no drawing with the number {id}."))?;
    let shown = show_all(d, s);
    let (_, lost) = page::ink(s, &shown, &facts(d, id));
    let r = |p: V2| p.map(|v| (v * 1e3).round() / 1e3 + 0.0);
    let views: Vec<Value> = s
        .views
        .iter()
        .map(|v| {
            let mut o = json!({"view": v.id, "name": view_name(v), "shows": v.look, "at": r(s.place(v.id)), "scale": scale_name(s.scale_of(v)), "hidden_lines": v.hidden, "smooth_lines": v.soft});
            let from = |id: u32, p: V2| r(shown.get(&id).map_or(p, |x| add2(p, zero(x))));
            match &v.look {
                Look::Section { of, line, .. } => o["shows"]["section"]["line"] = line.iter().map(|p| json!(from(*of, *p))).collect(),
                Look::Detail { of, at, .. } => o["shows"]["detail"]["at"] = json!(from(*of, *at)),
                Look::Plain { .. } | Look::Plan { .. } => {}
            }
            if let Some(x) = shown.get(&v.id) {
                (o["min"], o["max"]) = (json!(from(v.id, x.lo)), json!(from(v.id, x.hi)));
                let [a, b] = frame_of(s, v, x);
                o["on_paper"] = json!([r(a), r(b)]);
                o["points"] = x.points().iter().take(120).map(|p| json!(from(v.id, p.0))).collect();
            }
            o
        })
        .collect();
    let marks: Vec<Value> = s
        .marks
        .iter()
        .map(|m| {
            let mut o = json!({"mark": m.id, "view": m.view, "at": r(m.at), "values": m.what});
            if lost.contains(&m.id) {
                o["lost"] = "The edge or face it belongs to no longer exists.".into();
            }
            o
        })
        .collect();
    Ok(json!({"drawing": s.id, "name": s.name, "setup": s.setup, "table": s.table, "views": views, "marks": marks}))
}
