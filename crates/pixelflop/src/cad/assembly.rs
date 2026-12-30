//! Baugruppen bedienen: Bauteile, Gelenke, Bewegungsstudie, Stückliste, Varianten und verknüpfte Dateien.

use super::cmd::CadCmd;
use super::form::num_field;
use super::panels::{commit, toggle};
use super::world::Film;
use super::{CadDoc, Mode, Pick, cad_stem, grams, num, pixels, view};
use crate::app::App;
use crate::dialogs::{Dialog, End, close_button, field, footer};
use crate::files::{file_name, with_ext};
use crate::icons::Icon;
use crate::lang::{de, loc, msg, t};
use crate::more::Ask;
use super::studio::{Reel, Ride};
use crate::plus::dithers;
use crate::smart::{resolve, stamp};
use crate::theme::{semibold, tk};
use crate::widgets::{choice, color_button, hint, icon_button, section};
use eframe::egui::*;
use pixelflop_cad::Error;
use pixelflop_cad::asm::{self, Comp, Follow, Joint, Key as Mark, Spot, Way};
use pixelflop_cad::expr::Num;
use pixelflop_cad::io as cad_io;
use pixelflop_cad::math::{Bounds, Frame as Axes, Map, V3, len};
use pixelflop_cad::model::{Design, Kind, MATERIALS, Model};
use pixelflop_cad::refs::{BodyId, EdgeRef, FaceRef};
use pixelflop_cad::trace::Shot;
use pixelflop_core::anim;
use pixelflop_core::buffer::PixelBuf;
use pixelflop_core::io::flat::Format;
use pixelflop_core::io::{self, write_atomic};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Gelenk, das gerade gesetzt wird.
pub struct Joining {
    pub way: Way,
    /// Teile bleiben, wo sie sind; das Gelenk richtet sich nach ihnen.
    pub keep: bool,
    pub first: Option<(BodyId, Spot)>,
}
impl Default for Joining {
    fn default() -> Self {
        Joining { way: Way::Turn, keep: true, first: None }
    }
}
/// Ausgabe einer Bewegung als Film.
#[derive(Clone)]
pub struct FilmAsk {
    pub format: Format,
    /// Einzelne Bilder in einen Ordner statt einer Datei.
    pub single: bool,
    /// Als Video statt als bewegtes Bild.
    pub video: Option<crate::film::Kind>,
    pub size: [usize; 2],
    pub fps: u32,
    pub opt: anim::Options,
    pub way: Ride,
    /// Dauer in Sekunden; eine Bewegungsstudie bringt ihre eigene mit.
    pub secs: f64,
    /// Drehteller oder Kreis andersherum.
    pub left: bool,
    /// Kamerafahrt, die am Anfang endet, und die Ansichten, an denen sie nicht vorbeikommt.
    pub round: bool,
    pub skip: Vec<usize>,
    /// Bewegungsstudie auch bei bewegter Kamera abspielen.
    pub moves: bool,
    /// Mit Licht und Schatten gerendert, mit so vielen Strahlen je Bildpunkt.
    pub lit: bool,
    pub rays: usize,
}
impl FilmAsk {
    pub fn length(&self, d: &CadDoc) -> f64 {
        if self.way == Ride::Study { d.design.model.asm.study.round() } else { self.secs.clamp(0.1, 600.0) }
    }
    /// Bewegen sich Teile des Modells?
    pub fn moving(&self, d: &CadDoc) -> bool {
        (self.way == Ride::Study || self.moves) && !d.design.model.asm.study.keys.is_empty()
    }
    /// Stellt die Teile für einen Zeitpunkt.
    pub fn pose(&self, d: &mut CadDoc, run: Option<&asm::Run>, at: f64) {
        if self.moving(d) {
            let study = &d.design.model.asm.study;
            let at = at % study.round();
            let set = run.and_then(|r| r.at(at).cloned()).unwrap_or_else(|| study.at(at));
            d.show(set);
        }
    }
}
impl Default for FilmAsk {
    fn default() -> Self {
        FilmAsk { format: Format::Gif, single: false, video: None, size: [960, 640], fps: 20, opt: anim::Options { transparency: false, ..Default::default() }, way: Ride::Study, secs: 6.0, left: false, round: false, skip: vec![], moves: true, lit: false, rays: 24 }
    }
}
pub struct Line {
    pub name: String,
    pub count: usize,
    pub material: String,
    /// Gramm und Größe je Stück.
    pub weight: f64,
    pub size: V3,
    /// Alle Körper, die zu dieser Zeile gehören, je Stück.
    pub at: Vec<Vec<BodyId>>,
}
/// Zeilen der Stückliste.
pub fn parts_list(d: &CadDoc) -> Vec<Line> {
    let m = &d.design.model;
    let st = d.design.state();
    let mat = |b: &BodyId| d.look(*b).map_or(0, |l| l.material);
    asm::list(m, &st, &|b| d.hidden(b))
        .into_iter()
        .map(|r| {
            let mut kinds: Vec<usize> = r.bodies.iter().take(if r.comp.is_some() { usize::MAX } else { 1 }).map(mat).collect();
            kinds.sort_unstable();
            kinds.dedup();
            let name = |i: &usize| MATERIALS.get(*i).map_or("", |m| loc(if de() { m.0 } else { m.1 }));
            Line {
                name: r.comp.map_or_else(|| d.body_name(r.bodies[0]), |c| d.comp_name(c)),
                count: r.count,
                material: kinds.iter().map(name).collect::<Vec<_>>().join(", "),
                weight: r.volume.iter().zip(&r.bodies).map(|(v, b)| grams(*v, mat(b))).sum(),
                size: r.size,
                at: match r.comp {
                    Some(c) => m.asm.comps.iter().filter(|x| !x.hidden && m.asm.root(x.id).is_some_and(|r| r.id == c)).map(|x| m.asm.members(x.id)).collect(),
                    None => r.bodies.iter().map(|b| vec![*b]).collect(),
                },
            }
        })
        .collect()
}
fn parts_csv(list: &[Line]) -> String {
    let cell = |s: &str| if s.contains([';', '"', '\n']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() };
    let mut o = [t("Nr.", "No."), t("Name", "Name"), t("Anzahl", "Quantity"), t("Werkstoff", "Material"), t("Gewicht je Stück (g)", "Weight each (g)"), t("Gewicht gesamt (g)", "Total weight (g)"), "X (mm)", "Y (mm)", "Z (mm)"].join(";") + "\n";
    for (i, l) in list.iter().enumerate() {
        let n = |v: f64| if de() { format!("{v:.2}").replace('.', ",") } else { format!("{v:.2}") };
        o += &([(i + 1).to_string(), cell(&l.name), l.count.to_string(), cell(&l.material), n(l.weight), n(l.weight * l.count as f64), n(l.size[0]), n(l.size[1]), n(l.size[2])].join(";") + "\n");
    }
    o
}
/// Nummern der Stückliste über den Teilen.
pub fn numbers_ui(d: &CadDoc, eye: &view::Eye, p: &Painter) {
    let k = tk();
    let st = d.world.drawn.clone();
    for (i, l) in parts_list(d).iter().enumerate() {
        for ids in &l.at {
            let mut b = Bounds::default();
            ids.iter().filter_map(|b| st.body(*b).ok()).for_each(|x| b.join(&x.solid.bounds()));
            if let Some(q) = b.min[0].is_finite().then(|| eye.to(b.center())).flatten() {
                p.circle(q, 11.0, k.panel2.gamma_multiply(0.95), Stroke::new(1.5, k.accent));
                p.text(q, Align2::CENTER_CENTER, (i + 1).to_string(), semibold(12.0), k.text);
            }
        }
    }
}
fn moved(f: &Axes, m: &Map) -> Axes {
    Axes { o: m.at(f.o), x: m.dir(f.x), y: m.dir(f.y) }
}
/// Dichter Text für eine Stellung.
fn reading(angle: bool, v: f64) -> String {
    format!("{}{}", num(v), if angle { "°" } else { " mm" })
}
pub(super) fn axis_name(way: Way, i: usize) -> &'static str {
    match (way, i) {
        (Way::Ball, 1) => t("Neigung", "Tilt"),
        (Way::Ball, 2) => t("Rolle", "Roll"),
        (Way::Turn | Way::Ball, _) | (Way::Cylinder, 0) => t("Drehung", "Rotation"),
        _ => t("Weg", "Travel"),
    }
}

impl CadDoc {
    /// Stelle für ein Gelenk aus einer Auswahl.
    pub fn spot(&self, p: &(Pick, V3)) -> Option<(BodyId, Spot)> {
        let (Pick::Face(b, _) | Pick::Edge(b, _)) = &p.0 else { return None };
        let st = self.design.state();
        let spot = match self.grounded(p).0 {
            Pick::Face(s, f) => Spot::Face(FaceRef::to(s, &st.body(s).ok()?.solid, f)?),
            Pick::Edge(s, e) => {
                let x = &st.body(s).ok()?.solid;
                Spot::Edge(EdgeRef::to(s, x, x.edges().get(e)?))
            }
            _ => return None,
        };
        spot.frame(&st).ok()?;
        Some((*b, spot))
    }
    fn middle(&self, bodies: &[BodyId]) -> Spot {
        let st = self.design.state();
        let mut b = Bounds::default();
        bodies.iter().filter_map(|b| st.body(*b).ok()).for_each(|x| b.join(&x.solid.bounds()));
        Spot::Free(if b.min[0].is_finite() { Axes { o: b.center(), ..Axes::XY } } else { Axes::XY })
    }
    /// Fasst Körper zu einem Bauteil zusammen. Gehörten sie schon zu einem anderen, verlassen sie es.
    pub fn add_comp(&mut self, bodies: Vec<BodyId>) -> Option<u32> {
        let bodies: Vec<BodyId> = bodies.into_iter().filter(|b| !CadDoc::copied(*b)).collect();
        if bodies.is_empty() {
            return None;
        }
        let origin = self.middle(&bodies);
        let id = self.design.edit(t("Bauteil bilden", "Create Component"), |m| join_up(m, bodies, origin));
        self.touch();
        Some(id)
    }
    pub fn copy_comp(&mut self, id: u32) -> Option<u32> {
        let st = self.design.state();
        let (src, root) = (self.design.model.asm.comp(id)?.clone(), self.design.model.asm.root(id)?.clone());
        let mut b = Bounds::default();
        root.bodies.iter().filter_map(|b| st.body(*b).ok()).for_each(|x| b.join(&x.solid.bounds()));
        // Neben das Vorbild, damit die Kopie zu sehen ist.
        let place = self.world.pose.maps.get(&id).copied().unwrap_or(Map::ONE);
        let o = root.origin.frame(&st).map_or([0.0; 3], |f| f.o);
        let jump = pixelflop_cad::math::sub(place.at(o), o);
        let far = view::nice(b.size()[0].max(1.0) * 1.2);
        let n = self.design.edit(t("Bauteil kopieren", "Copy Component"), |m| {
            let n = m.id();
            let mut c = Comp::new(n, String::new(), vec![]);
            (c.of, c.origin, c.turn) = (Some(root.id), root.origin.clone(), src.turn.clone());
            c.shift = std::array::from_fn(|i| Num::from(((jump[i] + if i == 0 { far } else { 0.0 }) * 1000.0).round() / 1000.0));
            m.asm.comps.push(c);
            n
        });
        self.touch();
        Some(n)
    }
    /// Verbindet zwei Stellen. Das erste Teil bewegt sich gegen das zweite; lose Körper werden dabei zu Bauteilen.
    pub fn add_joint(&mut self, way: Way, keep: bool, moving: (BodyId, Spot), still: (BodyId, Spot)) -> Result<u32, Error> {
        let st = self.design.state();
        let a = &self.design.model.asm;
        if moving.0 == still.0 || a.owner(moving.0).is_some() && a.owner(moving.0) == a.owner(still.0) {
            return Err(Error::Pick);
        }
        let place = |b: BodyId| a.owner(b).and_then(|c| self.world.pose.maps.get(&c)).copied().unwrap_or(Map::ONE);
        let (mut at, mut to) = (still.1, moving.1);
        if keep {
            let g = to.frame(&st)?;
            let m = place(moving.0).then(&place(still.0).back());
            at = Spot::Free(moved(&g, &m));
            // Stehen die Teile schon schräg zueinander, zählt die Lage, wie sie gerade ist.
            if m.c != Map::ONE.c {
                to = Spot::Free(g);
            }
        }
        let origins = [&moving.0, &still.0].map(|b| self.middle(&[*b]));
        let id = self.design.edit(t("Gelenk", "Joint"), |m| {
            let [o, p] = origins;
            let b = m.asm.owner(moving.0).unwrap_or_else(|| join_up(m, vec![moving.0], o));
            let a = m.asm.owner(still.0).unwrap_or_else(|| join_up(m, vec![still.0], p));
            if !m.asm.comps.iter().any(|c| c.fixed) {
                if let Some(c) = m.asm.comp_mut(a) {
                    c.fixed = true;
                }
            }
            let n = m.id();
            let mut j = Joint::new(n, way, a, b, at, to);
            if !keep {
                let _ = j.settle(&st);
            }
            m.asm.joints.push(j);
            n
        });
        self.touch();
        Ok(id)
    }
    /// Bewegt ein Gelenk von Hand. In Schleifen folgen die anderen; mit offener Studie entsteht eine Marke.
    pub fn drive(&mut self, id: u32, i: usize, v: f64) {
        let mut vals = self.world.pose.values.get(&id).copied().unwrap_or_default();
        vals[i] = v;
        if let Some(f) = &self.film {
            let at = (f.t * 100.0).round() / 100.0;
            let at = if self.design.model.asm.study.swing && at > self.design.model.asm.study.len { 2.0 * self.design.model.asm.study.len - at } else { at };
            self.design.tweak(t("Marke setzen", "Set key"), |m| m.asm.study.set(id, at, vals));
            self.touch();
            return;
        }
        self.set.insert(id, vals);
        self.lead = Some(id);
        self.pose();
        let all = self.world.pose.values.clone();
        self.set.clear();
        self.lead = None;
        self.design.tweak(t("Gelenk bewegen", "Move joint"), |m| {
            for j in m.asm.joints.iter_mut().filter(|j| j.free()) {
                let Some(v) = all.get(&j.id) else { continue };
                for k in 0..j.way.free().len() {
                    if j.value[k].plain().is_none_or(|o| (o - v[k]).abs() > 1e-6) {
                        j.value[k] = Num::from((v[k] * 1e6).round() / 1e6);
                    }
                }
            }
        });
        self.touch();
    }
    /// Körper einer Datei neu einlesen, sofern sie sich geändert hat. Liefert erneuerte und fehlende.
    pub fn relink(&mut self) -> (usize, Vec<String>) {
        let list: Vec<(u32, String)> = self.design.model.steps.iter().filter_map(|s| if let Kind::Link { file, .. } = &s.kind { Some((s.id, file.clone())) } else { None }).collect();
        let (mut done, mut bad) = (0, vec![]);
        for (id, file) in list {
            let p = resolve(self.path.as_deref(), &file);
            let r = p.as_ref().and_then(|p| std::fs::read(p).ok()).map(|b| {
                let mut m = self.design.model.clone();
                m.relink(id, &b, &io::extension(Path::new(&file))).map(|c| c.then_some(m))
            });
            match r {
                Some(Ok(Some(m))) => {
                    self.design.edit(t("Verknüpfungen aktualisieren", "Update Links"), |x| *x = m);
                    done += 1;
                }
                Some(Ok(None)) => {}
                _ => bad.push(file_name(Path::new(&file))),
            }
        }
        if done > 0 {
            self.touch();
        }
        (done, bad)
    }
}
fn join_up(m: &mut Model, bodies: Vec<BodyId>, origin: Spot) -> u32 {
    for c in &mut m.asm.comps {
        c.bodies.retain(|b| !bodies.contains(b));
    }
    let empty: Vec<u32> = m.asm.comps.iter().filter(|c| c.of.is_none() && c.bodies.is_empty()).map(|c| c.id).collect();
    empty.into_iter().for_each(|c| m.asm.remove(c));
    // Ein einzelner benannter Körper gibt dem Bauteil seinen Namen.
    let name = if let [b] = bodies[..] { m.look(b).map_or_else(String::new, |l| l.name.clone()) } else { String::new() };
    let id = m.id();
    let mut c = Comp::new(id, name, bodies);
    c.origin = origin;
    m.asm.comps.push(c);
    id
}

/// Zahlenfeld für einen Teil der Baugruppe.
fn asm_num(ui: &mut Ui, d: &mut CadDoc, name: &str, unit: &str, mut v: Num, set: impl Fn(&mut Model, Num)) {
    let vars = d.design.vars.clone();
    if num_field(ui, name, &mut v, &vars, unit, &mut false) {
        d.design.tweak(name, |m| set(m, v.clone()));
        d.touch();
    }
}
fn fault(ui: &mut Ui, d: &CadDoc, id: u32) {
    if let Some(e) = d.world.pose.errors.get(&id) {
        ui.label(RichText::new(msg(e.message(de()))).size(12.0).color(tk().danger));
    }
}

impl App {
    pub fn asm_run(&mut self, c: CadCmd) {
        let Some(d) = self.mm() else { return };
        match c {
            CadCmd::Component => {
                let b = d.picked_bodies();
                match d.add_comp(b) {
                    Some(id) => self.cad_select(Pick::Comp(id)),
                    None => self.toast(t("Zuerst einen oder mehrere Körper wählen.", "Select one or more bodies first.")),
                }
            }
            CadCmd::CompCopy => {
                let mut list = d.picked_comps();
                if list.is_empty() {
                    let b = d.picked_bodies();
                    list.extend(d.add_comp(b));
                }
                let new: Vec<u32> = list.iter().filter_map(|c| d.copy_comp(*c)).collect();
                if new.is_empty() {
                    self.toast(t("Zuerst ein Bauteil oder einen Körper wählen.", "Select a component or a body first."));
                } else {
                    d.sel = new.into_iter().map(|c| (Pick::Comp(c), [0.0; 3])).collect();
                    d.rev += 1;
                }
            }
            CadCmd::Joint => {
                let first = d.sel.iter().find_map(|p| d.spot(p));
                d.film_close();
                d.mode = Mode::Join(Box::new(Joining { first, ..Default::default() }));
                d.sel.clear();
                d.rev += 1;
            }
            CadCmd::Contact => {
                let v = d.picked_comps();
                let [a, b] = v[..] else {
                    self.toast(t("Zuerst genau zwei Bauteile wählen.", "Select exactly two components first."));
                    return;
                };
                let had = d.design.model.asm.contacts.iter().position(|c| c.contains(&a) && c.contains(&b));
                d.design.edit(t("Kontakt", "Contact"), |m| match had {
                    Some(i) => _ = m.asm.contacts.remove(i),
                    None => m.asm.contacts.push([a, b]),
                });
                d.touch();
                self.toast(match had {
                    Some(_) => t("Kontakt entfernt.", "Contact removed."),
                    None => t("Kontakt gesetzt. Die Bewegungsstudie achtet jetzt nur auf gesetzte Kontakte.", "Contact set. The motion study now only watches the contacts you set."),
                });
            }
            CadCmd::Bolts => self.bolts_start(),
            CadCmd::SweepJoint => self.sweep_start(),
            CadCmd::Study => {
                if d.film.is_some() {
                    d.film_close();
                } else if d.design.model.asm.joints.is_empty() {
                    self.toast(t("Die Bewegungsstudie braucht mindestens ein Gelenk.", "The motion study needs at least one joint."));
                } else {
                    d.film = Some(Film::default());
                    d.film_to(0.0);
                    self.cad.unfold = Some(0);
                }
            }
            CadCmd::Explode => {
                d.apart = !d.apart;
                d.spread = if d.apart { 1.0 } else { 0.0 };
                d.pose();
                let mut g = d.cam;
                g.fit(&d.bounds(), 1.4);
                d.goal = Some(g);
            }
            CadCmd::PartList => self.dialog = Some(Dialog::Ask(Ask::Cad(super::looks::CadAsk::Parts))),
            CadCmd::Link => {
                let mut kinds = io::OWN_3D.to_vec();
                kinds.extend(cad_io::IN);
                let title = c.name();
                let Some(p) = self.picker().set_title(title).add_filter(title, &kinds).pick_file() else { return };
                self.cad_link(&p);
            }
            CadCmd::Relink => self.cad_links(true),
            _ => {}
        }
    }
    pub fn cad_select(&mut self, p: Pick) {
        if let Some(d) = self.mm() {
            d.sel = vec![(p, [0.0; 3])];
            d.rev += 1;
        }
        self.cad.unfold = Some(0);
    }
    /// Fügt eine Datei ein, die verknüpft bleibt.
    pub fn cad_link(&mut self, p: &Path) {
        let Some(d) = self.mm() else { return };
        if d.path.as_deref() == Some(p) {
            self.toast(t("Ein Modell kann nicht mit sich selbst verknüpft sein.", "A model cannot be linked to itself."));
            return;
        }
        let mut m = d.design.model.clone();
        let r = std::fs::read(p).map_err(|e| Error::File(e.to_string())).and_then(|b| m.link(p.to_string_lossy().into_owned(), &b, &io::kind(p)));
        match r {
            Ok(id) => {
                d.design.edit(t("Verknüpfte Datei", "Linked File"), |x| *x = m);
                // Als Bauteil lässt es sich gleich bewegen und verbinden.
                let b: Vec<BodyId> = d.design.state().bodies.iter().map(|b| b.id).filter(|b| b.0 == id).collect();
                let c = d.add_comp(b);
                if let Some(c) = c {
                    let n = p.file_stem().map_or_else(String::new, |s| s.to_string_lossy().into_owned());
                    if let Some(c) = d.design.model.asm.comp_mut(c) {
                        c.name = n;
                    }
                    d.touch();
                    self.cad_select(Pick::Comp(c));
                }
                self.cad_run(CadCmd::Fit);
            }
            Err(e) => self.cad_fail(&e),
        }
    }
    /// Bemerkt, wenn sich eine verknüpfte Datei geändert hat. `true`, wenn es welche gibt.
    pub fn cad_links_tick(&mut self) -> bool {
        let Some(d) = self.m() else { return false };
        let files: Vec<PathBuf> = d.design.model.steps.iter().filter_map(|s| if let Kind::Link { file, .. } = &s.kind { resolve(d.path.as_deref(), file) } else { None }).collect();
        if files.is_empty() || !matches!(d.mode, Mode::Idle) || d.film.is_some() {
            return !files.is_empty();
        }
        let mut new = false;
        for p in files {
            let now = stamp(&p);
            // Beim ersten Blick zählt nur der Stand.
            new |= self.cad.seen.insert(p, now).is_some_and(|old| old != now);
        }
        if new {
            self.cad_links(false);
        }
        true
    }
    pub fn cad_links(&mut self, tell: bool) {
        let Some(d) = self.mm() else { return };
        if !matches!(d.mode, Mode::Idle) || !d.design.model.steps.iter().any(|s| matches!(s.kind, Kind::Link { .. })) {
            if tell {
                self.toast(t("In diesem Modell gibt es keine verknüpften Dateien.", "There are no linked files in this model."));
            }
            return;
        }
        let (n, bad) = d.relink();
        if !bad.is_empty() {
            self.toast(format!("{} {}", t("Nicht gefunden oder nicht lesbar, der letzte Stand bleibt:", "Not found or not readable, the last version stays:"), bad.join(", ")));
        } else if n > 0 {
            self.toast(t("Verknüpfte Dateien wurden neu eingelesen.", "Linked files were read again."));
        } else if tell {
            self.toast(t("Alle Verknüpfungen sind aktuell.", "All links are up to date."));
        }
    }
    /// Entfernt gewählte Bauteile, Gelenke, Ansichten und Auswahlsätze. Körper bleiben.
    pub fn asm_delete(&mut self) -> bool {
        let Some(d) = self.mm() else { return false };
        let list: Vec<Pick> = d.sel.iter().map(|s| s.0.clone()).filter(|p| matches!(p, Pick::Comp(_) | Pick::Joint(_) | Pick::View(_) | Pick::Set(_))).collect();
        if list.is_empty() {
            return false;
        }
        d.design.edit(t("Löschen", "Delete"), |m| {
            let mut at: Vec<(bool, usize)> = vec![];
            for p in &list {
                match p {
                    Pick::Comp(c) => m.asm.remove(*c),
                    Pick::Joint(j) => m.asm.remove_joint(*j),
                    Pick::View(i) => at.push((true, *i)),
                    Pick::Set(i) => at.push((false, *i)),
                    _ => {}
                }
            }
            at.sort_unstable();
            for (view, i) in at.into_iter().rev() {
                if view { _ = m.views.remove(i) } else { _ = m.sets.remove(i) }
            }
        });
        d.sel.clear();
        d.touch();
        true
    }

    // ---- Gelenk setzen ----

    /// Nimmt einen Klick entgegen, während ein Gelenk entsteht.
    pub fn join_pick(&mut self, p: &(Pick, V3)) {
        let Some(d) = self.mm() else { return };
        let Some(s) = d.spot(p) else { return };
        let Mode::Join(j) = &mut d.mode else { return };
        let Some(first) = j.first.clone() else {
            j.first = Some(s);
            d.rev += 1;
            return;
        };
        let (way, keep) = (j.way, j.keep);
        match d.add_joint(way, keep, first, s) {
            Ok(id) => {
                d.mode = Mode::Idle;
                self.cad_select(Pick::Joint(id));
            }
            Err(Error::Pick) => self.toast(t("Bitte eine Stelle an einem anderen Bauteil anklicken.", "Please click a spot on another component.")),
            Err(e) => self.cad_fail(&e),
        }
    }
    pub fn join_ui(&mut self, ui: &mut Ui) {
        let Some(d) = self.mm() else { return };
        let Mode::Join(j) = &mut d.mode else { return };
        ui.label(RichText::new(t("Neues Gelenk", "New Joint")).font(semibold(14.5)));
        hint(ui, match j.first {
            None => t("Zuerst die Stelle am beweglichen Teil anklicken: eine Bohrung, runde Kante oder Fläche. Ihre Achse wird die Gelenkachse.", "First click the spot on the moving part: a hole, a round edge or a face. Its axis becomes the joint axis."),
            Some(_) if j.keep => t("Jetzt das Teil anklicken, gegen das es sich bewegt.", "Now click the part it moves against."),
            Some(_) => t("Jetzt die passende Stelle am anderen Teil anklicken.", "Now click the matching spot on the other part."),
        });
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for w in Way::ALL {
                if toggle(ui, if w == Way::Rigid { Icon::Lock } else { Icon::CadJoint }, loc(w.name(de())), j.way == w) {
                    j.way = w;
                }
            }
        });
        crate::widgets::tick(ui, &mut j.keep, t("Teile bleiben, wo sie sind", "Parts stay where they are"));
        if !j.keep {
            hint(ui, t("Das bewegliche Teil springt so an die zweite Stelle, dass beide Achsen aufeinander liegen.", "The moving part jumps to the second spot so that both axes line up."));
        }
        ui.add_space(6.0);
        if ui.button(t("Abbrechen", "Cancel")).clicked() {
            d.mode = Mode::Idle;
            d.rev += 1;
        }
    }

    // ---- Eigenschaften ----

    pub fn comp_ui(&mut self, ui: &mut Ui, id: u32) {
        let Some(d) = self.mm() else { return };
        let Some(c) = d.design.model.asm.comp(id).cloned() else { return };
        section(ui, if c.of.is_some() { t("Kopie eines Bauteils", "Copy of a Component") } else { t("Bauteil", "Component") });
        if let Some(n) = commit(ui, Id::unique(("comp-name", d.uid, id)), &d.comp_name(id), ui.available_width() - 14.0, t("Name", "Name"), false) {
            d.design.edit(t("Umbenennen", "Rename"), |m| if let Some(c) = m.asm.comp_mut(id) { c.name = n.trim().into() });
            d.touch();
        }
        fault(ui, d, id);
        let mut fixed = c.fixed;
        if crate::widgets::tick(ui, &mut fixed, t("Steht fest", "Fixed in place")).changed() {
            d.design.edit(t("Steht fest", "Fixed in place"), |m| if let Some(c) = m.asm.comp_mut(id) { c.fixed = fixed });
            d.touch();
        }
        section(ui, t("Lage", "Position"));
        let tied = !c.fixed && d.design.model.asm.joints.iter().any(|j| !j.off && (j.a == id || j.b == id));
        if tied {
            hint(ui, t("Ein Gelenk bestimmt die Lage, sobald ein anderes Teil feststeht.", "A joint sets the position once another part is fixed."));
        }
        for (i, n) in ["X", "Y", "Z"].into_iter().enumerate() {
            asm_num(ui, d, n, "mm", c.shift[i].clone(), |m, v| if let Some(c) = m.asm.comp_mut(id) { c.shift[i] = v });
        }
        for (i, n) in [t("Drehung um X", "Rotation about X"), t("Drehung um Y", "Rotation about Y"), t("Drehung um Z", "Rotation about Z")].into_iter().enumerate() {
            asm_num(ui, d, n, "°", c.turn[i].clone(), |m, v| if let Some(c) = m.asm.comp_mut(id) { c.turn[i] = v });
        }
        let spot = d.sel.iter().find_map(|p| d.spot(p));
        let free: Vec<BodyId> = d.sel.iter().filter_map(|p| if let Pick::Body(b) = p.0 { Some(b) } else { None }).filter(|b| !c.bodies.contains(b) && !CadDoc::copied(*b)).collect();
        ui.horizontal_wrapped(|ui| {
            if let Some((_, s)) = spot {
                if ui.button(t("Ursprung auf Auswahl", "Origin to Selection")).clicked() {
                    d.design.edit(t("Ursprung verlegen", "Move origin"), |m| if let Some(c) = m.asm.comp_mut(id) { c.origin = s });
                    d.touch();
                }
            }
            if c.of.is_none() && !free.is_empty() && ui.button(t("Körper aufnehmen", "Add Bodies")).clicked() {
                d.design.edit(t("Körper aufnehmen", "Add Bodies"), |m| {
                    m.asm.comps.iter_mut().for_each(|c| c.bodies.retain(|b| !free.contains(b)));
                    if let Some(c) = m.asm.comp_mut(id) {
                        c.bodies.extend(&free);
                    }
                    let empty: Vec<u32> = m.asm.comps.iter().filter(|c| c.of.is_none() && c.bodies.is_empty()).map(|c| c.id).collect();
                    empty.into_iter().for_each(|c| m.asm.remove(c));
                });
                d.sel.retain(|p| !matches!(p.0, Pick::Body(_)));
                d.touch();
            }
        });
        hint(ui, t("Mit Umschalt dazu gewählt: eine Fläche oder Kante als neuer Ursprung, ein Körper zum Aufnehmen.", "Shift-select along with it: a face or edge as the new origin, a body to add."));
    }

    pub fn joint_ui(&mut self, ui: &mut Ui, id: u32) {
        let Some(d) = self.mm() else { return };
        let Some(j) = d.design.model.asm.joint(id).cloned() else { return };
        let vars = d.design.vars.clone();
        section(ui, t("Gelenk", "Joint"));
        if let Some(n) = commit(ui, Id::unique(("joint-name", d.uid, id)), &d.joint_name(id), ui.available_width() - 14.0, t("Name", "Name"), false) {
            d.design.edit(t("Umbenennen", "Rename"), |m| if let Some(j) = m.asm.joint_mut(id) { j.name = n.trim().into() });
            d.touch();
        }
        ui.label(RichText::new(format!("{} ↔ {}", d.comp_name(j.b), d.comp_name(j.a))).size(12.0).color(tk().muted));
        fault(ui, d, id);
        let change = |d: &mut CadDoc, label: &str, f: &dyn Fn(&mut Joint)| {
            d.design.edit(label, |m| if let Some(j) = m.asm.joint_mut(id) { f(j) });
            d.touch();
        };
        let mut way = j.way;
        let ways: Vec<(Way, &str)> = Way::ALL.iter().map(|w| (*w, loc(w.name(de())))).collect();
        ui.horizontal(|ui| {
            if choice(ui, "joint-way", &mut way, &ways, 150.0) {
                change(d, t("Gelenkart", "Joint type"), &|j| j.way = way);
            }
            if icon_button(ui, Icon::Swap, 24.0, j.flip, t("Achse umdrehen", "Flip axis")).clicked() {
                change(d, t("Achse umdrehen", "Flip axis"), &|j| {
                    j.flip = !j.flip;
                    // Freie Achsen kennen kein Umdrehen, dort dreht sich der Rahmen selbst.
                    if let Spot::Free(f) = &mut j.to {
                        f.y = f.y.map(|v| -v);
                    }
                });
            }
        });
        self.joint_sliders(ui, id);
        let Some(d) = self.mm() else { return };
        for (i, angle) in way.free().iter().enumerate() {
            let n = axis_name(way, i);
            section(ui, n);
            let unit = if *angle { "°" } else { "mm" };
            if j.follow.is_none() || i > 0 {
                asm_num(ui, d, t("Stellung", "Position"), unit, j.value[i].clone(), |m, v| if let Some(j) = m.asm.joint_mut(id) { j.value[i] = v });
            }
            let mut on = j.min[i].is_some() || j.max[i].is_some();
            if crate::widgets::tick(ui, &mut on, t("Grenzen", "Limits")).changed() {
                let far = if *angle { 90.0 } else { 20.0 };
                change(d, t("Grenzen", "Limits"), &|j| (j.min[i], j.max[i]) = if on { (Some(0.0.into()), Some(far.into())) } else { (None, None) });
            }
            for (low, n) in [(true, t("Kleinster Wert", "Minimum")), (false, t("Größter Wert", "Maximum"))] {
                if let Some(v) = if low { &j.min[i] } else { &j.max[i] } {
                    asm_num(ui, d, n, unit, v.clone(), |m, v| if let Some(j) = m.asm.joint_mut(id) { *(if low { &mut j.min[i] } else { &mut j.max[i] }) = Some(v) });
                }
            }
        }
        if !j.off && j.follow.is_none() && !way.free().is_empty() {
            self.sweep_ui(ui, id);
        }
        let Some(d) = self.mm() else { return };
        section(ui, t("Nullstellung", "Zero Position"));
        asm_num(ui, d, t("Verdrehung", "Offset angle"), "°", j.turn.clone(), |m, v| if let Some(j) = m.asm.joint_mut(id) { j.turn = v });
        asm_num(ui, d, t("Abstand", "Distance"), "mm", j.gap.clone(), |m, v| if let Some(j) = m.asm.joint_mut(id) { j.gap = v });
        if !way.free().is_empty() {
            section(ui, t("Antrieb", "Drive"));
            // Nichts, was selbst schon diesem Gelenk folgt.
            let a = &d.design.model.asm;
            let loops = |mut k: u32| { for _ in 0..=a.joints.len() { if k == id { return true } match a.joint(k).and_then(|j| j.follow.as_ref()) { Some(f) => k = f.joint, None => return false } } true };
            let names: Vec<(u32, String)> = a.joints.iter().filter(|x| !x.way.free().is_empty() && !loops(x.id)).map(|x| (x.id, d.joint_name(x.id))).collect();
            let mut list: Vec<(u32, &str)> = vec![(0, t("Von Hand oder Formel", "By hand or formula"))];
            list.extend(names.iter().map(|n| (n.0, n.1.as_str())));
            let mut to = j.follow.as_ref().map_or(0, |f| f.joint);
            if choice(ui, "joint-follow", &mut to, &list, 190.0) {
                change(d, t("Antrieb", "Drive"), &|j| j.follow = (to > 0).then(|| Follow { joint: to, ratio: j.follow.as_ref().map_or(1.0.into(), |f| f.ratio.clone()) }));
            }
            if let Some(f) = &j.follow {
                asm_num(ui, d, t("Übersetzung", "Ratio"), "", f.ratio.clone(), |m, v| if let Some(f) = m.asm.joint_mut(id).and_then(|j| j.follow.as_mut()) { f.ratio = v });
                hint(ui, t("Bei Zahnrädern: minus Zähne des treibenden durch Zähne dieses Rades.", "For gears: minus the driving teeth divided by the teeth of this gear."));
            }
        }
        let mut off = j.off;
        if crate::widgets::tick(ui, &mut off, t("Aussetzen", "Suppress")).changed() {
            change(d, t("Aussetzen", "Suppress"), &|j| j.off = off);
        }
        // Formeln, die nicht aufgehen, färben ihr Feld bereits rot.
        let _ = vars;
    }
    /// Schieber für jede freie Bewegung eines Gelenks.
    fn joint_sliders(&mut self, ui: &mut Ui, id: u32) {
        let Some(d) = self.mm() else { return };
        let Some(j) = d.design.model.asm.joint(id).cloned() else { return };
        // Mit offener Studie lässt sich auch ein Gelenk mit Formel führen.
        if !j.free() && (d.film.is_none() || j.off || j.follow.is_some()) {
            return;
        }
        let now = d.world.pose.values.get(&id).copied().unwrap_or_default();
        let far = view::nice(len(d.extent().size()).max(10.0));
        for (i, angle) in j.way.free().iter().enumerate() {
            let [lo, hi] = j.range(i, &d.design.vars);
            let most = if *angle { 180.0 } else { far };
            let (lo, hi) = (lo.unwrap_or(-most), hi.unwrap_or(most));
            let mut v = (now[i] * 10.0).round() / 10.0;
            let x = ui
                .horizontal(|ui| {
                    ui.add_sized(vec2(62.0, 18.0), Label::new(RichText::new(axis_name(j.way, i)).size(12.0).color(tk().muted)).truncate());
                    ui.spacing_mut().slider_width = (ui.available_width() - 74.0).max(60.0);
                    ui.add(Slider::new(&mut v, lo.min(hi)..=hi.max(lo)).suffix(if *angle { "°" } else { " mm" }).max_decimals(1))
                })
                .inner;
            x.widget_info(|| WidgetInfo::slider(true, v, axis_name(j.way, i)));
            if x.changed() && (v - now[i]).abs() > 0.051 {
                d.drive(id, i, v);
            }
            if x.drag_stopped() {
                d.design.settle();
            }
        }
    }

    // ---- Bewegungsstudie ----

    pub fn film_ui(&mut self, ui: &mut Ui) {
        let k = tk();
        let Some(d) = self.mm() else { return };
        let Some(f) = &d.film else { return };
        let (now, playing, run) = (f.t, f.since.is_some(), f.run.clone());
        let study = d.design.model.asm.study.clone();
        section(ui, t("Bewegungsstudie", "Motion Study"));
        let mut play = false;
        ui.horizontal(|ui| {
            play = super::panels::play_button(ui, playing);
            let mut t0 = (now * 100.0).round() / 100.0;
            ui.spacing_mut().slider_width = (ui.available_width() - 72.0).max(60.0);
            let x = ui.add(Slider::new(&mut t0, 0.0..=study.round()).suffix(" s").max_decimals(2));
            x.widget_info(|| WidgetInfo::slider(true, t0, t("Zeit", "Time")));
            // Der Schieber rundet auch von selbst; nur ein echter Zug zählt.
            if x.changed() && (t0 - now).abs() > 0.006 {
                if let Some(f) = &mut d.film {
                    f.since = None;
                }
                d.film_to(t0);
            }
        });
        let mut s = study.clone();
        ui.horizontal(|ui| {
            ui.label(RichText::new(t("Dauer", "Duration")).color(k.muted));
            ui.add(DragValue::new(&mut s.len).range(0.2..=120.0).speed(0.05).max_decimals(1).suffix(" s"));
        });
        crate::widgets::tick(ui, &mut s.soft, t("Weich anfahren und abbremsen", "Ease in and out"));
        crate::widgets::tick(ui, &mut s.swing, t("Hin und zurück", "Back and forth"));
        crate::widgets::tick(ui, &mut s.stop, t("An Kontakten anhalten", "Stop at contacts"));
        // Eine Zeile je Gelenk mit seinen Marken
        let joints: Vec<u32> = d.design.model.asm.joints.iter().filter(|j| !j.off && j.follow.is_none() && !j.way.free().is_empty()).map(|j| j.id).collect();
        let mut jump = None;
        for id in &joints {
            section(ui, &d.joint_name(*id));
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width() - 6.0, 18.0), Sense::hover());
            ui.painter().rect_filled(r, k.rad(0.5), k.panel3);
            let x = |t: f64| r.min.x + 8.0 + (r.width() - 16.0) * (t / study.len.max(0.1)) as f32;
            let lane = if study.swing && now > study.len { 2.0 * study.len - now } else { now };
            ui.painter().vline(x(lane), r.y_range(), Stroke::new(1.5, k.accent));
            for (n, key) in study.keys.iter().enumerate().filter(|m| m.1.joint == *id) {
                let c = pos2(x(key.t), r.center().y);
                let b = ui.interact(Rect::from_center_size(c, Vec2::splat(14.0)), Id::unique(("film-key", id, n)), Sense::click());
                let way = d.design.model.asm.joint(*id).map_or(Way::Turn, |j| j.way);
                let text = format!("{} s: {}", num(key.t), way.free().iter().enumerate().map(|(i, a)| reading(*a, key.v[i])).collect::<Vec<_>>().join(", "));
                b.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{} {text}", t("Marke", "Key"))));
                let w = if b.hovered() { 6.5 } else { 5.0 };
                ui.painter().add(Shape::convex_polygon([vec2(0.0, -w), vec2(w, 0.0), vec2(0.0, w), vec2(-w, 0.0)].map(|v| c + v).to_vec(), if (key.t - lane).abs() < 0.005 { k.accent2 } else { k.text }, Stroke::NONE));
                if b.clicked() {
                    jump = Some(key.t);
                }
                if b.secondary_clicked() {
                    s.keys.retain(|q| q != key);
                }
                b.on_hover_text(format!("{text}\n{}", t("Rechtsklick löscht die Marke.", "Right-click deletes the key.")));
            }
        }
        if s != study {
            d.design.tweak(t("Bewegungsstudie", "Motion Study"), |m| m.asm.study = s);
            d.touch();
        }
        if let Some(t) = jump {
            d.film_to(t);
        }
        for id in joints {
            self.joint_sliders(ui, id);
        }
        hint(ui, t("Zeit wählen, dann ein Gelenk mit seinem Schieber bewegen: Dort entsteht eine Marke.", "Choose a time, then move a joint with its slider: a key is set there."));
        if let Some(r) = run {
            section(ui, t("Berührungen", "Contacts"));
            if r.hits.is_empty() {
                hint(ui, t("Nichts stößt an.", "Nothing collides."));
            }
            let Some(d) = self.m() else { return };
            for (t, [a, b]) in &r.hits {
                ui.label(RichText::new(format!("{} s: {} ↔ {}", num(*t), d.comp_name(*a), d.comp_name(*b))).size(12.0));
            }
        }
        ui.horizontal_wrapped(|ui| {
            if crate::widgets::primary(ui, t("Animation ausgeben …", "Export Animation…")).clicked() {
                self.dialog = Some(Dialog::Ask(Ask::Cad(super::looks::CadAsk::Film(FilmAsk::default()))));
            }
            if ui.button(t("Studie schließen", "Close Study")).clicked() {
                if let Some(d) = self.mm() {
                    d.film_close();
                }
            }
        });
        if play {
            self.film_play();
        }
    }
    pub fn film_play(&mut self) {
        let now = self.ctx.input(|i| i.time);
        let Some(d) = self.mm() else { return };
        let stop = d.design.model.asm.study.stop;
        let none = d.design.model.asm.study.keys.is_empty();
        let round = d.design.model.asm.study.round();
        let Some(f) = &mut d.film else { return };
        if f.since.take().is_some() {
            return;
        }
        if none {
            self.toast(t("Es gibt noch keine Marken. Zeit wählen und ein Gelenk bewegen.", "There are no keys yet. Choose a time and move a joint."));
            return;
        }
        if !stop || f.run.is_some() {
            f.since = Some(now - if f.t >= round - 0.01 { 0.0 } else { f.t });
            return;
        }
        let (uid, rev, m, st, vars) = (d.uid, d.rev, d.design.model.clone(), d.design.state(), d.design.vars.clone());
        self.spawn(t("Rechne Bewegung", "Calculating motion"), move || {
            let r = Arc::new(asm::run(&m, &st, &vars, 30.0, &|_| true));
            Box::new(move |a: &mut App| {
                let now = a.ctx.input(|i| i.time);
                let Some(d) = a.mm().filter(|d| d.uid == uid && d.rev == rev) else { return };
                if let Some(f) = &mut d.film {
                    (f.run, f.since) = (Some(r), Some(now));
                    d.film_to(0.0);
                }
            })
        });
    }

    // ---- Dialoge ----

    pub fn parts_ui(&mut self, ui: &mut Ui) -> End {
        let k = tk();
        let Some(d) = self.mm() else { return End::Cancel };
        let list = parts_list(d);
        if list.is_empty() {
            hint(ui, t("Es gibt noch keinen Körper.", "There is no body yet."));
        }
        ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            Grid::new("parts-list").num_columns(6).spacing(vec2(14.0, 6.0)).striped(true).show(ui, |ui| {
                for h in ["", t("Name", "Name"), t("Anzahl", "Quantity"), t("Werkstoff", "Material"), t("Gewicht", "Weight"), t("Größe in mm", "Size in mm")] {
                    ui.label(RichText::new(h).font(semibold(11.5)).color(k.muted));
                }
                ui.end_row();
                for (i, l) in list.iter().enumerate() {
                    ui.label((i + 1).to_string());
                    ui.scope(|ui| {
                        ui.set_width(130.0);
                        ui.add(Label::new(&l.name).truncate());
                    });
                    ui.label(l.count.to_string());
                    ui.label(&l.material);
                    ui.label(super::weight(l.weight));
                    ui.label(format!("{} × {} × {} mm", num(l.size[0]), num(l.size[1]), num(l.size[2])));
                    ui.end_row();
                }
            });
        });
        let all: f64 = list.iter().map(|l| l.weight * l.count as f64).sum();
        section(ui, &format!("{} {} · {}", list.iter().map(|l| l.count).sum::<usize>(), t("Teile", "parts"), super::weight(all)));
        if crate::widgets::tick(ui, &mut d.numbers, t("Nummern in der Ansicht zeigen", "Show numbers in the view")).changed() {
            d.rev += 1;
        }
        footer(ui, t("Als CSV sichern …", "Save as CSV…"), !list.is_empty())
    }
    pub fn parts_done(&mut self) {
        let Some(d) = self.m() else { return };
        let (csv, name) = (parts_csv(&parts_list(d)), format!("{} {}.csv", cad_stem(&d.title), t("Stückliste", "Parts List")));
        self.save_text(csv, &name, "csv");
    }
    /// Sichert Text über den Systemdialog.
    pub fn save_text(&mut self, text: String, name: &str, ext: &'static str) {
        let Some(p) = self.picker().add_filter(ext.to_uppercase(), &[ext]).set_file_name(name).save_file() else { return };
        let p = with_ext(p, ext);
        // Tabellenprogramme erkennen UTF-8 an dieser Marke.
        match write_atomic(&p, &[&[0xEF, 0xBB, 0xBF], text.as_bytes()].concat()) {
            Ok(()) => self.toast(format!("{} {}", t("Exportiert:", "Exported:"), file_name(&p))),
            Err(e) => self.error(msg(e.message(de()))),
        }
    }

    /// Dateiart, Größe und Aussehen eines Films.
    pub fn film_format_ui(&mut self, ui: &mut Ui, a: &mut FilmAsk) {
        use crate::film::Kind;
        let mut list = vec![(0, "GIF"), (1, "WebP"), (2, t("Bewegtes PNG", "Animated PNG")), (3, t("Einzelne PNG-Bilder", "Separate PNG images"))];
        list.extend([(4, "MP4", Kind::H264), (5, "AVI", Kind::Avi)].into_iter().filter(|v| v.2.works()).map(|v| (v.0, v.1)));
        let mut i = match (a.single, a.format) {
            _ if a.video == Some(Kind::H264) => 4,
            _ if a.video.is_some() => 5,
            (true, _) => 3,
            (_, Format::WebP) => 1,
            (_, Format::Png) => 2,
            _ => 0,
        };
        field(ui, "Format", |ui| {
            if choice(ui, "film-format", &mut i, &list, 170.0) {
                (a.single, a.format) = (i == 3, [Format::Gif, Format::WebP, Format::Png, Format::Png, Format::Png, Format::Png][i]);
                a.video = [None, None, None, None, Some(Kind::H264), Some(Kind::Avi)][i];
            }
        });
        for (n, v) in [(t("Breite", "Width"), 0), (t("Höhe", "Height"), 1)] {
            field(ui, n, |ui| _ = ui.add_sized(vec2(110.0, 24.0), DragValue::new(&mut a.size[v]).range(64..=3840).suffix(" px")));
        }
        field(ui, t("Bilder je Sekunde", "Frames per Second"), |ui| _ = ui.add_sized(vec2(110.0, 24.0), DragValue::new(&mut a.fps).range(2..=50)));
        if a.format == Format::Gif {
            field(ui, "Dithering", |ui| _ = choice(ui, "film-dither", &mut a.opt.dither, &dithers(), 130.0));
        }
        crate::widgets::tick(ui, &mut a.lit, t("Mit Licht und Schatten rendern", "Render with light and shadows"));
        if a.lit {
            field(ui, t("Qualität", "Quality"), |ui| _ = choice(ui, "film-rays", &mut a.rays, &super::studio::qualities(), 130.0));
        } else {
            crate::widgets::tick(ui, &mut a.opt.transparency, t("Hintergrund durchsichtig", "Transparent background"));
        }
        if !a.lit && !a.opt.transparency {
            field(ui, t("Hintergrund", "Background"), |ui| _ = color_button(ui, &mut a.opt.matte, false, t("Hintergrundfarbe", "Background color")));
        }
    }
    pub fn film_ask_ui(&mut self, ui: &mut Ui, a: &mut FilmAsk) -> End {
        self.film_format_ui(ui, a);
        if a.lit {
            hint(ui, t("Licht, Umgebung und Boden stellst du im Fenster „Rendern“ ein.", "Set light, environment and floor in the “Render” window."));
        }
        if let Some(d) = self.m() {
            hint(ui, &format!("{} {}", (d.design.model.asm.study.round() * a.fps as f64).round().max(1.0), t("Einzelbilder", "frames")));
        }
        footer(ui, t("Exportieren …", "Export…"), true)
    }
    pub fn film_done(&mut self, a: FilmAsk) {
        self.film_start(a, None, None);
    }

    pub fn variants_ui(&mut self, ui: &mut Ui) -> End {
        let k = tk();
        let Some(d) = self.mm() else { return End::Cancel };
        let uid = d.uid;
        if d.design.model.params.is_empty() {
            hint(ui, t("Varianten unterscheiden sich in ihren Parametern. Lege zuerst rechts unter „Parameter“ benannte Maße an.", "Variants differ in their parameters. First add named dimensions under “Parameters” on the right."));
            return close_button(ui);
        }
        let (cols, now) = (d.design.model.columns(), d.design.model.variant());
        let list = d.design.model.variants.clone();
        let mut job: Option<Box<dyn Fn(&mut Model)>> = None;
        if list.is_empty() {
            hint(ui, t("Jede Zeile ist eine Ausführung mit eigenen Werten.", "Every row is a version with its own values."));
        }
        ScrollArea::both().max_height(300.0).show(ui, |ui| {
            Grid::new("variants").spacing(vec2(6.0, 5.0)).show(ui, |ui| {
                if !list.is_empty() {
                    ui.label("");
                    ui.label(RichText::new(t("Name", "Name")).font(semibold(11.5)).color(k.muted));
                    for c in &cols {
                        let x = ui.add(Label::new(RichText::new(c).font(semibold(11.5)).color(k.muted)).sense(Sense::click()));
                        let c = c.clone();
                        x.on_hover_text(t("Rechtsklick nimmt den Parameter aus der Tabelle.", "Right-click takes the parameter out of the table.")).context_menu(|ui| {
                            if ui.button(t("Spalte entfernen", "Remove Column")).clicked() {
                                job = Some(Box::new(move |m| m.variants.iter_mut().for_each(|v| _ = v.values.remove(&c))));
                                ui.close();
                            }
                        });
                    }
                    ui.end_row();
                }
                for (i, v) in list.iter().enumerate() {
                    let x = crate::widgets::dot(ui, now == Some(i), "");
                    x.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, now == Some(i), &v.name));
                    if x.clicked() {
                        job = Some(Box::new(move |m| _ = m.use_variant(i)));
                    }
                    let wide = |ui: &mut Ui, id: Id, s: &str, w: f32, hint: &str| ui.scope(|ui| { ui.set_width(w); commit(ui, id, s, w - 10.0, hint, false) }).inner;
                    if let Some(n) = wide(ui, Id::unique(("variant", uid, i)), &v.name, 130.0, t("Name", "Name")) {
                        job = Some(Box::new(move |m| m.variants[i].name = n.clone()));
                    }
                    for c in &cols {
                        let cur = v.values.get(c).map_or("", |n| n.0.as_str());
                        if let Some(n) = wide(ui, Id::unique(("variant", uid, i, c)), cur, 84.0, c) {
                            let c = c.clone();
                            // Die gewählte Zeile ändert auch das Modell.
                            job = Some(Box::new(move |m| {
                                if n.trim().is_empty() { _ = m.variants[i].values.remove(&c) } else { _ = m.variants[i].values.insert(c.clone(), Num(n.clone())) }
                                if now == Some(i) {
                                    m.use_variant(i);
                                }
                            }));
                        }
                    }
                    if icon_button(ui, Icon::Trash, 22.0, false, t("Variante löschen", "Delete variant")).clicked() {
                        job = Some(Box::new(move |m| _ = m.variants.remove(i)));
                    }
                    ui.end_row();
                }
            });
        });
        ui.add_space(4.0);
        let (mut file, mut save, mut out) = (false, false, None);
        ui.horizontal_wrapped(|ui| {
            if toggle(ui, Icon::Plus, t("Variante hinzufügen", "Add Variant"), false) {
                let n = format!("{} {}", t("Variante", "Variant"), list.len() + 1);
                job = Some(Box::new(move |m| {
                    m.add_variant(n.clone());
                }));
            }
            let more: Vec<String> = d.design.model.params.iter().map(|p| p.name.clone()).filter(|n| !cols.contains(n)).collect();
            if !list.is_empty() && !more.is_empty() {
                ui.menu_button(t("Spalte hinzufügen", "Add Column"), |ui| {
                    for n in more {
                        if ui.button(&n).clicked() {
                            job = Some(Box::new(move |m| {
                                let v = m.params.iter().find(|p| p.name == n).map(|p| p.expr.clone()).unwrap_or_default();
                                m.variants.iter_mut().for_each(|x| _ = x.values.insert(n.clone(), v.clone()));
                            }));
                            ui.close();
                        }
                    }
                });
            }
        });
        ui.horizontal_wrapped(|ui| {
            file = ui.button(t("Tabelle laden …", "Load Table…")).clicked();
            ui.add_enabled_ui(!list.is_empty(), |ui| {
                save = ui.button(t("Als CSV sichern …", "Save as CSV…")).clicked();
                ui.menu_button(t("Alle Varianten exportieren", "Export All Variants"), |ui| {
                    for (n, e) in [("STL", "stl"), ("3MF", "3mf"), ("STEP", "step"), ("OBJ", "obj")] {
                        if ui.button(n).clicked() {
                            out = Some(e);
                            ui.close();
                        }
                    }
                });
            });
        });
        if let Some(f) = job {
            d.edit_params(t("Varianten", "Variants"), f);
        }
        if file {
            if let Some(p) = self.picker().add_filter("CSV", &["csv", "txt", "tsv"]).pick_file() {
                self.variants_read(&p);
            }
        }
        if save {
            if let Some((csv, name)) = self.m().map(|d| (d.design.model.variants_csv(), cad_stem(&d.title))) {
                self.save_text(csv, &format!("{name}.csv"), "csv");
            }
        }
        if let Some(e) = out {
            self.variants_out(e);
        }
        close_button(ui)
    }
    fn variants_read(&mut self, p: &Path) {
        let Some(d) = self.mm() else { return };
        let mut m = d.design.model.clone();
        match std::fs::read(p).map_err(|e| Error::File(e.to_string())).and_then(|b| m.read_variants(&String::from_utf8_lossy(&b))) {
            Ok(n) => {
                d.edit_params(t("Varianten", "Variants"), |x| *x = m.clone());
                self.toast(t("{} Varianten gelesen.", "{} variants read.").replace("{}", &n.to_string()));
            }
            Err(e) => self.cad_fail(&e),
        }
    }
    fn variants_out(&mut self, ext: &'static str) {
        let Some(dir) = self.picker().pick_folder() else { return };
        let Some(d) = self.m() else { return };
        let (m, name) = (d.design.model.clone(), cad_stem(&d.title));
        self.spawn(t("Exportiere", "Exporting"), move || {
            let r = variants_write(&m, &name, &dir, ext);
            Box::new(move |a: &mut App| match r {
                Ok(n) => a.toast(t("{} Dateien gesichert.", "{} files saved.").replace("{}", &n.to_string())),
                Err(e) => a.cad_fail(&e),
            })
        });
    }
}
/// Schreibt jede Variante in eine eigene Datei.
pub fn variants_write(m: &Model, name: &str, dir: &Path, ext: &str) -> Result<usize, Error> {
    let mut n = 0;
    let mut used: Vec<String> = vec![];
    for (i, v) in m.variants.iter().enumerate() {
        let mut m = m.clone();
        m.use_variant(i);
        let d = CadDoc::with(Design::new(m), String::new(), None);
        let base = crate::extras::clean_name(&format!("{name} {}", v.name));
        let file = (1..).map(|i| if i == 1 { base.clone() } else { format!("{base} {i}") }).find(|f| !used.contains(f)).unwrap_or(base);
        cad_io::write(&d.parts(&[]), ext).and_then(|b| write_atomic(&dir.join(format!("{file}.{ext}")), &b).map_err(|e| Error::File(e.message(de()))))?;
        used.push(file);
        n += 1;
    }
    Ok(n)
}
/// Zeichnet den Film Bild für Bild und schreibt ihn.
pub fn film_write(d: CadDoc, a: &FilmAsk, shot: &Shot, p: &Path, name: &str) -> io::Result<()> {
    film_make(d, a, shot, None, p, name, &|_| true).map(|_| ())
}
/// Wie `film_write`; `go` bekommt den fertigen Anteil und kann abbrechen, dann kommt `false` zurück.
pub fn film_make(mut d: CadDoc, a: &FilmAsk, shot: &Shot, rect: Option<Rect>, p: &Path, name: &str, go: &(dyn Fn(f32) -> bool + Sync)) -> io::Result<bool> {
    let bad = |e: String| io::Error::Io(std::io::Error::other(e));
    let mut shot = shot.clone();
    if a.lit && shot.sky.is_none() && let Some(p) = &shot.pano {
        shot.sky = Some(Arc::new(super::studio::pano(p).map_err(bad)?));
    }
    if a.lit && shot.scene.image.is_none() && let Some(p) = &shot.scene.photo {
        shot.scene.image = Some(Arc::new(super::studio::photo(p).map_err(bad)?));
    }
    // Durchsichtig wird der Film so, wie es im Fenster „Rendern“ steht; ein Video kennt das nicht.
    let clear = if a.lit { shot.transparent } else { a.opt.transparency };
    let opt = anim::Options { transparency: clear, ..a.opt };
    let size = if a.video.is_some() { a.size.map(|v| (v & !1).max(2)) } else { a.size };
    let ask = FilmAsk { size, ..a.clone() };
    let study = d.design.model.asm.study.clone();
    let run = (study.stop && ask.moving(&d)).then(|| asm::run(&d.design.model, &d.design.state(), &d.design.vars, a.fps as f64, &|_| true));
    let cam = d.cam;
    let reel = Reel::new(&mut d, &ask, cam, &shot, rect);
    let mut list = vec![];
    let mut film = a.video.map(|k| crate::film::Writer::create(p, k, size[0] as u32, size[1] as u32, a.fps.into(), 0.8, None)).transpose().map_err(bad)?;
    let mut parts = None;
    for i in 0..reel.count {
        let (cam, shot) = reel.at(&ask, reel.part(&ask, i));
        if ask.moving(&d) {
            ask.pose(&mut d, run.as_ref(), i as f64 / a.fps as f64);
            parts = None;
        }
        let part = |x: f32| (i as f32 + x) / reel.count as f32;
        let b = if a.lit {
            let parts = parts.get_or_insert_with(|| d.render_parts());
            pixelflop_cad::trace::render(parts, &cam, &shot, &|x| go(part(x))).and_then(|p| PixelBuf::from_raw(size[0] as u32, size[1] as u32, p))
        } else {
            go(part(1.0)).then(|| pixels(d.picture(size[0], size[1], &cam))).flatten()
        };
        let Some(b) = b else {
            // Abgebrochen: Ein halbes Video ist nicht zu gebrauchen.
            if film.take().is_some() {
                let _ = std::fs::remove_file(p);
            }
            return Ok(false);
        };
        let b = if clear && film.is_none() { b } else { backed(&b, a.opt.matte) };
        if let Some(f) = &mut film {
            f.push(&b.data).map_err(bad)?;
        } else if a.single {
            write_atomic(&p.join(format!("{name}-{:04}.png", i + 1)), &io::flat::encode(&b, &Default::default(), &io::flat::ExportOptions { format: Format::Png, ..Default::default() })?)?;
        } else {
            list.push((b, (1000.0 / a.fps as f64).round() as u32));
        }
    }
    if let Some(f) = film {
        f.finish().map_err(bad)?;
    } else if !a.single {
        write_atomic(p, &anim::encode(&list, a.format, &opt)?)?;
    }
    Ok(true)
}
fn backed(b: &PixelBuf, c: [u8; 4]) -> PixelBuf {
    let mut o = b.clone();
    for y in 0..b.h as i32 {
        for x in 0..b.w as i32 {
            let p = b.get(x, y);
            let a = p[3] as u32;
            let m = |i: usize| ((p[i] as u32 * a + c[i] as u32 * (255 - a)) / 255) as u8;
            o.set(x, y, [m(0), m(1), m(2), 255]);
        }
    }
    o
}
/// Eine Marke der Studie, für Werkzeuge von außen.
pub fn mark(joint: u32, t: f64, v: [f64; 3]) -> Mark {
    Mark { joint, t, v }
}
