//! Fräsen, Schichten für den Druck und Berechnungen: Rechnen im Hintergrund, Anzeige am Modell und Bedienung.

use super::cmd::CadCmd;
use super::shop::Job;
use super::{CadDoc, Pick, cad_stem, num};
use crate::app::App;
use crate::dialogs::field;
use crate::extras::clean_name;
use crate::files::{file_name, with_ext};
use crate::icons::{self, Icon};
use crate::lang::{de, loc, msg, t};
use crate::theme::{semibold, tk};
use crate::widgets::{choice, hint, icon_button, primary, section};
use eframe::egui::*;
use pixelflop_cad::cam::{self, Go, Note, Plan, Post, Tool, Work, Zero};
use pixelflop_cad::extra::Held;
use pixelflop_cad::fem::{self, Heat, Hold, Load, Push, Report, Study, Warm};
use pixelflop_cad::math::{Bounds, Map, V2, V3, add, dist, mad, mul, sub, unit};
use pixelflop_cad::model::{Blob, Kind, MATERIALS};
use pixelflop_cad::print::{self, Fill, Flavor, Seam, Setup};
use pixelflop_cad::refs::{BodyId, FaceRef};
use pixelflop_cad::solid::{Builder, Name, Solid, Surf};
use pixelflop_cad::view::{Item, Line};
use pixelflop_cad::{Error, gcode};
use pixelflop_core::io::write_atomic;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

const DIRS: [&str; 6] = ["+X", "−X", "+Y", "−Y", "+Z", "−Z"];
const CUT: [f32; 4] = [0.18, 0.55, 0.95, 1.0];
const DIVE: [f32; 4] = [0.93, 0.35, 0.25, 1.0];
const AIR: [f32; 4] = [0.95, 0.72, 0.2, 0.75];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum What {
    Mill,
    Print,
    Study,
}
/// Woraus gerechnet wurde; ändert sich davon etwas, ist das Ergebnis veraltet.
#[derive(Clone)]
struct Stamp {
    solids: Vec<Arc<Solid>>,
    set: Set,
}
#[derive(Clone, PartialEq)]
enum Set {
    Mill(Box<cam::Job>),
    Print(Box<Setup>),
    Study(Box<Study>, usize),
}
impl PartialEq for Stamp {
    fn eq(&self, o: &Self) -> bool {
        self.set == o.set && self.solids.len() == o.solids.len() && self.solids.iter().zip(&o.solids).all(|(a, b)| Arc::ptr_eq(a, b))
    }
}
pub struct Milled {
    pub plan: Plan,
    solid: Arc<Solid>,
    back: Map,
    /// Bahnen in der Lage des Modells mit der Strecke bis zu ihrem Ende.
    lines: Vec<(Line, f64)>,
    all: f64,
}
/// Schichten und was von ihren Deckflächen zu sehen ist.
pub struct Sliced {
    pub job: print::Job,
    tops: Vec<Vec<[V2; 2]>>,
}
struct Cut {
    solid: Arc<Solid>,
    paint: Arc<Vec<[u8; 4]>>,
    crash: usize,
    gouge: f64,
    rest: f64,
    gone: f64,
}
#[derive(Clone)]
pub enum Out {
    Mill(Arc<Milled>),
    Print(Arc<Sliced>),
    Study(Arc<Report>),
}
/// Was statt des Modells zu sehen ist.
#[derive(Default)]
pub struct Drawn {
    pub items: Vec<Item>,
    pub lines: Vec<Line>,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Shade {
    Stress,
    Shift,
    Heat,
}
pub struct Bench {
    pub what: What,
    run: Job<Result<Out, Error>>,
    /// Woran gerade gerechnet wird und das letzte Ergebnis.
    begun: Option<Stamp>,
    out: Option<(Stamp, Result<Out, Error>)>,
    /// Ergebnis statt Modell zeigen.
    pub show: bool,
    /// Beim Fräsen: Anteil der gefahrenen Strecke.
    pub upto: f64,
    paths: bool,
    air: bool,
    cut: Option<(f64, Result<Arc<Cut>, Error>)>,
    cutting: Job<(f64, Result<Arc<Cut>, Error>)>,
    /// Schicht beim Drucken.
    pub layer: usize,
    below: bool,
    shade: Shade,
    mode: usize,
    /// Wie stark die Verformung übertrieben wird; 1 heißt gut sichtbar.
    big: f64,
    since: Option<f64>,
    phase: f64,
    drawn: Option<Drawn>,
    stale: bool,
    /// Zum neuen Ergebnis blättern.
    jump: bool,
}
impl Bench {
    pub fn new(what: What) -> Self {
        Self {
            what,
            run: Job::new(),
            begun: None,
            out: None,
            show: true,
            upto: 1.0,
            paths: true,
            air: false,
            cut: None,
            cutting: Job::new(),
            layer: usize::MAX,
            below: true,
            shade: Shade::Stress,
            mode: 0,
            big: 1.0,
            since: None,
            phase: 1.0,
            drawn: None,
            stale: true,
            jump: false,
        }
    }
    pub fn cmd(&self, d: &CadDoc) -> CadCmd {
        match self.what {
            What::Mill => CadCmd::Mill,
            What::Print => CadCmd::Slice,
            What::Study => match d.design.model.works.study.kind {
                fem::Kind::Load => CadCmd::Stress,
                fem::Kind::Heat => CadCmd::Warm,
                fem::Kind::Modes => CadCmd::Tune,
                fem::Kind::Save => CadCmd::Lighten,
            },
        }
    }
    pub fn drawn(&self) -> Option<&Drawn> {
        self.drawn.as_ref()
    }
    pub fn redraw(&mut self) {
        self.stale = true;
    }
    pub fn busy(&self) -> bool {
        self.run.busy() || self.cutting.busy()
    }
    pub fn result(&self) -> Option<&Out> {
        self.out.as_ref()?.1.as_ref().ok()
    }
    /// Flächen, die in der Studie oder beim Fräsen gemeint sind, mit ihrer Farbe.
    pub fn marks(&self, d: &CadDoc) -> Vec<(BodyId, u32, [f32; 3])> {
        let w = &d.design.model.works;
        let st = d.design.state();
        let tint = |c: Color32| [c.r(), c.g(), c.b()].map(|v| f32::from(v) / 255.0);
        let list: Vec<(&FaceRef, Color32)> = match self.what {
            What::Print => vec![],
            What::Mill => w.mill.ops.iter().filter(|o| o.on).flat_map(|o| o.faces.iter().map(|f| (f, icons::GREEN))).collect(),
            What::Study => {
                let heat = matches!(w.study.kind, fem::Kind::Heat);
                let force = matches!(w.study.kind, fem::Kind::Load | fem::Kind::Save);
                let a = w.study.holds.iter().filter(|_| !heat).flat_map(|h| h.faces.iter().map(|f| (f, icons::GREEN)));
                let b = w.study.loads.iter().filter(|_| force).flat_map(|h| h.faces.iter().map(|f| (f, icons::ORANGE)));
                let c = w.study.heat.iter().filter(|_| heat).flat_map(|h| h.faces.iter().map(|f| (f, Color32::from_rgb(224, 68, 58))));
                a.chain(b).chain(c).collect()
            }
        };
        list.into_iter().filter_map(|(f, c)| st.face(f).ok().map(|(b, i)| (st.bodies[b].id, i, tint(c)))).collect()
    }
}

/// Pfeile für Kräfte und Drehachsen.
pub fn arrows(d: &CadDoc) -> Vec<Line> {
    let w = &d.design.model.works.study;
    if d.bench.as_ref().is_none_or(|b| b.what != What::Study) || !matches!(w.kind, fem::Kind::Load | fem::Kind::Save) {
        return vec![];
    }
    let (st, far) = (d.design.state(), d.bounds().size().iter().fold(0.0f64, |a, b| a.max(*b)) * 0.22);
    let c = [0.96, 0.55, 0.16, 1.0];
    let mut out = vec![];
    for l in &w.loads {
        for f in &l.faces {
            let Some((id, (p, n))) = st.face(f).ok().and_then(|(b, i)| Some((st.bodies[b].id, st.bodies[b].solid.face_point(i)?))) else { continue };
            let v = match l.push {
                Push::Force(v) | Push::Turn(v) => v,
                Push::Press(v) => mul(n, -v),
            };
            if pixelflop_cad::math::len(v) < 1e-12 {
                continue;
            }
            let m = d.map(id);
            let (p, v) = (m.at(p), unit(m.dir(v)));
            // Was ins Teil drückt, endet auf der Fläche, was zieht, beginnt dort.
            let tip = if pixelflop_cad::math::dot(v, m.dir(n)) <= 1e-9 { p } else { mad(p, v, far) };
            let side = pixelflop_cad::math::across(v);
            let mut put = |a, b| out.push(Line { a, b, color: c, width: 2.6, over: true });
            put(mad(tip, v, -far), tip);
            for s in [side, mul(side, -1.0)] {
                put(mad(mad(tip, v, -far * 0.22), s, far * 0.1), tip);
            }
        }
    }
    out
}

/// Farbverlauf von Blau über Grün und Gelb nach Rot.
pub fn ramp(v: f64) -> [u8; 4] {
    const C: [[f64; 3]; 6] = [[48.0, 62.0, 160.0], [38.0, 134.0, 214.0], [46.0, 180.0, 140.0], [208.0, 208.0, 66.0], [242.0, 146.0, 44.0], [206.0, 44.0, 44.0]];
    let x = if v.is_finite() { v.clamp(0.0, 1.0) * 5.0 } else { 0.0 };
    let i = (x as usize).min(4);
    let f = x - i as f64;
    let c = |k: usize| (C[i][k] + (C[i + 1][k] - C[i][k]) * f).round() as u8;
    [c(0), c(1), c(2), 255]
}
fn sheet(verts: Vec<V3>, tris: &[[u32; 3]]) -> Arc<Solid> {
    let mut b = Builder::default();
    b.verts = verts;
    let f = b.face(Name::default(), Surf::Free);
    tris.iter().for_each(|t| b.tri(f, t[0], t[1], t[2]));
    Arc::new(b.raw())
}
fn line(a: V3, b: V3, color: [f32; 4], width: f32) -> Line {
    Line { a, b, color, width, over: false }
}
/// Kanten eines Quaders.
fn frame(b: &Bounds, m: &Map, c: [f32; 4]) -> Vec<Line> {
    let p = |i: usize| m.at(std::array::from_fn(|a| if i >> a & 1 == 1 { b.max[a] } else { b.min[a] }));
    (0..8).flat_map(|i| (0..3).filter(move |a| i >> a & 1 == 0).map(move |a| (i, i | 1 << a))).map(|(i, j)| line(p(i), p(j), c, 1.2)).collect()
}

/// Rechnet die Bahnen und bringt sie in die Lage des Modells.
pub fn mill(s: &Arc<Solid>, job: &cam::Job, faces: &[Vec<u32>], stop: &AtomicBool) -> Result<Milled, Error> {
    let plan = job.plan(s, faces, stop)?;
    let back = plan.map.back();
    let tol = plan.stock.size().iter().fold(0.0f64, |a, b| a.max(*b)) / 4000.0;
    let (mut lines, mut all) = (vec![], 0.0);
    for p in &plan.paths {
        let mut i = 1;
        while i < p.moves.len() {
            // Stücke gleicher Art zusammen, ohne überflüssige Punkte
            let go = p.moves[i].go;
            let mut j = i;
            while j + 1 < p.moves.len() && p.moves[j + 1].go == go {
                j += 1;
            }
            let run: Vec<V3> = p.moves[i - 1..=j].iter().map(|m| m.to).collect();
            let far: f64 = run.windows(2).map(|w| dist(w[0], w[1])).sum();
            let less = cam::thin(&run, tol);
            let short: f64 = less.windows(2).map(|w| dist(w[0], w[1])).sum::<f64>().max(1e-12);
            let (c, w) = match go {
                Go::Cut => (CUT, 1.4),
                Go::Plunge => (DIVE, 1.6),
                Go::Rapid => (AIR, 1.0),
            };
            let mut at = all;
            for q in less.windows(2) {
                at += dist(q[0], q[1]) * far / short;
                lines.push((line(back.at(q[0]), back.at(q[1]), c, w), at));
            }
            all += far;
            i = j + 1;
        }
    }
    Ok(Milled { plan, solid: s.clone(), back, lines, all })
}
fn carve(m: &Milled, upto: f64, stop: &AtomicBool) -> Result<Arc<Cut>, Error> {
    let c = m.plan.carve(&m.solid, 360, upto, stop);
    let (s, kind) = c.solid()?;
    let last = upto > 0.999;
    let paint = kind
        .iter()
        .map(|k| match k {
            1 => [150, 158, 172, 255],
            2 => [222, 62, 52, 255],
            // Was noch steht, zählt erst am Ende.
            3 if last => [238, 164, 56, 255],
            _ => [92, 164, 226, 255],
        })
        .collect();
    Ok(Arc::new(Cut { solid: Arc::new(s.moved(&m.back)), paint: Arc::new(paint), crash: c.crash.len(), gouge: c.gouge, rest: c.rest, gone: c.gone }))
}
/// Nummern gemerkter Flächen am Körper.
pub fn numbers(d: &CadDoc, on: BodyId, f: &[FaceRef]) -> Result<Vec<u32>, Error> {
    let st = d.design.state();
    f.iter().map(|f| st.face(f).and_then(|(b, i)| if st.bodies[b].id == on { Ok(i) } else { Err(Error::NoFace) })).collect()
}
pub fn study(s: &Arc<Solid>, w: &Study, p: &fem::Picks, material: usize, stop: &AtomicBool) -> Result<Report, Error> {
    w.run(s, p, &fem::STUFF[material.min(fem::STUFF.len() - 1)], stop)
}

impl CadDoc {
    /// Körper, um den es beim Fräsen oder Berechnen geht: der gemerkte, sonst der erste sichtbare.
    pub fn bench_body(&self, what: What) -> Option<BodyId> {
        let (w, st) = (&self.design.model.works, self.design.state());
        let on = if what == What::Mill { w.mill_on } else { w.study_on };
        on.filter(|b| st.bodies.iter().any(|x| x.id == *b)).or_else(|| st.bodies.iter().find(|b| !self.hidden(b.id) && !b.solid.is_open()).map(|b| b.id))
    }
    fn bench_stamp(&self, what: What, printer: &Setup) -> Option<Stamp> {
        let (w, st) = (&self.design.model.works, self.design.state());
        if what == What::Print {
            let v = self.here();
            let solids: Vec<_> = v.bodies.iter().filter(|b| !self.hidden(b.id) && !b.solid.is_open()).map(|b| b.solid.clone()).collect();
            return (!solids.is_empty()).then(|| Stamp { solids, set: Set::Print(Box::new(printer.clone())) });
        }
        let b = self.bench_body(what)?;
        let solids = vec![st.body(b).ok()?.solid.clone()];
        let set = if what == What::Mill { Set::Mill(Box::new(w.mill.clone())) } else { Set::Study(Box::new(w.study.clone()), self.look(b).map_or(0, |l| l.material)) };
        Some(Stamp { solids, set })
    }
    /// Beginnt eine Rechnung mit dem jetzigen Stand.
    pub fn bench_start(&mut self, ctx: &Context, printer: &Setup) {
        let Some(what) = self.bench.as_ref().map(|b| b.what) else { return };
        let Some(s) = self.bench_stamp(what, printer) else { return };
        let on = self.bench_body(what).unwrap_or_default();
        let get = |f: &[FaceRef]| numbers(self, on, f);
        let picks = match &s.set {
            Set::Mill(j) => j.ops.iter().map(|o| get(&o.faces)).collect::<Result<Vec<_>, _>>().map(|v| (v, fem::Picks::default())),
            Set::Study(w, _) => (|| {
                Ok((vec![], fem::Picks {
                    holds: w.holds.iter().map(|h| get(&h.faces)).collect::<Result<_, _>>()?,
                    loads: w.loads.iter().map(|h| get(&h.faces)).collect::<Result<_, _>>()?,
                    heat: w.heat.iter().map(|h| get(&h.faces)).collect::<Result<_, _>>()?,
                }))
            })(),
            Set::Print(_) => Ok(Default::default()),
        };
        let Some(b) = &mut self.bench else { return };
        b.begun = Some(s.clone());
        b.run.start(ctx, move |stop| {
            let (faces, picks) = picks?;
            Ok(match &s.set {
                Set::Mill(j) => Out::Mill(Arc::new(mill(&s.solids[0], j, &faces, stop)?)),
                Set::Print(p) => {
                    let job = p.slice(&s.solids.iter().map(|s| &**s).collect::<Vec<_>>(), stop)?;
                    Out::Print(Arc::new(Sliced { tops: job.tops(), job }))
                },
                Set::Study(w, m) => Out::Study(Arc::new(study(&s.solids[0], w, &picks, *m, stop)?)),
            })
        });
    }
    /// Holt fertige Ergebnisse ab und hält die Anzeige auf dem Stand.
    pub fn bench_tick(&mut self, ctx: &Context, printer: &Setup) {
        let Some(b) = &mut self.bench else { return };
        let what = b.what;
        if let Some(r) = b.run.poll() {
            let r = r.unwrap_or(Err(Error::Stopped));
            if let Some(s) = b.begun.clone() {
                if let Ok(Out::Print(j)) = &r {
                    b.layer = b.layer.min(j.job.layers.len().saturating_sub(1));
                }
                // Beim Umstellen bleibt der Blick auf dem Modell, damit sich Flächen wählen lassen.
                b.jump = what != What::Mill && r.is_ok();
                b.show |= b.jump;
                (b.out, b.cut, b.stale) = (Some((s, r)), None, true);
                (b.mode, b.phase) = (0, 1.0);
            }
        }
        if let Some(c) = b.cutting.poll() {
            (b.cut, b.stale) = (c, true);
        }
        if let Some(Out::Mill(m)) = b.result() {
            let (m, upto) = (m.clone(), b.upto);
            if b.show && !b.cutting.busy() && b.cut.as_ref().is_none_or(|c| c.0 != upto) {
                b.cutting.start(ctx, move |stop| (upto, carve(&m, upto, stop)));
            }
        }
        if let Some(s) = b.since {
            b.phase = ((ctx.input(|i| i.time) - s) * 3.0).cos();
            b.stale = true;
            ctx.request_repaint();
        }
        // Fräsbahnen kommen von selbst, der Rest auf Knopfdruck.
        if what == What::Mill && !ctx.egui_is_using_pointer() && !self.design.model.works.mill.ops.is_empty() {
            let now = self.bench_stamp(what, printer);
            if now.is_some() && self.bench.as_ref().is_some_and(|b| b.begun != now) {
                self.bench_start(ctx, printer);
            }
        }
        if self.bench.as_mut().is_some_and(|b| std::mem::take(&mut b.stale)) {
            let v = self.bench_draw();
            if let Some(b) = &mut self.bench {
                b.drawn = v;
            }
            self.flux += 1;
        }
    }
    /// Ein Ergebnis zeigt nur, was auch zum jetzigen Modell gehört.
    pub fn bench_touch(&mut self) {
        let same = |a: &Stamp, b: &Stamp| a.solids.len() == b.solids.len() && a.solids.iter().zip(&b.solids).all(|(a, b)| Arc::ptr_eq(a, b));
        let Some(what) = self.bench.as_ref().map(|b| b.what) else { return };
        let now = self.bench_stamp(what, &Setup::default());
        let Some(b) = &mut self.bench else { return };
        if b.out.as_ref().is_some_and(|o| now.as_ref().is_none_or(|n| !same(&o.0, n))) {
            (b.out, b.cut, b.stale, b.since) = (None, None, true, None);
        }
    }
    pub fn bench_close(&mut self) {
        if self.bench.take().is_some() {
            self.rev += 1;
        }
    }
    fn bench_draw(&self) -> Option<Drawn> {
        let b = self.bench.as_ref().filter(|b| b.show)?;
        let mut v = Drawn::default();
        // Gerechnet wird in der Lage der Schritte, gezeigt in der der Baugruppe.
        let place = self.bench_body(b.what).filter(|_| b.what != What::Print).map_or(Map::ONE, |b| self.map(b));
        let put = |l: &Line| Line { a: place.at(l.a), b: place.at(l.b), ..*l };
        match b.result()? {
            Out::Mill(m) => {
                let c = b.cut.as_ref()?.1.as_ref().ok()?;
                v.items.push(Item { paint: Some(c.paint.clone()), ..Item::new(Arc::new(c.solid.moved(&place)), [0.6; 3]) });
                if b.paths {
                    let end = m.all * b.upto;
                    v.lines.extend(m.lines.iter().take_while(|l| l.1 <= end + 1e-9).filter(|l| b.air || l.0.color != AIR).map(|l| put(&l.0)));
                }
                v.lines.extend(frame(&m.plan.stock, &m.back.then(&place), [0.5, 0.55, 0.62, 0.8]));
            }
            Out::Print(x) => {
                let j = &x.job;
                let back = j.map.back();
                let at = b.layer.min(j.layers.len().saturating_sub(1));
                let shade = |k: print::Kind, f: f32| {
                    let c = k.color().map(|c| f32::from(c) / 255.0 * f);
                    [c[0], c[1], c[2], 1.0]
                };
                if b.below {
                    // Darunter reichen die Außenwände, bei vielen Schichten nicht jede.
                    let count: usize = j.layers[..at].iter().flat_map(|l| &l.roads).filter(|r| matches!(r.kind, print::Kind::Outer | print::Kind::Support)).map(|r| r.pts.len()).sum();
                    let step = (count / 90_000 + 1).max(1);
                    let many = x.tops[..at].iter().map(Vec::len).sum::<usize>() / 60_000 + 1;
                    for (l, t) in j.layers[..at].iter().zip(&x.tops) {
                        v.lines.extend(t.iter().step_by(many).map(|w| line(back.at([w[0][0], w[0][1], l.z]), back.at([w[1][0], w[1][1], l.z]), shade(print::Kind::Solid, 0.75), 1.6)));
                    }
                    for l in j.layers[..at].iter().rev().step_by(step) {
                        for r in l.roads.iter().filter(|r| matches!(r.kind, print::Kind::Outer | print::Kind::Support)) {
                            v.lines.extend(r.pts.windows(2).map(|w| line(back.at([w[0][0], w[0][1], l.z]), back.at([w[1][0], w[1][1], l.z]), shade(r.kind, 0.62), 1.3)));
                        }
                    }
                }
                if let Some(l) = j.layers.get(at) {
                    for r in &l.roads {
                        v.lines.extend(r.pts.windows(2).map(|w| line(back.at([w[0][0], w[0][1], l.z]), back.at([w[1][0], w[1][1], l.z]), shade(r.kind, 1.0), 2.4)));
                    }
                }
            }
            Out::Study(r) => {
                let kind = self.design.model.works.study.kind;
                if let (fem::Kind::Save, Some((s, _))) = (kind, &r.lean) {
                    v.items.push(Item::new(Arc::new(s.moved(&place)), [0.36, 0.66, 0.5]));
                    return Some(v);
                }
                let f = match kind {
                    fem::Kind::Modes => &r.modes.get(b.mode)?.1,
                    fem::Kind::Heat => r.heat.as_ref()?,
                    _ if b.shade == Shade::Heat && r.heat.is_some() => r.heat.as_ref()?,
                    _ => r.load.as_ref()?,
                };
                let move_by = if kind == fem::Kind::Heat { None } else if kind == fem::Kind::Modes { Some(f) } else { r.load.as_ref() };
                let far = move_by.map_or(0.0, |f| f.shift.iter().map(|s| pixelflop_cad::math::len(*s)).fold(0.0, f64::max));
                let size = Bounds::of(r.skin.verts.iter().copied()).size().iter().fold(0.0f64, |a, b| a.max(*b));
                let k = if far > 0.0 { b.big * b.phase * size * 0.08 / far } else { 0.0 };
                let verts: Vec<V3> = match move_by {
                    Some(m) => r.skin.verts.iter().zip(&m.shift).map(|(p, s)| place.at(mad(*p, *s, k))).collect(),
                    None => r.skin.verts.iter().map(|p| place.at(*p)).collect(),
                };
                let own: Vec<f64> = if kind == fem::Kind::Modes || kind == fem::Kind::Load && b.shade == Shade::Shift { f.shift.iter().map(|s| pixelflop_cad::math::len(*s)).collect() } else { f.value.clone() };
                let [lo, hi] = scale(r, kind, b.shade, &own);
                let paint = r.skin.tris.iter().map(|t| ramp((t.iter().map(|i| own[*i as usize]).sum::<f64>() / 3.0 - lo) / (hi - lo).max(1e-30))).collect();
                v.items.push(Item { paint: Some(Arc::new(paint)), ..Item::new(sheet(verts, &r.skin.tris), [0.6; 3]) });
                // Umriss des unverformten Körpers
                if let Some(s) = b.out.as_ref().and_then(|o| o.0.solids.first()).filter(|_| k != 0.0) {
                    for e in s.edges() {
                        v.lines.extend(s.edge_pts(e).windows(2).map(|w| line(place.at(w[0]), place.at(w[1]), [0.5, 0.53, 0.6, 0.55], 1.0)));
                    }
                }
            }
        }
        Some(v)
    }
}
/// Bereich der Farben: Verschiebung und Spannung ab null, Temperatur zwischen ihren Grenzen.
fn scale(r: &Report, kind: fem::Kind, shade: Shade, own: &[f64]) -> [f64; 2] {
    match (kind, shade) {
        (fem::Kind::Heat, _) => r.range,
        (fem::Kind::Load, Shade::Heat) if r.heat.is_some() => r.range,
        (fem::Kind::Load, Shade::Stress) => [0.0, r.stress],
        _ => [0.0, own.iter().copied().fold(0.0, f64::max)],
    }
}

// ---- Bedienung ----

pub fn work_name(w: Work) -> &'static str {
    match w {
        Work::Face => t("Planfräsen", "Face Off"),
        Work::Rough => t("Schruppen", "Roughing"),
        Work::Pocket => t("Taschen", "Pockets"),
        Work::Outside => t("Außenkontur", "Outer Contour"),
        Work::Inside => t("Innenkontur", "Inner Contour"),
        Work::Drill => t("Bohren", "Drilling"),
        Work::Finish => t("Schlichten", "Finishing"),
    }
}
fn work_tip(w: Work) -> &'static str {
    match w {
        Work::Face => t("Oberseite des Rohteils eben fräsen", "Mill the top of the stock flat"),
        Work::Rough => t("Überflüssiges Schicht für Schicht abtragen", "Remove excess material layer by layer"),
        Work::Pocket => t("Ebene Böden mit ihren Wänden", "Flat floors with their walls"),
        Work::Outside => t("Außen um das Teil herum, auf Wunsch mit Haltestegen", "Around the outside of the part, with holding tabs if wanted"),
        Work::Inside => t("Durchbrüche am Rand entlang", "Along the edge of cut-outs"),
        Work::Drill => t("Runde Löcher bohren oder spiralförmig öffnen", "Drill round holes or open them in a spiral"),
        Work::Finish => t("Gewölbte Flächen in engen Zeilen", "Curved faces in narrow rows"),
    }
}
fn kind_name(k: cam::Kind) -> &'static str {
    match k {
        cam::Kind::Flat => t("Schaftfräser", "Flat End Mill"),
        cam::Kind::Ball => t("Kugelfräser", "Ball End Mill"),
        cam::Kind::Vee => t("Gravierstichel", "V-Bit"),
        cam::Kind::Drill => t("Bohrer", "Drill Bit"),
    }
}
fn tool_name(x: &Tool) -> String {
    format!("{} · {} {} mm", x.num, kind_name(x.kind), num(x.d))
}
pub fn note_text(n: Note) -> &'static str {
    match n {
        Note::Nothing => t("Hier ist nichts zu fräsen.", "There is nothing to mill here."),
        Note::Thick => t("Das Werkzeug ist für mindestens eine Stelle zu dick.", "The tool is too thick for at least one spot."),
        Note::Short => t("Die Schneide ist kürzer als die Tiefe.", "The cutting edge is shorter than the depth."),
        Note::Tool => t("Dieses Werkzeug passt nicht zum Arbeitsgang.", "This tool does not fit the operation."),
    }
}
pub fn road_name(k: print::Kind) -> &'static str {
    match k {
        print::Kind::Outer => t("Außenwand", "Outer Wall"),
        print::Kind::Inner => t("Innenwand", "Inner Wall"),
        print::Kind::Solid => t("Deckschicht", "Solid Layer"),
        print::Kind::Infill => t("Füllung", "Infill"),
        print::Kind::Support => t("Stütze", "Support"),
        print::Kind::Brim => t("Rand am Boden", "Brim"),
    }
}
fn fill_name(f: Fill) -> &'static str {
    match f {
        Fill::Lines => t("Linien", "Lines"),
        Fill::Grid => t("Gitter", "Grid"),
        Fill::Triangles => t("Dreiecke", "Triangles"),
        Fill::Gyroid => t("Wellen", "Gyroid"),
        Fill::Rings => t("Ringe", "Concentric"),
    }
}
/// Dauer in Stunden und Minuten.
pub fn span(seconds: f64) -> String {
    let m = (seconds / 60.0).ceil().max(1.0) as u64;
    if m < 60 { format!("{m} min") } else { format!("{} h {} min", m / 60, m % 60) }
}
/// Drei gültige Stellen.
fn short(v: f64) -> String {
    if v == 0.0 || !v.is_finite() {
        return if v == 0.0 { "0".into() } else { "∞".into() };
    }
    let n = (2 - v.abs().log10().floor() as i32).clamp(0, 6) as usize;
    let s = format!("{v:.n$}");
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
    if de() { s.replace('.', ",") } else { s }
}
fn faces_text(n: usize) -> String {
    if n == 1 { t("1 Fläche", "1 face").into() } else { t("{} Flächen", "{} faces").replace("{}", &n.to_string()) }
}
fn drag(ui: &mut Ui, v: &mut f64, r: std::ops::RangeInclusive<f64>, dec: usize, unit: &str) {
    let speed = if dec > 1 { 0.01 } else if dec == 1 { 0.1 } else { 1.0 };
    ui.add(DragValue::new(v).range(r).speed(speed).max_decimals(dec).suffix(if unit.is_empty() { String::new() } else { format!(" {unit}") }).update_while_editing(false));
}
fn whole(ui: &mut Ui, v: &mut u32, r: std::ops::RangeInclusive<u32>) {
    ui.add(DragValue::new(v).range(r).speed(0.1).update_while_editing(false));
}
fn fact(ui: &mut Ui, n: &str, v: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(n).color(tk().muted));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.add(Label::new(v).truncate()));
    });
}
fn tell(ui: &mut Ui, ok: bool, s: &str) {
    let k = tk();
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::splat(15.0), Sense::hover());
        icons::paint(ui.painter(), r, if ok { Icon::Check } else { Icon::Warn }, if ok { k.ok } else { k.danger });
        ui.add(Label::new(RichText::new(s).size(12.0)).wrap());
    });
}
fn fold(ui: &mut Ui, name: &str, f: impl FnOnce(&mut Ui)) {
    CollapsingHeader::new(RichText::new(name).font(semibold(11.5))).show_unindented(ui, f);
}
fn up_ui(ui: &mut Ui, id: &str, up: &mut u8) {
    let opts: Vec<(u8, &str)> = DIRS.iter().enumerate().map(|(i, n)| (i as u8, *n)).collect();
    field(ui, t("Oben ist", "Up is"), |ui| _ = choice(ui, id, up, &opts, 60.0));
}

impl App {
    pub fn bench_run(&mut self, c: CadCmd) {
        let Some(d) = self.mm() else { return };
        if d.bench.as_ref().is_some_and(|b| b.cmd(d) == c) {
            d.bench_close();
            return;
        }
        let what = match c {
            CadCmd::Mill => What::Mill,
            CadCmd::Slice => What::Print,
            _ => What::Study,
        };
        if d.bench_body(What::Mill).is_none() {
            self.toast(t("Dafür braucht es einen geschlossenen Körper.", "This needs a closed body."));
            return;
        }
        d.ground();
        let on = d.picked_bodies().first().copied().filter(|b| d.design.state().body(*b).is_ok_and(|b| !b.solid.is_open()));
        let kind = match c {
            CadCmd::Warm => fem::Kind::Heat,
            CadCmd::Tune => fem::Kind::Modes,
            CadCmd::Lighten => fem::Kind::Save,
            _ => fem::Kind::Load,
        };
        let old = d.design.model.works.clone();
        let mut w = old.clone();
        match what {
            What::Mill => w.mill_on = on.or(w.mill_on),
            What::Study => (w.study_on, w.study.kind) = (on.or(w.study_on), kind),
            What::Print => {}
        }
        if w != old {
            d.design.edit(c.name(), |m| m.works = w);
        }
        d.film_close();
        (d.probe, d.diff, d.check) = (None, None, None);
        d.bench = Some(Box::new(Bench::new(what)));
        d.touch();
        self.cad.unfold = Some(0);
    }
    pub fn bench_ui(&mut self, ui: &mut Ui) {
        let Some(d) = self.mm() else { return };
        let Some(what) = d.bench.as_ref().map(|b| b.what) else { return };
        let c = d.bench.as_ref().map_or(CadCmd::Mill, |b| b.cmd(d));
        // Platz für die Laufleiste
        ui.set_max_width(ui.available_width() - 8.0);
        let mut close = false;
        ui.horizontal(|ui| {
            ui.label(RichText::new(c.name()).font(semibold(14.5)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| close = icon_button(ui, Icon::Close, 22.0, false, t("Schließen", "Close")).clicked());
        });
        if close {
            d.bench_close();
            return;
        }
        match what {
            What::Mill => self.mill_ui(ui),
            What::Print => self.slice_ui(ui),
            What::Study => self.study_ui(ui),
        }
    }
    /// Wahl des Körpers, wenn es mehrere gibt.
    fn bench_body_ui(&mut self, ui: &mut Ui, what: What) {
        let Some(d) = self.mm() else { return };
        let Some(old) = d.bench_body(what) else { return };
        let list: Vec<(BodyId, String)> = d.design.state().bodies.iter().filter(|b| !b.solid.is_open()).map(|b| (b.id, d.body_name(b.id))).collect();
        let mut on = old;
        if list.len() > 1 {
            let opts: Vec<(BodyId, &str)> = list.iter().map(|l| (l.0, l.1.as_str())).collect();
            field(ui, t("Körper", "Body"), |ui| _ = choice(ui, "bench-body", &mut on, &opts, 112.0));
        }
        if on != old {
            d.design.tweak(t("Körper wählen", "Choose Body"), |m| if what == What::Mill { m.works.mill_on = Some(on) } else { m.works.study_on = Some(on) });
            d.touch();
        }
    }
    /// Gewählte Flächen des Körpers; meldet, was nicht passt.
    fn bench_faces(&mut self, what: What) -> Option<Vec<FaceRef>> {
        let d = self.m()?;
        let on = d.bench_body(what)?;
        let all: Vec<FaceRef> = d.sel.iter().filter(|p| matches!(p.0, Pick::Face(..))).filter_map(|p| if let Some(Held::Face(f)) = d.hold(p) { Some(f) } else { None }).collect();
        let own: Vec<FaceRef> = all.iter().filter(|f| f.body == on).copied().collect();
        if own.len() < all.len() {
            self.toast(t("Die Flächen gehören zu einem anderen Körper.", "The faces belong to another body."));
            return None;
        }
        Some(own)
    }
    fn bench_pick(&mut self, f: &[FaceRef]) {
        let Some(d) = self.mm() else { return };
        d.sel = f.iter().filter_map(|f| d.release(&Held::Face(*f))).map(|p| (p, [0.0; 3])).collect();
        if let Some(b) = &mut d.bench {
            (b.show, b.stale) = (false, true);
        }
        d.rev += 1;
    }
    /// Knopf zum Rechnen, Fortschritt und Fehler. Liefert, ob ein gültiges Ergebnis da ist.
    fn bench_go(&mut self, ui: &mut Ui, able: bool) -> bool {
        let printer = self.set.printer.clone();
        let Some(d) = self.mm() else { return false };
        let Some(what) = d.bench.as_ref().map(|b| b.what) else { return false };
        let now = d.bench_stamp(what, &printer);
        let Some(b) = &mut d.bench else { return false };
        let fresh = b.out.as_ref().is_some_and(|o| Some(&o.0) == now.as_ref());
        ui.add_space(6.0);
        let mut go = false;
        if b.run.busy() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(t("Wird berechnet …", "Calculating…"));
                if ui.button(t("Abbrechen", "Cancel")).clicked() {
                    b.run = Job::new();
                }
            });
        } else if what != What::Mill {
            ui.add_enabled_ui(able && !fresh, |ui| go = primary(ui, t("Jetzt berechnen", "Calculate Now")).clicked());
            if b.out.is_some() && !fresh {
                hint(ui, t("Die Angaben haben sich geändert. Das Ergebnis gehört noch zum alten Stand.", "The settings have changed. The result still belongs to the old state."));
            }
        }
        let bad = b.out.as_ref().and_then(|o| o.1.as_ref().err()).map(|e| msg(e.message(de())));
        if let Some(e) = bad {
            tell(ui, false, &e);
        }
        let ok = b.result().is_some();
        if std::mem::take(&mut b.jump) {
            ui.scroll_to_cursor(Some(Align::TOP));
        }
        if ok {
            let mut show = b.show;
            if crate::widgets::tick(ui, &mut show, t("Ergebnis zeigen", "Show result")).changed() {
                (b.show, b.stale) = (show, true);
            }
        }
        if go {
            d.bench_start(ui.ctx(), &printer);
        }
        ok
    }
    fn bench_save(&mut self, text: &str, what: &str, ext: &'static str) {
        let Some(d) = self.m() else { return };
        let name = format!("{}.{ext}", clean_name(&format!("{} {what}", cad_stem(&d.title))));
        let Some(p) = self.picker().set_title(t("G-Code sichern", "Save G-Code")).add_filter(ext.to_uppercase(), &[ext]).set_file_name(name).save_file() else { return };
        let p = with_ext(p, ext);
        match write_atomic(&p, text.as_bytes()) {
            Ok(()) => self.toast(format!("{} {}", t("Exportiert:", "Exported:"), file_name(&p))),
            Err(e) => self.error(msg(e.message(de()))),
        }
    }

    // ---- Fräsen ----

    fn mill_ui(&mut self, ui: &mut Ui) {
        self.bench_body_ui(ui, What::Mill);
        let faces = self.m().map_or(0, |d| d.sel.iter().filter(|p| matches!(p.0, Pick::Face(..))).count());
        let Some(d) = self.mm() else { return };
        let old = d.design.model.works.mill.clone();
        let mut j = old.clone();
        let notes: Vec<(usize, Note)> = match d.bench.as_ref().and_then(|b| b.result()) {
            Some(Out::Mill(m)) => m.plan.notes.clone(),
            _ => vec![],
        };
        fold(ui, t("Rohteil und Nullpunkt", "Stock and Zero Point"), |ui| {
            up_ui(ui, "mill-up", &mut j.up);
            field(ui, t("Zugabe seitlich", "Extra at sides"), |ui| drag(ui, &mut j.stock[0], 0.0..=200.0, 1, "mm"));
            field(ui, t("Zugabe oben", "Extra on top"), |ui| drag(ui, &mut j.stock[1], 0.0..=200.0, 1, "mm"));
            field(ui, t("Zugabe unten", "Extra below"), |ui| drag(ui, &mut j.stock[2], 0.0..=200.0, 1, "mm"));
            field(ui, t("Nullpunkt", "Zero point"), |ui| _ = choice(ui, "mill-zero", &mut j.zero, &[(Zero::Corner, t("Ecke vorn links", "Front left corner")), (Zero::Center, t("Mitte", "Center")), (Zero::Model, t("wie im Modell", "as in the model"))], 112.0));
            crate::widgets::tick(ui, &mut j.bed, t("z = 0 unten statt oben", "z = 0 at the bottom instead of the top"));
            field(ui, t("Sicherheitshöhe", "Safe height"), |ui| drag(ui, &mut j.safe, 0.5..=100.0, 1, "mm"));
            crate::widgets::tick(ui, &mut j.climb, t("Gleichlauf", "Climb milling"));
            crate::widgets::tick(ui, &mut j.coolant, t("Kühlung einschalten", "Turn on coolant"));
        });
        fold(ui, t("Werkzeugtabelle", "Tool Table"), |ui| tools_ui(ui, &mut j));
        section(ui, t("Arbeitsgänge", "Operations"));
        let (mut gone, mut swap, mut pick, mut take) = (None, None, None, None);
        let names: Vec<(u32, String)> = j.tools.iter().map(|x| (x.num, tool_name(x))).collect();
        let opts: Vec<(u32, &str)> = names.iter().map(|n| (n.0, n.1.as_str())).collect();
        let count = j.ops.len();
        for (i, o) in j.ops.iter_mut().enumerate() {
            ui.push_id(("op", i), |ui| {
                ui.horizontal(|ui| {
                    crate::widgets::tick(ui, &mut o.on, "").on_hover_text(t("Mitrechnen", "Include"));
                    ui.label(RichText::new(work_name(o.work)).font(semibold(12.5))).on_hover_text(work_tip(o.work));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_button(ui, Icon::Trash, 20.0, false, t("Löschen", "Delete")).clicked() {
                            gone = Some(i);
                        }
                        ui.add_enabled_ui(i > 0, |ui| {
                            if icon_button(ui, Icon::Up, 20.0, false, t("Nach oben", "Move up")).clicked() {
                                swap = Some(i);
                            }
                        });
                    });
                });
                if !o.on {
                    return;
                }
                field(ui, t("Werkzeug", "Tool"), |ui| _ = choice(ui, "op-tool", &mut o.tool, &opts, 112.0));
                if !matches!(o.work, Work::Face | Work::Drill) {
                    field(ui, t("Aufmaß", "Leave"), |ui| drag(ui, &mut o.leave, 0.0..=20.0, 2, "mm"));
                }
                if matches!(o.work, Work::Outside | Work::Inside) {
                    field(ui, t("Haltestege", "Tabs"), |ui| {
                        whole(ui, &mut o.tabs, 0..=40);
                        if o.tabs > 0 {
                            drag(ui, &mut o.tab[0], 0.5..=50.0, 1, "");
                            ui.label("×");
                            drag(ui, &mut o.tab[1], 0.1..=50.0, 1, "mm");
                        }
                    });
                }
                if matches!(o.work, Work::Finish | Work::Face) {
                    field(ui, t("Zeilenrichtung", "Row direction"), |ui| drag(ui, &mut o.angle, -180.0..=180.0, 0, "°"));
                }
                if o.work == Work::Drill {
                    field(ui, t("Ausspanen alle", "Peck every"), |ui| drag(ui, &mut o.peck, 0.0..=50.0, 1, "mm"));
                }
                if !matches!(o.work, Work::Face | Work::Rough) {
                    ui.horizontal(|ui| {
                        let n = o.faces.len();
                        if n == 0 {
                            ui.label(RichText::new(t("Alle passenden Flächen", "All matching faces")).size(12.0).color(tk().muted));
                        } else if ui.link(faces_text(n)).clicked() {
                            pick = Some(o.faces.clone());
                        }
                        if faces > 0 && ui.small_button(t("Auswahl übernehmen", "Use selection")).clicked() {
                            take = Some(i);
                        }
                        if n > 0 && ui.small_button(t("Alle", "All")).clicked() {
                            o.faces.clear();
                        }
                    });
                }
                notes.iter().filter(|n| n.0 == i).for_each(|n| tell(ui, false, note_text(n.1)));
                ui.add_space(3.0);
            });
        }
        if let Some(i) = gone {
            j.ops.remove(i);
        }
        if let Some(i) = swap {
            j.ops.swap(i, i - 1);
        }
        if count == 0 {
            hint(ui, t("Arbeitsgänge laufen von oben nach unten. „Vorschlag“ legt passende an.", "Operations run from top to bottom. “Suggest” adds matching ones."));
        }
        ui.horizontal(|ui| {
            ui.menu_button(t("Hinzufügen", "Add"), |ui| {
                for w in Work::ALL {
                    if ui.button(work_name(w)).on_hover_text(work_tip(w)).clicked() {
                        j.ops.push(op_for(w, &j.tools));
                        ui.close();
                    }
                }
            });
            if count == 0 && ui.button(t("Vorschlag", "Suggest")).clicked() {
                j.ops = [Work::Face, Work::Rough, Work::Pocket, Work::Drill, Work::Inside, Work::Outside].map(|w| op_for(w, &j.tools)).to_vec();
            }
        });
        if j != old {
            let j = j.clone();
            d.design.tweak(t("Fräsen", "Mill"), |m| m.works.mill = j);
            d.touch();
        }
        if let Some(i) = take {
            if let Some(f) = self.bench_faces(What::Mill).filter(|f| !f.is_empty()) {
                if let Some(d) = self.mm() {
                    d.design.edit(t("Fräsen", "Mill"), |m| if let Some(o) = m.works.mill.ops.get_mut(i) { o.faces = f });
                    d.sel.clear();
                    d.touch();
                }
            }
        }
        if let Some(f) = pick {
            self.bench_pick(&f);
        }
        if count == 0 || !self.bench_go(ui, true) {
            return;
        }
        let Some(b) = self.mm().and_then(|d| d.bench.as_mut()) else { return };
        let Some(Out::Mill(m)) = b.result().cloned() else { return };
        let mut p = b.upto * 100.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().slider_width = (ui.available_width() - 70.0).max(60.0);
            let x = ui.add(Slider::new(&mut p, 0.0..=100.0).suffix(" %").max_decimals(0));
            x.widget_info(|| WidgetInfo::slider(true, p, t("Fortschritt", "Progress")));
            if x.changed() {
                (b.upto, b.show, b.stale) = (p / 100.0, true, true);
            }
        });
        ui.horizontal(|ui| {
            b.stale |= crate::widgets::tick(ui, &mut b.paths, t("Bahnen", "Paths")).changed();
            b.stale |= crate::widgets::tick(ui, &mut b.air, t("Eilgänge", "Rapid moves")).changed();
        });
        let minutes: f64 = m.plan.paths.iter().map(cam::Path::minutes).sum();
        let size = m.plan.stock.size();
        fact(ui, t("Rohteil", "Stock"), &format!("{} × {} × {} mm", short(size[0]), short(size[1]), short(size[2])));
        fact(ui, t("Laufzeit etwa", "Run time about"), &span(minutes * 60.0));
        if let Some((at, Ok(c))) = &b.cut {
            fact(ui, t("Abgetragen", "Removed"), &format!("{} cm³", short(c.gone / 1000.0)));
            if c.crash > 0 {
                tell(ui, false, t("Ein Eilgang führt durch Material.", "A rapid move runs through material."));
            }
            if c.gouge > 1.0 {
                tell(ui, false, &format!("{} {} mm²", t("Zu tief gefräst (rot):", "Cut too deep (red):"), short(c.gouge)));
            }
            if *at > 0.999 && c.rest > 1.0 {
                tell(ui, false, &format!("{} {} mm²", t("Hier steht noch Material (orange):", "Material is left here (orange):"), short(c.rest)));
            }
            if *at > 0.999 && c.crash == 0 && c.gouge <= 1.0 && c.rest <= 1.0 {
                tell(ui, true, t("Das Teil ist fertig gefräst.", "The part is fully milled."));
            }
        }
        let old = j.post;
        let opts: Vec<(Post, &str)> = Post::ALL.iter().map(|p| (p.0, p.1)).collect();
        field(ui, t("Steuerung", "Controller"), |ui| _ = choice(ui, "mill-post", &mut j.post, &opts, 112.0));
        let save = !m.plan.paths.is_empty() && crate::widgets::primary(ui, t("G-Code sichern …", "Save G-Code…")).clicked();
        hint(ui, t("Vor dem ersten Lauf in der Steuerung prüfen und ohne Material probefahren.", "Check it in the controller and do a dry run without material first."));
        if j.post != old {
            if let Some(d) = self.mm() {
                d.design.tweak(t("Fräsen", "Mill"), |x| x.works.mill.post = j.post);
                d.touch();
            }
        }
        if save {
            let title = self.m().map_or_else(String::new, |d| cad_stem(&d.title));
            let text = gcode::mill(&j, &m.plan, &title, &|i| j.ops.get(i).map_or("", |o| work_name(o.work)).to_string());
            self.bench_save(&text, t("Fräsen", "Mill"), j.post.ext());
        }
    }

    // ---- Drucken ----

    fn slice_ui(&mut self, ui: &mut Ui) {
        let mut s = self.set.printer.clone();
        let simple = self.set.simple;
        let k = tk();
        let mut sizes: Vec<([f64; 3], String)> = [[180.0; 3], [220.0, 220.0, 250.0], [250.0, 210.0, 210.0], [256.0; 3], [300.0, 300.0, 400.0]].into_iter().map(|b: [f64; 3]| (b, format!("{} × {} × {}", b[0], b[1], b[2]))).collect();
        if !sizes.iter().any(|x| x.0 == s.bed) {
            sizes.push((s.bed, format!("{} × {} × {}", num(s.bed[0]), num(s.bed[1]), num(s.bed[2]))));
        }
        let opts: Vec<([f64; 3], &str)> = sizes.iter().map(|x| (x.0, x.1.as_str())).collect();
        field(ui, &format!("{} (mm)", t("Bauraum", "Build volume")), |ui| _ = choice(ui, "bed", &mut s.bed, &opts, 112.0));
        // Übliche Werte je Filament: Düse, Bett, Lüfter
        let stuff = [("PLA", [210.0, 60.0, 100.0]), ("PETG", [240.0, 80.0, 40.0]), ("ABS / ASA", [250.0, 100.0, 15.0]), ("TPU", [225.0, 50.0, 60.0])];
        let own = [s.temp, s.bed_temp, s.fan];
        let mut now = stuff.iter().position(|x| x.1 == own).unwrap_or(4);
        let mut opts: Vec<(usize, &str)> = stuff.iter().enumerate().map(|(i, x)| (i, x.0)).collect();
        if now == 4 {
            opts.push((4, t("Eigene Werte", "Custom")));
        }
        field(ui, t("Filament", "Filament"), |ui| {
            if choice(ui, "stuff", &mut now, &opts, 112.0) && now < 4 {
                [s.temp, s.bed_temp, s.fan] = stuff[now].1;
            }
        });
        field(ui, t("Schichthöhe", "Layer height"), |ui| drag(ui, &mut s.layer, 0.04..=1.2, 2, "mm"));
        field(ui, t("Füllung", "Infill"), |ui| {
            drag(ui, &mut s.infill, 0.0..=100.0, 0, "%");
            _ = choice(ui, "fill", &mut s.fill, &Fill::ALL.map(|f| (f, fill_name(f))), 70.0);
        });
        crate::widgets::tick(ui, &mut s.support, t("Stützen unter Überhängen", "Supports under overhangs"));
        ui.horizontal(|ui| {
            let mut on = s.brim > 0.0;
            if crate::widgets::tick(ui, &mut on, t("Rand gegen Ablösen", "Brim against warping")).changed() {
                s.brim = if on { 5.0 } else { 0.0 };
            }
        });
        if !simple {
            fold(ui, t("Wände und Decken", "Walls and Tops"), |ui| {
                field(ui, t("Wandlinien", "Wall lines"), |ui| whole(ui, &mut s.walls, 1..=50));
                field(ui, t("Schichten oben", "Top layers"), |ui| whole(ui, &mut s.top, 0..=100));
                field(ui, t("Schichten unten", "Bottom layers"), |ui| whole(ui, &mut s.bottom, 0..=100));
                field(ui, t("Naht", "Seam"), |ui| _ = choice(ui, "seam", &mut s.seam, &[(Seam::Back, t("hinten", "at the back")), (Seam::Near, t("am nächsten Punkt", "nearest point")), (Seam::Corner, t("in Ecken", "in corners"))], 112.0));
                crate::widgets::tick(ui, &mut s.vase, t("Vase: eine Wand ohne Naht", "Vase: one wall without a seam"));
            });
            fold(ui, t("Stützen und Rand", "Supports and Brim"), |ui| {
                field(ui, t("Stützen ab", "Support from"), |ui| drag(ui, &mut s.limit, 10.0..=89.0, 0, "°"));
                field(ui, t("Dichte", "Density"), |ui| drag(ui, &mut s.dense, 5.0..=60.0, 0, "%"));
                field(ui, t("Freie Schichten", "Gap layers"), |ui| whole(ui, &mut s.gap, 0..=10));
                field(ui, t("Abstand", "Offset"), |ui| drag(ui, &mut s.aside, 0.0..=5.0, 2, "mm"));
                field(ui, t("Randbreite", "Brim width"), |ui| drag(ui, &mut s.brim, 0.0..=30.0, 1, "mm"));
                field(ui, t("Vorlauf-Runden", "Skirt loops"), |ui| whole(ui, &mut s.skirt, 0..=20));
            });
            fold(ui, t("Temperatur und Kühlung", "Temperature and Cooling"), |ui| {
                field(ui, t("Düse", "Nozzle"), |ui| drag(ui, &mut s.temp, 150.0..=450.0, 0, "°C"));
                field(ui, t("Druckbett", "Print bed"), |ui| drag(ui, &mut s.bed_temp, 0.0..=200.0, 0, "°C"));
                field(ui, t("Lüfter", "Fan"), |ui| drag(ui, &mut s.fan, 0.0..=100.0, 0, "%"));
                field(ui, t("Zeit je Schicht", "Time per layer"), |ui| drag(ui, &mut s.cool, 0.0..=120.0, 0, "s"));
            });
            fold(ui, t("Geschwindigkeit", "Speed"), |ui| {
                for (i, n) in [t("Außenwand", "Outer Wall"), t("Innenwand", "Inner Wall"), t("Füllung", "Infill"), t("Leerweg", "Travel"), t("Erste Schicht", "First layer")].into_iter().enumerate() {
                    field(ui, n, |ui| drag(ui, &mut s.speed[i], 1.0..=1000.0, 0, "mm/s"));
                }
                field(ui, t("Beschleunigung", "Acceleration"), |ui| drag(ui, &mut s.accel, 50.0..=50_000.0, 0, "mm/s²"));
            });
            fold(ui, t("Drucker", "Printer"), |ui| {
                up_ui(ui, "print-up", &mut s.up);
                field(ui, t("Bauraum", "Build volume"), |ui| s.bed.iter_mut().zip(["", "", "mm"]).for_each(|(v, u)| drag(ui, v, 20.0..=3000.0, 0, u)));
                crate::widgets::tick(ui, &mut s.round, t("Rundes Druckbett", "Round print bed"));
                field(ui, t("Düsenweite", "Nozzle size"), |ui| {
                    let was = s.nozzle;
                    drag(ui, &mut s.nozzle, 0.1..=2.0, 2, "mm");
                    if s.nozzle != was {
                        s.width = (s.nozzle * 1.125 * 100.0).round() / 100.0;
                    }
                });
                field(ui, t("Bahnbreite", "Line width"), |ui| drag(ui, &mut s.width, 0.1..=3.0, 2, "mm"));
                field(ui, t("Erste Schicht", "First layer"), |ui| drag(ui, &mut s.first, 0.05..=1.2, 2, "mm"));
                field(ui, t("Filamentdicke", "Filament size"), |ui| drag(ui, &mut s.filament, 1.0..=4.0, 2, "mm"));
                field(ui, t("Fluss", "Flow"), |ui| drag(ui, &mut s.flow, 0.5..=1.5, 2, ""));
                field(ui, t("Rückzug", "Retraction"), |ui| {
                    drag(ui, &mut s.retract, 0.0..=12.0, 1, "mm");
                    drag(ui, &mut s.retract_speed, 5.0..=120.0, 0, "mm/s");
                });
                field(ui, t("Anheben", "Lift"), |ui| drag(ui, &mut s.hop, 0.0..=5.0, 1, "mm"));
                field(ui, t("Firmware", "Firmware"), |ui| _ = choice(ui, "flavor", &mut s.flavor, &[(Flavor::Marlin, "Marlin"), (Flavor::Klipper, "Klipper"), (Flavor::RepRap, "RepRapFirmware")], 112.0));
                for (n, v) in [(t("Zeilen am Anfang", "Lines at the start"), &mut s.start), (t("Zeilen am Ende", "Lines at the end"), &mut s.end)] {
                    ui.label(RichText::new(n).color(k.muted));
                    ui.add(TextEdit::multiline(v).font(TextStyle::Monospace).desired_rows(2).desired_width(f32::INFINITY).hint_text(t("Leer nimmt die üblichen Zeilen. {temp} und {bed} werden ersetzt.", "Empty uses the usual lines. {temp} and {bed} are replaced.")));
                }
            });
        }
        if s != self.set.printer {
            self.set.printer = s.clone();
            self.set.save();
        }
        if !self.bench_go(ui, true) {
            return;
        }
        let Some(b) = self.mm().and_then(|d| d.bench.as_mut()) else { return };
        let Some((made, Ok(Out::Print(x)))) = b.out.clone() else { return };
        let j = &x.job;
        let n = j.layers.len();
        let mut at = b.layer.min(n.saturating_sub(1)) + 1;
        ui.horizontal(|ui| {
            ui.spacing_mut().slider_width = (ui.available_width() - 60.0).max(60.0);
            let x = ui.add(Slider::new(&mut at, 1..=n.max(1)));
            x.widget_info(|| WidgetInfo::slider(true, at as f64, t("Schicht", "Layer")));
            if x.changed() {
                (b.layer, b.show, b.stale) = (at - 1, true, true);
            }
        });
        if let Some(l) = j.layers.get(at - 1) {
            hint(ui, &format!("{} · z = {} mm · {} s", t("Schicht {} von {}", "Layer {} of {}").replacen("{}", &at.to_string(), 1).replacen("{}", &n.to_string(), 1), num((l.z * 1000.0).round() / 1000.0), l.seconds.round()));
        }
        b.stale |= crate::widgets::tick(ui, &mut b.below, t("Schichten darunter zeigen", "Show layers below")).changed();
        ui.horizontal_wrapped(|ui| {
            for x in print::Kind::ALL.iter().filter(|x| j.layers.iter().any(|l| l.roads.iter().any(|r| r.kind == **x))) {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(11.0), Sense::hover());
                let c = x.color();
                ui.painter().rect_filled(r, 2.0, Color32::from_rgb(c[0], c[1], c[2]));
                ui.label(RichText::new(road_name(*x)).size(11.5));
            }
        });
        let Set::Print(set) = &made.set else { return };
        let dense = [1.24, 1.27, 1.05, 1.21][stuff.iter().position(|x| x.1 == [set.temp, set.bed_temp, set.fan]).unwrap_or(0)];
        fact(ui, t("Druckzeit etwa", "Print time about"), &span(j.seconds));
        fact(ui, t("Filament", "Filament"), &format!("{} m · {} g", short(j.length / 1000.0), short(j.volume * dense)));
        if j.waste > 0.01 {
            fact(ui, t("davon Stützen und Rand", "of which supports and brim"), &format!("{} %", short(j.waste / j.volume.max(1e-9) * 100.0)));
        }
        if j.large {
            tell(ui, false, t("Zu groß für den Bauraum", "Too large for the build volume"));
        }
        let mut go = false;
        ui.add_enabled_ui(!j.large, |ui| go = primary(ui, t("Druckdatei sichern …", "Save Print File…")).clicked());
        if go {
            let title = self.m().map_or_else(String::new, |d| cad_stem(&d.title));
            let text = set.gcode(j, &title);
            self.bench_save(&text, "", "gcode");
        }
    }

    // ---- Berechnen ----

    fn study_ui(&mut self, ui: &mut Ui) {
        self.bench_body_ui(ui, What::Study);
        let Some(d) = self.mm() else { return };
        let Some(on) = d.bench_body(What::Study) else { return };
        let picked = d.sel.iter().filter(|p| matches!(p.0, Pick::Face(..))).count();
        let old = d.design.model.works.study.clone();
        let mut s = old.clone();
        let was = d.look(on).map_or(0, |l| l.material).min(MATERIALS.len() - 1);
        let mut mat = was;
        let opts: Vec<(usize, &str)> = MATERIALS.iter().enumerate().map(|(i, m)| (i, loc(if de() { m.0 } else { m.1 }))).collect();
        field(ui, t("Werkstoff", "Material"), |ui| _ = choice(ui, "study-mat", &mut mat, &opts, 112.0));
        if mat != was {
            d.design.edit(t("Werkstoff", "Material"), |m| m.look_mut(on).dress(mat));
            d.touch();
        }
        let (mut pick, mut gone, mut add_to) = (None, None, None);
        let head = |ui: &mut Ui, name: &str, group: u8, i: usize, faces: &[FaceRef], pick: &mut Option<Vec<FaceRef>>, gone: &mut Option<(u8, usize)>, all: &str| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(name).font(semibold(12.0)));
                if faces.is_empty() {
                    ui.label(RichText::new(all).size(12.0).color(tk().muted));
                } else if ui.link(faces_text(faces.len())).clicked() {
                    *pick = Some(faces.to_vec());
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_button(ui, Icon::Trash, 20.0, false, t("Löschen", "Delete")).clicked() {
                        *gone = Some((group, i));
                    }
                });
            });
        };
        let heat = s.kind == fem::Kind::Heat;
        let force = matches!(s.kind, fem::Kind::Load | fem::Kind::Save);
        if !heat {
            section(ui, t("Halterungen", "Supports"));
            if s.holds.is_empty() {
                hint(ui, if s.kind == fem::Kind::Modes { t("Ohne Halterung schwingt das Teil frei in der Luft.", "Without a support the part vibrates freely in the air.") } else { t("Wo ist das Teil befestigt? Flächen anklicken und hier übernehmen.", "Where is the part fixed? Click faces and add them here.") });
            }
            for (i, h) in s.holds.iter_mut().enumerate() {
                ui.push_id(("hold", i), |ui| {
                    head(ui, t("Fest", "Fixed"), 0, i, &h.faces, &mut pick, &mut gone, "");
                    ui.horizontal(|ui| {
                        for (a, n) in ["X", "Y", "Z"].into_iter().enumerate() {
                            crate::widgets::tick(ui, &mut h.axes[a], n);
                        }
                    });
                });
            }
            ui.add_enabled_ui(picked > 0, |ui| {
                if ui.button(t("Gewählte Flächen halten", "Fix Selected Faces")).clicked() {
                    add_to = Some(0u8);
                }
            });
        }
        if force {
            section(ui, t("Kräfte", "Forces"));
            for (i, l) in s.loads.iter_mut().enumerate() {
                ui.push_id(("load", i), |ui| {
                    head(ui, t("Last", "Load"), 1, i, &l.faces, &mut pick, &mut gone, "");
                    let mut k = match l.push {
                        Push::Force(_) => 0,
                        Push::Press(_) => 1,
                        Push::Turn(_) => 2,
                    };
                    ui.horizontal(|ui| {
                        if choice(ui, "push", &mut k, &[(0, t("Kraft", "Force")), (1, t("Druck", "Pressure")), (2, t("Drehmoment", "Torque"))], 92.0) {
                            l.push = [Push::Force([0.0, 0.0, -100.0]), Push::Press(0.1), Push::Turn([0.0, 0.0, 1.0])][k];
                        }
                        match &mut l.push {
                            Push::Press(p) => drag(ui, p, -1000.0..=1000.0, 2, "MPa"),
                            _ => _ = ui.label(RichText::new(["N", "", "N·m"][k]).color(tk().muted)),
                        }
                    });
                    if let Push::Force(v) | Push::Turn(v) = &mut l.push {
                        ui.horizontal(|ui| {
                            for (a, n) in ["X", "Y", "Z"].into_iter().enumerate() {
                                ui.label(n);
                                drag(ui, &mut v[a], -1e7..=1e7, 1, "");
                            }
                        });
                    }
                });
            }
            ui.add_enabled_ui(picked > 0, |ui| {
                if ui.button(t("Gewählte Flächen belasten", "Load Selected Faces")).clicked() {
                    add_to = Some(1);
                }
            });
            let mut g = s.gravity != [0.0; 3];
            if crate::widgets::tick(ui, &mut g, t("Eigengewicht", "Own weight")).changed() {
                s.gravity = if g { [0.0, 0.0, -9.81] } else { [0.0; 3] };
            }
        }
        if heat || s.kind == fem::Kind::Load && !s.heat.is_empty() {
            section(ui, t("Wärme", "Heat"));
            for (i, h) in s.heat.iter_mut().enumerate() {
                ui.push_id(("heat", i), |ui| {
                    let all = if matches!(h.warm, Warm::Power(_)) { t("ganzer Körper", "whole body") } else { t("rundum", "all around") };
                    head(ui, t("Quelle", "Source"), 2, i, &h.faces, &mut pick, &mut gone, all);
                    let mut k = match h.warm {
                        Warm::At(_) => 0,
                        Warm::Power(_) => 1,
                        Warm::Air(..) => 2,
                    };
                    ui.horizontal(|ui| {
                        if choice(ui, "warm", &mut k, &[(0, t("Temperatur", "Temperature")), (1, t("Leistung", "Power")), (2, t("Luft", "Air"))], 92.0) {
                            h.warm = [Warm::At(60.0), Warm::Power(5.0), Warm::Air(10.0, 20.0)][k];
                        }
                        match &mut h.warm {
                            Warm::At(v) => drag(ui, v, -273.0..=5000.0, 1, "°C"),
                            Warm::Power(v) => drag(ui, v, -1e6..=1e6, 2, "W"),
                            Warm::Air(a, v) => {
                                drag(ui, v, -273.0..=5000.0, 1, "°C");
                                drag(ui, a, 0.1..=100_000.0, 1, "W/m²K");
                            }
                        }
                    });
                    if matches!(h.warm, Warm::Air(..)) {
                        hint(ui, t("Zweiter Wert: Übergang in W/(m²·K), ruhige Luft etwa 10, Gebläse 50, Wasser 1000", "Second value: transfer in W/(m²·K), still air about 10, fan 50, water 1000"));
                    }
                });
            }
            ui.horizontal_wrapped(|ui| {
                ui.add_enabled_ui(picked > 0, |ui| {
                    if ui.button(t("Gewählte Flächen erwärmen", "Heat Selected Faces")).clicked() {
                        add_to = Some(2);
                    }
                });
                if ui.button(t("Luft rundum", "Air All Around")).clicked() {
                    s.heat.push(Heat { faces: vec![], warm: Warm::Air(10.0, 20.0) });
                }
            });
            if !heat {
                crate::widgets::tick(ui, &mut s.grow, t("Wärmedehnung mitrechnen", "Include thermal expansion"));
            }
        }
        if s.kind == fem::Kind::Save {
            section(ui, t("Material sparen", "Save Material"));
            let mut v = s.keep * 100.0;
            field(ui, t("Material behalten", "Material to keep"), |ui| drag(ui, &mut v, 5.0..=95.0, 0, "%"));
            s.keep = v / 100.0;
            field(ui, t("Kleinster Steg", "Smallest rib"), |ui| drag(ui, &mut s.rib, 0.0..=100.0, 1, "mm"));
            hint(ui, t("0 wählt die Stegbreite selbst. Gehaltene und belastete Flächen bleiben stehen.", "0 chooses the rib width automatically. Fixed and loaded faces are kept."));
        }
        if s.kind == fem::Kind::Modes {
            field(ui, t("Anzahl", "Quantity"), |ui| {
                let mut n = s.modes as u32;
                whole(ui, &mut n, 1..=20);
                s.modes = n as usize;
            });
        }
        let quick = matches!(s.kind, fem::Kind::Modes | fem::Kind::Save);
        let own = format!("{} {}", s.cells, t("Quader", "blocks"));
        let mut fine = vec![(8000, t("grob", "coarse")), (40_000, t("mittel", "medium")), (200_000, t("fein", "fine"))];
        // Skripte dürfen jede Zahl wählen.
        if !fine.iter().any(|f| f.0 == s.cells) {
            fine.push((s.cells, &own));
        }
        field(ui, t("Genauigkeit", "Accuracy"), |ui| _ = choice(ui, "cells", &mut s.cells, &fine, 112.0));
        if quick && s.cells > 8000 {
            hint(ui, t("Das kann einige Minuten dauern. „Grob“ reicht oft für einen ersten Eindruck.", "This can take several minutes. “Coarse” is often enough for a first impression."));
        }
        match gone {
            Some((0, i)) => _ = s.holds.remove(i),
            Some((1, i)) => _ = s.loads.remove(i),
            Some((_, i)) => _ = s.heat.remove(i),
            None => {}
        }
        if let Some(g) = add_to {
            if let Some(faces) = self.bench_faces(What::Study).filter(|f| !f.is_empty()) {
                let push = self.m().map_or([0.0, 0.0, -100.0], |d| into(d, &faces));
                match g {
                    0 => s.holds.push(Hold { faces, axes: [true; 3] }),
                    1 => s.loads.push(Load { faces, push: Push::Force(push) }),
                    _ => s.heat.push(Heat { faces, warm: Warm::At(60.0) }),
                }
                if let Some(d) = self.mm() {
                    d.sel.clear();
                }
            }
        }
        let Some(d) = self.mm() else { return };
        if s != old {
            let n = s.clone();
            d.design.tweak(t("Berechnung", "Simulation"), |m| m.works.study = n);
            d.touch();
        }
        if let Some(f) = pick {
            self.bench_pick(&f);
        }
        let ready = s.ready();
        if let Err(e) = &ready {
            hint(ui, &msg(e.message(de())));
        }
        if self.bench_go(ui, ready.is_ok()) {
            self.report_ui(ui, on);
        }
    }
    fn report_ui(&mut self, ui: &mut Ui, on: BodyId) {
        let Some(d) = self.mm() else { return };
        let grams = d.design.state().body(on).map_or(0.0, |b| super::grams(b.solid.mass().volume, d.look(on).map_or(0, |l| l.material)));
        let Some(b) = &mut d.bench else { return };
        let Some((made, Ok(Out::Study(r)))) = b.out.clone() else { return };
        let Set::Study(s, _) = &made.set else { return };
        section(ui, t("Ergebnis", "Result"));
        let mut take = false;
        match s.kind {
            fem::Kind::Load => {
                let mut opts = vec![(Shade::Stress, t("Spannung", "Stress")), (Shade::Shift, t("Verformung", "Deformation"))];
                if r.heat.is_some() {
                    opts.push((Shade::Heat, t("Temperatur", "Temperature")));
                }
                field(ui, t("Farben zeigen", "Colors show"), |ui| b.stale |= choice(ui, "shade", &mut b.shade, &opts, 112.0));
                let (hi, unit) = match b.shade {
                    Shade::Stress => ([0.0, r.stress], "MPa"),
                    Shade::Shift => ([0.0, r.most], "mm"),
                    Shade::Heat => (r.range, "°C"),
                };
                legend(ui, hi, unit);
                fact(ui, t("Größte Spannung", "Highest stress"), &format!("{} MPa", short(r.stress)));
                fact(ui, t("Größte Verformung", "Largest deformation"), &format!("{} mm", short(r.most)));
                fact(ui, t("Sicherheit", "Safety factor"), &short(r.safety));
                if r.safety < 1.0 {
                    tell(ui, false, t("Das Teil bricht oder verbiegt sich bleibend.", "The part breaks or bends permanently."));
                } else if r.safety < 2.0 {
                    tell(ui, false, t("Knapp. Üblich ist mindestens das Doppelte.", "Tight. At least a factor of two is common."));
                } else {
                    tell(ui, true, t("Das Teil hält.", "The part holds."));
                }
            }
            fem::Kind::Heat => {
                legend(ui, r.range, "°C");
                fact(ui, t("Wärmste Stelle", "Hottest spot"), &format!("{} °C", short(r.range[1])));
                fact(ui, t("Kühlste Stelle", "Coolest spot"), &format!("{} °C", short(r.range[0])));
            }
            fem::Kind::Modes => {
                for (i, (f, _)) in r.modes.iter().enumerate() {
                    if ui.selectable_label(b.mode == i, format!("{}.  {} Hz", i + 1, short(*f))).clicked() {
                        (b.mode, b.show, b.stale) = (i, true, true);
                    }
                }
            }
            fem::Kind::Save => {
                if let Some((x, part)) = &r.lean {
                    fact(ui, t("Material übrig", "Material left"), &format!("{} %", short(part * 100.0)));
                    fact(ui, t("Gewicht", "Weight"), &format!("{} g → {} g", short(grams), short(grams * part)));
                    take = primary(ui, t("Als neuen Körper übernehmen", "Add as New Body")).clicked();
                    hint(ui, &format!("{} {}", x.tris.len(), t("Dreiecke. Der alte Körper wird ausgeblendet und bleibt erhalten.", "triangles. The old body is hidden and kept.")));
                }
            }
        }
        if matches!(s.kind, fem::Kind::Load | fem::Kind::Modes) {
            ui.horizontal(|ui| {
                if super::panels::play_button(ui, b.since.is_some()) {
                    b.since = if b.since.is_some() { None } else { Some(ui.input(|i| i.time)) };
                    (b.phase, b.stale, b.show) = (1.0, true, true);
                }
                ui.label(RichText::new(t("Übertreibung", "Exaggeration")).color(tk().muted));
                ui.spacing_mut().slider_width = (ui.available_width() - 10.0).max(40.0);
                b.stale |= ui.add(Slider::new(&mut b.big, 0.0..=3.0).show_value(false)).changed();
            });
        }
        hint(ui, &format!("{} {} · {} × {} × {} mm", r.cells, t("Quader", "blocks"), short(r.cell[0]), short(r.cell[1]), short(r.cell[2])));
        hint(ui, t("Näherung für gleichmäßiges Material. Gedruckte Teile halten zwischen den Schichten weniger aus.", "An approximation for uniform material. Printed parts are weaker between layers."));
        if take {
            self.lean_take(on, &r);
        }
    }
    /// Die leichte Form wird ein eigener Körper, der alte verschwindet nur aus dem Bild.
    pub fn lean_take(&mut self, on: BodyId, r: &Report) {
        let Some((s, _)) = &r.lean else { return };
        let Some(d) = self.mm() else { return };
        let name = format!("{} ({})", d.body_name(on), t("leicht", "light"));
        let color = d.look(on).and_then(|l| l.color);
        let material = d.look(on).map_or(0, |l| l.material);
        let mut s = s.clone();
        d.design.edit(t("Material sparen", "Save Material"), |m| {
            let blob = m.id();
            s.faces.iter_mut().for_each(|f| f.name.feat = blob + 1);
            m.blobs.insert(blob, Blob::Mesh(Arc::new(s)));
            let id = m.push(Kind::Mesh { blob });
            let l = m.look_mut(BodyId(id, 0));
            (l.name, l.color, l.material) = (name, color, material);
            m.look_mut(on).hidden = true;
        });
        d.bench = None;
        d.touch();
        self.toast(t("Die leichte Form ist jetzt ein eigener Körper.", "The lighter shape is now its own body."));
    }
}
/// 100 N in die Flächen hinein.
fn into(d: &CadDoc, f: &[FaceRef]) -> V3 {
    let st = d.design.state();
    let n = f.iter().filter_map(|f| st.face(f).ok()).filter_map(|(b, i)| st.bodies[b].solid.face_point(i)).fold([0.0; 3], |a, p| add(a, p.1));
    if pixelflop_cad::math::len(n) < 1e-6 { [0.0, 0.0, -100.0] } else { mul(unit(sub([0.0; 3], n)), 100.0).map(|v| (v * 10.0).round() / 10.0 + 0.0) }
}
fn legend(ui: &mut Ui, r: [f64; 2], unit: &str) {
    let (b, _) = ui.allocate_exact_size(vec2(ui.available_width() - 4.0, 12.0), Sense::hover());
    let n = 48;
    for i in 0..n {
        let c = ramp((i as f64 + 0.5) / f64::from(n));
        let x = |i: i32| b.min.x + b.width() * i as f32 / n as f32;
        ui.painter().rect_filled(Rect::from_min_max(pos2(x(i), b.min.y), pos2(x(i + 1) + 0.5, b.max.y)), 0.0, Color32::from_rgb(c[0], c[1], c[2]));
    }
    ui.horizontal(|ui| {
        ui.label(RichText::new(short(r[0])).size(11.0).color(tk().muted));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(RichText::new(format!("{} {unit}", short(r[1]))).size(11.0).color(tk().muted)));
    });
}
/// Arbeitsgang mit dem ersten passenden Werkzeug.
pub fn op_for(w: Work, tools: &[Tool]) -> cam::Op {
    let want = match w {
        Work::Drill => cam::Kind::Drill,
        Work::Finish => cam::Kind::Ball,
        _ => cam::Kind::Flat,
    };
    cam::Op { work: w, tool: tools.iter().find(|x| x.kind == want).or(tools.first()).map_or(1, |x| x.num), leave: if w == Work::Rough { 0.3 } else { 0.0 }, tabs: if w == Work::Outside { 4 } else { 0 }, ..Default::default() }
}
fn tools_ui(ui: &mut Ui, j: &mut cam::Job) {
    let mut gone = None;
    let kinds = [cam::Kind::Flat, cam::Kind::Ball, cam::Kind::Vee, cam::Kind::Drill].map(|k| (k, kind_name(k)));
    for (i, x) in j.tools.iter_mut().enumerate() {
        CollapsingHeader::new(tool_name(x)).id_salt(("tool", i)).show(ui, |ui| {
            field(ui, t("Art", "Kind"), |ui| _ = choice(ui, "tool-kind", &mut x.kind, &kinds, 112.0));
            field(ui, t("Durchmesser", "Diameter"), |ui| drag(ui, &mut x.d, 0.05..=100.0, 2, "mm"));
            if matches!(x.kind, cam::Kind::Vee | cam::Kind::Drill) {
                field(ui, t("Spitzenwinkel", "Tip angle"), |ui| drag(ui, &mut x.angle, 5.0..=179.0, 0, "°"));
            }
            field(ui, t("Schneidenlänge", "Cutting length"), |ui| drag(ui, &mut x.len, 0.5..=300.0, 1, "mm"));
            field(ui, t("Drehzahl", "Spindle speed"), |ui| drag(ui, &mut x.rpm, 0.0..=100_000.0, 0, "1/min"));
            field(ui, t("Vorschub", "Feed"), |ui| drag(ui, &mut x.feed, 1.0..=50_000.0, 0, "mm/min"));
            field(ui, t("Eintauchen", "Plunge"), |ui| drag(ui, &mut x.plunge, 1.0..=20_000.0, 0, "mm/min"));
            if x.kind != cam::Kind::Drill {
                field(ui, t("Tiefe je Schicht", "Depth per pass"), |ui| drag(ui, &mut x.step, 0.02..=100.0, 2, "mm"));
                let mut v = x.over * 100.0;
                field(ui, t("Seitlich", "Sideways"), |ui| drag(ui, &mut v, 1.0..=95.0, 0, "%"));
                x.over = v / 100.0;
            }
            if ui.button(t("Werkzeug löschen", "Delete Tool")).clicked() {
                gone = Some(i);
            }
        });
    }
    if let Some(i) = gone.filter(|_| j.tools.len() > 1) {
        j.tools.remove(i);
    }
    if ui.button(t("Neues Werkzeug", "New Tool")).clicked() {
        let num = j.tools.iter().map(|x| x.num).max().unwrap_or(0) + 1;
        j.tools.push(Tool { num, ..Default::default() });
    }
}
