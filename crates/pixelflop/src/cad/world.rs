//! Der Stand, der zu sehen ist: Bauteile an ihrem Platz, Bewegung, Explosionsansicht und Einfärbungen.
//!
//! Formulare und Skizzen arbeiten in der Lage, in der gezeichnet wurde. Alles andere zeigt die Baugruppe, wie sie steht.

use super::{COLOR, CadDoc, Mode, Pick};
use crate::lang::t;
use eframe::egui::Context;
use pixelflop_cad::asm::{COPY, Pose, Run, Stage, Values, explode, solve};
use pixelflop_cad::extra::{Held, Side, What};
use pixelflop_cad::math::{Bounds, Map, V3, sub};
use pixelflop_cad::model::{Look, MATERIALS, State};
use pixelflop_cad::refs::{BodyId, EdgeRef, FaceRef};
use pixelflop_cad::skin::{Skin, Tex};
use pixelflop_cad::solid::Solid;
use pixelflop_cad::trace;
use pixelflop_cad::view::Camera;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// Offene Bewegungsstudie.
#[derive(Default)]
pub struct Film {
    /// Gezeigte Zeit in Sekunden.
    pub t: f64,
    /// Beginn der laufenden Wiedergabe.
    pub since: Option<f64>,
    /// Durchgerechnet mit Kontakten.
    pub run: Option<Arc<Run>>,
}
#[derive(Default)]
pub struct World {
    place: Stage,
    shift: Stage,
    pub pose: Pose,
    /// Bauteile an ihrem Platz.
    pub state: Arc<State>,
    /// Dazu auseinandergezogen, wenn die Explosionsansicht an ist.
    pub drawn: Arc<State>,
    by: BTreeMap<BodyId, V3>,
    pub center: Option<(V3, f64)>,
}
/// Vier Ansichten nebeneinander; `at` ist die, in der gearbeitet wird.
pub struct Quad {
    pub cams: [Camera; 4],
    pub at: usize,
}
/// Farbige Prüfung der Oberfläche.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Probe {
    Bend,
    /// Zugänglichkeit: Richtung (0 bis 5) und Durchmesser des Werkzeugs.
    Reach(usize, f64),
}
pub struct Probed {
    pub what: Probe,
    pub paint: BTreeMap<BodyId, Arc<Vec<[u8; 4]>>>,
    /// Krümmung: kleinste Radien außen und innen. Zugänglichkeit: Anteile der Fläche.
    pub facts: Vec<f64>,
}
/// Vergleich mit einem anderen Stand.
pub struct Diff {
    pub name: String,
    pub parts: Vec<(Side, Arc<Solid>)>,
    pub steps: Vec<(What, String)>,
    /// Volumen, das dazukam und wegfiel.
    pub sizes: [f64; 2],
}
/// Texturen, die schon gerechnet sind.
#[derive(Default)]
pub struct Skins(RefCell<HashMap<String, Arc<Tex>>>);

pub fn axis(i: usize) -> V3 {
    let mut v = [0.0; 3];
    v[i / 2 % 3] = if i.is_multiple_of(2) { 1.0 } else { -1.0 };
    v
}

impl CadDoc {
    /// Wird gerade in der Lage gearbeitet, in der gezeichnet wurde?
    pub fn flat(&self) -> bool {
        matches!(self.mode, Mode::Form(_) | Mode::Sketch(_) | Mode::Place)
    }
    /// Der Stand, auf den sich Auswahl und Anzeige beziehen.
    pub fn here(&self) -> Arc<State> {
        if self.flat() { self.design.state() } else { self.world.drawn.clone() }
    }
    /// Stellt alle Bauteile neu auf. Rechnet keinen Schritt des Modells.
    pub fn pose(&mut self) {
        let st = self.design.state();
        let m = &self.design.model;
        let w = &mut self.world;
        w.pose = solve(m, &st, &self.design.vars, &self.set, self.lead);
        w.state = w.place.place(m, &st, &w.pose.maps);
        let off: Vec<BodyId> = self.world.state.bodies.iter().map(|b| b.id).filter(|b| self.hidden(*b)).collect();
        let m = &self.design.model;
        let w = &mut self.world;
        w.by = if self.spread > 0.0 { explode(m, &w.state, self.spread, &|b| off.contains(&b)) } else { BTreeMap::new() };
        w.drawn = if w.by.is_empty() { w.state.clone() } else { w.shift.shift(&w.state, &w.by) };
        self.world.center = if self.mass { self.center() } else { None };
        self.flux += 1;
    }
    fn center(&self) -> Option<(V3, f64)> {
        let st = self.world.drawn.clone();
        let l: Vec<(&Solid, f64)> = st.bodies.iter().filter(|b| !self.hidden(b.id)).map(|b| (&*b.solid, MATERIALS.get(self.look(b.id).map_or(0, |l| l.material)).map_or(1.24, |m| m.2))).collect();
        (!l.is_empty()).then(|| trace::center(&l))
    }
    /// Aussehen eines Körpers; Kopien sehen aus wie ihr Vorbild.
    pub fn look(&self, b: BodyId) -> Option<&Look> {
        let m = &self.design.model;
        m.look(m.asm.source(b))
    }
    pub fn hidden(&self, b: BodyId) -> bool {
        let a = &self.design.model.asm;
        self.solo.contains(&b) || self.look(b).is_some_and(|l| l.hidden) || a.owner(b).and_then(|c| a.comp(c)).is_some_and(|c| c.hidden)
    }
    /// Vor dem Löschen geschützt und in der Ansicht nicht anzuklicken?
    pub fn locked(&self, b: BodyId) -> bool {
        self.look(b).is_some_and(|l| l.locked)
    }
    /// Wählt, worauf sich ein Menü bezieht. Gehört es schon zur Auswahl, bleibt diese, wie sie ist.
    pub fn aim(&mut self, p: Option<(Pick, V3)>) {
        let Some(p) = p else { return self.sel.clear() };
        let inside = match &p.0 {
            Pick::Face(b, _) | Pick::Edge(b, _) => self.sel.iter().any(|s| s.0 == Pick::Body(*b)),
            _ => false,
        };
        if !inside && !self.sel.iter().any(|s| s.0 == p.0) {
            self.sel = vec![p];
        }
    }
    pub fn color(&self, b: BodyId) -> [u8; 3] {
        self.look(b).and_then(|l| l.color.or(l.wears())).unwrap_or(COLOR)
    }
    /// Wände, Türen und Fenster heißen von selbst passend.
    fn house_name(&self, b: BodyId) -> Option<String> {
        use pixelflop_cad::house::{FIRST, Fit, PER};
        use pixelflop_cad::model::Kind;
        Some(match self.design.model.step(b.0)?.kind {
            Kind::Wall { .. } => t("Wände", "Walls").into(),
            Kind::Opening { fit, .. } if b.1 >= FIRST => {
                let (name, leaf) = if fit == Fit::Door { (t("Tür", "Door"), t("Blatt", "Leaf")) } else { (t("Fenster", "Window"), t("Scheibe", "Pane")) };
                return Some(format!("{name}: {}", if (b.1 - FIRST).is_multiple_of(PER) { t("Rahmen", "Frame") } else { leaf }));
            }
            Kind::Slab { below, .. } => if below { t("Bodenplatte", "Base slab") } else { t("Decke", "Ceiling") }.into(),
            Kind::Roof { .. } => if b.1 > FIRST { t("Giebel", "Gable") } else { t("Dach", "Roof") }.into(),
            Kind::Stairs { .. } => format!("{}: {}", t("Treppe", "Stairs"), match b.1.wrapping_sub(FIRST) { 0 => t("Stufen", "Steps"), 1 => t("Träger", "Supports"), _ => t("Geländer", "Railing") }),
            Kind::Furnish { piece, .. } => super::building::part_name(piece, b.1.wrapping_sub(FIRST)),
            _ => return None,
        })
    }
    pub fn body_name(&self, b: BodyId) -> String {
        let a = &self.design.model.asm;
        let src = a.source(b);
        let own = self.look(b).filter(|l| !l.name.is_empty()).map_or_else(|| self.house_name(src).unwrap_or_else(|| format!("{} {}", t("Körper", "Body"), self.design.state().bodies.iter().position(|x| x.id == src).unwrap_or(0) + 1)), |l| l.name.clone());
        match a.owner(b).filter(|_| b != src) {
            Some(c) => format!("{} · {own}", self.comp_name(c)),
            None => own,
        }
    }
    pub fn comp_name(&self, id: u32) -> String {
        let a = &self.design.model.asm;
        let Some(c) = a.comp(id) else { return String::new() };
        if !c.name.is_empty() {
            return c.name.clone();
        }
        match a.root(id).filter(|r| r.id != id) {
            Some(r) => {
                let n = a.comps.iter().take_while(|x| x.id != id).filter(|x| x.of.is_some() && a.root(x.id).is_some_and(|y| y.id == r.id)).count();
                format!("{} ({})", self.comp_name(r.id), n + 2)
            }
            None => format!("{} {}", t("Bauteil", "Component"), a.comps.iter().take_while(|x| x.id != id).filter(|x| x.of.is_none()).count() + 1),
        }
    }
    pub fn joint_name(&self, id: u32) -> String {
        let a = &self.design.model.asm;
        match a.joint(id) {
            Some(j) if !j.name.is_empty() => j.name.clone(),
            Some(_) => format!("{} {}", t("Gelenk", "Joint"), a.joints.iter().take_while(|x| x.id != id).count() + 1),
            None => String::new(),
        }
    }
    /// Lage eines Körpers gegenüber der, in der gezeichnet wurde.
    pub fn map(&self, b: BodyId) -> Map {
        let own = self.design.model.asm.owner(b).and_then(|c| self.world.pose.maps.get(&c)).copied().unwrap_or(Map::ONE);
        own.then(&Map::shift(self.world.by.get(&b).copied().unwrap_or_default()))
    }
    /// Übersetzt eine Auswahl aus der Baugruppe in die Lage, in der gezeichnet wurde.
    pub fn grounded(&self, p: &(Pick, V3)) -> (Pick, V3) {
        let (Pick::Body(b) | Pick::Face(b, _) | Pick::Edge(b, _)) = &p.0 else { return p.clone() };
        let (src, at) = (self.design.model.asm.source(*b), if p.1 == [0.0; 3] { p.1 } else { self.map(*b).back().at(p.1) });
        (match &p.0 {
            Pick::Face(_, f) => Pick::Face(src, *f),
            Pick::Edge(_, e) => Pick::Edge(src, *e),
            _ => Pick::Body(src),
        }, at)
    }
    pub fn ground(&mut self) {
        self.sel = self.sel.iter().map(|p| self.grounded(p)).collect();
    }
    pub fn picked_bodies(&self) -> Vec<BodyId> {
        let a = &self.design.model.asm;
        let mut v: Vec<BodyId> = self
            .sel
            .iter()
            .flat_map(|p| match &p.0 {
                Pick::Body(b) | Pick::Face(b, _) | Pick::Edge(b, _) => vec![*b],
                Pick::Comp(c) => a.members(*c),
                _ => vec![],
            })
            .collect();
        v.sort();
        v.dedup();
        v
    }
    /// Gewählte Bauteile, auch über ihre Körper.
    pub fn picked_comps(&self) -> Vec<u32> {
        let a = &self.design.model.asm;
        let mut v: Vec<u32> = vec![];
        for (p, _) in &self.sel {
            let c = match p {
                Pick::Comp(c) => Some(*c),
                Pick::Body(b) | Pick::Face(b, _) | Pick::Edge(b, _) => a.owner(*b),
                _ => None,
            };
            v.extend(c.filter(|c| !v.contains(c)));
        }
        v
    }
    /// Merkt sich eine Auswahl so, dass sie Änderungen übersteht.
    pub fn hold(&self, p: &(Pick, V3)) -> Option<Held> {
        let st = self.design.state();
        Some(match self.grounded(p).0 {
            Pick::Body(b) => Held::Body(b),
            Pick::Face(b, f) => Held::Face(FaceRef::to(b, &st.body(b).ok()?.solid, f)?),
            Pick::Edge(b, e) => {
                let s = &st.body(b).ok()?.solid;
                Held::Edge(EdgeRef::to(b, s, s.edges().get(e)?))
            }
            _ => return None,
        })
    }
    pub fn release(&self, h: &Held) -> Option<Pick> {
        let st = self.design.state();
        Some(match h {
            Held::Body(b) => Pick::Body(st.body(*b).ok()?.id),
            Held::Face(f) => st.face(f).ok().map(|(b, f)| Pick::Face(st.bodies[b].id, f))?,
            Held::Edge(e) => st.edge(e).ok().map(|(b, e)| Pick::Edge(st.bodies[b].id, e))?,
        })
    }
    /// Einzeln gefärbte Flächen, nach dem Körper aus den Schritten.
    pub fn painted(&self) -> HashMap<BodyId, Vec<(u32, [f32; 3])>> {
        let mut out: HashMap<BodyId, Vec<(u32, [f32; 3])>> = HashMap::new();
        let m = &self.design.model;
        if !m.paints.is_empty() {
            let st = self.design.state();
            for p in &m.paints {
                if let Ok((b, f)) = st.face(&p.face) {
                    out.entry(st.bodies[b].id).or_default().push((f, p.color.map(|v| v as f32 / 255.0)));
                }
            }
        }
        out
    }
    /// Textur in der Farbe eines Körpers.
    pub fn tex(&self, skin: &Skin, color: [u8; 3], b: &Bounds) -> Option<Arc<Tex>> {
        if skin.grain.fitted() {
            return Tex::new(skin, color, &self.design.model, b).map(Arc::new);
        }
        let key = format!("{skin:?}{color:?}");
        if let Some(t) = self.skins.0.borrow().get(&key) {
            return Some(t.clone());
        }
        let t = Arc::new(Tex::new(skin, color, &self.design.model, b)?);
        let mut l = self.skins.0.borrow_mut();
        // Beim Ziehen an Farbe oder Größe sammelt sich sonst viel an.
        if l.len() > 24 {
            l.clear();
        }
        l.insert(key, t.clone());
        Some(t)
    }
    /// Unabhängige Fassung zum Rechnen im Hintergrund.
    pub fn twin(&self) -> CadDoc {
        let mut d = CadDoc::with(self.design.clone(), self.title.clone(), None);
        (d.cam, d.edges, d.spread, d.set, d.lead) = (self.cam, self.edges, self.spread, self.set.clone(), self.lead);
        d.solo = self.solo.clone();
        (d.labels, d.numbers) = (self.labels, self.numbers);
        d.pose();
        d
    }
    /// Grenzen der sichtbaren Körper.
    pub fn extent(&self) -> Bounds {
        let mut b = Bounds::default();
        self.here().bodies.iter().filter(|x| !self.hidden(x.id)).for_each(|x| b.join(&x.solid.bounds()));
        b
    }

    // ---- Bewegung ----

    /// Zeigt die Studie zu einer Zeit.
    pub fn film_to(&mut self, t: f64) {
        let Some(f) = &mut self.film else { return };
        f.t = t.clamp(0.0, self.design.model.asm.study.round());
        let set = f.run.as_ref().and_then(|r| r.at(f.t).cloned()).unwrap_or_else(|| self.design.model.asm.study.at(f.t));
        self.show(set);
    }
    pub fn show(&mut self, set: Values) {
        (self.set, self.lead) = (set, None);
        self.pose();
    }
    pub fn film_close(&mut self) {
        if self.film.take().is_some() {
            self.show(Values::new());
        }
    }
    pub fn film_tick(&mut self, now: f64, ctx: &Context) {
        let Some(Film { since: Some(s), .. }) = &self.film else { return };
        let round = self.design.model.asm.study.round();
        let t = (now - s).max(0.0) % round;
        self.film_to(t);
        ctx.request_repaint();
    }
    /// Gehört ein Körper zu einer Kopie?
    pub fn copied(b: BodyId) -> bool {
        b.0 & COPY != 0
    }
    /// Verschiebung für die Explosionsansicht aus einem Punkt herausrechnen.
    pub fn unspread(&self, b: BodyId, p: V3) -> V3 {
        sub(p, self.world.by.get(&b).copied().unwrap_or_default())
    }
}
