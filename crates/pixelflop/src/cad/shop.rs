//! Fertigung: Zuschnittliste, Abwicklung als Datei und das Verteilen flacher Teile auf Platten.

use super::cmd::CadCmd;
use super::form::size_text;
use super::looks::CadAsk;
use super::{CadDoc, cad_stem, grams, num};
use crate::app::App;
use crate::dialogs::{Dialog, End, field, footer};
use crate::files::{file_name, with_ext};
use crate::icons::Icon;
use crate::lang::{de, loc, msg, t};
use crate::more::Ask;
use crate::theme::{semibold, tk};
use crate::widgets::{choice, hint, icon_button, section};
use eframe::egui::*;
use pixelflop_cad::Error;
use pixelflop_cad::frame::{self, Member, Profile, Stuff};
use pixelflop_cad::metal::{Bend, Flat};
use pixelflop_cad::model::MATERIALS;
use pixelflop_cad::nest::{self, Drawing, Piece, Plan, Stock};
use pixelflop_cad::refs::BodyId;
use pixelflop_cad::solid::Solid;
use pixelflop_core::io::write_atomic;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};

/// Gemerkte Angaben der Werkstatt.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Shop {
    pub stock: Stock,
    /// Länge der Stangen und Breite des Sägeschnitts.
    pub bar: f64,
    pub kerf: f64,
    /// Lage der ungedehnten Faser beim Biegen.
    pub k: f64,
    pub svg: bool,
}
impl Default for Shop {
    fn default() -> Self {
        Self { stock: Stock::default(), bar: 6000.0, kerf: 3.0, k: 0.44, svg: false }
    }
}

// ---- Zuschnittliste ----

/// Zeile der Zuschnittliste.
pub struct Row {
    pub what: String,
    pub member: Member,
    pub bodies: Vec<BodyId>,
    /// Gewicht je Stück in Gramm.
    pub weight: f64,
}
fn material(d: &CadDoc, b: BodyId) -> usize {
    d.look(b).map_or(0, |l| l.material)
}
fn material_name(i: usize) -> &'static str {
    MATERIALS.get(i).map_or("", |m| loc(if de() { m.0 } else { m.1 }))
}
pub fn stuff_name(s: &Stuff) -> String {
    let name = match s {
        Stuff::Own => t("Eigener Querschnitt", "Custom section"),
        Stuff::Profile(p, _) => Profile::ALL.iter().find(|x| x.0 == *p).map_or("", |x| loc(if de() { x.1 } else { x.2 })),
        Stuff::Pipe(_, w) if *w > 0.0 => t("Rohr", "Tube"),
        Stuff::Pipe(..) => t("Kabel", "Cable"),
    };
    let size = s.size();
    let size = if matches!(s, Stuff::Profile(..)) && size.contains(',') { size_text(&size) } else if de() { size.replace('.', ",") } else { size };
    if size.is_empty() { name.into() } else { format!("{name} {size}") }
}
/// Alle sichtbaren Stäbe und Rohre, auch die in kopierten Bauteilen.
pub fn rows(d: &CadDoc) -> Vec<Row> {
    let (st, base) = (d.here(), d.design.state());
    let all = st.bodies.iter().filter(|b| !d.hidden(b.id)).filter_map(|b| Some((b.id, base.members.get(&d.design.model.asm.source(b.id))?.clone()))).collect();
    frame::cut_list(&all)
        .into_iter()
        .map(|r| {
            let weight = r.bodies.first().and_then(|b| Some(grams(st.body(*b).ok()?.solid.mass().volume, material(d, *b)))).unwrap_or(0.0);
            Row { what: stuff_name(&r.member.stuff), member: r.member, bodies: r.bodies, weight }
        })
        .collect()
}
/// Schweißnähte: Nahtdicke, Länge und Anzahl.
pub fn welds(d: &CadDoc) -> Vec<(f64, f64, usize)> {
    d.design.state().welds.values().copied().collect()
}
/// Aufteilung einer Sorte auf Stangen.
pub struct Bars {
    pub what: String,
    /// Längen je Stange; `None`, wenn ein Stück länger als die Stange ist.
    pub list: Option<Vec<Vec<f64>>>,
    pub total: f64,
}
pub fn bars(rows: &[Row], stock: f64, kerf: f64) -> Vec<Bars> {
    let mut out: Vec<(String, Vec<f64>)> = vec![];
    // Kabel kommt von der Rolle.
    for r in rows.iter().filter(|r| !matches!(r.member.stuff, Stuff::Pipe(_, w) if w <= 0.0)) {
        let lens = std::iter::repeat_n(r.member.len, r.bodies.len());
        match out.iter_mut().find(|o| o.0 == r.what) {
            Some(o) => o.1.extend(lens),
            None => out.push((r.what.clone(), lens.collect())),
        }
    }
    out.into_iter().map(|(what, l)| Bars { what, total: l.iter().sum(), list: frame::bars(&l, stock, kerf).map(|b| b.into_iter().map(|b| b.into_iter().map(|i| l[i]).collect()).collect()) }).collect()
}
fn cuts(m: &Member) -> String {
    let one = |v: f64| if v.abs() < 0.05 { t("gerade", "square").to_string() } else { format!("{}°", num((v.abs() * 10.0).round() / 10.0)) };
    if m.cuts.iter().all(|v| v.abs() < 0.05) { t("gerade", "square").into() } else { format!("{} / {}", one(m.cuts[0]), one(m.cuts[1])) }
}
fn round(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}
fn cell(s: &str) -> String {
    if s.contains([';', '"', '\n']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() }
}
fn fixed(v: f64) -> String {
    let s = format!("{v:.2}");
    if de() { s.replace('.', ",") } else { s }
}
fn cut_csv(d: &CadDoc, rows: &[Row], shop: &Shop) -> String {
    let mut o = String::new();
    let mut line = |v: &[String]| o += &(v.iter().map(|s| cell(s)).collect::<Vec<_>>().join(";") + "\r\n");
    let head = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    line(&head(&[t("Nr.", "No."), t("Profil", "Section"), t("Länge (mm)", "Length (mm)"), t("Schnitt am Anfang (°)", "Cut at the start (°)"), t("Schnitt am Ende (°)", "Cut at the end (°)"), t("Anzahl", "Quantity"), t("Werkstoff", "Material"), t("Gewicht je Stück (g)", "Weight each (g)")]));
    for (i, r) in rows.iter().enumerate() {
        let m = &r.member;
        line(&[(i + 1).to_string(), r.what.clone(), fixed(m.len), fixed(m.cuts[0].abs()), fixed(m.cuts[1].abs()), r.bodies.len().to_string(), r.bodies.first().map_or("", |b| material_name(material(d, *b))).into(), fixed(r.weight)]);
    }
    if rows.iter().any(|r| !r.member.bends.is_empty()) {
        line(&[]);
        line(&head(&[t("Nr.", "No."), t("Biegung", "Bend"), t("Gerades Stück davor (mm)", "Straight before (mm)"), t("Verdrehung (°)", "Rotation (°)"), t("Winkel (°)", "Angle (°)"), t("Radius (mm)", "Radius (mm)")]));
        for (i, r) in rows.iter().enumerate().filter(|r| !r.1.member.bends.is_empty()) {
            for (j, b) in r.member.bends.iter().enumerate() {
                line(&[(i + 1).to_string(), (j + 1).to_string(), fixed(b[0]), fixed(b[1]), fixed(b[2]), fixed(b[3])]);
            }
            line(&[(i + 1).to_string(), t("Rest", "Rest").into(), fixed(r.member.tail)]);
        }
    }
    let list = bars(rows, shop.bar, shop.kerf);
    if !list.is_empty() {
        line(&[]);
        line(&head(&[t("Profil", "Section"), t("Stange", "Bar"), t("Stücke (mm)", "Pieces (mm)"), t("Rest (mm)", "Rest (mm)")]));
        for b in &list {
            for (i, l) in b.list.iter().flatten().enumerate() {
                line(&[b.what.clone(), (i + 1).to_string(), l.iter().map(|v| num(round(*v))).collect::<Vec<_>>().join(" + "), fixed(rest(l, shop))]);
            }
        }
    }
    let w = welds(d);
    if !w.is_empty() {
        line(&[]);
        line(&head(&[t("Nahtdicke a", "Throat thickness a"), t("Anzahl", "Quantity"), t("Länge (mm)", "Length (mm)")]));
        w.iter().for_each(|(a, l, n)| line(&[fixed(*a), n.to_string(), fixed(*l)]));
    }
    o
}
fn rest(l: &[f64], s: &Shop) -> f64 {
    (s.bar - l.iter().sum::<f64>() - s.kerf * l.len().saturating_sub(1) as f64).max(0.0)
}

// ---- Flache Teile ----

/// Ein Körper, der flach werden soll: Nummer, Name, Netz und Werkstoff.
type Source = (BodyId, String, Arc<Solid>, usize);
/// Gleiche Zuschnitte zusammen.
pub struct Item {
    pub name: String,
    pub flat: Flat,
    pub ids: Vec<BodyId>,
    pub material: usize,
}
/// Die gewählten Körper, sonst alle sichtbaren.
pub fn sources(d: &CadDoc, pick: &[BodyId]) -> Vec<Source> {
    d.here().bodies.iter().filter(|b| if pick.is_empty() { !d.hidden(b.id) } else { pick.contains(&b.id) }).map(|b| (b.id, d.body_name(b.id), b.solid.clone(), material(d, b.id))).collect()
}
/// Wickelt alles ab und nennt, was kein flaches Teil ist.
pub fn flatten(src: &[Source], k: f64) -> (Vec<Item>, Vec<String>) {
    let (mut out, mut miss): (Vec<Item>, Vec<String>) = (vec![], vec![]);
    for (id, name, s, material) in src {
        let Ok(flat) = nest::flat_of(s, k) else {
            miss.push(name.clone());
            continue;
        };
        match out.iter_mut().find(|i| i.material == *material && nest::same(&i.flat, &flat)) {
            Some(i) => i.ids.push(*id),
            None => out.push(Item { name: name.clone(), flat, ids: vec![*id], material: *material }),
        }
    }
    (out, miss)
}
/// Rechnet abseits der Oberfläche; ein neuer Auftrag ersetzt den alten.
pub(super) struct Job<T> {
    rx: Option<Receiver<T>>,
    stop: Arc<AtomicBool>,
}
impl<T: Send + 'static> Job<T> {
    pub fn new() -> Self {
        Self { rx: None, stop: Default::default() }
    }
    pub fn start(&mut self, ctx: &Context, f: impl FnOnce(&AtomicBool) -> T + Send + 'static) {
        self.stop.store(true, Ordering::Relaxed);
        self.stop = Default::default();
        let (tx, rx) = channel();
        let (stop, ctx) = (self.stop.clone(), ctx.clone());
        self.rx = Some(rx);
        std::thread::spawn(move || {
            // Geht etwas schief, endet der Kanal, und das Fenster wartet nicht länger.
            let _ = tx.send(f(&stop));
            ctx.request_repaint();
        });
    }
    /// Ergebnis, sobald es da ist; `Some(None)`, wenn die Rechnung abgebrochen ist.
    pub fn poll(&mut self) -> Option<Option<T>> {
        use std::sync::mpsc::TryRecvError::*;
        let r = match self.rx.as_ref()?.try_recv() {
            Ok(v) => Some(v),
            Err(Empty) => return None,
            Err(Disconnected) => None,
        };
        self.rx = None;
        Some(r)
    }
    pub fn busy(&self) -> bool {
        self.rx.is_some()
    }
}
impl<T> Drop for Job<T> {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
/// Abgewickelte Teile, die im Hintergrund entstehen.
struct Flats {
    src: Arc<Vec<Source>>,
    k: Option<f64>,
    items: Arc<Vec<Item>>,
    miss: Vec<String>,
    job: Job<(Vec<Item>, Vec<String>)>,
}
impl Flats {
    fn new(src: Vec<Source>) -> Self {
        Self { src: Arc::new(src), k: None, items: Default::default(), miss: vec![], job: Job::new() }
    }
    /// Meldet, wenn neue Teile da sind.
    fn update(&mut self, ctx: &Context, k: f64) -> bool {
        if self.k != Some(k) && !ctx.egui_is_using_pointer() {
            self.k = Some(k);
            let src = self.src.clone();
            self.job.start(ctx, move |_| flatten(&src, k));
        }
        let Some(r) = self.job.poll() else { return false };
        let (items, miss) = r.unwrap_or_default();
        (self.items, self.miss) = (Arc::new(items), miss);
        true
    }
    fn miss_ui(&self, ui: &mut Ui) {
        if !self.miss.is_empty() {
            let n = self.miss.len();
            let s = if n > 4 { format!("{} … (+{})", self.miss[..4].join(", "), n - 4) } else { self.miss.join(", ") };
            hint(ui, &format!("{} {s}", t("Kein flaches Teil:", "Not a flat part:")));
        }
    }
}
/// Nummern der Biegungen im Bild und als Tabelle darunter.
pub fn labelled(name: &str, f: &Flat) -> Drawing {
    let mut d = Drawing::of(f);
    let low = f.region.outer.pts.iter().fold([f64::INFINITY; 2], |m, p| [m[0].min(p[0]), m[1].min(p[1])]);
    let h = (f.size()[0].max(f.size()[1]) * 0.02).clamp(2.0, 10.0);
    let mut y = low[1] - 2.0 * h;
    let mut say = |s: String| {
        d.texts.push(([low[0], y], h, s));
        y -= 1.6 * h;
    };
    say(format!("{name}  t = {} mm", num(f.t)));
    f.bends.iter().enumerate().for_each(|(i, b)| say(format!("{}: {}", i + 1, bend_text(b))));
    for (i, b) in f.bends.iter().enumerate() {
        d.texts.push(([(b.a[0] + b.b[0]) / 2.0 + 0.4 * h, (b.a[1] + b.b[1]) / 2.0 + 0.4 * h], h, (i + 1).to_string()));
    }
    d
}
fn bend_text(b: &Bend) -> String {
    format!("{}° {} R{}", num(round(b.angle)), if b.up { t("hoch", "up") } else { t("runter", "down") }, num(b.r))
}
/// Zeichnet Umrisse und Biegelinien in das Rechteck.
fn paint(ui: &Ui, r: Rect, d: &Drawing, names: &[([f64; 2], String)]) {
    let k = tk();
    let pts = d.cut.iter().flat_map(|l| l.pts.iter().copied()).chain(d.frame.into_iter().flat_map(|s| [[0.0; 2], s]));
    let (mut a, mut b) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    pts.for_each(|p| (0..2).for_each(|i| (a[i], b[i]) = (a[i].min(p[i]), b[i].max(p[i]))));
    if !a[0].is_finite() {
        return;
    }
    let s = r.shrink(8.0);
    let f = (s.width() as f64 / (b[0] - a[0]).max(1e-6)).min(s.height() as f64 / (b[1] - a[1]).max(1e-6));
    let to = |p: [f64; 2]| pos2(s.center().x + ((p[0] - (a[0] + b[0]) / 2.0) * f) as f32, s.center().y - ((p[1] - (a[1] + b[1]) / 2.0) * f) as f32);
    let p = ui.painter().with_clip_rect(r);
    if let Some(z) = d.frame {
        p.rect(Rect::from_two_pos(to([0.0; 2]), to(z)), 0.0, k.panel3, Stroke::new(1.0, k.muted), StrokeKind::Middle);
    }
    for l in &d.cut {
        p.add(Shape::closed_line(l.pts.iter().map(|q| to(*q)).collect(), Stroke::new(1.3, k.text)));
    }
    for b in &d.bends {
        let c = if b.up { crate::icons::BLUE } else { crate::icons::ORANGE };
        p.extend(Shape::dashed_line(&[to(b.a), to(b.b)], Stroke::new(1.2, c), 5.0, 3.0));
    }
    for (q, n) in names {
        p.text(to(*q), Align2::CENTER_CENTER, n, FontId::proportional(11.0), k.accent2);
    }
}
pub(super) fn canvas(ui: &mut Ui, h: f32) -> Rect {
    let k = tk();
    let r = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover()).0;
    ui.painter().rect(r, k.rad(0.6), k.panel, Stroke::new(1.0, k.border), StrokeKind::Inside);
    r
}
pub(super) fn drag(ui: &mut Ui, v: &mut f64, r: std::ops::RangeInclusive<f64>, dec: usize, unit: &str) {
    ui.add(DragValue::new(v).range(r).speed(if dec > 1 { 0.01 } else { 1.0 }).max_decimals(dec).suffix(if unit.is_empty() { String::new() } else { format!(" {unit}") }).update_while_editing(false));
}
fn format_ui(ui: &mut Ui, svg: &mut bool) {
    field(ui, t("Dateiformat", "File format"), |ui| {
        ui.selectable_value(svg, false, "DXF");
        ui.selectable_value(svg, true, "SVG");
    });
}

pub struct FlatAsk {
    flats: Flats,
    sel: usize,
}
pub struct NestAsk {
    flats: Flats,
    /// Gewünschte Stückzahl je Teil.
    count: Vec<usize>,
    /// Gewählte Sorte aus Werkstoff und Dicke.
    sort: usize,
    /// Wofür der Plan gerechnet ist.
    done: Option<(Stock, Vec<usize>, usize)>,
    plan: Option<Result<Plan, Error>>,
    job: Job<Result<Plan, Error>>,
    sheet: usize,
}
/// Was auf dieselbe Platte passt: gleicher Werkstoff und gleiche Dicke.
pub fn sorts(items: &[Item]) -> Vec<(usize, f64, Vec<usize>)> {
    let mut v: Vec<(usize, f64, Vec<usize>)> = vec![];
    for (i, x) in items.iter().enumerate() {
        match v.iter_mut().find(|s| s.0 == x.material && (s.1 - x.flat.t).abs() < 0.01) {
            Some(s) => s.2.push(i),
            None => v.push((x.material, x.flat.t, vec![i])),
        }
    }
    v
}
impl NestAsk {
    pub fn new(src: Vec<Source>) -> Self {
        Self { flats: Flats::new(src), count: vec![], sort: 0, done: None, plan: None, job: Job::new(), sheet: 0 }
    }
    /// Nimmt fertig abgewickelte Teile an.
    pub(super) fn fresh(&mut self, ctx: &Context, shop: &Shop) {
        if self.flats.update(ctx, shop.k) {
            self.count = self.flats.items.iter().map(|i| i.ids.len()).collect();
            (self.done, self.sort) = (None, 0);
        }
    }
    /// Platte, Abstände und Stückzahlen.
    pub(super) fn side(&mut self, ui: &mut Ui, shop: &mut Shop) {
        let items = self.flats.items.clone();
        let sorts = sorts(&items);
        if sorts.len() > 1 {
            let names: Vec<String> = sorts.iter().map(|s| format!("{} · {} mm", material_name(s.0), num(s.1))).collect();
            let opts: Vec<(usize, &str)> = names.iter().enumerate().map(|(i, n)| (i, n.as_str())).collect();
            field(ui, t("Material", "Material"), |ui| _ = choice(ui, "nest-sort", &mut self.sort, &opts, 140.0));
        }
        let s = &mut shop.stock;
        field(ui, t("Platte", "Sheet"), |ui| {
            drag(ui, &mut s.size[0], 1.0..=20_000.0, 1, "");
            ui.label("×");
            drag(ui, &mut s.size[1], 1.0..=20_000.0, 1, "mm");
        });
        field(ui, t("Abstand", "Offset"), |ui| drag(ui, &mut s.gap, 0.0..=200.0, 1, "mm"));
        field(ui, t("Rand", "Margin"), |ui| drag(ui, &mut s.margin, 0.0..=500.0, 1, "mm"));
        field(ui, t("Drehen", "Rotate"), |ui| {
            _ = choice(ui, "nest-turn", &mut s.turns, &[(1, t("nicht", "not at all")), (2, "180°"), (4, "90°"), (8, "45°"), (24, "15°")], 100.0);
        });
        section(ui, t("Teile", "Parts"));
        ScrollArea::vertical().id_salt("nest-parts").max_height(150.0).show(ui, |ui| {
            for i in sorts.get(self.sort).map_or(&[][..], |s| &s.2) {
                ui.horizontal(|ui| {
                    ui.add(DragValue::new(&mut self.count[*i]).range(0..=999).speed(0.1).update_while_editing(false));
                    ui.add(Label::new(RichText::new(&items[*i].name).size(12.5)).truncate());
                });
            }
        });
        self.flats.miss_ui(ui);
    }
    /// Rechnet den Plan im Hintergrund neu, sobald sich etwas geändert hat.
    pub(super) fn work(&mut self, ctx: &Context, shop: &Shop) {
        let want = (shop.stock, self.count.clone(), self.sort);
        if !self.flats.job.busy() && self.done.as_ref() != Some(&want) && !ctx.egui_is_using_pointer() {
            self.done = Some(want);
            (self.plan, self.sheet) = (None, 0);
            let (p, s) = (self.pieces(), shop.stock);
            self.job.start(ctx, move |stop| nest::nest(&p, &s, &|| stop.load(Ordering::Relaxed)));
        }
        if let Some(r) = self.job.poll() {
            self.plan = Some(r.unwrap_or(Err(Error::Stopped)));
        }
    }
    /// Gezeigte Platte mit den Namen der Teile.
    pub(super) fn sheet_now(&mut self, stock: &Stock) -> Option<(Drawing, Vec<([f64; 2], String)>)> {
        let Some(Ok(plan)) = &self.plan else { return None };
        self.sheet = self.sheet.min(plan.sheets.checked_sub(1)?);
        let p = self.pieces();
        let names = plan.spots.iter().filter(|s| s.sheet == self.sheet).map(|s| (s.map(middle(&p[s.piece].flat)), p[s.piece].name.clone())).collect();
        Some((Drawing::sheet(&p, plan, stock, self.sheet), names))
    }
    pub(super) fn page(&self) -> (usize, usize) {
        (self.sheet, if let Some(Ok(p)) = &self.plan { p.sheets } else { 0 })
    }
    pub(super) fn pages(&mut self, ui: &mut Ui) {
        let Some(Ok(plan)) = &self.plan else { return };
        ui.horizontal(|ui| {
            ui.add_enabled_ui(self.sheet > 0, |ui| {
                if icon_button(ui, Icon::StepBack, 22.0, false, t("Vorige Platte", "Previous sheet")).clicked() {
                    self.sheet -= 1;
                }
            });
            ui.label(t("Platte {} von {}", "Sheet {} of {}").replacen("{}", &(self.sheet + 1).to_string(), 1).replacen("{}", &plan.sheets.to_string(), 1));
            ui.add_enabled_ui(self.sheet + 1 < plan.sheets, |ui| {
                if icon_button(ui, Icon::StepNext, 22.0, false, t("Nächste Platte", "Next sheet")).clicked() {
                    self.sheet += 1;
                }
            });
            ui.label(RichText::new(format!("{} {} %", t("Genutzt:", "Used:"), num(round(plan.used * 100.0)))).color(tk().muted));
        });
    }
    pub(super) fn waiting(&self, ui: &Ui, r: Rect) {
        match &self.plan {
            Some(Err(e)) => wait(ui, r, false, &msg(e.message(de()))),
            Some(Ok(_)) => wait(ui, r, self.flats.job.busy(), t("Kein Körper lässt sich flach auslegen.", "No body can be laid out flat.")),
            None => wait(ui, r, true, ""),
        }
    }
    fn pieces(&self) -> Vec<Piece> {
        let Some(s) = sorts(&self.flats.items).into_iter().nth(self.sort) else { return vec![] };
        s.2.into_iter().filter(|i| self.count[*i] > 0).map(|i| Piece { name: self.flats.items[i].name.clone(), flat: self.flats.items[i].flat.clone(), count: self.count[i] }).collect()
    }
}

/// Mehrere Zeichnungen erhalten Nummern im Namen.
pub fn numbered(p: &Path, n: usize) -> Vec<PathBuf> {
    if n == 1 {
        return vec![p.to_path_buf()];
    }
    let (stem, ext) = (p.file_stem().unwrap_or_default().to_string_lossy().into_owned(), p.extension().unwrap_or_default().to_string_lossy().into_owned());
    (1..=n).map(|i| p.with_file_name(format!("{stem} {i}.{ext}"))).collect()
}
pub fn text_of(d: &Drawing, p: &Path) -> String {
    if pixelflop_core::io::extension(p) == "svg" { d.svg() } else { d.dxf() }
}

impl App {
    pub fn shop_run(&mut self, c: CadCmd) {
        let Some(d) = self.mm() else { return };
        let ask = match c {
            CadCmd::Laser => {
                let Some(a) = super::laser::LaserAsk::new(d) else {
                    self.toast(t("Dafür braucht es ein flaches Teil oder eine Skizze.", "This needs a flat part or a sketch."));
                    return;
                };
                CadAsk::Laser(Box::new(a))
            }
            CadCmd::CutList => {
                if rows(d).is_empty() && welds(d).is_empty() {
                    self.toast(t("Es gibt noch keinen Rahmen und kein Rohr.", "There is no frame or pipe yet."));
                    return;
                }
                CadAsk::Cut
            }
            _ => {
                let src = sources(d, &d.picked_bodies());
                if src.is_empty() {
                    self.toast(t("Es gibt noch keinen Körper.", "There is no body yet."));
                    return;
                }
                if c == CadCmd::FlatOut { CadAsk::Flat(Box::new(FlatAsk { flats: Flats::new(src), sel: 0 })) } else { CadAsk::Nest(Box::new(NestAsk::new(src))) }
            }
        };
        self.dialog = Some(Dialog::Ask(Ask::Cad(ask)));
    }

    pub fn cut_ui(&mut self, ui: &mut Ui) -> End {
        let k = tk();
        let mut shop = self.set.shop;
        let Some(d) = self.m() else { return End::Cancel };
        let list = rows(d);
        ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
            Grid::new("cut-list").num_columns(6).spacing(vec2(14.0, 6.0)).striped(true).show(ui, |ui| {
                for h in ["", t("Profil", "Section"), t("Länge", "Length"), t("Schnitte", "Cuts"), t("Anzahl", "Quantity"), t("Gewicht", "Weight")] {
                    ui.label(RichText::new(h).font(semibold(11.5)).color(k.muted));
                }
                ui.end_row();
                for (i, r) in list.iter().enumerate() {
                    ui.label((i + 1).to_string());
                    ui.label(&r.what);
                    ui.label(format!("{} mm", num(round(r.member.len))));
                    ui.label(cuts(&r.member));
                    ui.label(r.bodies.len().to_string());
                    ui.label(super::weight(r.weight));
                    ui.end_row();
                }
            });
            for (i, r) in list.iter().enumerate().filter(|r| !r.1.member.bends.is_empty()) {
                ui.add_space(6.0);
                section(ui, &format!("{} {} · {}", t("Biegetabelle für Nr.", "Bend table for no."), i + 1, r.what));
                Grid::new(("cut-bends", i)).num_columns(5).spacing(vec2(14.0, 4.0)).show(ui, |ui| {
                    for h in ["", t("Gerades Stück davor", "Straight before"), t("Verdrehung", "Rotation"), t("Winkel", "Angle"), t("Radius", "Radius")] {
                        ui.label(RichText::new(h).size(11.5).color(k.muted));
                    }
                    ui.end_row();
                    for (j, b) in r.member.bends.iter().enumerate() {
                        ui.label((j + 1).to_string());
                        ui.label(format!("{} mm", num(round(b[0]))));
                        ui.label(format!("{}°", num(round(b[1]))));
                        ui.label(format!("{}°", num(round(b[2]))));
                        ui.label(format!("{} mm", num(round(b[3]))));
                        ui.end_row();
                    }
                });
                hint(ui, &format!("{} {} mm", t("Danach gerade:", "Straight afterwards:"), num(round(r.member.tail))));
            }
            let w = welds(d);
            if !w.is_empty() {
                ui.add_space(6.0);
                section(ui, t("Schweißnähte", "Welds"));
                for (a, l, n) in w {
                    ui.label(format!("a{} · {n} × · {} mm", num(a), num(round(l))));
                }
            }
            let some = list.iter().any(|r| !matches!(r.member.stuff, Stuff::Pipe(_, w) if w <= 0.0));
            if some {
                ui.add_space(6.0);
                section(ui, t("Auf Stangen verteilt", "Spread over bars"));
                field(ui, t("Stangenlänge", "Bar length"), |ui| drag(ui, &mut shop.bar, 10.0..=100_000.0, 0, "mm"));
                field(ui, t("Sägeschnitt", "Saw cut"), |ui| drag(ui, &mut shop.kerf, 0.0..=50.0, 1, "mm"));
                for b in bars(&list, shop.bar, shop.kerf) {
                    let Some(l) = &b.list else {
                        ui.label(RichText::new(format!("{}: {}", b.what, t("Ein Stück ist länger als die Stange.", "One piece is longer than the bar."))).size(12.0).color(k.danger));
                        continue;
                    };
                    let waste = 100.0 * (1.0 - b.total / (l.len() as f64 * shop.bar));
                    ui.label(RichText::new(format!("{}: {} {} · {} {} %", b.what, l.len(), if l.len() == 1 { t("Stange", "bar") } else { t("Stangen", "bars") }, t("Verschnitt", "waste"), num(round(waste)))).size(12.5));
                    for x in l.iter().take(12) {
                        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
                        ui.painter().rect_filled(r, 2.0, k.panel3);
                        let mut at = 0.0;
                        for v in x {
                            let q = |v: f64| r.min.x + (v / shop.bar) as f32 * r.width();
                            let c = Rect::from_x_y_ranges(q(at)..=q(at + v), r.y_range()).shrink2(vec2(0.5, 0.0));
                            ui.painter().rect_filled(c, 2.0, k.soft);
                            ui.painter().with_clip_rect(c).text(c.center(), Align2::CENTER_CENTER, if c.width() > 56.0 { format!("{} mm", num(round(*v))) } else { num(round(*v)) }, FontId::proportional(10.5), k.text);
                            at += v + shop.kerf;
                        }
                    }
                    if l.len() > 12 {
                        hint(ui, &format!("+ {}", l.len() - 12));
                    }
                }
            }
        });
        let g: f64 = list.iter().map(|r| r.weight * r.bodies.len() as f64).sum();
        section(ui, &format!("{} {} · {}", list.iter().map(|r| r.bodies.len()).sum::<usize>(), t("Teile", "parts"), super::weight(g)));
        self.shop_keep(shop);
        footer(ui, t("Als CSV sichern …", "Save as CSV…"), true)
    }
    pub fn cut_done(&mut self) {
        let Some(d) = self.m() else { return };
        let (csv, name) = (cut_csv(d, &rows(d), &self.set.shop), format!("{} {}.csv", cad_stem(&d.title), CadCmd::CutList.name()));
        self.save_text(csv, &name, "csv");
    }
    pub(super) fn shop_keep(&mut self, s: Shop) {
        if s != self.set.shop {
            self.set.shop = s;
            self.set.save();
        }
    }

    pub fn flat_ui(&mut self, ui: &mut Ui, a: &mut FlatAsk) -> End {
        let mut shop = self.set.shop;
        a.flats.update(ui.ctx(), shop.k);
        let items = a.flats.items.clone();
        a.sel = a.sel.min(items.len().saturating_sub(1));
        if items.len() > 1 {
            let opts: Vec<(usize, &str)> = items.iter().enumerate().map(|(i, x)| (i, x.name.as_str())).collect();
            field(ui, t("Teil", "Part"), |ui| _ = choice(ui, "flat-part", &mut a.sel, &opts, 220.0));
        }
        field(ui, t("K-Faktor", "K-factor"), |ui| drag(ui, &mut shop.k, 0.0..=1.0, 2, ""));
        let r = canvas(ui, 260.0);
        if let Some(x) = items.get(a.sel) {
            let f = &x.flat;
            let names: Vec<_> = f.bends.iter().enumerate().map(|(i, b)| ([(b.a[0] + b.b[0]) / 2.0, (b.a[1] + b.b[1]) / 2.0], (i + 1).to_string())).collect();
            paint(ui, r, &Drawing::of(f), &names);
            let s = f.size();
            section(ui, &format!("{} × {} × {} mm · {} {} mm", num(round(s[0])), num(round(s[1])), num(f.t), t("Schnittlänge", "Cut length"), num(round(f.cut_length()))));
            if x.ids.len() > 1 {
                hint(ui, &format!("{} × {}", x.ids.len(), t("gleich", "identical")));
            }
            ScrollArea::vertical().max_height(110.0).show(ui, |ui| {
                for (i, b) in f.bends.iter().enumerate() {
                    let l = (b.a[0] - b.b[0]).hypot(b.a[1] - b.b[1]);
                    ui.label(RichText::new(format!("{}: {} · {} mm", i + 1, bend_text(b), num(round(l)))).size(12.0));
                }
            });
        } else {
            wait(ui, r, a.flats.job.busy(), t("Kein Körper lässt sich flach auslegen.", "No body can be laid out flat."));
        }
        a.flats.miss_ui(ui);
        format_ui(ui, &mut shop.svg);
        self.shop_keep(shop);
        footer(ui, t("Sichern …", "Save…"), !items.is_empty() && !a.flats.job.busy())
    }
    pub fn flat_done(&mut self, a: &FlatAsk) {
        let Some(x) = a.flats.items.get(a.sel) else { return };
        self.save_plates(&x.name.clone(), &[labelled(&x.name, &x.flat)]);
    }
    /// Sichert Zeichnungen über den Systemdialog, mehrere mit Nummern im Namen.
    fn save_plates(&mut self, name: &str, list: &[Drawing]) {
        let ext = if self.set.shop.svg { "svg" } else { "dxf" };
        let Some(p) = self.picker().set_title(t("Exportieren", "Export")).add_filter(ext.to_uppercase(), &[ext]).set_file_name(format!("{}.{ext}", crate::extras::clean_name(name))).save_file() else { return };
        let files = numbered(&with_ext(p, ext), list.len());
        // Nach dem ersten Namen hat das System gefragt, nach den weiteren nicht.
        if let Some(p) = files.iter().find(|p| list.len() > 1 && p.exists()) {
            self.toast(format!("{} {}", t("Die Datei gibt es schon:", "The file already exists:"), file_name(p)));
            return;
        }
        for (p, d) in files.iter().zip(list) {
            if let Err(e) = write_atomic(p, text_of(d, p).as_bytes()) {
                self.error(msg(e.message(de())));
                return;
            }
        }
        self.toast(format!("{} {}", t("Exportiert:", "Exported:"), files.iter().map(|p| file_name(p)).collect::<Vec<_>>().join(", ")));
    }

    pub fn nest_ui(&mut self, ui: &mut Ui, a: &mut NestAsk) -> End {
        let mut shop = self.set.shop;
        a.fresh(ui.ctx(), &shop);
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(268.0);
                a.side(ui, &mut shop);
                format_ui(ui, &mut shop.svg);
            });
            ui.vertical(|ui| {
                a.work(ui.ctx(), &shop);
                let r = canvas(ui, 330.0);
                if let Some(d) = a.sheet_now(&shop.stock) {
                    paint(ui, r, &d.0, &d.1);
                    a.pages(ui);
                } else {
                    a.waiting(ui, r);
                }
            });
        });
        self.shop_keep(shop);
        footer(ui, t("Sichern …", "Save…"), !a.job.busy() && matches!(&a.plan, Some(Ok(p)) if p.sheets > 0))
    }
    pub fn nest_done(&mut self, a: &NestAsk) {
        let (Some(Ok(plan)), Some(d)) = (&a.plan, self.m()) else { return };
        let (p, s) = (a.pieces(), a.done.as_ref().map_or(self.set.shop.stock, |d| d.0));
        let name = format!("{} {}", cad_stem(&d.title), t("Platte", "Sheet"));
        let list: Vec<Drawing> = (0..plan.sheets).map(|i| Drawing::sheet(&p, plan, &s, i)).collect();
        self.save_plates(&name, &list);
    }
}
fn middle(f: &Flat) -> [f64; 2] {
    let p = &f.region.outer.pts;
    let n = p.len().max(1) as f64;
    p.iter().fold([0.0; 2], |a, q| [a[0] + q[0] / n, a[1] + q[1] / n])
}
fn wait(ui: &Ui, r: Rect, busy: bool, text: &str) {
    let s = if busy { t("Wird berechnet …", "Calculating…") } else { text };
    let g = ui.painter().layout(s.into(), FontId::proportional(13.0), tk().muted, r.width() - 30.0);
    ui.painter().galley(r.center() - g.size() / 2.0, g, tk().muted);
}
