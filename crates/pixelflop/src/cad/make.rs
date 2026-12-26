//! Fräsen, Drucken, Lasern und Berechnen für Assistent, Skripte und MCP.

use super::bench::{self, What};
use super::tools::{r1, r3, say, store, target};
use super::{CadDoc, Mode, laser, shop};
use crate::app::App;
use crate::files::with_ext;
use crate::mcp::{Out, read};
use crate::remote::Res;
use pixelflop_cad::area::Area;
use pixelflop_cad::cam::{self, Note, Tool, Work};
use pixelflop_cad::fem::{self, Heat, Hold, Load, Push, Warm};
use pixelflop_cad::gcode;
use pixelflop_cad::laser::Route;
use pixelflop_cad::math::V3;
use pixelflop_cad::model::MATERIALS;
use pixelflop_cad::nest::{Drawing, Piece, Stock as Plate, nest};
use pixelflop_cad::refs::{BodyId, FaceRef};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const NAMES: [&str; 4] = ["mill_part", "slice_model", "laser_cut", "analyze_part"];
const SIDES: [&str; 6] = ["+x", "-x", "+y", "-y", "+z", "-z"];

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Args {
    model: u64,
    body: Option<BodyId>,
    bodies: Vec<BodyId>,
    sketches: Vec<u32>,
    operations: Vec<Value>,
    tools: Vec<Value>,
    settings: Value,
    path: PathBuf,
    overwrite: bool,
    sheet: Option<[f64; 2]>,
    gap: Option<f64>,
    margin: Option<f64>,
    copies: Option<usize>,
    score_bends: Option<bool>,
    kind: fem::Kind,
    holds: Vec<HoldArg>,
    loads: Vec<LoadArg>,
    heat: Vec<HeatArg>,
    gravity: Option<V3>,
    cells: Option<usize>,
    modes: Option<usize>,
    keep: Option<f64>,
    rib: Option<f64>,
    add_body: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HoldArg {
    faces: Vec<V3>,
    #[serde(default = "all_axes")]
    axes: [bool; 3],
}
fn all_axes() -> [bool; 3] {
    [true; 3]
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LoadArg {
    faces: Vec<V3>,
    force: Option<V3>,
    pressure: Option<f64>,
    torque: Option<V3>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HeatArg {
    #[serde(default)]
    faces: Vec<V3>,
    temperature: Option<f64>,
    watts: Option<f64>,
    air: Option<[f64; 2]>,
}

/// Übernimmt einzelne Angaben in vorhandene Einstellungen und meldet verschriebene Namen.
fn merge<T: Serialize + DeserializeOwned>(base: &T, change: Value) -> Res<T> {
    let mut v = serde_json::to_value(base).map_err(|e| e.to_string())?;
    if let Some(o) = v.as_object_mut() {
        let Value::Object(c) = change else {
            return if change.is_null() { read(v) } else { Err("Settings must be an object.".into()) };
        };
        for (k, mut x) in c {
            if !o.contains_key(&k) {
                return Err(format!("Unknown value {k}. Known: {}", o.keys().cloned().collect::<Vec<_>>().join(", ")));
            }
            if let (true, Some(s)) = (k == "up", x.as_str()) {
                x = SIDES.iter().position(|d| *d == s).ok_or_else(|| format!("Unknown side {s}. Known: {}", SIDES.join(", ")))?.into();
            }
            o.insert(k, x);
        }
    }
    read(v)
}
/// Flächen am Körper zu Punkten, die auf ihnen liegen.
fn faces(d: &CadDoc, on: BodyId, at: &[V3]) -> Res<Vec<FaceRef>> {
    let st = d.design.state();
    let s = &st.body(on).map_err(say)?.solid;
    at.iter()
        .map(|p| {
            let r = FaceRef { body: on, name: None, at: *p };
            let i = r.find(s).map_err(|e| format!("{} {p:?}", say(e)))?;
            Ok(FaceRef::to(on, s, i).map_or(r, |f| FaceRef { at: *p, ..f }))
        })
        .collect()
}
/// Rechnet, bricht aber nach einer Weile ab: Solange steht das Fenster still.
fn timed<T>(f: impl FnOnce(&AtomicBool) -> Res<T>) -> Res<T> {
    let stop = Arc::new(AtomicBool::new(false));
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let s = stop.clone();
    std::thread::spawn(move || {
        if rx.recv_timeout(Duration::from_secs(90)) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
            s.store(true, Ordering::Relaxed);
        }
    });
    let r = f(&stop);
    drop(tx);
    if stop.load(Ordering::Relaxed) { Err("This took longer than 90 seconds and was stopped. Try coarser settings.".into()) } else { r }
}
fn note(n: Note) -> &'static str {
    match n {
        Note::Nothing => "nothing to mill here",
        Note::Thick => "the tool is too thick for at least one spot",
        Note::Short => "the cutting edge is shorter than the depth",
        Note::Tool => "this tool does not fit the operation",
    }
}

pub fn run(app: &mut App, name: &str, v: Value) -> Res<Out> {
    let a: Args = read(v)?;
    let i = app.cad.docs.iter().position(|d| d.uid == a.model).ok_or_else(|| format!("There is no open model with the number {}. See list_models.", a.model))?;
    app.set_space(true);
    app.cad.cur = i;
    if matches!(app.cad.docs[i].mode, Mode::Form(_) | Mode::Sketch(_)) {
        return Err("The user is editing a sketch or a step in this model. It has to be finished first.".into());
    }
    let r = match name {
        "mill_part" => mill(app, i, a),
        "slice_model" => slice(app, i, a),
        "laser_cut" => cut(app, i, a),
        _ => analyze(app, i, a),
    };
    app.ctx.request_repaint();
    r.map(Out::Json)
}
fn title(d: &CadDoc) -> String {
    super::cad_stem(&d.title)
}
/// Speichert, wenn ein Pfad angegeben ist. Geprüft wird vor dem Rechnen.
fn place(a: &Args, ext: &str) -> Res<Option<PathBuf>> {
    if a.path.as_os_str().is_empty() { Ok(None) } else { target(with_ext(a.path.clone(), ext), a.overwrite).map(Some) }
}
fn body(d: &CadDoc, a: &Args, what: What) -> Res<BodyId> {
    let b = a.body.or_else(|| d.bench_body(what)).ok_or("There is no solid body.")?;
    d.design.state().body(b).map_err(say)?;
    Ok(b)
}

fn mill(app: &mut App, i: usize, a: Args) -> Res<Value> {
    let d = &mut app.cad.docs[i];
    let on = body(d, &a, What::Mill)?;
    let mut job = merge(&cam::Job { ops: vec![], ..d.design.model.works.mill.clone() }, a.settings.clone())?;
    if !a.tools.is_empty() {
        job.tools = a.tools.iter().map(|t| merge(&Tool::default(), t.clone())).collect::<Res<_>>()?;
    }
    if a.operations.is_empty() {
        let kept = d.design.model.works.mill.ops.clone();
        job.ops = if kept.is_empty() { [Work::Rough, Work::Pocket, Work::Drill, Work::Outside].map(|w| bench::op_for(w, &job.tools)).to_vec() } else { kept };
    }
    for o in &a.operations {
        let mut o = o.clone();
        let w: Work = read(o.get("work").cloned().ok_or("Every operation needs work.")?)?;
        let at: Vec<V3> = o.as_object_mut().and_then(|o| o.remove("faces")).map_or(Ok(vec![]), read)?;
        let mut op = merge(&bench::op_for(w, &job.tools), o)?;
        op.faces = faces(d, on, &at)?;
        if job.tool(op.tool).is_none() {
            return Err(format!("There is no tool {}.", op.tool));
        }
        job.ops.push(op);
    }
    let path = place(&a, job.post.ext())?;
    let s = d.design.state().body(on).map_err(say)?.solid.clone();
    let picks = job.ops.iter().map(|o| bench::numbers(d, on, &o.faces)).collect::<Result<Vec<_>, _>>().map_err(say)?;
    let (plan, left) = timed(|stop| {
        let p = job.plan(&s, &picks, stop).map_err(say)?;
        let c = p.carve(&s, 300, 1.0, stop);
        Ok((p, c))
    })?;
    let name = |i: usize| job.ops.get(i).and_then(|o| serde_json::to_value(o.work).ok()).unwrap_or_default();
    let ops: Vec<Value> = plan.paths.iter().map(|p| json!({"work": name(p.op), "tool": p.tool.num, "minutes": r1(p.minutes())})).collect();
    let notes: Vec<Value> = plan.notes.iter().map(|(i, n)| json!({"work": name(*i), "note": note(*n)})).collect();
    let mut out = json!({
        "model": a.model, "body": on, "stock_size": plan.stock.size().map(r1), "operations": ops, "notes": notes,
        "minutes": r1(plan.paths.iter().map(cam::Path::minutes).sum()), "removed_cm3": r1(left.gone / 1000.0),
        "too_deep_mm2": r1(left.gouge), "left_standing_mm2": r1(left.rest), "rapid_moves_through_material": left.crash.len(),
    });
    if let Some(p) = path {
        let text = gcode::mill(&job, &plan, &title(d), &|i| name(i).as_str().unwrap_or_default().to_string());
        store(&p, text.as_bytes())?;
        out["saved"] = json!(p.display().to_string());
    }
    d.design.edit(crate::lang::t("Fräsen", "Mill"), |m| (m.works.mill, m.works.mill_on) = (job, Some(on)));
    d.bench_touch();
    Ok(out)
}

fn slice(app: &mut App, i: usize, a: Args) -> Res<Value> {
    let set = merge(&app.set.printer, a.settings.clone())?;
    let d = &app.cad.docs[i];
    let v = d.here();
    let parts: Vec<_> = v.bodies.iter().filter(|b| if a.bodies.is_empty() { !d.hidden(b.id) } else { a.bodies.contains(&b.id) }).filter(|b| !b.solid.is_open()).map(|b| b.solid.clone()).collect();
    if parts.is_empty() {
        return Err("There is no solid body.".into());
    }
    let path = place(&a, "gcode")?;
    let j = timed(|stop| set.slice(&parts.iter().map(|s| &**s).collect::<Vec<_>>(), stop).map_err(say))?;
    let mut out = json!({
        "model": a.model, "layers": j.layers.len(), "height": r1(j.layers.last().map_or(0.0, |l| l.z)), "minutes": r1(j.seconds / 60.0),
        "filament_m": r1(j.length / 1000.0), "filament_cm3": r1(j.volume), "support_and_brim_percent": r1(j.waste * 100.0), "fits_printer": !j.large, "settings": set,
    });
    if let Some(p) = path {
        store(&p, set.gcode(&j, &title(d)).as_bytes())?;
        out["saved"] = json!(p.display().to_string());
    }
    Ok(out)
}

fn cut(app: &mut App, i: usize, a: Args) -> Res<Value> {
    let beam = merge(&app.set.beam, a.settings.clone())?;
    let shop = app.set.shop;
    let d = &app.cad.docs[i];
    // Erst alle Wege, dann die Dateien
    let (mut routes, mut miss): (Vec<Route>, Vec<String>) = (vec![], vec![]);
    if a.sketches.is_empty() {
        let w = shop.stock;
        let s = Plate { size: a.sheet.unwrap_or(w.size), gap: a.gap.unwrap_or(w.gap).max(0.0), margin: a.margin.unwrap_or(w.margin).max(0.0), turns: w.turns };
        let (items, no) = shop::flatten(&shop::sources(d, &a.bodies), shop.k);
        miss = no;
        for (_, _, list) in shop::sorts(&items) {
            let p: Vec<Piece> = list.iter().map(|i| Piece { name: items[*i].name.clone(), flat: items[*i].flat.clone(), count: items[*i].ids.len() * a.copies.unwrap_or(1).clamp(1, 1000) }).collect();
            let since = Instant::now();
            let plan = nest(&p, &s, &|| since.elapsed().as_secs() > 30).map_err(say)?;
            routes.extend((0..plan.sheets).map(|i| laser::route(&Drawing::sheet(&p, &plan, &s, i), a.score_bends.unwrap_or(true), None, &beam)));
        }
    } else {
        if let Some(x) = a.sketches.iter().find(|s| !d.design.state().sketches.contains_key(s)) {
            return Err(format!("There is no sketch {x}."));
        }
        let (area, marks): (Area, _) = laser::sketch_lines(d, &a.sketches);
        routes.push(pixelflop_cad::laser::plan(&area, &marks, None, &beam));
    }
    routes.retain(|r| !r.strokes.is_empty());
    if routes.is_empty() {
        return Err("There is nothing to cut. Bodies must be plates or bent sheets, sketches need closed shapes or lines.".into());
    }
    let list: Vec<Value> = routes
        .iter()
        .map(|r| {
            let cuts = r.strokes.iter().filter(|s| !s.mark);
            json!({"cuts": cuts.clone().count(), "cut_length": r1(cuts.map(pixelflop_cad::laser::Stroke::length).sum()), "scored_lines": r.strokes.iter().filter(|s| s.mark).count(), "minutes": r1(r.minutes(&beam))})
        })
        .collect();
    let mut out = json!({"model": a.model, "sheets": list, "not_flat": miss, "settings": beam});
    if !a.path.as_os_str().is_empty() {
        let files = shop::numbered(&with_ext(a.path.clone(), beam.out.ext()), routes.len());
        let files = files.into_iter().map(|p| target(p, a.overwrite)).collect::<Res<Vec<_>>>()?;
        for (p, r) in files.iter().zip(&routes) {
            store(p, r.write(&beam, &title(d)).as_bytes())?;
        }
        out["saved"] = json!(files.iter().map(|p| p.display().to_string()).collect::<Vec<_>>());
    }
    Ok(out)
}

fn analyze(app: &mut App, i: usize, a: Args) -> Res<Value> {
    let d = &mut app.cad.docs[i];
    let on = body(d, &a, What::Study)?;
    let mut w = fem::Study { kind: a.kind, cells: a.cells.unwrap_or(if matches!(a.kind, fem::Kind::Load | fem::Kind::Heat) { 20000 } else { 4000 }).clamp(200, 200_000), ..Default::default() };
    w.holds = a.holds.iter().map(|h| Ok(Hold { faces: faces(d, on, &h.faces)?, axes: h.axes })).collect::<Res<_>>()?;
    w.loads = a
        .loads
        .iter()
        .map(|l| {
            let push = match (l.force, l.pressure, l.torque) {
                (Some(f), None, None) => Push::Force(f),
                (None, Some(p), None) => Push::Press(p),
                (None, None, Some(v)) => Push::Turn(v),
                _ => return Err("Every load needs exactly one of force, pressure or torque.".to_string()),
            };
            Ok(Load { faces: faces(d, on, &l.faces)?, push })
        })
        .collect::<Res<_>>()?;
    w.heat = a
        .heat
        .iter()
        .map(|h| {
            let warm = match (h.temperature, h.watts, h.air) {
                (Some(x), None, None) => Warm::At(x),
                (None, Some(x), None) => Warm::Power(x),
                (None, None, Some([k, x])) => Warm::Air(k, x),
                _ => return Err("Every heat entry needs exactly one of temperature, watts or air.".to_string()),
            };
            Ok(Heat { faces: faces(d, on, &h.faces)?, warm })
        })
        .collect::<Res<_>>()?;
    w.gravity = a.gravity.unwrap_or_default();
    w.modes = a.modes.unwrap_or(w.modes).clamp(1, 20);
    w.keep = a.keep.unwrap_or(w.keep).clamp(0.05, 0.95);
    w.rib = a.rib.unwrap_or(w.rib).max(0.0);
    let get = |f: &[FaceRef]| bench::numbers(d, on, f).map_err(say);
    let picks = fem::Picks {
        holds: w.holds.iter().map(|h| get(&h.faces)).collect::<Res<_>>()?,
        loads: w.loads.iter().map(|h| get(&h.faces)).collect::<Res<_>>()?,
        heat: w.heat.iter().map(|h| get(&h.faces)).collect::<Res<_>>()?,
    };
    let s = d.design.state().body(on).map_err(say)?.solid.clone();
    let material = d.look(on).map_or(0, |l| l.material);
    let r = timed(|stop| bench::study(&s, &w, &picks, material, stop).map_err(say))?;
    let mut out = json!({"model": a.model, "body": on, "material": MATERIALS.get(material).map(|m| m.1), "cells": r.cells, "note": "An approximation for uniform material. Printed parts are weaker between layers."});
    if r.load.is_some() {
        out["largest_shift_mm"] = json!(r.most);
        out["largest_stress_mpa"] = json!(r1(r.stress));
        out["largest_stress_at"] = json!(r3(r.at));
        out["safety"] = json!(r1(r.safety));
        out["force_into_holds_n"] = json!(r3(r.hold));
    }
    if r.heat.is_some() {
        out["temperature_range_c"] = json!(r.range.map(r1));
    }
    if !r.modes.is_empty() {
        out["frequencies_hz"] = json!(r.modes.iter().map(|m| r1(m.0)).collect::<Vec<_>>());
    }
    if let Some((_, part)) = &r.lean {
        out["volume_left_percent"] = json!(r1(part * 100.0));
    }
    d.design.edit(crate::lang::t("Berechnen", "Simulate"), |m| (m.works.study, m.works.study_on) = (w, Some(on)));
    d.bench_touch();
    if a.add_body && r.lean.is_some() {
        app.lean_take(on, &r);
        out["new_body"] = json!(app.cad.docs[i].design.state().bodies.last().map(|b| b.id));
    }
    Ok(out)
}
