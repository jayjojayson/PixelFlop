//! Der 3D-Bereich: Modelle neben den Bildern, mit eigener Ansicht, Skizzen, Arbeitsschritten und Zeitleiste.

pub mod assembly;
pub mod band;
pub mod beam;
pub mod card;
pub mod cmd;
pub mod fasten;
pub mod form;
pub mod free;
pub mod looks;
pub mod mark;
pub mod menu;
pub mod panels;
pub mod paper;
pub mod ribbon;
pub mod rings;
pub mod sketch;
pub mod bench;
pub mod inked;
pub mod laser;
pub mod live;
pub mod make;
pub mod building;
pub mod shelf;
pub mod shop;
pub mod slicer;
pub mod studio;
pub mod timeline;
pub mod tools;
pub mod view;
pub mod world;

use crate::app::App;
use crate::commands::Cmd;
use crate::dialogs::{After, Dialog};
use crate::files::{Backup, file_name, stem, with_ext};
use crate::lang::{de, msg, t};
use crate::more::Extra;
use cmd::CadCmd;
use eframe::egui::*;
use pixelflop_cad::io as cad_io;
use pixelflop_cad::math::{Bounds, Frame, V3};
use pixelflop_cad::model::{Blob, Design, Kind, MATERIALS, Model, Step};
use pixelflop_cad::refs::{AxisRef, BodyId, PlaneRef, PointRef};
use pixelflop_cad::sketch::Id as SkId;
use pixelflop_cad::view::{Camera, Picture};
use pixelflop_cad::{Error, inspect};
use pixelflop_core::buffer::PixelBuf;
use pixelflop_core::document::{Document, Layer};
use pixelflop_core::io::{self, write_atomic};
use std::path::PathBuf;
use std::sync::Arc;

/// Etwas, das man in der Ansicht oder im Browser wählen kann.
#[derive(Clone, Debug, PartialEq)]
pub enum Pick {
    Body(BodyId),
    Face(BodyId, u32),
    Edge(BodyId, usize),
    Plane(PlaneRef),
    Axis(AxisRef),
    Sketch(u32),
    Region(u32, usize),
    Curve(u32, SkId),
    /// Ecke eines Körpers, Punkt einer Skizze oder der Ursprung.
    Point(PointRef),
    Step(u32),
    Comp(u32),
    Joint(u32),
    /// Gespeicherte Ansicht und Auswahlsatz, nach ihrer Stelle in der Liste.
    View(usize),
    Set(usize),
}

#[derive(Default)]
pub enum Mode {
    #[default]
    Idle,
    /// Ebene für eine neue Skizze wählen.
    Place,
    Sketch(Box<sketch::SketchEdit>),
    Form(Box<form::Form>),
    Measure(Vec<(Pick, V3)>),
    /// Beschriftung setzen.
    Mark(mark::Marking),
    /// Gelenk zwischen zwei Bauteilen setzen.
    Join(Box<assembly::Joining>),
    /// Zeichnungsblatt.
    Sheet(Box<paper::SheetEdit>),
}

/// Schnittansicht: Achse (0 bis 2), Lage und Seite.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Section {
    pub axis: usize,
    pub at: f64,
    pub flip: bool,
}
impl Section {
    pub fn plane(&self) -> (V3, f64) {
        let mut n = [0.0; 3];
        n[self.axis] = if self.flip { -1.0 } else { 1.0 };
        (n, n[self.axis] * self.at)
    }
    /// Zeichenebene an dieser Stelle.
    pub fn sheet(&self) -> PlaneRef {
        let mut f = [Frame::YZ, Frame::XZ, Frame::XY][self.axis];
        f.o[self.axis] = self.at;
        PlaneRef::Free(f)
    }
}
/// Laufende Wiedergabe: so viele Schritte sind zu sehen, und seit wann.
#[derive(Clone, Copy)]
pub struct Play {
    pub at: usize,
    pub since: Option<f64>,
}
/// Ergebnis der Druckprüfung mit eingefärbten Dreiecken je Körper.
pub struct Check {
    pub list: Vec<(BodyId, inspect::Print, Arc<Vec<[u8; 4]>>)>,
    pub rev: u64,
}

pub struct CadDoc {
    pub uid: u64,
    pub title: String,
    pub path: Option<PathBuf>,
    pub design: Design,
    saved: Model,
    dirty: bool,
    pub autosaved: u64,
    /// Zählt bei jeder sichtbaren Änderung hoch.
    pub rev: u64,
    pub cam: Camera,
    /// Ziel einer Kamerafahrt.
    pub goal: Option<Camera>,
    pub sel: Vec<(Pick, V3)>,
    /// Licht und Kamera, wie sie im Fenster „Rendern“ zuletzt standen.
    pub shot: Option<pixelflop_cad::trace::Shot>,
    pub hover: Option<(Pick, V3)>,
    /// Anfang des Auswahlrahmens, solange er aufgezogen wird.
    pub band: Option<Pos2>,
    pub mode: Mode,
    pub edges: bool,
    pub wire: bool,
    pub origin: bool,
    /// Die Grundebenen sind nur zu sehen, weil noch kein Körper da ist.
    pub guide: bool,
    pub section: Option<Section>,
    pub play: Option<Play>,
    pub check: Option<Check>,
    pub clash: Vec<(BodyId, BodyId, f64)>,
    pub key: [Option<view::Shown>; 4],
    pub tex: [Option<TextureHandle>; 4],
    /// Zählt Änderungen, die nur die Ansicht betreffen.
    pub flux: u64,
    /// Körper, die beim Isolieren nur in der Ansicht weichen. Neue Körper bleiben so immer zu sehen.
    pub solo: Vec<BodyId>,
    /// Ebene des Geschosses, auf dem gerade gebaut wird; 0 ist das Erdgeschoss.
    pub floor: u32,
    pub world: world::World,
    /// Stellungen, die gerade gezeigt werden statt der gespeicherten, und das Gelenk, das in Schleifen führt.
    pub set: pixelflop_cad::asm::Values,
    pub lead: Option<u32>,
    pub film: Option<world::Film>,
    /// Zuletzt durchfahrenes Gelenk und die Fundstelle, die gerade gezeigt wird.
    pub swept: Option<fasten::Swept>,
    pub mark: Option<V3>,
    /// Fertigen oder Berechnen, solange es offen ist.
    pub bench: Option<Box<bench::Bench>>,
    /// Explosionsansicht, 0 bis 1.
    pub spread: f64,
    pub apart: bool,
    pub quad: Option<world::Quad>,
    pub zebra: bool,
    /// Gerenderte Ansicht, solange sie eingeschaltet ist.
    pub live: Option<Box<live::Live>>,
    /// Schwerpunkt im Bild.
    pub mass: bool,
    /// Nummern der Stückliste im Bild.
    pub numbers: bool,
    /// Beschriftung zeigen, auch in gerenderten Bildern.
    pub labels: bool,
    /// Gewählte Beschriftung, und ob ihr Textfeld den Cursor bekommen soll.
    pub note: Option<u32>,
    pub write: bool,
    pub probe: Option<world::Probed>,
    pub diff: Option<world::Diff>,
    pub skins: world::Skins,
    /// Frühere Stände aus der Datei.
    pub past: Vec<pixelflop_cad::extra::Version>,
    /// Vorlagenbilder als Texturen, nach Nummer.
    pub images: std::collections::HashMap<u32, TextureHandle>,
}
impl CadDoc {
    pub fn new(model: Model, title: String, path: Option<PathBuf>) -> Self {
        Self::with(Design::new(model), title, path)
    }
    pub fn with(design: Design, title: String, path: Option<PathBuf>) -> Self {
        let model = design.model.clone();
        let empty = model.steps.is_empty();
        let mut d = Self {
            uid: pixelflop_core::document::new_id(),
            title,
            path,
            design,
            saved: model,
            dirty: false,
            autosaved: 0,
            rev: 1,
            cam: Camera::default(),
            goal: None,
            sel: vec![],
            shot: None,
            hover: None,
            band: None,
            mode: Mode::Idle,
            edges: true,
            wire: false,
            origin: empty,
            guide: empty,
            section: None,
            play: None,
            check: None,
            clash: vec![],
            key: Default::default(),
            tex: Default::default(),
            flux: 0,
            solo: vec![],
            floor: 0,
            world: Default::default(),
            set: Default::default(),
            lead: None,
            film: None,
            swept: None,
            mark: None,
            bench: None,
            spread: 0.0,
            apart: false,
            quad: None,
            zebra: false,
            live: None,
            mass: false,
            numbers: false,
            labels: true,
            note: None,
            write: false,
            probe: None,
            diff: None,
            skins: Default::default(),
            past: vec![],
            images: Default::default(),
        };
        d.pose();
        d.cam.fit(&d.bounds(), 1.4);
        d
    }
    pub fn dirty(&self) -> bool {
        self.dirty || matches!(&self.mode, Mode::Sketch(s) if s.changed())
    }
    /// Nach jeder Änderung am Modell aufrufen.
    pub fn touch(&mut self) {
        self.rev += 1;
        self.play = None;
        self.dirty = *self.settled() != self.saved;
        self.clash.clear();
        self.mark = None;
        (self.probe, self.diff) = (None, None);
        if let Some(f) = &mut self.film {
            (f.run, f.since) = (None, None);
            self.set = self.design.model.asm.study.at(f.t);
        }
        self.pose();
        self.bench_touch();
        let st = self.here();
        if self.guide && !st.bodies.is_empty() {
            (self.guide, self.origin) = (false, false);
        }
        // Eine Auswahl, die es nicht mehr gibt, würde ins Leere zeigen.
        let ok = |p: &Pick| match p {
            Pick::Body(b) => st.body(*b).is_ok(),
            Pick::Face(b, f) => st.body(*b).is_ok_and(|b| (*f as usize) < b.solid.faces.len()),
            Pick::Edge(b, e) => st.body(*b).is_ok_and(|b| *e < b.solid.edges().len()),
            Pick::Sketch(s) => st.sketches.contains_key(s),
            Pick::Region(s, i) => st.sketches.get(s).is_some_and(|s| *i < s.regions.len()),
            Pick::Curve(s, c) => st.sketches.get(s).is_some_and(|s| s.sketch.curves.contains_key(c)),
            Pick::Plane(PlaneRef::Made(i)) => st.planes.contains_key(i),
            Pick::Step(i) => self.design.model.step(*i).is_some(),
            Pick::Comp(i) => self.design.model.asm.comp(*i).is_some(),
            Pick::Joint(i) => self.design.model.asm.joint(*i).is_some(),
            Pick::View(i) => *i < self.design.model.views.len(),
            Pick::Set(i) => *i < self.design.model.sets.len(),
            _ => true,
        };
        self.sel.retain(|p| ok(&p.0));
        if self.hover.as_ref().is_some_and(|p| !ok(&p.0)) {
            self.hover = None;
        }
        if let Mode::Measure(v) = &mut self.mode {
            v.retain(|p| ok(&p.0));
        }
    }
    /// Modell ohne den Schritt, der gerade eingestellt wird.
    pub fn settled(&self) -> &Model {
        match &self.mode {
            Mode::Form(f) => &f.old,
            Mode::Sketch(s) => &s.old,
            _ => &self.design.model,
        }
    }
    /// Stand zum Sichern, mit einer offenen Skizze.
    pub fn to_save(&self) -> Model {
        let mut m = self.settled().clone();
        if let Mode::Sketch(s) = &self.mode {
            s.store(&mut m);
        }
        m
    }
    pub fn mark_saved(&mut self) {
        self.saved = self.settled().clone();
        self.dirty = false;
    }
    /// Gilt als ungesichert, etwa nach einer Wiederherstellung.
    pub fn mark_lost(&mut self) {
        self.saved = Model::default();
        self.dirty = true;
        self.autosaved = u64::MAX;
    }
    pub fn open_form(&mut self, f: form::Form) {
        self.mode = Mode::Form(Box::new(f));
        self.rev += 1;
    }
    pub fn can_undo(&self) -> (bool, bool) {
        match &self.mode {
            Mode::Sketch(s) => s.can_undo(),
            Mode::Form(_) => (true, false),
            _ => (self.design.can_undo().is_some(), self.design.can_redo().is_some()),
        }
    }
    /// Alles Sichtbare: Körper, Skizzen und Vorlagen.
    pub fn bounds(&self) -> Bounds {
        let st = self.here();
        let mut b = Bounds::default();
        st.bodies.iter().filter(|x| !self.hidden(x.id)).for_each(|x| b.join(&x.solid.bounds()));
        for (id, s) in &st.sketches {
            if self.design.model.step(*id).is_some_and(|s| !s.hidden) {
                s.sketch.curves.keys().flat_map(|c| s.sketch.trace(*c)).for_each(|p| b.add(s.frame.at(p)));
            }
        }
        if b.is_empty() { Bounds { min: [-30.0, -30.0, 0.0], max: [30.0, 30.0, 20.0] } } else { b }
    }
    /// Zahl der Schritte vor der Zeitmarke, beim Abspielen der gezeigten.
    pub fn marker(&self) -> usize {
        let n = self.design.model.steps.len();
        self.play.map_or(self.design.model.upto.unwrap_or(n), |p| p.at).min(n)
    }
    /// Stand, der gerade zu sehen ist.
    pub fn shown(&self) -> Arc<pixelflop_cad::model::State> {
        match self.play.and_then(|p| self.design.model.steps.get(p.at)) {
            Some(s) => self.design.before(s.id),
            None => self.here(),
        }
    }
    /// Ist ein Schritt eingeblendet? Beim Abspielen gilt das auch für den, der gerade dazugekommen ist.
    pub fn seen(&self, id: u32) -> bool {
        self.design.model.step(id).is_some_and(|s| !s.hidden) || self.play.is_some_and(|p| p.at.checked_sub(1).and_then(|i| self.design.model.steps.get(i)).is_some_and(|s| s.id == id))
    }
    /// Rückt die Wiedergabe weiter; am letzten Schritt bleibt sie stehen.
    fn play_tick(&mut self, now: f64, ctx: &Context) {
        let Some(mut p) = self.play else { return };
        let steps = &self.design.model.steps;
        let wait = (14.0 / steps.len().max(1) as f64).clamp(0.3, 0.9);
        let since = *p.since.get_or_insert(now);
        if now - since >= wait {
            p = Play { at: p.at + 1, since: Some(now) };
        }
        // Ausgesetzte Schritte ändern nichts und werden übersprungen.
        while p.at > 0 && steps.get(p.at - 1).is_some_and(|s| s.off) {
            p.at += 1;
        }
        self.play = (p.at < steps.len() && matches!(self.mode, Mode::Idle)).then_some(p);
        if self.play.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64((wait - (now - p.since.unwrap_or(now))).max(0.0)));
        }
        if p.since == Some(now) {
            // Zeitleiste und Tasten sind in diesem Bild schon gezeichnet.
            ctx.request_repaint();
        }
    }
    pub fn step_name(&self, s: &Step) -> String {
        if !s.name.is_empty() {
            return s.name.clone();
        }
        // Gleichartige Schritte werden durchgezählt.
        let n = self.design.model.steps.iter().take_while(|x| x.id != s.id).filter(|x| x.kind.index() == s.kind.index()).count();
        format!("{} {}", form::kind_name(&s.kind), n + 1)
    }
    /// Ändert die Parameter, auch während eine Skizze oder ein Schritt offen ist. `f` läuft dann ein zweites Mal für den Stand davor.
    pub fn edit_params(&mut self, label: &str, f: impl Fn(&mut Model)) {
        let old = match &mut self.mode {
            Mode::Form(x) => &mut x.old,
            Mode::Sketch(x) => &mut x.old,
            _ => {
                self.design.edit(label, |m| f(m));
                self.touch();
                return;
            }
        };
        let was = old.clone();
        f(old);
        let new = *old != was;
        f(&mut self.design.model);
        if new {
            self.design.record(label, was);
        }
        self.design.update();
        let vars = self.design.vars.clone();
        match &mut self.mode {
            Mode::Form(x) => x.stale = true,
            Mode::Sketch(x) => {
                // Hängt die Unterlage an einem Parameter, wandert die Skizze mit.
                if let Ok(f) = self.design.state().plane(&x.sk.on) {
                    x.frame = f;
                }
                x.renew(vars);
            }
            _ => {}
        }
        self.touch();
    }
    /// Benennt einen Parameter um, auch in der offenen Skizze oder im offenen Schritt.
    pub fn rename_param(&mut self, i: usize, to: &str) -> bool {
        use pixelflop_cad::expr::{renamed, valid_name};
        let Some(from) = self.design.model.params.get(i).map(|p| p.name.clone()) else { return false };
        if !valid_name(to) || self.design.model.params.iter().any(|p| p.name == to) {
            return false;
        }
        match &mut self.mode {
            Mode::Form(x) => x.kind = renamed(&x.kind, &from, to).unwrap_or_else(|| x.kind.clone()),
            Mode::Sketch(x) => x.rename(&from, to),
            _ => {}
        }
        self.edit_params(t("Parameter umbenennen", "Rename parameter"), |m| {
            if let Some(mut n) = renamed(&*m, &from, to) {
                n.params[i].name = to.into();
                n.rename_column(&from, to);
                n.blobs = m.blobs.clone();
                *m = n;
            }
        });
        true
    }
    /// Sichtbare oder angegebene Körper an ihrem Platz, ohne Explosionsansicht.
    pub fn parts(&self, only: &[BodyId]) -> Vec<cad_io::Part> {
        let st = if self.flat() { self.design.state() } else { self.world.state.clone() };
        st.bodies.iter().filter(|b| if only.is_empty() { !self.hidden(b.id) } else { only.contains(&b.id) }).map(|b| cad_io::Part { name: self.body_name(b.id), solid: b.solid.clone(), color: self.color(b.id), finish: pixelflop_cad::skin::Finish::of(self.design.model.look(b.id)) }).collect()
    }
    /// Bauteile und Gelenke für Roboter-Simulationen.
    pub fn robot(&self) -> Result<pixelflop_cad::robot::Robot, Error> {
        let st = self.design.state();
        let look = |b: BodyId| (self.body_name(b), self.color(b), self.design.model.look(b).map_or(0, |l| l.material));
        pixelflop_cad::robot::urdf(&self.design.model, &st, &self.design.vars, &cad_stem(&self.title), &|b| self.hidden(b), &look)
    }
    /// Bild der Ansicht in fester Größe, ohne Hilfslinien.
    pub fn picture(&self, w: usize, h: usize, cam: &Camera) -> Picture {
        let k = crate::theme::Tokens::of(crate::theme::Theme::Light);
        let s = view::scene(self, &self.here(), &k, false);
        pixelflop_cad::view::render(&s, cam, w, h, 3)
    }
    pub fn thumb(&self) -> Option<Vec<u8>> {
        let mut c = Camera::default();
        c.fit(&self.bounds(), 1.0);
        let p = self.picture(256, 256, &c);
        png(p)
    }
}
/// Farbe von Körpern ohne eigene.
pub const COLOR: [u8; 3] = [150, 165, 186];

pub fn pixels(p: Picture) -> Option<PixelBuf> {
    let data = p.rgba.chunks_exact(4).flat_map(|c| Color32::from_rgba_premultiplied(c[0], c[1], c[2], c[3]).to_srgba_unmultiplied()).collect();
    PixelBuf::from_raw(p.w as u32, p.h as u32, data)
}
pub fn png(p: Picture) -> Option<Vec<u8>> {
    let o = io::flat::ExportOptions { format: io::flat::Format::Png, ..Default::default() };
    io::flat::encode(&pixels(p)?, &Default::default(), &o).ok()
}

#[derive(Default)]
pub struct Cad {
    /// Zeigt das Fenster gerade den 3D-Bereich?
    pub on: bool,
    pub docs: Vec<CadDoc>,
    pub cur: usize,
    /// Beim nächsten Zeichnen aufklappen: 0 Eigenschaften, 1 Parameter.
    pub unfold: Option<usize>,
    /// Gewählter Reiter der Werkzeugleiste
    pub tab: usize,
    /// Beim Skizzieren oder auf einem Blatt ist ein anderer Reiter als der eigene offen.
    pub aside: bool,
    /// Werkzeug der Leiste, das gerade gezogen wird.
    pub lift: Option<ribbon::Lift>,
    /// Erlaubte Abweichung einer Skizze aus dem Schnitt; 0 richtet sich nach der Größe.
    pub trace: f64,
    /// Kleinster erlaubter Abstand beim Durchfahren eines Gelenks.
    pub air: f64,
    /// Flächen der schwebenden Boxen über der Ansicht.
    pub cards: Vec<eframe::egui::Rect>,
    /// Zeichnet die Ansicht auf der Grafikkarte, wenn sie dafür taugt.
    pub card: Option<Box<card::Card>>,
    /// Rendert auf der Grafikkarte.
    pub beam: Option<std::sync::Arc<beam::Beam>>,
    /// Umbenennen im Browser: was, Text, eben erst begonnen.
    pub rename: Option<(Pick, String, bool)>,
    pub shelf: shelf::Shelf,
    pub search: String,
    /// Einstellungen des letzten gerenderten Bildes.
    pub shot: pixelflop_cad::trace::Shot,
    /// Laufende Berechnungen von Bildern und Filmen.
    pub work: Vec<studio::Work>,
    /// Gemessene Strahlen je Sekunde, für die geschätzte Dauer.
    pub speed: f64,
    /// Zuletzt gesehener Stand verknüpfter Dateien.
    pub seen: std::collections::HashMap<PathBuf, Option<crate::smart::Stamp>>,
    /// Gefundene Druckprogramme.
    pub slicers: Option<Vec<PathBuf>>,
    /// Kopierte Körper.
    pub clip: Option<menu::Clip>,
    /// Schritt, zu dem die Zeitleiste beim nächsten Zeichnen rollt.
    pub seek: Option<u32>,
    /// Kopierte Schritte und ihr Modell.
    pub steps: Option<(u64, pixelflop_cad::course::Bundle)>,
    /// Schritt, von dem aus ein Bereich gewählt wird.
    pub anchor: Option<u32>,
    pub naming: Option<timeline::Naming>,
    pub memo: timeline::Memo,
    /// Ist die Liste am Rand zu sehen?
    pub listed: bool,
    /// Gewählter Schritt in den Eigenschaften.
    pub step: Option<timeline::Card>,
    /// Das erste Maß darin bekommt den Textzeiger.
    pub sizes: bool,
    /// Zeile, zu der der Browser rollt.
    pub find: Option<Pick>,
    /// Werkzeug, dessen Optionen ein Aufklappmenü gerade zeigt.
    pub options: Option<cmd::CadCmd>,
}

impl App {
    /// Aktives Modell, falls der 3D-Bereich zu sehen ist.
    pub fn m(&self) -> Option<&CadDoc> {
        self.cad.docs.get(self.cad.cur).filter(|_| self.cad.on && !self.pics.on)
    }
    pub fn mm(&mut self) -> Option<&mut CadDoc> {
        let on = self.cad.on && !self.pics.on;
        self.cad.docs.get_mut(self.cad.cur).filter(|_| on)
    }
    pub fn cad_fail(&mut self, e: &Error) {
        self.error(msg(e.message(de())));
    }
    pub fn set_space(&mut self, cad: bool) {
        self.pics.on = false;
        if self.cad.on != cad {
            self.finish_modes();
            self.act = crate::canvas::Act::None;
            self.cad.on = cad;
        }
    }
    pub fn cad_new(&mut self) {
        // Leere, unberührte Modelle nicht stapeln.
        let n = self.cad.docs.len() + 1;
        let title = if n == 1 { t("Modell", "Model").to_string() } else { format!("{} {n}", t("Modell", "Model")) };
        self.cad_add(Model::default(), title, None);
    }
    pub fn cad_add(&mut self, m: Model, title: String, path: Option<PathBuf>) -> u64 {
        self.set_space(true);
        self.cad.docs.push(CadDoc::new(m, title, path));
        self.cad.cur = self.cad.docs.len() - 1;
        self.cad.rename = None;
        self.ctx.request_repaint();
        self.cad.docs[self.cad.cur].uid
    }
    /// Öffnet Modelle und Netze; `false`, wenn die Datei keine 3D-Datei ist.
    pub fn cad_open(&mut self, p: &PathBuf) -> bool {
        let ext = io::kind(p);
        if ext != cad_io::EXT && !cad_io::IN.contains(&ext.as_str()) {
            return false;
        }
        if let Some(i) = self.cad.docs.iter().position(|d| d.path.as_ref() == Some(p)) {
            self.set_space(true);
            self.cad.cur = i;
            return true;
        }
        let p = p.clone();
        self.spawn(&format!("{} {}", t("Öffne", "Opening"), file_name(&p)), move || {
            let r = std::fs::read(&p).map_err(|e| Error::File(e.to_string())).and_then(|b| if ext == cad_io::EXT { cad_io::load_all(&b).map(|m| (m.0, m.1, false)) } else { mesh_file(&b, &ext, &p).map(|m| (m.0, vec![], m.1)) });
            Box::new(move |a: &mut App| match r {
                Ok((m, past, fixed)) => {
                    let own = ext == cad_io::EXT;
                    let title = if own { file_name(&p) } else { stem_any(&p) };
                    a.cad_add(m, title, own.then(|| p.clone()));
                    if let Some(d) = a.mm() {
                        d.past = past;
                    }
                    a.cad_links(false);
                    if fixed {
                        a.toast(mended(&ext));
                    }
                    a.set.add_recent(&p);
                    a.set.save();
                }
                Err(e) => {
                    a.set.recent.retain(|r| *r != p || p.exists());
                    a.error(format!("{}: {}", file_name(&p), msg(e.message(de()))));
                }
            })
        });
        true
    }
    pub fn cad_save(&mut self, i: usize, save_as: bool) -> bool {
        let Some(d) = self.cad.docs.get(i) else { return false };
        let path = match d.path.clone().filter(|_| !save_as) {
            Some(p) => p,
            None => {
                let f = self.picker().set_title(t("3D-Modell speichern", "Save 3D Model")).add_filter("PixelFlop 3D", &io::OWN_3D).set_file_name(format!("{}.{}", cad_stem(&d.title), cad_io::EXT));
                match f.save_file() {
                    Some(p) => with_ext(p, cad_io::EXT),
                    None => return false,
                }
            }
        };
        self.cad_save_to(i, path)
    }
    pub fn cad_save_to(&mut self, i: usize, path: PathBuf) -> bool {
        let Some(d) = self.cad.docs.get_mut(i) else { return false };
        let thumb = d.thumb();
        let m = d.to_save();
        let mut past = d.past.clone();
        pixelflop_cad::extra::remember(&mut past, &m, crate::update::now(), String::new());
        match cad_io::save_all(&m, thumb, &past).and_then(|b| write_atomic(&path, &b).map_err(|e| Error::File(e.message(de())))) {
            Ok(()) => {
                // Eine offene Skizze ist in der Datei, zählt hier aber erst nach dem Abschließen.
                d.mark_saved();
                d.past = past;
                d.title = file_name(&path);
                d.path = Some(path.clone());
                let uid = d.uid;
                self.session.forget(uid);
                self.set.add_recent(&path);
                self.set.save();
                self.toast(format!("{} {}", t("Gespeichert:", "Saved:"), file_name(&path)));
                true
            }
            Err(e) => {
                self.error(format!("{} {}", t("Speichern fehlgeschlagen.", "Saving failed."), msg(e.message(de()))));
                false
            }
        }
    }
    pub fn cad_close(&mut self, i: usize) {
        let Some(d) = self.cad.docs.get(i) else { return };
        if d.dirty() {
            let uid = d.uid;
            self.set_space(true);
            self.cad.cur = i;
            self.dialog = Some(Dialog::Unsaved { uid, after: After::One });
            return;
        }
        self.cad_drop(i);
    }
    pub fn cad_drop(&mut self, i: usize) {
        if i >= self.cad.docs.len() {
            return;
        }
        let d = self.cad.docs.remove(i);
        self.session.forget(d.uid);
        if self.cad.cur > i || self.cad.cur >= self.cad.docs.len() {
            self.cad.cur = self.cad.cur.saturating_sub(1);
        }
        self.cad.rename = None;
        if self.cad.docs.is_empty() && !self.docs.is_empty() {
            self.cad.on = false;
        }
    }
    /// Gibt an, ob ein allgemeiner Befehl hier schon erledigt ist.
    pub fn cad_takes(&mut self, c: Cmd) -> bool {
        if !self.cad.on {
            return false;
        }
        match c {
            Cmd::Save => _ = self.cad_save(self.cad.cur, false),
            Cmd::SaveAs => _ = self.cad_save(self.cad.cur, true),
            Cmd::Close if self.m().is_some() => self.cad_close(self.cad.cur),
            Cmd::Undo | Cmd::Redo => self.cad_undo(c == Cmd::Undo),
            Cmd::Clear => self.cad_delete(),
            Cmd::Copy => self.cad_job(menu::Job::Copy),
            Cmd::Cut => self.cad_job(menu::Job::Cut),
            Cmd::Paste => self.cad_job(menu::Job::Paste),
            Cmd::ZoomIn | Cmd::ZoomOut => {
                if let Some(d) = self.mm() {
                    if let Mode::Sheet(e) = &mut d.mode {
                        e.zoom *= if c == Cmd::ZoomIn { 1.25 } else { 0.8 };
                        return true;
                    }
                    let mut g = d.goal.unwrap_or(d.cam);
                    g.span = (g.span * if c == Cmd::ZoomIn { 0.8 } else { 1.25 }).clamp(0.05, 1e5);
                    d.goal = Some(g);
                }
            }
            Cmd::Fit => self.cad_run(CadCmd::Fit),
            Cmd::Export if matches!(self.m().map(|d| &d.mode), Some(Mode::Sheet(_))) => self.cad_run(CadCmd::SheetOut),
            Cmd::Export => self.cad_run(CadCmd::ExportStl),
            Cmd::X(Extra::NextDoc | Extra::PrevDoc) => {
                let n = self.cad.docs.len().max(1);
                self.cad.cur = (self.cad.cur + if c == Cmd::X(Extra::NextDoc) { 1 } else { n - 1 }) % n;
            }
            // Alles Übrige, was ein Bild braucht, hat hier keine Bedeutung.
            c => return c.needs_doc() || c.pictures(),
        }
        true
    }
    fn cad_undo(&mut self, back: bool) {
        let Some(d) = self.mm() else { return };
        match &mut d.mode {
            Mode::Sketch(s) => s.undo(back),
            // Ein offener Schritt wird verworfen, statt darunter etwas zurückzunehmen.
            // Beim freien Formen geht es Strich für Strich zurück.
            Mode::Form(f) => {
                if !free::step(f, back) && back {
                    self.form_end(false);
                }
            }
            _ => {
                if back {
                    d.design.undo();
                } else {
                    d.design.redo();
                }
                d.touch();
            }
        }
    }
    fn cad_delete(&mut self) {
        let Some(d) = self.mm() else { return };
        if let Mode::Sketch(s) = &mut d.mode {
            s.delete();
            return;
        }
        if matches!(d.mode, Mode::Idle) && d.sel.is_empty() && d.note_drop() {
            return;
        }
        if matches!(d.mode, Mode::Sheet(_)) {
            self.paper_delete();
            return;
        }
        if let Mode::Form(f) = &mut d.mode {
            free::run(f, free::Job::Delete);
        }
        if !matches!(d.mode, Mode::Idle) {
            return;
        }
        let steps: Vec<u32> = d
            .sel
            .iter()
            .filter_map(|p| match &p.0 {
                Pick::Step(i) | Pick::Sketch(i) | Pick::Plane(PlaneRef::Made(i)) | Pick::Axis(AxisRef::Made(i)) | Pick::Region(i, _) | Pick::Curve(i, _) => Some(*i),
                _ => None,
            })
            .collect();
        if !steps.is_empty() {
            self.cad_delete_steps(&steps);
            return;
        }
        if self.asm_delete() {
            return;
        }
        let Some(d) = self.mm() else { return };
        d.ground();
        let mut bodies = d.picked_bodies();
        let all = bodies.len();
        bodies.retain(|b| !d.locked(*b));
        if bodies.len() < all {
            self.toast(menu::guarded());
        }
        let Some(d) = self.mm() else { return };
        if !bodies.is_empty() {
            match d.design.add(form::kind_name(&Kind::Remove { bodies: vec![] }), Kind::Remove { bodies }) {
                Ok(_) => d.touch(),
                Err(e) => self.cad_fail(&e),
            }
        }
    }
    pub fn cad_delete_steps(&mut self, ids: &[u32]) {
        let Some(d) = self.m() else { return };
        // Brauchen spätere Schritte etwas davon, entscheidet der Mensch, was mit ihnen geschieht.
        let more = d.design.doomed(ids);
        if more.is_empty() {
            return self.steps_remove(ids);
        }
        self.dialog = Some(crate::dialogs::Dialog::Ask(crate::more::Ask::Cad(looks::CadAsk::Steps { ids: ids.to_vec(), more, all: true })));
    }

    /// Spielt den Aufbau ab der Zeitmarke ab, vom Ende aus wieder von vorn. Noch einmal hält an dieser Stelle an.
    pub fn cad_play(&mut self) {
        let Some(d) = self.mm() else { return };
        let n = d.design.model.steps.len();
        let playing = d.play.is_some();
        let at = d.marker();
        if n == 0 || !matches!(d.mode, Mode::Idle) {
            return;
        }
        let upto = (playing && at < n).then_some(at);
        if d.design.model.upto != upto {
            d.design.edit(t("Zeitmarke", "Time marker"), |m| m.upto = upto);
            d.touch();
        }
        d.play = (!playing).then_some(Play { at: if at < n { at.max(1) } else { 1 }, since: None });
        d.hover = None;
    }
    /// Schließt ab, was gerade offen ist: Schritt, Skizze, Messung oder Gelenk.
    pub fn cad_rest(&mut self) {
        let Some(d) = self.mm() else { return };
        match &d.mode {
            Mode::Form(f) => {
                let ok = !f.stale && d.design.error(f.id).is_none();
                self.form_end(ok);
            }
            Mode::Sketch(_) => self.sketch_done(true),
            Mode::Measure(_) | Mode::Mark(_) | Mode::Place | Mode::Join(_) | Mode::Sheet(_) => {
                d.mode = Mode::Idle;
                d.rev += 1;
            }
            Mode::Idle => {}
        }
    }
    pub fn cad_run(&mut self, c: CadCmd) {
        let Some(d) = self.mm() else { return };
        if c.group() != cmd::Group::View {
            d.play = None;
        }
        // Auswahlhilfen gelten auch mitten in einem Schritt, der Kanten oder Flächen sammelt.
        if c.group() == cmd::Group::Pick {
            self.cad_similar(c);
            return;
        }
        if c.paper() || matches!(c, CadCmd::Drawing | CadCmd::FloorPlan) || matches!((&d.mode, c), (Mode::Sheet(_), CadCmd::Fit)) {
            self.paper_run(c);
            return;
        }
        if matches!(d.mode, Mode::Sheet(_)) && c.group() == cmd::Group::View {
            d.mode = Mode::Idle;
            d.rev += 1;
        }
        if c.draws() {
            if matches!(d.mode, Mode::Sketch(_)) {
                self.sketch_cmd(c);
            }
            return;
        }
        // Reine Ansichtsbefehle lassen offene Schritte in Ruhe.
        if !matches!(c.group(), cmd::Group::View) && !matches!(c, CadCmd::Section | CadCmd::Params) {
            let same = matches!((&d.mode, c), (Mode::Measure(_), CadCmd::Measure) | (Mode::Mark(mark::Marking { sort: pixelflop_cad::notes::Sort::Text, .. }), CadCmd::NoteText) | (Mode::Mark(mark::Marking { sort: pixelflop_cad::notes::Sort::Size, .. }), CadCmd::NoteSize) | (Mode::Mark(mark::Marking { sort: pixelflop_cad::notes::Sort::Number, .. }), CadCmd::NoteNumber) | (Mode::Place, CadCmd::Sketch) | (Mode::Join(_), CadCmd::Joint));
            self.cad_rest();
            if same {
                return;
            }
        }
        let Some(d) = self.mm() else { return };
        if c == CadCmd::Sketch {
            d.ground();
        }
        let st = if c == CadCmd::LookAt { d.here() } else { d.design.state() };
        let look = |d: &mut CadDoc, f: &Frame| {
            let mut g = d.goal.unwrap_or(d.cam);
            g.face(f);
            let b = d.bounds();
            g.fit(&b, 1.4);
            d.goal = Some(g);
        };
        match c {
            CadCmd::Sketch => {
                let on = d.sel.iter().find_map(|(p, _)| match form::adapt(p, form::Want::Plane, &st) {
                    Some(Pick::Plane(p)) => Some(p),
                    _ => None,
                });
                match on {
                    Some(p) => self.sketch_new(p),
                    None => {
                        d.mode = Mode::Place;
                        d.rev += 1;
                    }
                }
            }
            CadCmd::EditSketch => {
                let id = d.sel.iter().find_map(|(p, _)| if let Pick::Sketch(s) | Pick::Region(s, _) | Pick::Curve(s, _) | Pick::Step(s) = p { Some(*s) } else { None }).filter(|s| st.sketches.contains_key(s)).or(st.sketches.keys().last().copied());
                match id {
                    Some(i) => self.sketch_edit(i),
                    None => self.toast(t("Es gibt noch keine Skizze.", "There is no sketch yet.")),
                }
            }
            // Eine gewählte Ebene gilt vor der Schnittansicht. Ohne beides hilft erst der Schieber beim Finden der Stelle.
            CadCmd::CutSketch => {
                let on = d.sel.iter().find_map(|(p, _)| match form::adapt(p, form::Want::Plane, &st) {
                    Some(Pick::Plane(p)) => Some(p),
                    _ => None,
                });
                match on.or_else(|| d.section.map(|s| s.sheet())) {
                    Some(p) => {
                        d.section = None;
                        self.sketch_new(p);
                        self.sketch_cut();
                    }
                    None if st.bodies.is_empty() => self.toast(t("Es gibt noch keinen Körper.", "There is no body yet.")),
                    None => {
                        let b = d.bounds();
                        d.section = Some(Section { axis: 2, at: b.center()[2], flip: false });
                        d.rev += 1;
                        self.toast(t("Schnitt an die gewünschte Stelle schieben, dann „Skizze“ klicken.", "Move the section to the spot you want, then click “Sketch”."));
                    }
                }
            }
            CadCmd::Params => self.cad.unfold = Some(1),
            CadCmd::Coats => {
                let s = &mut self.cad.shelf;
                (s.open, s.rooms) = (!s.open || s.rooms, false);
            }
            CadCmd::Storeys => {
                let s = &mut self.cad.shelf;
                (s.open, s.rooms) = (false, !s.rooms);
            }
            CadCmd::Play => self.cad_play(),
            CadCmd::StepsWide => self.set.steps_large = !self.set.steps_large,
            CadCmd::StepsList => {
                self.set.steps_list = !self.set.steps_list;
                self.ui.panels_hidden = false;
            }
            CadCmd::Recalc => self.steps_refresh(),
            CadCmd::NoteText | CadCmd::NoteSize | CadCmd::NoteNumber => {
                if st.bodies.is_empty() {
                    return self.toast(t("Es gibt noch keinen Körper.", "There is no body yet."));
                }
                let sort = match c {
                    CadCmd::NoteText => pixelflop_cad::notes::Sort::Text,
                    CadCmd::NoteSize => pixelflop_cad::notes::Sort::Size,
                    _ => pixelflop_cad::notes::Sort::Number,
                };
                d.sel.clear();
                (d.note, d.labels) = (None, true);
                d.mode = Mode::Mark(mark::Marking { sort, first: None });
                d.rev += 1;
            }
            CadCmd::Labels => d.labels = !d.labels,
            CadCmd::Measure => {
                let v = std::mem::take(&mut d.sel).into_iter().filter(|p| view::measurable(&p.0)).take(2).collect();
                d.mode = Mode::Measure(v);
                d.rev += 1;
            }
            CadCmd::Section => {
                let b = d.bounds();
                d.section = if d.section.is_some() { None } else { Some(Section { axis: 1, at: b.center()[1], flip: true }) };
                d.rev += 1;
            }
            CadCmd::PrintCheck => {
                if d.check.take().is_some() {
                    d.rev += 1;
                } else {
                    self.cad_check();
                }
            }
            CadCmd::Orient | CadCmd::SplitFit => {
                d.ground();
                if c == CadCmd::Orient { self.cad_orient() } else { self.cad_split_fit() }
            }
            CadCmd::Send => self.cad_send(),
            CadCmd::Clash => {
                let v = clashes(d);
                d.clash = v.clone();
                d.sel = v.iter().flat_map(|c| [c.0, c.1]).map(|b| (Pick::Body(b), [0.0; 3])).collect();
                d.rev += 1;
                if v.is_empty() {
                    self.toast(t("Keine Überschneidungen gefunden.", "No interference found."));
                } else {
                    let s: Vec<String> = v.iter().map(|(a, b, x)| format!("{} ∩ {}: {} mm³", d.body_name(*a), d.body_name(*b), num(*x))).collect();
                    self.toast(s.join("\n"));
                }
            }
            CadCmd::ImportMesh | CadCmd::ImportCloud | CadCmd::ImportBoard | CadCmd::ImportLines | CadCmd::Canvas | CadCmd::Relief => self.cad_import(c),
            CadCmd::ExportStl => self.cad_export("stl", "STL"),
            CadCmd::Export3mf => self.cad_export("3mf", "3MF"),
            CadCmd::ExportObj => self.cad_export("obj", "OBJ"),
            CadCmd::ExportStep => self.cad_export("step", "STEP"),
            CadCmd::ExportPly => self.cad_export("ply", "PLY"),
            CadCmd::ExportGlb => self.cad_export("glb", "GLB"),
            CadCmd::ExportUsd => self.cad_export_as(&[("usdz", "USDZ"), ("usda", "USD")]),
            CadCmd::ExportSketch => self.cad_export_sketch(),
            CadCmd::ExportRobot => self.cad_export_robot(),
            CadCmd::ToImage => {
                let (w, h) = (1920, 1280);
                let p = d.picture(w, h, &d.cam);
                let title = cad_stem(&d.title);
                if let Some(b) = pixels(p) {
                    let doc = Document::from_layers(w as u32, h as u32, 144.0, vec![Layer::raster(title.clone(), b, 0, 0)]);
                    self.set_space(false);
                    self.add_doc(doc, title, None, t("Aus 3D-Ansicht", "From 3D view"));
                }
            }
            CadCmd::Fit => {
                let mut g = d.goal.unwrap_or(d.cam);
                g.fit(&d.bounds(), 1.4);
                d.goal = Some(g);
            }
            CadCmd::Home => {
                let mut g = Camera { persp: d.cam.persp, ..Default::default() };
                g.fit(&d.bounds(), 1.4);
                d.goal = Some(g);
            }
            CadCmd::Top => look(d, &Frame::XY),
            CadCmd::Front => look(d, &Frame::XZ),
            CadCmd::Side => look(d, &Frame::YZ),
            CadCmd::LookAt => {
                let f = d.sel.iter().find_map(|(p, _)| match form::adapt(p, form::Want::Plane, &st) {
                    Some(Pick::Plane(p)) => st.plane(&p).ok(),
                    _ => None,
                });
                match f {
                    Some(f) => look(d, &f),
                    None => self.toast(t("Zuerst eine ebene Fläche oder Ebene wählen.", "Select a flat face or plane first.")),
                }
            }
            CadCmd::Persp => d.cam.persp = !d.cam.persp,
            CadCmd::Edges => (d.edges, d.rev) = (!d.edges, d.rev + 1),
            CadCmd::Wire => (d.wire, d.rev) = (!d.wire, d.rev + 1),
            CadCmd::Origin => (d.origin, d.guide, d.rev) = (!d.origin, false, d.rev + 1),
            c if matches!(c.group(), cmd::Group::Asm) || matches!(c, CadCmd::Link | CadCmd::Relink | CadCmd::Bolts) => self.asm_run(c),
            c if c.shows() => self.looks_run(c),
            CadCmd::Brick if crate::ext::first_brick().is_none() => self.ext_manage(),
            c => self.form_new(c),
        }
    }

    pub fn cad_check(&mut self) {
        let limits = self.set.print3d;
        let Some(d) = self.mm() else { return };
        let list = d
            .here()
            .bodies
            .iter()
            .filter(|b| !d.hidden(b.id))
            .map(|b| {
                let s = &b.solid;
                let r = inspect::print_check(s, limits.angle, limits.room);
                let floor = s.bounds().min[2];
                let paint = (0..s.tris.len()).map(|i| if inspect::hangs(s, i, limits.angle, floor) { [235, 92, 60, 255] } else { [0; 4] }).collect();
                (b.id, r, Arc::new(paint))
            })
            .collect::<Vec<_>>();
        let empty = list.is_empty();
        d.check = Some(Check { list, rev: d.rev + 1 });
        d.rev += 1;
        self.cad.unfold = Some(0);
        if empty {
            self.toast(t("Es gibt noch keinen Körper.", "There is no body yet."));
        }
    }

    fn cad_import(&mut self, c: CadCmd) {
        let mesh = matches!(c, CadCmd::ImportMesh | CadCmd::ImportCloud | CadCmd::ImportBoard);
        let (title, ext): (&str, &[&str]) = match c {
            CadCmd::ImportMesh => (t("Körper einlesen", "Import Bodies"), &cad_io::IN),
            CadCmd::ImportCloud => (c.name(), &["ply", "pcd", "xyz", "pts", "asc"]),
            CadCmd::ImportBoard => (c.name(), &["kicad_pcb", "emn"]),
            CadCmd::ImportLines => (t("Zeichnung einlesen", "Import Drawing"), &["svg", "dxf"]),
            _ => (t("Bild wählen", "Choose Image"), io::OPEN_EXT),
        };
        let Some(p) = self.picker().set_title(title).add_filter(title, ext).pick_file() else { return };
        if matches!(c, CadCmd::Canvas | CadCmd::Relief) {
            match io::open(&p) {
                Ok(o) => {
                    let (b, _) = pixelflop_core::compose::Compositor::default().output(&o.doc);
                    self.cad_image(&b, c == CadCmd::Relief);
                }
                Err(e) => self.error(msg(e.message(de()))),
            }
            return;
        }
        let ext = io::extension(&p);
        let Some(d) = self.mm() else { return };
        let r = std::fs::read(&p).map_err(|e| Error::File(e.to_string())).and_then(|b| {
            if mesh {
                let mut m = d.design.model.clone();
                let fixed = import(&mut m, &b, &ext, &p)?;
                d.design.edit(t("Körper einlesen", "Import Bodies"), |x| *x = m);
                Ok(fixed)
            } else {
                let sketch = cad_io::read_sketch(&b, &ext, PlaneRef::Xy)?;
                d.design.add(t("Zeichnung einlesen", "Import Drawing"), Kind::Sketch { sketch }).map(|_| false)
            }
        });
        d.touch();
        match r {
            Ok(fixed) => {
                if fixed {
                    self.toast(mended(&ext));
                }
                self.cad_run(CadCmd::Fit);
                // Bei Punktwolken entscheiden die Angaben über das Ergebnis.
                let cloud = self.m().and_then(|d| d.design.model.steps.iter().rfind(|s| matches!(s.kind, Kind::Cloud { .. })).map(|s| s.id));
                if let Some(id) = cloud.filter(|_| mesh && self.m().is_some_and(|d| d.design.model.steps.last().is_some_and(|s| Some(s.id) == cloud))) {
                    self.form_edit(id);
                }
            }
            Err(e) => self.cad_fail(&e),
        }
    }
    /// Legt ein Bild als Vorlage oder Relief ins Modell.
    pub fn cad_image(&mut self, b: &PixelBuf, relief: bool) {
        // Als Relief reichen 400 Punkte je Seite, sonst werden die Netze unhandlich.
        let most = if relief { 400.0 } else { 2000.0 };
        let k = (most / b.w.max(b.h) as f32).min(1.0);
        let (w, h) = (((b.w as f32 * k) as u32).max(2), ((b.h as f32 * k) as u32).max(2));
        let small = pixelflop_core::transform::resample(b, w, h, pixelflop_core::transform::Resample::Bilinear);
        let px: Vec<u8> = (0..h as i32).flat_map(|y| (0..w as i32).map(move |x| (x, y))).flat_map(|(x, y)| small.get(x, y)).collect();
        let Some(d) = self.mm() else { return };
        let old = d.design.model.clone();
        let blob = d.design.model.id();
        d.design.model.blobs.insert(blob, Blob::Image(w as usize, h as usize, Arc::new(px)));
        let kind = if relief {
            Kind::Relief { blob, on: PlaneRef::Xy, width: 80.0.into(), base: 1.0.into(), height: 3.0.into(), invert: false }
        } else {
            Kind::Canvas { blob, on: PlaneRef::Xy, at: [0.0.into(), 0.0.into()], width: 100.0.into(), opacity: 150 }
        };
        let id = d.design.model.push(kind.clone());
        d.open_form(form::Form::new(id, true, kind, form::Part::Plane, false, old));
        self.cad_run(CadCmd::Fit);
    }
    fn cad_export(&mut self, ext: &'static str, name: &str) {
        self.cad_export_as(&[(ext, name)]);
    }
    /// Ein Fenster für alle Formate; die Endung entscheidet.
    pub fn cad_export_any(&mut self) {
        self.cad_export_as(&[("step", "STEP"), ("stl", "STL"), ("3mf", "3MF"), ("obj", "OBJ"), ("ply", "PLY"), ("glb", "GLB"), ("usdz", "USDZ"), ("usda", "USD")]);
    }
    fn cad_export_as(&mut self, kinds: &[(&'static str, &str)]) {
        let Some(d) = self.m() else { return };
        let parts = d.parts(&d.picked_bodies());
        if parts.is_empty() {
            self.toast(t("Es gibt noch keinen Körper.", "There is no body yet."));
            return;
        }
        let first = kinds[0].0;
        let f = self.picker().set_title(t("Exportieren", "Export")).set_file_name(format!("{}.{first}", cad_stem(&d.title)));
        let Some(p) = kinds.iter().fold(f, |f, (e, n)| f.add_filter(*n, &[*e])).save_file() else { return };
        let ext = kinds.iter().map(|k| k.0).find(|e| *e == io::extension(&p)).unwrap_or(first);
        let p = with_ext(p, ext);
        self.spawn(t("Exportiere", "Exporting"), move || {
            let r = cad_io::write(&parts, ext).and_then(|b| write_atomic(&p, &b).map_err(|e| Error::File(e.message(de()))));
            Box::new(move |a: &mut App| match r {
                Ok(()) => a.toast(format!("{} {}", t("Exportiert:", "Exported:"), file_name(&p))),
                Err(e) => a.cad_fail(&e),
            })
        });
    }
    /// Sichert Bauteile und Gelenke für Roboter-Simulationen als ZIP.
    fn cad_export_robot(&mut self) {
        let Some(d) = self.m() else { return };
        let r = match d.robot() {
            Ok(r) => r,
            Err(e) => return self.cad_fail(&e),
        };
        let Some(p) = self.picker().set_title(CadCmd::ExportRobot.name()).add_filter("ZIP", &["zip"]).set_file_name(format!("{}.zip", cad_stem(&d.title))).save_file() else { return };
        let p = with_ext(p, "zip");
        if let Err(e) = write_atomic(&p, &r.data) {
            return self.error(msg(e.message(de())));
        }
        let mut s = format!("{} {}\n{} {}, {} {}", t("Exportiert:", "Exported:"), file_name(&p), t("Bauteile:", "Components:"), r.links, t("Gelenke:", "Joints:"), r.joints);
        if r.loops > 0 {
            s += &format!("\n{} {}", t("Weggelassen, weil URDF keine geschlossenen Ketten kennt:", "Left out because URDF has no closed chains:"), r.loops);
        }
        self.toast(s);
    }
    fn cad_export_sketch(&mut self) {
        let Some(d) = self.m() else { return };
        let st = d.design.state();
        let id = d.sel.iter().find_map(|(p, _)| if let Pick::Sketch(s) | Pick::Region(s, _) | Pick::Curve(s, _) | Pick::Step(s) = p { Some(*s) } else { None });
        let Some(s) = id.and_then(|i| st.sketches.get(&i)).or(st.sketches.values().last()) else {
            self.toast(t("Es gibt noch keine Skizze.", "There is no sketch yet."));
            return;
        };
        let Some(p) = self.picker().set_title(t("Exportieren", "Export")).add_filter("DXF", &["dxf"]).add_filter("SVG", &["svg"]).set_file_name(format!("{}.dxf", cad_stem(&d.title))).save_file() else { return };
        let (p, text) = if io::extension(&p) == "svg" { (p, cad_io::svg(&s.sketch)) } else { (with_ext(p, "dxf"), cad_io::dxf(&s.sketch)) };
        match write_atomic(&p, text.as_bytes()) {
            Ok(()) => self.toast(format!("{} {}", t("Exportiert:", "Exported:"), file_name(&p))),
            Err(e) => self.error(msg(e.message(de()))),
        }
    }

    // ---- Sicherungen ----

    pub fn cad_autosave(&mut self) {
        let due: Vec<_> = self.cad.docs.iter().filter(|d| d.dirty() && (d.autosaved != d.rev || matches!(&d.mode, Mode::Sketch(s) if s.changed()))).map(|d| (d.uid, d.rev, d.to_save(), d.past.clone(), Backup { title: d.title.clone(), path: d.path.clone(), photo: None, file: PathBuf::new() })).collect();
        for (uid, rev, m, past, b) in due {
            let Some([file, info]) = self.session.files3d(uid) else { return };
            self.spawn(t("Sichere", "Backing up"), move || {
                let r = backup(&m, &past, &b, &file, &info);
                Box::new(move |a: &mut App| {
                    match (r, a.cad.docs.iter_mut().find(|d| d.uid == uid)) {
                        (Ok(()), Some(d)) => d.autosaved = rev,
                        (Ok(()), None) => a.session.forget(uid),
                        (Err(e), _) => a.error(format!("{} {}", t("Die automatische Sicherung ist fehlgeschlagen.", "The automatic backup failed."), msg(e.message(de())))),
                    }
                    a.clear_backups();
                })
            });
        }
    }
}
pub fn backup(m: &Model, past: &[pixelflop_cad::extra::Version], b: &Backup, file: &std::path::Path, info: &std::path::Path) -> io::Result<()> {
    let data = cad_io::save_all(m, None, past).map_err(|e| io::Error::Io(std::io::Error::other(e.message(de()))))?;
    write_atomic(file, &data)?;
    write_atomic(info, &serde_json::to_vec(b).unwrap_or_default())
}
/// Liest Körper in ein Modell. Zu einer Leiterplatte im IDF-Format gehört eine zweite Datei mit den Bauteilen.
fn import(m: &mut Model, b: &[u8], ext: &str, p: &std::path::Path) -> Result<bool, Error> {
    if ext != "emn" {
        let r = cad_io::import(m, b, ext)?;
        if ext == "kicad_pcb" {
            name_board(m);
        }
        return Ok(r);
    }
    let parts = ["emp", "EMP"].iter().find_map(|e| std::fs::read(p.with_extension(e)).ok());
    let r = cad_io::board(m, pixelflop_cad::ecad::idf(b, parts.as_deref())?)?;
    name_board(m);
    Ok(r)
}
/// Platinen ohne Titel heißen wenigstens „Leiterplatte“.
fn name_board(m: &mut Model) {
    m.looks.iter_mut().filter(|l| l.name.is_empty() && l.material == pixelflop_cad::ecad::MATERIAL).for_each(|l| l.name = CadCmd::ImportBoard.name().into());
}
fn mesh_file(b: &[u8], ext: &str, p: &std::path::Path) -> Result<(Model, bool), Error> {
    let mut m = Model::default();
    let fixed = import(&mut m, b, ext, p)?;
    Ok((m, fixed))
}
/// Hinweis nach dem Einlesen einer Datei, die nicht ganz sauber war.
fn mended(ext: &str) -> &'static str {
    if matches!(ext, "step" | "stp" | "iges" | "igs" | "brep" | "brp" | "fcstd") { t("Einige Flächen ließen sich nur annähern.", "Some faces could only be approximated.") } else { t("Das Netz hatte Lücken. Sie wurden geschlossen.", "The mesh had gaps. They were closed.") }
}
fn stem_any(p: &std::path::Path) -> String {
    p.file_stem().map_or_else(String::new, |s| s.to_string_lossy().into_owned())
}
/// Titel ohne unsere Endung.
pub fn cad_stem(title: &str) -> String {
    io::OWN_3D.iter().find_map(|e| title.strip_suffix(&format!(".{e}"))).map_or_else(|| stem(title), Into::into)
}
pub fn clashes(d: &CadDoc) -> Vec<(BodyId, BodyId, f64)> {
    let st = d.world.state.clone();
    let l: Vec<_> = st.bodies.iter().filter(|b| !d.hidden(b.id)).collect();
    let mut v = vec![];
    for i in 0..l.len() {
        for j in i + 1..l.len() {
            let x = inspect::overlap(&l[i].solid, &l[j].solid);
            if x > 1e-3 {
                v.push((l[i].id, l[j].id, x));
            }
        }
    }
    v
}
/// Gewicht in der passenden Einheit.
pub fn weight(g: f64) -> String {
    match g {
        ..1e4 => format!("{} g", num(g)),
        1e4..1e7 => format!("{} kg", num(g / 1e3)),
        _ => format!("{} t", num(g / 1e6)),
    }
}
/// Rauminhalt aus mm³ in der passenden Einheit.
pub fn space(v: f64) -> String {
    if v < 1e9 { format!("{} cm³", num(v / 1e3)) } else { format!("{} m³", num(v / 1e9)) }
}
/// Masse in Gramm.
pub fn grams(volume: f64, material: usize) -> f64 {
    volume / 1000.0 * MATERIALS.get(material).map_or(1.24, |m| m.2)
}
/// Zahl für die Anzeige mit höchstens drei Stellen, im Deutschen mit Komma.
pub fn num(v: f64) -> String {
    let d: i32 = if v.abs() >= 1000.0 { 0 } else if v.abs() >= 100.0 { 1 } else { 3 };
    let p = 10f64.powi(d);
    let s = pixelflop_cad::expr::show((v * p).round() / p);
    if de() { s.replace('.', ",") } else { s }
}
