//! Aussehen und Ansichten: Oberflächen, gerendertes Bild, gespeicherte Ansichten, Auswahlsätze, farbige Prüfungen, Vergleich und Verlauf.

use super::assembly::FilmAsk;
use super::cmd::CadCmd;
use super::form;
use super::world::{Diff, Probe, Probed, Quad, axis};
use super::{CadDoc, Mode, Pick, cad_stem, num, view};
use crate::app::App;
use crate::dialogs::{Dialog, End, close_button, field, footer};
use crate::icons::Icon;
use crate::lang::{de, loc, msg, t};
use crate::more::Ask;
use crate::theme::{semibold, tk};
use crate::widgets::{choice, color3_button, hint, icon_button, section, slider};
use eframe::egui::*;
use pixelflop_cad::Error;
use pixelflop_cad::extra::{Saved, Set, Side, What, alike, alike_faces, chain, changes, compare, remember};
use pixelflop_cad::io as cad_io;
use pixelflop_cad::math::len;
use pixelflop_cad::model::{Blob, Design, Look, Model};
use pixelflop_cad::refs::{BodyId, FaceRef};
use pixelflop_cad::skin::{Finish, Grain, Paint, Skin};
use pixelflop_cad::trace::{self, Env, Part, Reach, Shot};
use pixelflop_cad::view::Camera;
use pixelflop_core::io;
use pixelflop_core::buffer::PixelBuf;
use pixelflop_core::document::{Document, Layer};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

pub enum CadAsk {
    Parts,
    Variants,
    Film(FilmAsk),
    Render(Box<RenderAsk>),
    Compare(CompareAsk),
    History { note: String },
    View { name: String },
    Set { name: String },
    /// Zuschnittliste, Abwicklung und Plattenaufteilung.
    Cut,
    Flat(Box<super::shop::FlatAsk>),
    Nest(Box<super::shop::NestAsk>),
    Laser(Box<super::laser::LaserAsk>),
}
impl CadAsk {
    pub fn title(&self) -> &'static str {
        match self {
            CadAsk::Parts => CadCmd::PartList.name(),
            CadAsk::Variants => CadCmd::Variants.name(),
            CadAsk::Film(_) => t("Animation ausgeben", "Export Animation"),
            CadAsk::Render(_) => CadCmd::Render.name(),
            CadAsk::Compare(_) => CadCmd::Compare.name(),
            CadAsk::History { .. } => CadCmd::History.name(),
            CadAsk::View { .. } => CadCmd::SaveView.name(),
            CadAsk::Set { .. } => CadCmd::KeepSet.name(),
            CadAsk::Cut => CadCmd::CutList.name(),
            CadAsk::Flat(_) => CadCmd::FlatOut.name(),
            CadAsk::Nest(_) => CadCmd::Nest.name(),
            CadAsk::Laser(_) => CadCmd::Laser.name(),
        }
    }
    pub fn width(&self) -> f32 {
        match self {
            CadAsk::Parts | CadAsk::Cut => 620.0,
            CadAsk::Flat(_) => 480.0,
            CadAsk::Nest(_) => 780.0,
            CadAsk::Laser(_) => 860.0,
            CadAsk::Variants => 560.0,
            CadAsk::Render(_) => 720.0,
            CadAsk::Compare(_) | CadAsk::History { .. } => 420.0,
            _ => 330.0,
        }
    }
}
/// Fenster zum Rendern mit einer kleinen Vorschau, die im Hintergrund nachkommt.
pub struct RenderAsk {
    pub shot: Shot,
    seen: Option<Shot>,
    tex: Option<TextureHandle>,
    /// Zählt Aufträge; ältere brechen ab.
    turn: Arc<AtomicU64>,
    tx: Sender<(u64, usize, usize, Vec<u8>)>,
    rx: Receiver<(u64, usize, usize, Vec<u8>)>,
}
impl RenderAsk {
    pub fn new(shot: Shot) -> Self {
        let (tx, rx) = channel();
        RenderAsk { shot, seen: None, tex: None, turn: Default::default(), tx, rx }
    }
}
#[derive(Clone, PartialEq)]
pub enum With {
    /// Zuletzt gesicherter Stand.
    Saved,
    Past(usize),
    Open(u64),
    File(PathBuf),
}
pub struct CompareAsk {
    pub with: With,
}

/// Vor wie langer Zeit etwas war.
pub fn ago(then: u64) -> String {
    let s = crate::update::now().saturating_sub(then);
    let (n, text) = match s {
        0..60 => return t("gerade eben", "just now").into(),
        60..3600 => (s / 60, t("vor {} Min.", "{} min ago")),
        3600..86400 => (s / 3600, t("vor {} Std.", "{} h ago")),
        _ => (s / 86400, t("vor {} Tagen", "{} days ago")),
    };
    text.replace("{}", &n.to_string())
}

impl CadDoc {
    /// Alles Sichtbare mit seiner Oberfläche, fertig zum Rendern.
    pub fn render_parts(&self) -> Vec<Part> {
        let mut k = tk();
        k.dark = false;
        let st = self.here();
        let s = view::scene(self, &st, &k, false);
        let ids: Vec<BodyId> = st.bodies.iter().map(|b| b.id).filter(|b| !self.hidden(*b)).collect();
        s.items.into_iter().zip(ids).map(|(mut item, b)| { item.ghost = false; Part { item, finish: Finish::of(self.look(b)) } }).collect()
    }
    /// Kamera so, dass der gezeigte Ausschnitt ins Bild passt.
    fn shot_cam(&self, shot: &Shot, r: Option<Rect>) -> Camera {
        let mut c = self.cam;
        if let Some(r) = r {
            let (a, b) = (r.width() as f64 / r.height().max(1.0) as f64, shot.w as f64 / shot.h.max(1) as f64);
            if b < a {
                // Schmaler als das Fenster: Die Breite entscheidet, aber nur so weit, wie das Modell sie braucht.
                let mut f = c;
                f.fit(&self.extent(), b);
                c.span = c.span.max(f.span.min(c.span * a / b));
            }
        }
        c
    }
    pub fn view_now(&self, name: String) -> Saved {
        let m = &self.design.model;
        Saved { name, cam: self.cam, section: self.section.map(|s| (s.axis, s.at, s.flip)), apart: self.spread, hidden: m.looks.iter().filter(|l| l.hidden).map(|l| l.body).collect(), off: m.asm.comps.iter().filter(|c| c.hidden).map(|c| c.id).collect() }
    }
    pub fn view_to(&mut self, i: usize) {
        let Some(v) = self.design.model.views.get(i).cloned() else { return };
        self.goal = Some(v.cam);
        self.section = v.section.map(|(axis, at, flip)| super::Section { axis, at, flip });
        (self.spread, self.apart) = (v.apart, v.apart > 0.0);
        let now = self.view_now(String::new());
        let sort = |mut l: Vec<BodyId>| { l.sort(); l };
        if sort(now.hidden) != sort(v.hidden.clone()) || now.off != v.off {
            self.design.edit(t("Sichtbarkeit", "Visibility"), |m| {
                m.looks.iter_mut().for_each(|l| l.hidden = false);
                v.hidden.iter().for_each(|b| m.look_mut(*b).hidden = true);
                m.asm.comps.iter_mut().for_each(|c| c.hidden = v.off.contains(&c.id));
            });
            self.touch();
        } else {
            self.pose();
        }
        self.rev += 1;
    }
    /// Alles, was der gewählten Kante oder Fläche gleicht oder an sie anschließt.
    pub fn similar(&self, p: &Pick, line: bool) -> Vec<Pick> {
        let st = if let Mode::Form(f) = &self.mode { self.design.before(f.id) } else { self.here() };
        match p {
            Pick::Edge(b, e) => match st.body(*b) {
                Ok(x) if *e < x.solid.edges().len() => if line { chain(&x.solid, *e) } else { alike(&x.solid, *e) }.into_iter().map(|e| Pick::Edge(*b, e)).collect(),
                _ => vec![],
            },
            Pick::Face(b, f) if !line => st.body(*b).map(|x| alike_faces(&x.solid, *f).into_iter().map(|f| Pick::Face(*b, f)).collect()).unwrap_or_default(),
            _ => vec![],
        }
    }
    /// Rechnet eine farbige Prüfung aus.
    pub fn probe(&self, what: Probe) -> Probed {
        let st = self.here();
        let list: Vec<_> = st.bodies.iter().filter(|b| !self.hidden(b.id)).collect();
        let area = |s: &pixelflop_cad::solid::Solid, i: usize| { let [a, b, c] = s.tri(i); use pixelflop_cad::math::{cross, sub}; len(cross(sub(b, a), sub(c, a))) / 2.0 };
        match what {
            Probe::Bend => {
                let size = len(self.extent().size()).max(1.0);
                let mut most = [0.0f64; 2];
                let paint = list
                    .iter()
                    .map(|b| {
                        let v = trace::bend(&b.solid);
                        let p = v.iter().map(|k| {
                            most[usize::from(*k < 0.0)] = most[usize::from(*k < 0.0)].max(k.abs());
                            let u = 1.0 - (-k.abs() * size / 6.0).exp();
                            let to = if *k > 0.0 { [240.0, 96.0, 56.0] } else { [52.0, 120.0, 246.0] };
                            let c: [u8; 3] = std::array::from_fn(|i| (206.0 + (to[i] - 206.0) * u) as u8);
                            [c[0], c[1], c[2], 255]
                        });
                        (b.id, Arc::new(p.collect()))
                    })
                    .collect();
                Probed { what, paint, facts: most.iter().map(|k| if *k > 1e-6 { 1.0 / k } else { f64::INFINITY }).collect() }
            }
            Probe::Reach(dir, size) => {
                let solids: Vec<_> = list.iter().map(|b| b.solid.clone()).collect();
                let mut sum = [0.0; 4];
                let paint = trace::access(&solids, axis(dir), size)
                    .into_iter()
                    .zip(&list)
                    .map(|(v, b)| {
                        let p = v.iter().enumerate().map(|(i, r)| {
                            let n = *r as usize;
                            sum[n] += area(&b.solid, i);
                            REACH[n]
                        });
                        (b.id, Arc::new(p.collect()))
                    })
                    .collect();
                let all: f64 = sum.iter().sum::<f64>().max(1e-9);
                Probed { what, paint, facts: sum.iter().map(|v| v / all * 100.0).collect() }
            }
        }
    }
    pub fn compare_with(&self, old: &Model, name: String, mixed: bool) -> Diff {
        let mut o = CadDoc::with(Design::new(old.clone()), String::new(), None);
        o.pose();
        let parts = compare(&o.world.state, &self.world.state, mixed);
        let size = |s: Side| parts.iter().filter(|p| p.0 == s).map(|p| p.1.mass().volume).sum();
        let sizes = [size(Side::New), size(Side::Gone)];
        let mut steps = vec![];
        if !mixed {
            let (s, p) = changes(old, &self.design.model);
            steps.extend(s.into_iter().map(|(w, i)| {
                let of = if w == What::Removed { &o } else { self };
                (w, of.design.model.step(i).map_or_else(String::new, |s| of.step_name(s)))
            }));
            steps.extend(p.into_iter().map(|(w, n)| {
                let v = |m: &Model| m.params.iter().find(|p| p.name == n).map_or_else(String::new, |p| p.expr.0.clone());
                let s = match w {
                    What::Changed => format!("{n}: {} → {}", v(old), v(&self.design.model)),
                    What::Added => format!("{n} = {}", v(&self.design.model)),
                    What::Removed => format!("{n} = {}", v(old)),
                };
                (w, s)
            }));
        }
        Diff { name, parts, steps, sizes }
    }
}
/// Farben der Zugänglichkeit: frei, gedreht, teilweise, nie.
const REACH: [[u8; 4]; 4] = [[96, 190, 124, 255], [240, 196, 66, 255], [242, 140, 56, 255], [226, 72, 66, 255]];
fn reach_names() -> [&'static str; 4] {
    let _ = Reach::Free;
    [t("Erreichbar", "Reachable"), t("Nur nach Umspannen", "Only after turning the part"), t("Teilweise verdeckt", "Partly covered"), t("Nicht erreichbar", "Not reachable")]
}
fn legend(ui: &mut Ui, c: [u8; 4], name: &str, v: &str) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
        ui.painter().rect_filled(r.shrink(1.0), 3.0, Color32::from_rgb(c[0], c[1], c[2]));
        ui.label(RichText::new(name).size(12.0));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(RichText::new(v).size(12.0).color(tk().muted)));
    });
}
/// Liest ein Modell oder Netz zum Vergleichen.
fn read_model(p: &Path) -> Result<Model, Error> {
    let b = std::fs::read(p).map_err(|e| Error::File(e.to_string()))?;
    let ext = io::extension(p);
    if ext == cad_io::EXT { cad_io::load(&b) } else { super::mesh_file(&b, &ext, p).map(|m| m.0) }
}

impl App {
    pub fn looks_run(&mut self, c: CadCmd) {
        let shot = self.cad.shot.clone();
        let Some(d) = self.mm() else { return };
        let ask = |a| Some(Dialog::Ask(Ask::Cad(a)));
        match c {
            CadCmd::CutList | CadCmd::FlatOut | CadCmd::Nest | CadCmd::Laser => self.shop_run(c),
            c if matches!(c.group(), super::cmd::Group::Make | super::cmd::Group::Calc) => self.bench_run(c),
            CadCmd::Variants => self.dialog = ask(CadAsk::Variants),
            CadCmd::Mass => {
                d.mass = !d.mass;
                d.pose();
            }
            CadCmd::Zebra => (d.zebra, d.rev) = (!d.zebra, d.rev + 1),
            CadCmd::Bend => {
                d.probe = if d.probe.as_ref().is_some_and(|p| p.what == Probe::Bend) { None } else { Some(d.probe(Probe::Bend)) };
                (d.check, d.rev) = (None, d.rev + 1);
                self.cad.unfold = Some(0);
            }
            CadCmd::Reach => {
                if d.probe.take_if(|p| matches!(p.what, Probe::Reach(..))).is_some() {
                    d.rev += 1;
                } else {
                    self.reach(4, 6.0);
                    self.cad.unfold = Some(0);
                }
            }
            CadCmd::Compare => {
                if d.diff.take().is_some() {
                    d.rev += 1;
                    return;
                }
                let with = if d.path.is_some() && d.dirty { With::Saved } else if d.past.is_empty() { With::File(PathBuf::new()) } else { With::Past(d.past.len() - 1) };
                self.dialog = ask(CadAsk::Compare(CompareAsk { with }));
            }
            CadCmd::History => self.dialog = ask(CadAsk::History { note: String::new() }),
            CadCmd::Render => {
                if d.extent().is_empty() {
                    self.toast(t("Es gibt noch keinen Körper.", "There is no body yet."));
                } else {
                    self.dialog = ask(CadAsk::Render(Box::new(RenderAsk::new(shot))));
                }
            }
            CadCmd::SaveView => {
                let name = format!("{} {}", t("Ansicht", "View"), d.design.model.views.len() + 1);
                self.dialog = ask(CadAsk::View { name });
            }
            CadCmd::Quad => match d.quad.take() {
                // Übrig bleibt die Ansicht, in der gerade gearbeitet wurde.
                Some(_) => d.rev += 1,
                None => {
                    let (b, now) = (d.bounds(), d.goal.take().unwrap_or(d.cam));
                    let flat = |back| { let mut c = Camera { persp: false, ..now }; c.look(back); c.fit(&b, 1.4); c };
                    d.cam = now;
                    d.quad = Some(Quad { cams: [now, flat([0.0, 0.0, 1.0]), flat([0.0, -1.0, 0.0]), flat([1.0, 0.0, 0.0])], at: 0 });
                    d.rev += 1;
                }
            },
            _ => {}
        }
    }
    /// Prüft im Hintergrund, wo ein Werkzeug hinkommt.
    fn reach(&mut self, dir: usize, size: f64) {
        let Some(d) = self.m() else { return };
        let (uid, rev, twin) = (d.uid, d.design.changes(), d.twin());
        self.spawn(t("Prüfe Zugänglichkeit", "Checking tool access"), move || {
            let p = twin.probe(Probe::Reach(dir, size));
            Box::new(move |a: &mut App| {
                if let Some(d) = a.mm().filter(|d| d.uid == uid && d.design.changes() == rev) {
                    (d.probe, d.check, d.rev) = (Some(p), None, d.rev + 1);
                }
            })
        });
    }

    // ---- Auswahl ----

    pub fn cad_similar(&mut self, c: CadCmd) {
        let Some(d) = self.mm() else { return };
        if matches!(d.mode, Mode::Sketch(_) | Mode::Place | Mode::Join(_) | Mode::Sheet(_)) {
            return;
        }
        if c == CadCmd::KeepSet {
            if d.sel.iter().any(|p| d.hold(p).is_some()) && !matches!(d.mode, Mode::Form(_)) {
                let name = format!("{} {}", t("Auswahl", "Selection"), d.design.model.sets.len() + 1);
                self.dialog = Some(Dialog::Ask(Ask::Cad(CadAsk::Set { name })));
            } else {
                self.toast(t("Zuerst Körper, Flächen oder Kanten wählen.", "Select bodies, faces or edges first."));
            }
            return;
        }
        let line = c == CadCmd::Chain;
        let mut any = false;
        if let Mode::Form(f) = &d.mode {
            let base = d.design.before(f.id);
            let held: Vec<Pick> = form::held(&f.kind, f.part, &base);
            let mut more: Vec<Pick> = vec![];
            for p in held.iter().flat_map(|p| d.similar(p, line)) {
                any = true;
                if !held.contains(&p) && !more.contains(&p) {
                    more.push(p);
                }
            }
            for p in more {
                view::feed(d, p);
            }
        } else {
            let mut all: Vec<Pick> = vec![];
            for (p, _) in &d.sel {
                let v = d.similar(p, line);
                any |= !v.is_empty();
                for p in if v.is_empty() { vec![p.clone()] } else { v } {
                    if !all.contains(&p) {
                        all.push(p);
                    }
                }
            }
            if any {
                d.sel = all.into_iter().map(|p| (p, [0.0; 3])).collect();
                d.rev += 1;
            }
        }
        if !any {
            self.toast(if line { t("Zuerst eine Kante wählen.", "Select an edge first.") } else { t("Zuerst eine Kante oder Fläche wählen.", "Select an edge or a face first.") });
        }
    }
    /// Holt einen Auswahlsatz zurück, auch in einen offenen Schritt.
    pub fn use_set(&mut self, i: usize) {
        let Some(d) = self.mm() else { return };
        let Some(s) = d.design.model.sets.get(i).cloned() else { return };
        let list: Vec<Pick> = s.items.iter().filter_map(|h| d.release(h)).collect();
        let lost = s.items.len() - list.len();
        if matches!(d.mode, Mode::Form(_)) {
            for p in list {
                view::feed(d, p);
            }
        } else {
            d.sel = std::iter::once(Pick::Set(i)).chain(list).map(|p| (p, [0.0; 3])).collect();
            d.rev += 1;
        }
        if lost > 0 {
            self.toast(t("{} Teile dieser Auswahl gibt es nicht mehr.", "{} parts of this selection no longer exist.").replace("{}", &lost.to_string()));
        }
    }

    // ---- Oberfläche ----

    /// Glanz, Durchsicht und Textur gewählter Körper.
    pub fn finish_ui(&mut self, ui: &mut Ui, bodies: &[BodyId]) {
        let Some(d) = self.mm() else { return };
        let Some(first) = bodies.first() else { return };
        let src: Vec<BodyId> = bodies.iter().map(|b| d.design.model.asm.source(*b)).collect();
        let look = d.look(*first).cloned();
        let f = Finish::of(look.as_ref());
        let skin = look.and_then(|l| l.skin);
        let change = |d: &mut CadDoc, label: &str, g: &dyn Fn(&mut Look)| {
            d.design.tweak(label, |m| src.iter().for_each(|b| g(m.look_mut(*b))));
            d.touch();
        };
        section(ui, t("Oberfläche", "Finish"));
        let (mut gloss, mut clear, mut metal) = (f.gloss * 100.0, f.clear * 100.0, f.metal);
        if slider(ui, t("Glanz", "Gloss"), &mut gloss, 0.0..=100.0, "%").changed() {
            change(d, t("Glanz", "Gloss"), &|l| l.gloss = Some(gloss / 100.0));
        }
        if slider(ui, t("Durchsicht", "Transparency"), &mut clear, 0.0..=100.0, "%").changed() {
            change(d, t("Durchsicht", "Transparency"), &|l| l.clear = Some(clear / 100.0));
        }
        if ui.checkbox(&mut metal, t("Metallisch", "Metallic")).changed() {
            change(d, t("Metallisch", "Metallic"), &|l| l.metal = Some(metal));
        }
        let own = skin.as_ref().map(|s| s.grain).filter(|g| matches!(g, Grain::Image(_)));
        let mut list = vec![(None, t("Keine", "None"))];
        list.extend(Grain::ALL.iter().copied().chain(own).map(|g| (Some(g), loc(g.name(de())))));
        let mut g = skin.as_ref().map(|s| s.grain);
        let mut load = false;
        ui.horizontal(|ui| {
            ui.label(RichText::new(t("Textur", "Texture")).color(tk().muted));
            if choice(ui, "cad-grain", &mut g, &list, 118.0) {
                let size = skin.as_ref().map_or(40.0, |s| s.size);
                change(d, t("Textur", "Texture"), &|l| l.skin = g.map(|grain| Skin { grain, size }));
            }
            load = icon_button(ui, Icon::Image, 24.0, own.is_some(), t("Eigenes Bild als Textur", "Custom image as texture")).clicked();
        });
        if let Some(s) = &skin {
            let mut size = s.size;
            ui.horizontal(|ui| {
                ui.label(RichText::new(t("Kachelgröße", "Tile size")).color(tk().muted));
                if ui.add(DragValue::new(&mut size).range(0.5..=2000.0).speed(0.5).max_decimals(1).suffix(" mm")).changed() {
                    change(d, t("Kachelgröße", "Tile size"), &|l| if let Some(s) = &mut l.skin { s.size = size });
                }
            });
        }
        if load {
            self.skin_load(&src);
        }
    }
    fn skin_load(&mut self, bodies: &[BodyId]) {
        let Some(p) = self.picker().add_filter(t("Bild wählen", "Choose Image"), io::OPEN_EXT).pick_file() else { return };
        match io::open(&p) {
            Ok(o) => {
                let (b, _) = pixelflop_core::compose::Compositor::default().output(&o.doc);
                self.skin_image(bodies, &b);
            }
            Err(e) => self.error(msg(e.message(de()))),
        }
    }
    pub fn skin_image(&mut self, bodies: &[BodyId], b: &PixelBuf) {
        let k = (1024.0f32 / b.w.max(b.h) as f32).min(1.0);
        let (w, h) = (((b.w as f32 * k) as u32).max(1), ((b.h as f32 * k) as u32).max(1));
        let small = pixelflop_core::transform::resample(b, w, h, pixelflop_core::transform::Resample::Bilinear);
        let px: Vec<u8> = (0..h as i32).flat_map(|y| (0..w as i32).map(move |x| (x, y))).flat_map(|(x, y)| small.get(x, y)).collect();
        let Some(d) = self.mm() else { return };
        d.design.edit(t("Textur", "Texture"), |m| {
            let id = m.id();
            m.blobs.insert(id, Blob::Image(w as usize, h as usize, Arc::new(px)));
            bodies.iter().for_each(|b| m.look_mut(*b).skin = Some(Skin { grain: Grain::Image(id), size: 40.0 }));
        });
        d.touch();
    }
    /// Farbe einzelner Flächen.
    pub fn paint_ui(&mut self, ui: &mut Ui) {
        let Some(d) = self.mm() else { return };
        let st = d.design.state();
        let list: Vec<(BodyId, u32)> = d.sel.iter().filter_map(|p| if let Pick::Face(b, f) = d.grounded(p).0 { Some((b, f)) } else { None }).collect();
        let Some((b, f)) = list.first().copied() else { return };
        let had = d.painted().get(&b).and_then(|v| v.iter().find(|x| x.0 == f).map(|x| x.1.map(|v| (v * 255.0).round() as u8)));
        let mut c = had.unwrap_or(d.color(b));
        let refs: Vec<FaceRef> = list.iter().filter_map(|(b, f)| FaceRef::to(*b, &st.body(*b).ok()?.solid, *f)).collect();
        let is = |r: &FaceRef| st.face(r).is_ok_and(|(i, f)| list.contains(&(st.bodies[i].id, f)));
        ui.horizontal(|ui| {
            ui.label(RichText::new(t("Farbe der Fläche", "Face color")).color(tk().muted));
            if color3_button(ui, &mut c, t("Farbe der Fläche", "Face color")) {
                d.design.tweak(t("Farbe der Fläche", "Face color"), |m| {
                    m.paints.retain(|p| !is(&p.face));
                    m.paints.extend(refs.iter().map(|r| Paint { face: *r, color: c }));
                });
                d.touch();
            }
            if had.is_some() && icon_button(ui, Icon::Trash, 22.0, false, t("Farbe der Fläche entfernen", "Remove face color")).clicked() {
                d.design.edit(t("Farbe der Fläche entfernen", "Remove face color"), |m| m.paints.retain(|p| !is(&p.face)));
                d.touch();
            }
        });
    }

    // ---- Ergebnis einer Prüfung oder eines Vergleichs ----

    pub fn probe_ui(&mut self, ui: &mut Ui) {
        let Some(d) = self.mm() else { return };
        if let Some((c, g)) = d.world.center.filter(|_| d.mass) {
            section(ui, CadCmd::Mass.name());
            ui.label(RichText::new(format!("X {}  Y {}  Z {} mm · {}", num(c[0]), num(c[1]), num(c[2]), super::weight(g))).size(12.0));
        }
        let mut again = None;
        if let Some(p) = &d.probe {
            match p.what {
                Probe::Bend => {
                    section(ui, CadCmd::Bend.name());
                    let r = |v: f64| if v.is_finite() { format!("{} {} mm", t("ab Radius", "from radius"), num(v)) } else { "–".into() };
                    legend(ui, [240, 96, 56, 255], t("Nach außen gewölbt", "Curved outward"), &r(p.facts[0]));
                    legend(ui, [52, 120, 246, 255], t("Nach innen gewölbt", "Curved inward"), &r(p.facts[1]));
                }
                Probe::Reach(mut dir, mut size) => {
                    section(ui, CadCmd::Reach.name());
                    for (i, n) in reach_names().iter().enumerate() {
                        legend(ui, REACH[i], n, &format!("{} %", num((p.facts[i] * 10.0).round() / 10.0)));
                    }
                    let old = (dir, size);
                    let list = [(0, t("Von rechts", "From the right")), (1, t("Von links", "From the left")), (2, t("Von hinten", "From the back")), (3, t("Von vorn", "From the front")), (4, t("Von oben", "From above")), (5, t("Von unten", "From below"))];
                    field(ui, t("Richtung", "Direction"), |ui| _ = choice(ui, "reach-dir", &mut dir, &list, 120.0));
                    let mut go = dir != old.0;
                    field(ui, t("Durchmesser", "Diameter"), |ui| {
                        let x = ui.add(DragValue::new(&mut size).range(0.0..=200.0).speed(0.1).max_decimals(1).suffix(" mm"));
                        go |= x.drag_stopped() || x.lost_focus() && size != old.1;
                        if !go && size != old.1 {
                            // Während des Ziehens nur den Wert zeigen.
                            ui.ctx().request_repaint();
                        }
                    });
                    if go {
                        again = Some((dir, size));
                    } else if size != old.1 {
                        if let Some(p) = &mut d.probe {
                            p.what = Probe::Reach(dir, size);
                        }
                    }
                }
            }
        }
        if let Some((a, b)) = again {
            self.reach(a, b);
        }
        let Some(d) = self.mm() else { return };
        let Some(x) = &d.diff else { return };
        section(ui, &format!("{} {}", t("Vergleich mit", "Compared with"), x.name));
        legend(ui, NEW, t("Neu", "Added"), &format!("{} cm³", num(x.sizes[0] / 1000.0)));
        legend(ui, GONE, t("Entfallen", "Removed"), &format!("{} cm³", num(x.sizes[1] / 1000.0)));
        if x.parts.iter().all(|p| p.0 == Side::Both) {
            hint(ui, t("Die Körper sind gleich.", "The bodies are identical."));
        }
        for (w, s) in &x.steps {
            let c = match w {
                What::Added => NEW,
                What::Removed => GONE,
                What::Changed => [240, 180, 60, 255],
            };
            legend(ui, c, s, match w { What::Added => t("neu", "new"), What::Removed => t("entfallen", "removed"), What::Changed => t("geändert", "changed") });
        }
        if ui.button(t("Vergleich beenden", "End Comparison")).clicked() {
            (d.diff, d.rev) = (None, d.rev + 1);
        }
    }
    /// Gibt es zu Prüfung, Vergleich oder Schwerpunkt etwas zu zeigen?
    pub fn probing(&self) -> bool {
        self.m().is_some_and(|d| d.mass || d.probe.is_some() || d.diff.is_some())
    }

    // ---- Dialoge ----

    pub fn cad_ask_ui(&mut self, ui: &mut Ui, a: &mut CadAsk) -> End {
        match a {
            CadAsk::Parts => self.parts_ui(ui),
            CadAsk::Cut => self.cut_ui(ui),
            CadAsk::Flat(a) => self.flat_ui(ui, a),
            CadAsk::Nest(a) => self.nest_ui(ui, a),
            CadAsk::Laser(a) => self.laser_ui(ui, a),
            CadAsk::Variants => self.variants_ui(ui),
            CadAsk::Film(f) => self.film_ask_ui(ui, f),
            CadAsk::Render(r) => self.render_ui(ui, r),
            CadAsk::Compare(c) => self.compare_ui(ui, c),
            CadAsk::History { note } => self.history_ui(ui, note),
            CadAsk::View { name } | CadAsk::Set { name } => {
                field(ui, t("Name", "Name"), |ui| _ = ui.add(TextEdit::singleline(name).desired_width(170.0)));
                footer(ui, "OK", !name.trim().is_empty())
            }
        }
    }
    pub fn cad_ask_done(&mut self, a: CadAsk) {
        match a {
            CadAsk::Parts => self.parts_done(),
            CadAsk::Cut => self.cut_done(),
            CadAsk::Flat(a) => self.flat_done(&a),
            CadAsk::Nest(a) => self.nest_done(&a),
            CadAsk::Laser(a) => self.laser_done(&a),
            CadAsk::Film(f) => self.film_done(f),
            CadAsk::Render(r) => self.render_done(r.shot),
            CadAsk::Compare(c) => self.compare_done(c.with),
            CadAsk::Variants | CadAsk::History { .. } => {}
            CadAsk::View { name } => {
                let Some(d) = self.mm() else { return };
                let v = d.view_now(name.trim().into());
                d.design.edit(t("Ansicht merken", "Save View"), |m| m.views.push(v));
                d.touch();
            }
            CadAsk::Set { name } => {
                let Some(d) = self.mm() else { return };
                let items = d.sel.iter().filter_map(|p| d.hold(p)).collect();
                d.design.edit(t("Auswahl merken", "Save Selection"), |m| m.sets.push(Set { name: name.trim().into(), items }));
                d.touch();
            }
        }
    }

    fn render_ui(&mut self, ui: &mut Ui, r: &mut RenderAsk) -> End {
        let rect = self.ui.canvas;
        let ctx = ui.ctx().clone();
        while let Ok((n, w, h, px)) = r.rx.try_recv() {
            if n == r.turn.load(Ordering::Relaxed) {
                r.tex = Some(ctx.load_texture("render", ColorImage::from_rgba_unmultiplied([w, h], &px), TextureOptions::LINEAR));
            }
        }
        if r.seen.as_ref() != Some(&r.shot) {
            if let Some(d) = self.m() {
                r.seen = Some(r.shot.clone());
                let n = r.turn.fetch_add(1, Ordering::Relaxed) + 1;
                let k = (400.0 / r.shot.w as f64).min(300.0 / r.shot.h as f64);
                let small = Shot { w: ((r.shot.w as f64 * k) as usize).max(1), h: ((r.shot.h as f64 * k) as usize).max(1), rays: 14, ..r.shot.clone() };
                let (parts, cam, turn, tx) = (d.render_parts(), d.shot_cam(&r.shot, rect), r.turn.clone(), r.tx.clone());
                std::thread::spawn(move || {
                    if let Some(px) = trace::render(&parts, &cam, &small, &|_| turn.load(Ordering::Relaxed) == n) {
                        let _ = tx.send((n, small.w, small.h, px));
                        ctx.request_repaint();
                    }
                });
            }
        }
        ui.horizontal_top(|ui| {
            let (b, _) = ui.allocate_exact_size(vec2(400.0, 300.0), Sense::hover());
            let k = tk();
            ui.painter().rect_filled(b, k.rad(0.6), k.panel3);
            let s = vec2(r.shot.w as f32, r.shot.h as f32);
            let q = Rect::from_center_size(b.center(), s * (b.width() / s.x).min(b.height() / s.y));
            match &r.tex {
                Some(x) => {
                    if r.shot.transparent {
                        crate::widgets::checker(ui.painter(), q, 8.0);
                    }
                    ui.painter().image(x.id(), q, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
                }
                None => _ = ui.painter().text(b.center(), Align2::CENTER_CENTER, t("Vorschau wird berechnet …", "Calculating preview…"), FontId::proportional(12.5), k.muted),
            }
            ui.vertical(|ui| {
                let s = &mut r.shot;
                let list: Vec<(Env, &str)> = Env::ALL.iter().map(|e| (*e, loc(e.name(de())))).collect();
                field(ui, t("Umgebung", "Environment"), |ui| _ = choice(ui, "render-env", &mut s.env, &list, 130.0));
                for (n, v) in [(t("Breite", "Width"), &mut s.w), (t("Höhe", "Height"), &mut s.h)] {
                    field(ui, n, |ui| _ = ui.add_sized(vec2(110.0, 24.0), DragValue::new(v).range(64..=8000).suffix(" px")));
                }
                let q = [(24, t("Schnell", "Fast")), (96, t("Gut", "Good")), (300, t("Sehr gut", "Very good")), (900, t("Beste", "Best"))];
                field(ui, t("Qualität", "Quality"), |ui| _ = choice(ui, "render-rays", &mut s.rays, &q, 130.0));
                let [mut yaw, mut up] = s.sun.map(|v| v as f32);
                slider(ui, t("Sonne: Richtung", "Sun: direction"), &mut yaw, -180.0..=180.0, "°");
                slider(ui, t("Sonne: Höhe", "Sun: height"), &mut up, 2.0..=90.0, "°");
                s.sun = [yaw as f64, up as f64];
                for (n, v, m) in [(t("Sonnenlicht", "Sunlight"), &mut s.power, 300.0), (t("Weiche Schatten", "Soft shadows"), &mut s.soft, 100.0), (t("Helligkeit", "Brightness"), &mut s.bright, 300.0)] {
                    let mut p = *v * 100.0;
                    if slider(ui, n, &mut p, 0.0..=m, "%").changed() {
                        *v = p / 100.0;
                    }
                }
                ui.checkbox(&mut s.floor, t("Boden mit Schatten", "Floor with shadows"));
                if s.floor {
                    let mut p = s.mirror * 100.0;
                    if slider(ui, t("Spiegelung im Boden", "Floor reflection"), &mut p, 0.0..=100.0, "%").changed() {
                        s.mirror = p / 100.0;
                    }
                }
                ui.checkbox(&mut s.transparent, t("Hintergrund durchsichtig", "Transparent background"));
                if !s.transparent {
                    let mut own = s.back.is_some();
                    ui.horizontal(|ui| {
                        if ui.checkbox(&mut own, t("Eigene Farbe", "Custom color")).changed() {
                            s.back = own.then_some([238, 240, 244]);
                        }
                        if let Some(c) = &mut s.back {
                            color3_button(ui, c, t("Hintergrundfarbe", "Background color"));
                        }
                    });
                }
            });
        });
        let end = footer(ui, t("Rendern", "Render"), true);
        if !matches!(end, End::Open) {
            // Die Vorschau hat ausgedient.
            r.turn.fetch_add(1, Ordering::Relaxed);
        }
        end
    }
    fn render_done(&mut self, shot: Shot) {
        self.cad.shot = shot.clone();
        let rect = self.ui.canvas;
        let Some(d) = self.m() else { return };
        let (parts, cam, title) = (d.render_parts(), d.shot_cam(&shot, rect), cad_stem(&d.title));
        self.spawn(t("Rendere", "Rendering"), move || {
            let px = trace::render(&parts, &cam, &shot, &|_| true);
            Box::new(move |a: &mut App| {
                let Some(b) = px.and_then(|p| PixelBuf::from_raw(shot.w as u32, shot.h as u32, p)) else { return };
                let doc = Document::from_layers(b.w, b.h, 144.0, vec![Layer::raster(title.clone(), b, 0, 0)]);
                a.set_space(false);
                a.add_doc(doc, title, None, t("Gerendert", "Rendered"));
            })
        });
    }

    fn compare_ui(&mut self, ui: &mut Ui, c: &mut CompareAsk) -> End {
        let Some(d) = self.m() else { return End::Cancel };
        hint(ui, t("Grün ist neu, rot ist entfallen, grau ist gleich geblieben.", "Green is new, red is gone, gray is unchanged."));
        ui.add_space(4.0);
        ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
            if d.path.is_some() {
                ui.radio_value(&mut c.with, With::Saved, t("Zuletzt gesicherter Stand", "Last saved version"));
            }
            for (i, v) in d.past.iter().enumerate().rev() {
                ui.radio_value(&mut c.with, With::Past(i), stamp_text(v.time, &v.note));
            }
            for o in self.cad.docs.iter().filter(|o| o.uid != d.uid) {
                ui.radio_value(&mut c.with, With::Open(o.uid), &o.title);
            }
            ui.horizontal(|ui| {
                let file = matches!(c.with, With::File(_));
                let name = if let With::File(p) = &c.with { p.file_name().map(|n| n.to_string_lossy().into_owned()) } else { None };
                if ui.radio(file, name.unwrap_or_else(|| t("Andere Datei", "Another file").into())).clicked() && !file {
                    c.with = With::File(PathBuf::new());
                }
                if ui.button(t("Wählen …", "Choose…")).clicked() {
                    let mut e = vec![cad_io::EXT];
                    e.extend(cad_io::IN);
                    if let Some(p) = self.picker().add_filter(t("3D-Modelle", "3D models"), &e).pick_file() {
                        c.with = With::File(p);
                    }
                }
            });
        });
        footer(ui, t("Vergleichen", "Compare"), !matches!(&c.with, With::File(p) if p.as_os_str().is_empty()))
    }
    pub fn compare_done(&mut self, w: With) {
        let Some(d) = self.m() else { return };
        let (uid, rev, twin) = (d.uid, d.design.changes(), d.twin());
        // Andere Modelle haben eigene Nummern und werden als Ganzes verglichen.
        let (old, name, mixed): (Result<Model, PathBuf>, String, bool) = match w {
            With::Saved => (Ok(d.saved.clone()), t("dem gesicherten Stand", "the saved version").into(), false),
            With::Past(i) => match d.past.get(i) {
                Some(v) => (Ok(v.model.clone()), stamp_text(v.time, &v.note), false),
                None => return,
            },
            With::Open(u) => match self.cad.docs.iter().find(|o| o.uid == u) {
                Some(o) => (Ok(o.design.model.clone()), o.title.clone(), true),
                None => return,
            },
            With::File(p) => {
                let n = crate::files::file_name(&p);
                (Err(p), n, true)
            }
        };
        self.spawn(t("Vergleiche", "Comparing"), move || {
            let r = old.or_else(|p| read_model(&p)).map(|m| {
                // Eine Datei mit denselben Schritten ist ein anderer Stand desselben Modells.
                let same = m.steps.iter().filter(|s| twin.design.model.step(s.id).is_some_and(|x| x.kind == s.kind)).count();
                twin.compare_with(&m, name, mixed && same * 2 < m.steps.len().max(1))
            });
            Box::new(move |a: &mut App| match r {
                Ok(x) => {
                    if let Some(d) = a.mm().filter(|d| d.uid == uid && d.design.changes() == rev) {
                        (d.diff, d.rev) = (Some(x), d.rev + 1);
                        d.sel.clear();
                    }
                    a.cad.unfold = Some(0);
                }
                Err(e) => a.cad_fail(&e),
            })
        });
    }

    fn history_ui(&mut self, ui: &mut Ui, note: &mut String) -> End {
        let k = tk();
        let Some(d) = self.mm() else { return End::Cancel };
        hint(ui, t("Jedes Sichern legt einen Stand in der Datei ab, benannte bleiben am längsten erhalten.", "Every save keeps a version in the file, named ones stay the longest."));
        ui.horizontal(|ui| {
            let e = ui.add(TextEdit::singleline(note).hint_text(t("Name für diesen Stand", "Name for this version")).desired_width(210.0));
            e.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, t("Name für diesen Stand", "Name for this version")));
            ui.add_enabled_ui(!note.trim().is_empty(), |ui| {
                if ui.button(t("Stand festhalten", "Keep Version")).clicked() {
                    let m = d.to_save();
                    remember(&mut d.past, &m, crate::update::now(), note.trim().into());
                    note.clear();
                    // Der Verlauf gehört zur Datei und will gesichert werden.
                    d.dirty = true;
                }
            });
        });
        ui.add_space(4.0);
        if d.past.is_empty() {
            hint(ui, t("Noch keine früheren Stände.", "No earlier versions yet."));
        }
        let (mut back, mut look, mut drop) = (None, None, None);
        ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
            for (i, v) in d.past.iter().enumerate().rev() {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(150.0);
                        ui.label(RichText::new(if v.note.is_empty() { ago(v.time) } else { v.note.clone() }).font(semibold(12.5)));
                        let steps = t("{} Schritte", "{} steps").replace("{}", &v.model.steps.len().to_string());
                        ui.label(RichText::new(if v.note.is_empty() { steps } else { format!("{} · {steps}", ago(v.time)) }).size(11.5).color(k.muted));
                    });
                    if ui.button(t("Vergleichen", "Compare")).clicked() {
                        look = Some(i);
                    }
                    if ui.button(t("Zurückholen", "Restore")).clicked() {
                        back = Some(i);
                    }
                    if icon_button(ui, Icon::Trash, 22.0, false, t("Stand löschen", "Delete version")).clicked() {
                        drop = Some(i);
                    }
                });
                ui.separator();
            }
        });
        if let Some(i) = drop {
            d.past.remove(i);
            d.dirty = true;
        }
        if let Some(m) = back.and_then(|i| d.past.get(i)).map(|v| v.model.clone()) {
            d.restore(m);
            self.toast(t("Der frühere Stand ist zurück. Rückgängig macht das ungeschehen.", "The earlier version is back. Undo reverts this."));
            return End::Cancel;
        }
        if let Some(i) = look {
            self.compare_done(With::Past(i));
            return End::Cancel;
        }
        close_button(ui)
    }
}
impl CadDoc {
    pub fn restore(&mut self, m: Model) {
        self.design.edit(t("Stand zurückgeholt", "Version restored"), |x| {
            // Neue Nummern dürfen keine alten treffen.
            let next = x.next.max(m.next);
            *x = m;
            x.next = next;
        });
        self.sel.clear();
        self.touch();
    }
}
pub const NEW: [u8; 4] = [62, 180, 110, 255];
pub const GONE: [u8; 4] = [226, 72, 66, 255];
fn stamp_text(time: u64, note: &str) -> String {
    if note.is_empty() { ago(time) } else { format!("{note}, {}", ago(time)) }
}
