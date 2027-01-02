//! Werkzeuge für Assistent, Skripte und MCP: Modelle bauen, beschreiben, ansehen und ausgeben.

use super::paper::Edits;
use super::studio::Ride;
use super::{Mode, png};
use crate::app::App;
use crate::files::file_name;
use crate::lang::{de, msg, t};
use crate::mcp::{Out, read};
use crate::remote::Res;
use pixelflop_cad::course::Stuck;
use pixelflop_cad::asm::{Follow, Spot, Way};
use pixelflop_cad::expr::{Num, Param, Vars, valid_name};
use pixelflop_cad::extra::Variant;
use pixelflop_cad::io as cad_io;
use pixelflop_cad::light::{Form, Lamp, Lens, NORMAL};
use pixelflop_cad::math::{Bounds, V2, V3, add2, dist, dist2, mul2};
use pixelflop_cad::coats::Coat;
use pixelflop_cad::model::{Kind, MATERIALS, State};
use pixelflop_cad::outline;
use pixelflop_cad::refs::{BodyId, PlaneRef};
use pixelflop_cad::region::RegionRef;
use pixelflop_cad::sketch::{At, Flow, Gauge, Id, ORIGIN, Rule, Shape, Sketch};
use pixelflop_cad::skin::{Grain, Skin};
use pixelflop_cad::solid::Surf;
use pixelflop_cad::scene::{Place, Scene};
use pixelflop_cad::trace::{Env, Shot};
use pixelflop_cad::view::Camera;
use pixelflop_cad::{Error, inspect};
use pixelflop_core::buffer::PixelBuf;
use pixelflop_core::io::{flat, write_atomic};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

pub const NAMES: [&str; 39] = [
    "new_model", "open_model", "list_models", "describe_model", "view_model", "add_sketch", "add_feature", "edit_step", "arrange_steps", "set_parameter", "set_body", "set_building", "check_model", "to_relief", "undo_model", "save_model", "close_model",
    "set_component", "add_joint", "set_joint", "sweep_joint", "bolt_holes", "parts_list", "set_variant", "render_model", "line_drawing", "add_label", "save_animation", "add_drawing", "describe_drawing", "view_drawing", "edit_drawing",
    "cut_list", "flat_pattern", "nest_parts", "mill_part", "slice_model", "laser_cut", "analyze_part",
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RoomName {
    at: V3,
    name: String,
}
#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Args {
    model: u64,
    document: u64,
    name: Option<String>,
    path: PathBuf,
    details: bool,
    view: Option<String>,
    max_size: Option<u32>,
    plane: Value,
    shapes: Vec<Value>,
    feature: Value,
    step: u32,
    changes: Value,
    suppress: Option<bool>,
    delete: bool,
    value: Option<Num>,
    note: Option<String>,
    body: Option<BodyId>,
    color: Option<String>,
    material: Option<String>,
    visible: Option<bool>,
    steps: Option<u32>,
    overwrite: bool,
    width: Option<Num>,
    height: Option<Num>,
    base: Option<Num>,
    gloss: Option<f32>,
    metal: Option<bool>,
    transparency: Option<f32>,
    texture: Option<Option<Grain>>,
    surface: Option<String>,
    texture_size: Option<f64>,
    component: Option<u32>,
    bodies: Vec<BodyId>,
    copy_of: Option<u32>,
    fixed: Option<bool>,
    position: Option<[Num; 3]>,
    rotation: Option<[Num; 3]>,
    way: Option<Way>,
    moving: Value,
    against: Value,
    keep: Option<bool>,
    joint: Option<u32>,
    values: Value,
    min: Option<Vec<Option<Num>>>,
    max: Option<Vec<Option<Num>>>,
    follow: Option<u32>,
    ratio: Option<Num>,
    #[serde(rename = "use")]
    pick: bool,
    environment: Option<Env>,
    quality: Option<u32>,
    pixels: Option<[usize; 2]>,
    transparent: bool,
    keys: Vec<Frame>,
    seconds: Option<f64>,
    swing: bool,
    fps: Option<u32>,
    drawing: Option<u32>,
    setup: Option<Value>,
    table: Option<bool>,
    views: Vec<Value>,
    marks: Vec<Value>,
    auto: Option<Vec<String>>,
    bar: Option<f64>,
    kerf: Option<f64>,
    clearance: Option<f64>,
    axis: usize,
    range: Option<[f64; 2]>,
    set_limits: bool,
    add: bool,
    only: Vec<usize>,
    head: Option<pixelflop_cad::parts::Stock>,
    washers: Option<bool>,
    thread: bool,
    k: Option<f64>,
    sheet: Option<[f64; 2]>,
    gap: Option<f64>,
    margin: Option<f64>,
    turns: Option<u32>,
    copies: Option<usize>,
    camera: Option<String>,
    focal_length: Option<f64>,
    blur: Option<f64>,
    focus: Option<V3>,
    lights: Vec<Light>,
    environment_image: PathBuf,
    environment_light: Option<f32>,
    environment_turn: Option<f64>,
    background: Option<Place>,
    background_photo: PathBuf,
    background_scale: Option<f32>,
    background_turn: Option<f32>,
    background_blur: Option<f32>,
    sun: Option<[f64; 2]>,
    sunlight: Option<f32>,
    motion: Option<String>,
    render: bool,
    cameras: Vec<String>,
    back_to_start: bool,
    smooth: Option<f32>,
    layers: bool,
    line_width: Option<f32>,
    hidden: Option<bool>,
    soft: bool,
    kind: Option<pixelflop_cad::notes::Sort>,
    at: Option<V3>,
    to: Option<V3>,
    text: Option<String>,
    offset: Option<V3>,
    label: Option<u32>,
    step_numbers: Vec<u32>,
    after: Option<u32>,
    group: Option<String>,
    copy: bool,
    dependents: bool,
    add_storey: bool,
    copy_walls: Option<bool>,
    slab: Option<Num>,
    storey: Option<u32>,
    rooms: Vec<RoomName>,
    size: Option<f32>,
}
/// Leuchte zum Rendern.
#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Light {
    #[serde(rename = "type")]
    form: Form,
    direction: f64,
    height: f64,
    distance: f64,
    size: Option<f64>,
    color: Option<String>,
    strength: f32,
    beam: f64,
    aim: Option<V3>,
}
impl Default for Light {
    fn default() -> Self {
        let l = Lamp::default();
        Light { form: l.form, direction: l.way[0], height: l.way[1], distance: l.far, size: None, color: None, strength: l.power, beam: l.angle, aim: None }
    }
}
impl Args {
    /// Licht und Kamera zum Rendern.
    fn shot(&mut self) -> Res<Shot> {
        let base = Shot::default();
        let lamps = std::mem::take(&mut self.lights)
            .into_iter()
            .map(|l| {
                let new = Lamp::new(l.form);
                let color = l.color.as_deref().map(crate::mcp::color).transpose()?.map_or(new.color, |c| [c[0], c[1], c[2]]);
                Ok(Lamp { way: [l.direction, l.height], far: l.distance.clamp(0.05, 100.0), size: l.size.unwrap_or(new.size).clamp(0.005, 20.0), color, power: l.strength.clamp(0.0, 1000.0), angle: l.beam, aim: l.aim, ..new })
            })
            .collect::<Res<Vec<_>>>()?;
        let own = !self.environment_image.as_os_str().is_empty();
        let sky = own.then(|| super::studio::pano(&self.environment_image).map(std::sync::Arc::new)).transpose()?;
        let photo = (!self.background_photo.as_os_str().is_empty()).then(|| super::studio::photo(&self.background_photo).map(std::sync::Arc::new)).transpose()?;
        let set = Scene::default();
        let scene = Scene { place: self.background.filter(|_| photo.is_none()), image: photo, scale: self.background_scale.unwrap_or(1.0), turn: self.background_turn.unwrap_or(0.0), haze: self.background_blur.unwrap_or(set.haze), ..set };
        Ok(Shot {
            scene,
            env: self.environment.unwrap_or_default(),
            transparent: self.transparent,
            lamps,
            lens: Lens { mm: self.focal_length.unwrap_or(NORMAL).clamp(10.0, 600.0), blur: self.blur.unwrap_or(0.0).clamp(0.0, 1.0), focus: self.focus },
            glow: self.environment_light.unwrap_or(1.0).clamp(0.0, 100.0),
            turn: self.environment_turn.unwrap_or(0.0),
            sun: self.sun.unwrap_or(base.sun),
            power: self.sunlight.unwrap_or(if own { 0.0 } else { 1.0 }).clamp(0.0, 100.0),
            back: if own { None } else { base.back },
            sky,
            clean: self.smooth.unwrap_or(base.clean).clamp(0.0, 1.0),
            ..base
        })
    }
}
/// Gespeicherte Ansicht mit diesem Namen.
fn camera(d: &super::CadDoc, name: &str) -> Res<usize> {
    let v = &d.design.model.views;
    v.iter().position(|v| v.name == name).ok_or_else(|| format!("There is no saved view {name}. Known: {}", v.iter().map(|v| v.name.as_str()).collect::<Vec<_>>().join(", ")))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Frame {
    joint: u32,
    time: f64,
    values: Vec<f64>,
}
/// Stelle an einem Körper: eine Fläche oder Kante, benannt durch einen Punkt darauf.
fn spot(d: &super::CadDoc, v: &Value) -> Res<(BodyId, Spot)> {
    let b = v.get("body").ok_or("The spot needs a body and a face or an edge.")?;
    let (what, at) = ["face", "edge"].iter().find_map(|k| v.get(*k).map(|x| (*k, x))).ok_or("The spot needs a face or an edge, given as a point [x, y, z] on it.")?;
    let s: Spot = read(json!({what: {"body": b, "at": at}}))?;
    s.frame(&d.design.state()).map_err(say)?;
    Ok((read(b.clone())?, s))
}

pub fn say(e: Error) -> String {
    msg(e.message(de())).to_string()
}
pub fn r3(v: V3) -> V3 {
    v.map(|x| (x * 1e4).round() / 1e4 + 0.0)
}
pub fn r1(v: f64) -> f64 {
    (v * 1e3).round() / 1e3
}

/// Ebene aus kurzer Schreibweise: Name, Nummer eines Schritts oder Punkt auf einer Fläche.
fn plane(v: &Value) -> Value {
    match v {
        Value::Null => "xy".into(),
        Value::Number(n) => json!({"made": n}),
        Value::Object(o) if o.contains_key("at") => json!({"face": v}),
        v => v.clone(),
    }
}
fn feature(mut v: Value) -> Res<Kind> {
    let o = v.as_object_mut().ok_or("The feature must be an object with a type.")?;
    // Ohne Maße kommt ein Möbel in seiner üblichen Größe.
    if o.get("type").is_some_and(|t| t == "furnish") && !o.contains_key("size") {
        let p: pixelflop_cad::furnish::Piece = read(o.get("piece").cloned().unwrap_or_default())?;
        o.insert("size".into(), json!(p.size()));
    }
    for k in ["on", "plane", "by"] {
        if let Some(x) = o.get_mut(k) {
            *x = plane(x);
        }
    }
    let kind = o.get("type").and_then(Value::as_str).unwrap_or_default().to_string();
    if matches!(kind.as_str(), "sketch" | "mesh" | "cloud" | "relief" | "canvas" | "link") {
        return Err(format!("{kind} cannot be added this way. Use add_sketch, open_model or to_relief."));
    }
    if !Kind::NAMES.iter().any(|n| n.0 == kind) {
        return Err(format!("Unknown feature type {kind}. See list_options with kind features."));
    }
    // Ein Netz darf auch als Ausgangsform mit Handgriffen kommen.
    if let Some(c) = o.get_mut("cage").filter(|c| c.get("shape").is_some()) {
        let r: pixelflop_cad::cage::Recipe = read(c.clone())?;
        *c = serde_json::to_value(r.build().map_err(say)?).unwrap_or_default();
    }
    let given: Vec<String> = o.keys().cloned().collect();
    let k: Kind = serde_json::from_value(v).map_err(|e| format!("Invalid feature: {e}. See list_options with kind features."))?;
    // Verschriebene Angaben fielen sonst still unter den Tisch.
    let known = serde_json::to_value(&k).unwrap_or_default();
    if let Some(bad) = given.iter().find(|g| known.get(g.as_str()).is_none()) {
        let names = known.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>().join(", ")).unwrap_or_default();
        return Err(format!("Unknown value {bad} in {kind}. Known: {names}"));
    }
    Ok(k)
}
/// Beispiele aller Arbeitsschritte, für `list_options`.
pub fn features() -> Value {
    serde_json::from_str(FEATURES).unwrap_or_default()
}
const FEATURES: &str = r#"[
    {"type": "extrude", "sketch": 1, "extent": {"dist": 10}, "op": "new"},
    {"type": "extrude", "sketch": 1, "profiles": [{"at": [5, 5]}], "extent": "through", "flip": true, "op": "cut"},
    {"type": "extrude", "sketch": 1, "extent": {"symmetric": "height"}, "taper": 2, "start": 0, "op": "join"},
    {"type": "extrude", "sketch": 1, "extent": {"dist": 10}, "thin": {"t": 2, "side": 0, "curves": []}, "op": "new"},
    {"type": "rib", "sketch": 3, "t": 2, "side": 0, "web": false, "flip": false},
    {"type": "part", "spots": {"on": {"plane": {"face": {"at": [0, 0, 10]}}, "at": [[0, 0]]}}, "kind": "socket", "size": "M3", "len": 12, "sunk": true, "thread": false, "bore": true, "show": true, "play": 0.2},
    {"type": "part", "spots": {"sketch": {"sketch": 1}}, "kind": "bearing", "size": "608"},
    {"type": "revolve", "sketch": 1, "axis": "z", "angle": 360},
    {"type": "sweep", "sketch": 1, "path": 2, "twist": 0},
    {"type": "loft", "sections": [[1, null], [2, null]], "smooth": false},
    {"type": "primitive", "shape": "box", "on": "xy", "at": [0, 0, 0], "size": [40, 20, 10], "op": "new"},
    {"type": "primitive", "shape": "cylinder", "at": [0, 0, 0], "size": [10, 20, 0]},
    {"type": "coil", "d": 20, "pitch": 5, "turns": 6, "size": 2, "wire": "round"},
    {"type": "hole", "spots": {"on": {"plane": {"face": {"at": [0, 0, 10]}}, "at": [[0, 0], [10, 5]]}}, "d": 4.5, "depth": null, "kind": {"sink": {"d": 9, "angle": 90}}},
    {"type": "hole", "spots": {"sketch": {"sketch": 1}}, "d": 6, "depth": 12, "thread": 1, "play": 0.2},
    {"type": "hole", "spots": {"on": {"plane": "xy", "at": [[0, 0]]}}, "d": 6.35, "thread": 1.27, "depth": 10, "flip": true},
    {"type": "thread", "face": {"at": [5, 0, 10]}, "pitch": 1.5, "play": 0.2, "more": [{"at": [25, 0, 10]}]},
    {"type": "fillet", "edges": [{"at": [20, 10, 5]}], "r": 2},
    {"type": "fillet", "edges": [{"at": [20, 10, 5]}], "r": 2, "r2": 5},
    {"type": "chamfer", "edges": [{"at": [20, 0, 10]}], "a": 1},
    {"type": "shell", "open": [{"at": [0, 0, 10]}], "t": 2},
    {"type": "draft", "faces": [{"at": [20, 0, 5]}], "plane": "xy", "angle": 3},
    {"type": "push_pull", "faces": [{"at": [20, 0, 5]}], "d": 5},
    {"type": "delete_face", "faces": [{"at": [20, 0, 5]}]},
    {"type": "split_face", "faces": [{"at": [0, 0, 10]}], "by": "yz"},
    {"type": "split_face", "faces": [{"at": [0, 0, 10]}], "sketch": 3},
    {"type": "replace_face", "faces": [{"at": [0, 0, 10]}], "by": 5},
    {"type": "dome", "faces": [{"at": [0, 0, 10]}], "h": 4},
    {"type": "emboss", "sketch": 3, "face": {"at": [10, 0, 5]}, "h": 1},
    {"type": "corner", "at": [{"corner": {"at": [20, 10, 10]}}], "a": 5},
    {"type": "cells", "bodies": [[2, 0], [3, 0]], "at": [], "join": false, "keep": false},
    {"type": "hull", "bodies": [[2, 0], [3, 0]], "shape": "convex", "gap": 0, "keep": false},
    {"type": "mesh_fix", "bodies": [[2, 0]], "crumbs": 1, "tol": 0.05, "smooth": 0.1},
    {"type": "wall", "sketch": 3, "t": 240, "h": 2500},
    {"type": "opening", "spots": {"on": {"plane": {"face": {"at": [1000, -120, 1000]}}, "at": [[1000, 0]]}}, "fit": "door", "w": 885, "h": 2010},
    {"type": "opening", "spots": {"on": {"plane": {"face": {"at": [1000, -120, 1000]}}, "at": [[1000, 0]]}}, "fit": "window", "w": 1200, "h": 1200, "sill": 900, "panes": 2},
    {"type": "slab", "walls": [[4, 0]], "t": 200, "over": 0, "below": false},
    {"type": "roof", "walls": [], "shape": "gable", "pitch": 38, "over": 500, "t": 220, "turn": 0, "ends": true},
    {"type": "roof", "shape": "hip", "pitch": 30, "over": 500, "t": 220},
    {"type": "stairs", "on": "xy", "at": [1000, 1000, 0], "turn": 90, "plan": "straight", "rise": 2700, "width": 900, "going": 270, "n": 0, "solid": false, "right": false, "rail": "both", "cut": true},
    {"type": "stairs", "plan": "spiral", "rise": 2700, "width": 800, "going": 240, "rail": "left"},
    {"type": "furnish", "piece": "sofa", "on": "xy", "at": [2000, 4800, 0], "turn": 0, "size": [2100, 950, 820]},
    {"type": "fingers", "a": [2, 0], "b": [3, 0], "n": 5, "play": 0.1},
    {"type": "tabs", "face": {"at": [20, 0, 5]}, "into": [3, 0], "n": 2, "w": 10, "len": 0, "play": 0.1},
    {"type": "dogbone", "edges": [{"at": [10, 10, 5]}], "d": 3, "side": false},
    {"type": "boss", "spots": {"on": {"plane": {"face": {"at": [0, 0, 2]}}, "at": [[10, 10]]}}, "d": 7, "h": 12, "hole": 2.5, "deep": 0, "draft": 1, "ribs": 4, "reach": 5},
    {"type": "lip", "faces": [{"at": [19, 0, 20]}], "w": 1, "h": 2, "play": 0.15, "groove": false, "outside": false},
    {"type": "snap", "spots": {"on": {"plane": {"face": {"at": [0, 0, 2]}}, "at": [[10, 0]]}}, "turn": 0, "w": 6, "t": 1.6, "len": 12, "hook": 1.2, "angle": 35, "into": [], "play": 0.2},
    {"type": "gear", "on": "xy", "at": [0, 0, 0], "kind": "spur", "m": 2, "z": 20, "width": 8, "angle": 20, "helix": 0, "double": false, "bore": 5, "play": 0.1, "op": "new"},
    {"type": "gear", "kind": "inner", "m": 2, "z": 40, "width": 8},
    {"type": "pulley", "on": "xy", "at": [0, 0, 0], "belt": "gt2", "z": 20, "width": 7, "flange": 1, "bore": 5, "play": 0.1},
    {"type": "splined", "on": "xy", "at": [0, 0, 0], "n": 6, "inner": 16, "outer": 20, "b": 4, "len": 40, "op": "new"},
    {"type": "brick", "code": "//@ name: Clip\n//@ brick: clip | Clip\n//@ param: d | Cable | 6.0 | 1..40 | mm\nfn clip(p) { tube(p.d + 4, p.d, 10) - box(p.d * 0.7, 20, 30).move(0, 10, -10) }", "part": "clip", "values": {"d": 8}, "on": "xy", "at": [0, 0, 0], "op": "new"},
    {"type": "grid", "sketch": 3, "cell": "hex", "size": 8, "wall": 1.6, "border": 2, "whole": false, "depth": null},
    {"type": "sheet", "sketch": 1, "t": 1.5, "op": "new"},
    {"type": "sheet", "sketch": 1, "curves": [], "width": 40, "t": 1.5, "r": 1.5, "flip": false, "op": "new"},
    {"type": "flange", "edges": [{"at": [20, 0, 1.5]}], "len": 20, "angle": 90, "r": 1.5, "gap": [0, 0], "seat": "inside", "relief": 0},
    {"type": "fold", "face": {"at": [0, 0, 1.5]}, "line": {"line": [3, 1]}, "angle": 90, "r": 1.5, "k": 0.44, "flip": false},
    {"type": "unfold", "face": {"at": [0, 0, 1.5]}, "k": 0.44, "keep": true},
    {"type": "frame", "sketch": 1, "profile": "box", "size": [40, 40, 3, 0], "turn": 0, "corner": "miter"},
    {"type": "frame", "edges": [{"at": [100, 0, 0]}], "profile": "beam", "size": [46, 80, 3.8, 5.2], "corner": "butt", "drop": true},
    {"type": "route", "sketch": 1, "d": 12, "wall": 1, "r": 30},
    {"type": "route", "points": [{"free": [0, 0, 0]}, {"free": [0, 0, 80]}, {"free": [60, 0, 80]}], "d": 6, "wall": 0, "soft": true, "sag": 10},
    {"type": "weld", "edges": [{"at": [20, 0, 10]}], "a": 3, "dash": [30, 30]},
    {"type": "skin_pull", "sketch": 1, "curves": [], "a": 20, "b": 0, "taper": 0},
    {"type": "skin_turn", "sketch": 1, "axis": "z", "angle": 360},
    {"type": "skin_sweep", "sketch": 1, "path": 2, "twist": 0},
    {"type": "skin_loft", "sections": [[1, []], [2, []]], "smooth": true},
    {"type": "skin_fill", "sketch": 1, "rise": 0},
    {"type": "skin_fill", "edges": [{"at": [10, 0, 20]}], "rise": 4},
    {"type": "skin_copy", "faces": [{"at": [0, 0, 10]}], "d": 0},
    {"type": "stitch", "bodies": [], "tol": 0.01},
    {"type": "extend", "edges": [{"at": [10, 0, 20]}], "d": 5},
    {"type": "thicken", "bodies": [[4, 0]], "a": 2, "b": 0, "op": "new"},
    {"type": "trim", "bodies": [[4, 0]], "by": "xz", "keep": "front"},
    {"type": "trim", "bodies": [[4, 0]], "tool": [5, 0], "keep": "back", "drop": true},
    {"type": "cage", "cage": {"shape": "box", "size": [40, 30, 20], "n": [2, 2, 1], "mirror": [false, false, false], "edits": [{"do": "extrude", "faces": [[10, 0, 10]], "d": 15}, {"do": "move", "faces": [[10, 0, 25]], "by": [5, 0, 0]}, {"do": "scale", "faces": [[15, 0, 25]], "by": [0.5, 0.5, 1]}, {"do": "sharp", "edges": [[0, 0, -10]]}]}, "fine": 3, "op": "new"},
    {"type": "clay", "body": [2, 0], "strokes": [{"tool": "pull", "r": 6, "k": 0.6, "flip": false, "mirror": [true, false, false], "p": [[0, 0, 10], [2, 0, 10], [4, 0, 10]]}, {"tool": "smooth", "r": 8, "k": 0.5, "p": [[2, 0, 11]]}], "fine": 0},
    {"type": "combine", "target": [2, 0], "tools": [[3, 0]], "op": "join"},
    {"type": "split", "bodies": [[2, 0]], "by": "xz"},
    {"type": "split", "bodies": [[2, 0]], "by": "yz", "pins": {"kind": "loose", "n": 2, "d": 5, "depth": 6, "play": 0.3}},
    {"type": "move", "bodies": [[2, 0]], "shift": [10, 0, 0], "axis": "z", "angle": 45, "spin": [0, 0, 30], "copy": false},
    {"type": "lay_flat", "face": {"at": [20, 0, 5]}},
    {"type": "lay_flat", "face": {"body": [2, 0], "at": [0, 0, 0]}, "down": [0, 0, 1]},
    {"type": "scale", "bodies": [[2, 0]], "k": [2, 2, 2]},
    {"type": "warp", "bodies": [[2, 0]], "how": "bend", "axis": "z", "v": 90, "turn": 0, "from": 20, "to": 80},
    {"type": "warp", "how": "twist", "v": 120},
    {"type": "struts", "bodies": [[2, 0]], "d": 3, "mesh": false, "keep": false},
    {"type": "warp", "how": "taper", "v": 50},
    {"type": "warp", "how": "stretch", "v": 25, "slim": true},
    {"type": "mirror", "items": {"bodies": [[2, 0]]}, "plane": "yz", "join": true},
    {"type": "pattern_rect", "items": {"steps": [4]}, "a": "x", "n": 3, "gap": 12, "b": ["y", 2, 15]},
    {"type": "pattern_circ", "items": {"steps": [4]}, "axis": "z", "n": 6, "angle": 360},
    {"type": "pattern_path", "items": {"steps": [4]}, "path": 3, "n": 5, "gap": null, "align": true},
    {"type": "pattern_points", "items": {"bodies": [[2, 0]]}, "sketch": 3},
    {"type": "remove", "bodies": [[3, 0]]},
    {"type": "plane", "def": {"offset": ["xy", 20]}},
    {"type": "plane", "def": {"through": ["origin", {"corner": {"at": [20, 10, 10]}}, {"free": [0, 10, 10]}]}},
    {"type": "plane", "def": {"tangent": [{"at": [5, 0, 10]}, 0]}},
    {"type": "plane", "def": {"path": {"sketch": 3, "at": 50}}},
    {"type": "point", "def": {"at": [10, 0, 5]}},
    {"type": "point", "def": {"meet": ["z", "xy"]}},
    {"type": "axis", "def": {"points": ["origin", {"made": 6}]}},
    {"type": "axis", "def": {"planes": ["xz", {"made": 5}]}},
    {"type": "axis", "def": {"face": {"at": [5, 0, 10]}}}
]"#;
/// Beispiele aller Formen einer Skizze, für `list_options`.
pub fn shapes() -> Value {
    json!([
        {"type": "rectangle", "center": [0, 0], "width": 40, "height": "depth"},
        {"type": "rectangle", "corner": [0, 0], "width": 40, "height": 20, "radius": 3},
        {"type": "circle", "center": [10, 5], "diameter": 6},
        {"type": "polygon", "center": [0, 0], "sides": 6, "width": 10},
        {"type": "slot", "from": [0, 0], "to": [20, 0], "width": 5},
        {"type": "ellipse", "center": [0, 0], "width": 30, "height": 12},
        {"type": "path", "points": [[0, 0], [20, 0], [20, 10]], "closed": true},
        {"type": "arc", "from": [0, 0], "through": [5, 5], "to": [10, 0]},
        {"type": "curve", "points": [[0, 0], [10, 8], [20, 0]], "closed": false, "style": "through"},
        {"type": "conic", "from": [0, 0], "to": [20, 0], "corner": [10, 15], "fullness": 0.5},
        {"type": "arc_slot", "center": [0, 0], "from": [20, 0], "to": [0, 20], "width": 5},
        {"type": "text", "at": [0, 0], "text": "Hello", "size": 8, "font": "", "bold": true},
        {"type": "point", "at": [5, 5]},
        {"type": "section", "bodies": [[2, 0]], "tolerance": 0.05},
    ])
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum Draw {
    Rectangle { center: Option<[Num; 2]>, corner: Option<[Num; 2]>, width: Num, height: Num, radius: Option<Num> },
    Circle { center: [Num; 2], diameter: Num },
    Polygon { center: [Num; 2], sides: usize, width: Num },
    Slot { from: [Num; 2], to: [Num; 2], width: Num },
    Ellipse { center: [Num; 2], width: Num, height: Num },
    Path { points: Vec<[Num; 2]>, #[serde(default)] closed: bool },
    Arc { from: [Num; 2], through: [Num; 2], to: [Num; 2] },
    Curve { points: Vec<[Num; 2]>, #[serde(default)] closed: bool, #[serde(default)] style: Flow },
    Conic { from: [Num; 2], to: [Num; 2], corner: [Num; 2], fullness: Num },
    /// Gegen den Uhrzeigersinn von `from` nach `to`.
    ArcSlot { center: [Num; 2], from: [Num; 2], to: [Num; 2], width: Num },
    Text { at: [Num; 2], text: String, size: Num, #[serde(default)] font: String, #[serde(default)] bold: bool, #[serde(default)] italic: bool },
    Point { at: [Num; 2] },
    /// Was die Ebene aus den Körpern schneidet; ohne Angabe aus allen.
    Section { #[serde(default)] bodies: Vec<BodyId>, tolerance: Option<f64> },
}

struct Pen<'a> {
    sk: Sketch,
    v: &'a Vars,
    /// Körper für Schnitte; fehlt beim bloßen Prüfen der Beispiele.
    st: Option<std::sync::Arc<State>>,
}
impl Pen<'_> {
    fn pos(&self, p: &[Num; 2]) -> Result<V2, Error> {
        Ok([p[0].get(self.v)?, p[1].get(self.v)?])
    }
    /// Punkt an fester Stelle. Formeln werden zu Maßen vom Ursprung und folgen so ihren Parametern.
    fn put(&mut self, p: &[Num; 2]) -> Result<Id, Error> {
        let at = self.pos(p)?;
        let same = self.sk.points.iter().find(|(_, q)| dist2(**q, at) < 1e-9).map(|x| *x.0);
        if let Some(i) = same {
            return Ok(i);
        }
        let i = self.sk.point(at);
        if p.iter().all(|n| n.plain().is_some()) {
            self.sk.rule(Rule::Fix(i, at));
            return Ok(i);
        }
        for k in 0..2 {
            if at[k].abs() < 1e-9 {
                self.sk.rule(if k == 0 { Rule::Plumb(i, ORIGIN) } else { Rule::Level(i, ORIGIN) });
            } else {
                let g = if k == 0 { Gauge::DistX(ORIGIN, i) } else { Gauge::DistY(ORIGIN, i) };
                let n = if at[k] < 0.0 { p[k].plain().map_or_else(|| Num(format!("-({})", p[k].0)), |x| (-x).into()) } else { p[k].clone() };
                self.sk.dim(g, n);
            }
        }
        Ok(i)
    }
    fn size(&self, n: &Num) -> Result<f64, Error> {
        n.get(self.v).and_then(|x| if x > 0.0 { Ok(x) } else { Err(Error::Size) })
    }
    fn draw(&mut self, d: Draw) -> Result<(), Error> {
        match d {
            Draw::Rectangle { center, corner, width, height, radius } => {
                let s = [self.size(&width)?, self.size(&height)?];
                let l = if let Some(c) = corner {
                    let a = self.put(&c)?;
                    self.sk.add_rect(At::Old(a), add2(self.sk.pt(a), s))
                } else {
                    let c = self.put(&center.unwrap_or_else(|| ["0".into(), "0".into()]))?;
                    self.sk.add_rect_center(At::Old(c), add2(self.sk.pt(c), mul2(s, 0.5)))
                };
                for (i, n) in [(0, width), (1, height)] {
                    if let Some([a, b]) = self.sk.ends(l[i]) {
                        self.sk.dim(Gauge::Dist(a, b), n);
                    }
                }
                if let Some(r) = radius {
                    let x = r.get(self.v)?;
                    if x > 0.0 {
                        if x * 2.0 >= s[0].min(s[1]) {
                            return Err(Error::Size);
                        }
                        let mut arcs = vec![];
                        for i in 0..4 {
                            arcs.push(self.sk.round_corner(l[i], l[(i + 1) % 4], x, false)?);
                        }
                        // Ein Maß genügt, die übrigen Ecken folgen ihm.
                        for rule in self.sk.rules.values_mut() {
                            if let Rule::Dim { gauge: Gauge::Radius(c), value, .. } = rule {
                                if arcs.contains(c) {
                                    *value = r.clone();
                                }
                            }
                        }
                    }
                }
            }
            Draw::Circle { center, diameter } => {
                let c = self.put(&center)?;
                let r = self.size(&diameter)? / 2.0;
                let k = self.sk.add_circle(At::Old(c), r);
                self.sk.dim(Gauge::Diameter(k), diameter);
            }
            Draw::Polygon { center, sides, width } => {
                let c = self.put(&center)?;
                let w = self.size(&width)?;
                let p = add2(self.sk.pt(c), [w / 2.0, 0.0]);
                let l = self.sk.add_ngon(At::Old(c), p, sides, true);
                // Der innere Hilfskreis kommt zuletzt und trägt die Schlüsselweite.
                if let Some(k) = self.sk.curves.keys().next_back().copied() {
                    self.sk.dim(Gauge::Diameter(k), width);
                }
                self.sk.rule(Rule::Vertical(l[l.len() - 1]));
            }
            Draw::Slot { from, to, width } => {
                let (a, b) = (self.put(&from)?, self.put(&to)?);
                let w = self.size(&width)?;
                let v = self.sk.add_slot(At::Old(a), At::Old(b), w)?;
                self.sk.dim(Gauge::Diameter(v[1]), width);
            }
            Draw::Ellipse { center, width, height } => {
                let c = self.put(&center)?;
                let (w, h) = (self.size(&width)? / 2.0, self.size(&height)? / 2.0);
                let a = self.sk.point(add2(self.sk.pt(c), [w, 0.0]));
                self.sk.add(Shape::Ellipse { c, a, r: h });
            }
            Draw::Path { points, closed } => {
                let v = points.iter().map(|p| self.put(p)).collect::<Result<Vec<_>, _>>()?;
                let n = v.len();
                if n < 2 {
                    return Err(Error::Size);
                }
                for i in 0..if closed { n } else { n - 1 } {
                    if v[i] != v[(i + 1) % n] {
                        self.sk.add(Shape::Line { a: v[i], b: v[(i + 1) % n] });
                    }
                }
            }
            Draw::Arc { from, through, to } => {
                let (a, b, m) = (self.put(&from)?, self.put(&to)?, self.pos(&through)?);
                self.sk.add_arc3(At::Old(a), At::Old(b), m)?;
            }
            Draw::Curve { points, closed, style } => {
                let p = points.iter().map(|p| self.put(p)).collect::<Result<Vec<_>, _>>()?;
                if p.len() < 2 {
                    return Err(Error::Size);
                }
                if style == Flow::Handles {
                    self.sk.add_handles(&p.into_iter().map(At::Old).collect::<Vec<_>>(), closed)?;
                } else {
                    self.sk.add(Shape::Spline { p, closed, flow: style });
                }
            }
            Draw::Conic { from, to, corner, fullness } => {
                let (a, b, k) = (self.put(&from)?, self.put(&to)?, self.put(&corner)?);
                let rho = fullness.get(self.v)?;
                self.sk.add_conic(At::Old(a), At::Old(b), At::Old(k), rho)?;
            }
            Draw::ArcSlot { center, from, to, width } => {
                let (c, a, b) = (self.put(&center)?, self.put(&from)?, self.pos(&to)?);
                let w = self.size(&width)?;
                let v = self.sk.add_slot_arc(At::Old(c), At::Old(a), b, true, w)?;
                self.sk.dim(Gauge::Diameter(v[2]), width);
            }
            Draw::Text { at, text, size, font, bold, italic } => {
                let at = self.put(&at)?;
                let size = self.size(&size)?;
                self.sk.add(Shape::Text { at, text, font, size, bold, italic, angle: 0.0 });
            }
            Draw::Point { at } => _ = self.put(&at)?,
            Draw::Section { bodies, tolerance } => {
                let Some(st) = &self.st else { return Ok(()) };
                let f = st.plane(&self.sk.on)?;
                let list: Vec<_> = st.bodies.iter().filter(|b| bodies.is_empty() || bodies.contains(&b.id)).collect();
                let loops: Vec<Vec<V2>> = list.iter().flat_map(|b| outline::cut(&b.solid, &f)).collect();
                let size = list.iter().fold(0.0, |m: f64, b| b.solid.bounds().size().into_iter().fold(m, f64::max));
                if self.sk.add_outline(&loops, tolerance.filter(|t| *t > 0.0).unwrap_or_else(|| outline::fine(size)), self.v).is_empty() {
                    return Err(Error::NoSection);
                }
            }
        }
        Ok(())
    }
}

/// Führt ein Werkzeug des 3D-Bereichs aus.
pub fn run(app: &mut App, name: &str, v: Value) -> Res<Out> {
    if super::make::NAMES.contains(&name) {
        return super::make::run(app, name, v);
    }
    let mut a: Args = read(v)?;
    match name {
        "new_model" => {
            app.cad_new();
            let d = app.mm().ok_or("")?;
            if let Some(n) = a.name {
                d.title = n;
            }
            return describe(app, false).map(Out::Json);
        }
        "open_model" => {
            let fixed = open(app, &a.path)?;
            let mut v = describe(app, false)?;
            if fixed {
                v["notes"] = json!(["The mesh had gaps. They were closed."]);
            }
            return Ok(Out::Json(v));
        }
        "list_models" => {
            let now = app.m().map(|d| d.uid);
            let v: Vec<Value> = app.cad.docs.iter().map(|d| json!({"model": d.uid, "name": d.title, "bodies": d.design.state().bodies.len(), "steps": d.design.model.steps.len(), "unsaved_changes": d.dirty(), "current": Some(d.uid) == now})).collect();
            return Ok(Out::Json(json!({"models": v})));
        }
        "to_relief" => {
            let i = app.docs.iter().position(|d| d.uid == a.document).ok_or("There is no open image with this number.")?;
            let d = &app.docs[i];
            let b = d.comp.output(&d.doc).0;
            app.cad_new();
            app.cad_image(&b, true);
            // Das Formular steht mit seinen Vorgaben offen; hier wird es gleich abgeschlossen.
            let f = app.mm().and_then(|d| if let Mode::Form(f) = &mut d.mode { Some(f) } else { None }).ok_or("The image could not be converted.")?;
            if let Kind::Relief { width, base, height, .. } = &mut f.kind {
                for (to, n) in [(width, a.width), (base, a.base), (height, a.height)] {
                    if let Some(n) = n {
                        *to = n;
                    }
                }
            }
            f.stale = true;
            app.form_apply();
            app.form_end(true);
            return describe(app, false).map(Out::Json);
        }
        _ => {}
    }

    let i = app.cad.docs.iter().position(|d| d.uid == a.model).ok_or_else(|| format!("There is no open model with the number {}. See list_models.", a.model))?;
    app.set_space(true);
    app.cad.cur = i;
    let (limits, work, beam) = (app.set.print3d, app.set.shop, app.cad.beam.clone());
    let d = &mut app.cad.docs[i];
    if matches!(d.mode, Mode::Form(_) | Mode::Sketch(_)) {
        return Err("The user is editing a sketch or a step in this model. It has to be finished first.".into());
    }
    if !matches!(d.mode, Mode::Sheet(_)) {
        d.mode = Mode::Idle;
    }
    let label = |k: &Kind| super::form::kind_name(k).to_string();
    match name {
        "describe_model" => return describe(app, a.details).map(Out::Json),
        "view_model" => {
            let mut c = Camera { persp: false, ..d.cam };
            match a.view.as_deref() {
                None | Some("current") => c = d.cam,
                Some(v) => c.look(side(v)?),
            }
            if matches!(a.view.as_deref(), Some("top" | "bottom")) {
                c.yaw = 0.0;
            }
            c.fit(&d.bounds(), 4.0 / 3.0);
            let w = a.max_size.unwrap_or(1024).clamp(64, 2048) as usize;
            return png(d.picture(w, w * 3 / 4, &c)).map(Out::Image).ok_or_else(|| "The view could not be drawn.".into());
        }
        "add_sketch" => {
            let on: PlaneRef = read(plane(&a.plane))?;
            let mut pen = Pen { sk: Sketch::new(on), v: &d.design.vars, st: Some(d.design.state()) };
            for (i, s) in a.shapes.into_iter().enumerate() {
                let kind = s["type"].as_str().unwrap_or_default().to_string();
                let s: Draw = serde_json::from_value(s).map_err(|e| format!("Shape {}: {e}. See list_options with kind shapes.", i + 1))?;
                pen.draw(s).map_err(|e| format!("Shape {} ({kind}): {}", i + 1, say(e)))?;
            }
            let sketch = pen.sk;
            let k = Kind::Sketch { sketch };
            let id = d.design.add(&label(&k), k).map_err(say)?;
            rename(d, id, a.name);
        }
        "add_feature" => {
            let k = feature(a.feature)?;
            let id = d.design.add(&label(&k), k).map_err(say)?;
            // Verbrauchte Skizzen verschwinden wie beim Arbeiten von Hand.
            let used = pixelflop_cad::model::uses(&d.design.model.step(id).ok_or("")?.kind);
            for s in &mut d.design.model.steps {
                if used.contains(&s.id) && matches!(s.kind, Kind::Sketch { .. }) {
                    s.hidden = true;
                }
            }
            rename(d, id, a.name);
        }
        "edit_step" => {
            let s = d.design.model.step(a.step).cloned().ok_or_else(|| format!("There is no step {}. See describe_model.", a.step))?;
            if a.delete {
                let users = d.design.users(a.step);
                if !users.is_empty() {
                    return Err(format!("Other steps need this one: {users:?}. Delete those first."));
                }
                d.design.edit(t("Schritt löschen", "Delete Step"), |m| m.steps.retain(|x| x.id != a.step));
            } else {
                // Manche Modelle packen die Änderung noch einmal ein, wie bei add_feature.
                let inner = a.changes.as_object().filter(|c| c.len() == 1).and_then(|c| c.get("feature")).filter(|f| f.is_object());
                if let Some(c) = inner.unwrap_or(&a.changes).as_object() {
                    let mut v = serde_json::to_value(&s.kind).map_err(|e| e.to_string())?;
                    if matches!(s.kind, Kind::Sketch { .. }) {
                        let mut k = s.kind.clone();
                        dims(&mut k, c)?;
                        d.design.replace(&label(&s.kind), a.step, k).map_err(say)?;
                    } else {
                        let o = v.as_object_mut().ok_or("")?;
                        for (k, x) in c {
                            o.insert(k.clone(), x.clone());
                        }
                        d.design.replace(&label(&s.kind), a.step, feature(v)?).map_err(say)?;
                    }
                }
                if let Some(off) = a.suppress {
                    d.design.edit(t("Schritt unterdrücken", "Suppress Step"), |m| m.steps.iter_mut().filter(|x| x.id == a.step).for_each(|x| x.off = off));
                }
                rename(d, a.step, a.name);
            }
        }
        "arrange_steps" => arrange(d, &a)?,
        "set_parameter" => {
            let n = a.name.unwrap_or_default();
            if a.delete {
                d.design.edit(t("Parameter löschen", "Delete Parameter"), |m| m.params.retain(|p| p.name != n));
            } else {
                if !valid_name(&n) {
                    return Err(format!("{n:?} is not possible as a name. Use letters, digits and _ and no unit."));
                }
                let x = a.value.ok_or("Missing argument: value")?;
                let old = d.design.model.clone();
                d.design.edit("Parameter", |m| match m.params.iter_mut().find(|p| p.name == n) {
                    Some(p) => {
                        p.expr = x;
                        p.note = a.note.unwrap_or_else(|| p.note.clone());
                    }
                    None => m.params.push(Param { name: n, expr: x, note: a.note.unwrap_or_default() }),
                });
                if let Some(e) = d.design.param_errors.iter().flatten().next().cloned() {
                    if d.design.model != old {
                        d.design.undo();
                    }
                    return Err(say(e));
                }
            }
        }
        "set_body" => {
            let b = a.body.ok_or("Missing argument: body")?;
            d.design.state().body(b).map_err(say)?;
            let c = a.color.as_deref().map(crate::mcp::color).transpose()?;
            let m = a.material.map(|m| MATERIALS.iter().position(|x| x.1.eq_ignore_ascii_case(&m) || x.0.eq_ignore_ascii_case(&m)).ok_or_else(|| format!("Unknown material {m}. Known: {}", MATERIALS.map(|m| m.1).join(", ")))).transpose()?;
            let coat = a.surface.map(|s| Coat::find(&s).ok_or_else(|| format!("Unknown surface {s}. See list_options with kind surfaces."))).transpose()?;
            d.design.edit(t("Körper ändern", "Change Body"), |x| {
                let l = x.look_mut(b);
                l.name = a.name.unwrap_or_else(|| l.name.clone());
                if let Some(m) = m {
                    l.dress(m);
                }
                if let Some(c) = coat {
                    c.put(l);
                }
                l.color = c.map(|c| [c[0], c[1], c[2]]).or(l.color);
                l.hidden = a.visible.map_or(l.hidden, |v| !v);
                l.gloss = a.gloss.map(|v| v.clamp(0.0, 1.0)).or(l.gloss);
                l.metal = a.metal.or(l.metal);
                l.clear = a.transparency.map(|v| v.clamp(0.0, 1.0)).or(l.clear);
                if let Some(g) = a.texture {
                    l.skin = g.map(|grain| Skin { grain, size: grain.usual() });
                }
                if let (Some(s), Some(v)) = (&mut l.skin, a.texture_size) {
                    s.size = v.clamp(0.5, 2000.0);
                }
            });
        }
        "check_model" => {
            let st = d.design.state();
            let v: Vec<Value> = st
                .bodies
                .iter()
                .map(|b| {
                    let p = inspect::print_check(&b.solid, limits.angle, limits.room);
                    let best = pixelflop_cad::parts::poses(&b.solid, limits.angle, limits.room).first().map(|p| json!({"down": r3(p.down), "overhang_area": r1(p.overhang), "bed_contact_area": r1(p.bed), "height": r1(p.height), "fits_printer": p.fits}));
                    json!({
                        "best_orientation": best, "body": b.id, "name": d.body_name(b.id), "watertight": p.closed, "separate_parts": p.parts, "fits_printer": p.fits,
                        "needs_supports": p.overhang > 1.0, "overhang_area": r1(p.overhang), "bed_contact_area": r1(p.bed),
                        "thinnest_wall": p.thin.is_finite().then(|| r1(p.thin)), "thinnest_at": r3(p.thin_at), "wall_ok": p.thin >= limits.wall - 1e-6,
                    })
                })
                .collect();
            let clash: Vec<Value> = super::clashes(d).into_iter().map(|(a, b, v)| json!({"bodies": [a, b], "volume": r1(v)})).collect();
            return Ok(Out::Json(json!({"model": d.uid, "bodies": v, "overlaps": clash, "printer": {"room": limits.room, "overhang_angle": limits.angle, "thinnest_printable_wall": limits.wall}})));
        }
        "set_component" => {
            let id = match (a.component, a.copy_of) {
                (Some(c), _) => c,
                (None, Some(c)) => d.copy_comp(c).ok_or_else(|| format!("There is no component {c}. See describe_model."))?,
                (None, None) => {
                    let st = d.design.state();
                    if let Some(b) = a.bodies.iter().find(|b| st.body(**b).is_err()) {
                        let all = st.bodies.iter().map(|b| format!("[{}, {}]", b.id.0, b.id.1)).collect::<Vec<_>>().join(", ");
                        return Err(format!("There is no body [{}, {}]. A body is a pair [step, index]. This model has {all}. Give several bodies as separate pairs, for example [[2, 0], [7, 0]].", b.0, b.1));
                    }
                    d.add_comp(a.bodies).ok_or("Give bodies for a new component, copy_of for a copy, or component to change one.")?
                }
            };
            if d.design.model.asm.comp(id).is_none() {
                return Err(format!("There is no component {id}. See describe_model."));
            }
            d.design.tweak(t("Bauteil", "Component"), |m| {
                if a.delete {
                    return m.asm.remove(id);
                }
                let Some(c) = m.asm.comp_mut(id) else { return };
                c.name = a.name.unwrap_or_else(|| c.name.clone());
                c.fixed = a.fixed.unwrap_or(c.fixed);
                c.hidden = a.visible.map_or(c.hidden, |v| !v);
                c.shift = a.position.unwrap_or_else(|| c.shift.clone());
                c.turn = a.rotation.unwrap_or_else(|| c.turn.clone());
            });
            d.design.settle();
        }
        "add_joint" => {
            let (b, f) = (spot(d, &a.moving)?, spot(d, &a.against)?);
            let id = d.add_joint(a.way.unwrap_or(Way::Turn), a.keep.unwrap_or(false), b, f).map_err(say)?;
            if let (Some(n), Some(j)) = (a.name, d.design.model.asm.joint_mut(id)) {
                j.name = n;
            }
        }
        "set_joint" => {
            let id = a.joint.ok_or("Missing argument: joint")?;
            let way = d.design.model.asm.joint(id).ok_or_else(|| format!("There is no joint {id}. See describe_model."))?.way;
            if a.follow.is_some_and(|f| f == id || d.design.model.asm.joint(f).is_none()) {
                return Err("follow must be the number of another joint.".into());
            }
            let v: Option<Vec<Num>> = if a.values.is_null() { None } else { Some(read(a.values)?) };
            let n = way.free().len();
            if v.as_ref().is_some_and(|v| v.len() > n) {
                return Err(format!("This joint has {n} values."));
            }
            d.design.edit(t("Gelenk", "Joint"), |m| {
                if a.delete {
                    return m.asm.remove_joint(id);
                }
                let Some(j) = m.asm.joint_mut(id) else { return };
                j.name = a.name.unwrap_or_else(|| j.name.clone());
                j.off = a.suppress.unwrap_or(j.off);
                v.into_iter().flatten().enumerate().for_each(|(i, v)| j.value[i] = v);
                for (to, l) in [(&mut j.min, a.min), (&mut j.max, a.max)] {
                    l.into_iter().flatten().take(n).enumerate().for_each(|(i, v)| to[i] = v);
                }
                if let Some(f) = a.follow {
                    j.follow = Some(Follow { joint: f, ratio: a.ratio.unwrap_or_else(|| 1.0.into()) });
                }
            });
        }
        "sweep_joint" => {
            let id = a.joint.ok_or("Missing argument: joint")?;
            let j = d.design.model.asm.joint(id).ok_or_else(|| format!("There is no joint {id}. See describe_model."))?;
            let turn = *j.way.free().get(a.axis).ok_or("This joint has no such motion.")?;
            if j.off || j.follow.is_some() {
                return Err("This joint is suppressed or follows another one. Sweep the joint that drives it.".into());
            }
            let air = a.clearance.unwrap_or(0.0).clamp(0.0, 1000.0);
            let s = pixelflop_cad::sweep::sweep(&d.design.model, &d.design.state(), &d.design.vars, id, a.axis, a.range, air, &|b| d.hidden(b), &|_| true).ok_or("This joint cannot be moved.")?;
            let meet = |m: Option<pixelflop_cad::sweep::Meet>| m.map(|m| json!({"at": r1(m.at), "bodies": m.pair, "names": m.pair.map(|b| d.body_name(b)), "point": r3(m.p), "distance": r1(m.gap)}));
            let side = |i: usize| json!({"too_close": meet(s.near[i]), "contact": meet(s.hit[i]), "chain_stops": s.stuck[i].map(r1)});
            let free = s.free(true);
            let o = json!({"model": d.uid, "joint": id, "unit": if turn { "degrees" } else { "mm" }, "start": r1(s.start), "range": s.range.map(r1), "downward": side(0), "upward": side(1), "free_range": free.map(r1), "overlapping_at_start": s.base});
            if a.set_limits && free != s.range {
                d.limit_joint(id, &[(a.axis, free)]);
            }
            return Ok(Out::Json(o));
        }
        "bolt_holes" => {
            use pixelflop_cad::bolts::{Hold, Wish, suit};
            let wish = Wish { head: a.head.unwrap_or_default(), washers: a.washers.unwrap_or(true) };
            let st = d.world.state.clone();
            let list: Vec<_> = d.bolt_spots(&a.bodies).into_iter().map(|s| { let b = suit(&s, wish, &st); (s, b) }).collect();
            if let Some(i) = a.only.iter().find(|i| **i >= list.len()) {
                return Err(format!("There is no place {i}. Found: {}.", list.len()));
            }
            let v: Vec<Value> = list
                .iter()
                .enumerate()
                .map(|(i, (s, b))| {
                    let b = b.as_ref().map(|b| json!({"screw": b.head, "size": b.size, "length": b.len, "grip": r1(b.grip), "washers": b.washers(), "held_by": match b.hold { Hold::Nut => "nut", Hold::Thread => "thread", Hold::Insert => "insert" }, "collides": b.tight, "engages_too_little": b.short}));
                    json!({"place": i, "at": r3(s.center()), "axis": r3(s.a), "smallest_hole": r1(s.d()), "bodies": s.bodies(), "suggestion": b})
                })
                .collect();
            let mut o = json!({"model": d.uid, "places": v});
            if a.add {
                let pick: Vec<_> = list.into_iter().enumerate().filter(|(i, _)| a.only.is_empty() || a.only.contains(i)).filter_map(|(_, x)| x.1).collect();
                if !pick.is_empty() {
                    o["added_steps"] = json!(d.add_bolts(&pick, a.thread));
                }
            }
            return Ok(Out::Json(o));
        }
        "parts_list" => {
            let v: Vec<Value> = super::assembly::parts_list(d).into_iter().map(|l| json!({"name": l.name, "quantity": l.count, "material": l.material, "grams_each": r1(l.weight), "size": r3(l.size)})).collect();
            return Ok(Out::Json(json!({"model": d.uid, "parts": v})));
        }
        "cut_list" => {
            use super::shop;
            let list = shop::rows(d);
            let (bar, kerf) = (a.bar.unwrap_or(work.bar).clamp(1.0, 1e6), a.kerf.unwrap_or(work.kerf).clamp(0.0, 100.0));
            let v: Vec<Value> = list
                .iter()
                .map(|r| {
                    let bends: Vec<Value> = r.member.bends.iter().map(|b| json!({"straight_before": r3([b[0]; 3])[0], "rotation": r1(b[1]), "angle": r1(b[2]), "radius": r1(b[3])})).collect();
                    json!({"section": r.what, "length": r1(r.member.len), "cut_angles": r.member.cuts.map(|c| r1(c.abs())), "quantity": r.bodies.len(), "grams_each": r1(r.weight), "bodies": r.bodies, "bends": bends, "straight_after": r1(r.member.tail)})
                })
                .collect();
            let bars: Vec<Value> = shop::bars(&list, bar, kerf).into_iter().map(|b| json!({"section": b.what, "bars": b.list.map(|l| l.into_iter().map(|x| x.into_iter().map(r1).collect::<Vec<_>>()).collect::<Vec<_>>()), "total_length": r1(b.total)})).collect();
            let welds: Vec<Value> = shop::welds(d).into_iter().map(|(a, l, n)| json!({"throat": a, "length": r1(l), "seams": n})).collect();
            return Ok(Out::Json(json!({"model": d.uid, "members": v, "bar_length": bar, "saw_cut": kerf, "bars": bars, "welds": welds})));
        }
        "flat_pattern" => {
            use super::shop;
            let b = a.body.ok_or("Missing argument: body")?;
            d.here().body(b).map_err(say)?;
            let src = shop::sources(d, &[b]);
            let s = src.first().ok_or("There is no such body.")?;
            let f = pixelflop_cad::nest::flat_of(&s.2, a.k.unwrap_or(work.k)).map_err(say)?;
            let bends: Vec<Value> = f.bends.iter().map(|b| json!({"from": b.a.map(r1), "to": b.b.map(r1), "angle": r1(b.angle), "radius": r1(b.r), "up": b.up})).collect();
            let mut o = json!({"body": b, "size": f.size().map(r1), "thickness": r1(f.t), "cut_length": r1(f.cut_length()), "bends": bends});
            if !a.path.as_os_str().is_empty() {
                let p = drawing_path(a.path, a.overwrite)?;
                store(&p, shop::text_of(&shop::labelled(&s.1, &f), &p).as_bytes())?;
                o["saved"] = json!(p.display().to_string());
            }
            return Ok(Out::Json(o));
        }
        "nest_parts" => {
            use super::shop;
            use pixelflop_cad::nest::{Drawing, Piece, Stock as Plate, nest};
            let w = work.stock;
            let s = Plate { size: a.sheet.unwrap_or(w.size), gap: a.gap.unwrap_or(w.gap).max(0.0), margin: a.margin.unwrap_or(w.margin).max(0.0), turns: a.turns.unwrap_or(w.turns).clamp(1, 72) };
            let (items, miss) = shop::flatten(&shop::sources(d, &a.bodies), a.k.unwrap_or(work.k));
            if items.is_empty() {
                return Err("None of the bodies is a plate or a bent sheet.".into());
            }
            let path = if a.path.as_os_str().is_empty() { None } else { Some(drawing_path(a.path, true)?) };
            let sorts = shop::sorts(&items);
            let (mut out, mut draws) = (vec![], vec![]);
            for (material, t, list) in &sorts {
                let p: Vec<Piece> = list.iter().map(|i| Piece { name: items[*i].name.clone(), flat: items[*i].flat.clone(), count: items[*i].ids.len() * a.copies.unwrap_or(1).clamp(1, 1000) }).collect();
                let since = std::time::Instant::now();
                let plan = nest(&p, &s, &|| since.elapsed().as_secs() > 30).map_err(say)?;
                let spots: Vec<Value> = plan.spots.iter().map(|x| json!({"part": p[x.piece].name, "sheet": x.sheet + 1, "rotation": r1(x.angle.to_degrees()), "position": x.at.map(r1)})).collect();
                out.push(json!({"material": MATERIALS.get(*material).map(|m| m.1), "thickness": r1(*t), "sheets": plan.sheets, "used_percent": r1(plan.used * 100.0), "placed": spots}));
                draws.extend((0..plan.sheets).map(|i| Drawing::sheet(&p, &plan, &s, i)));
            }
            let mut o = json!({"sheet": s.size, "groups": out, "not_flat": miss});
            if let Some(p) = path {
                let files = shop::numbered(&p, draws.len());
                if let Some(p) = files.iter().find(|p| !a.overwrite && p.exists()) {
                    return Err(format!("{} {}", t("Die Datei gibt es schon:", "The file already exists:"), p.display()));
                }
                for (p, d) in files.iter().zip(&draws) {
                    store(p, shop::text_of(d, p).as_bytes())?;
                }
                o["saved"] = json!(files.iter().map(|p| p.display().to_string()).collect::<Vec<_>>());
            }
            return Ok(Out::Json(o));
        }
        "set_variant" => {
            let n = a.name.ok_or("Missing argument: name")?;
            let v: std::collections::BTreeMap<String, Num> = if a.values.is_null() { Default::default() } else { read(a.values)? };
            if let Some(p) = v.keys().find(|k| !d.design.model.params.iter().any(|p| p.name == **k)) {
                return Err(format!("There is no parameter {p}. Create it with set_parameter first."));
            }
            d.design.edit(t("Varianten", "Variants"), |m| {
                let i = m.variants.iter().position(|x| x.name == n);
                if a.delete {
                    return if let Some(i) = i { _ = m.variants.remove(i) };
                }
                let i = i.unwrap_or_else(|| {
                    m.variants.push(Variant { name: n.clone(), values: Default::default() });
                    m.variants.len() - 1
                });
                m.variants[i].values.extend(v);
                if a.pick {
                    m.use_variant(i);
                }
            });
        }
        "render_model" => {
            let base = a.shot()?;
            let mut c = Camera { persp: true, ..d.cam };
            if let Some(v) = a.view.as_deref().filter(|v| *v != "current") {
                c.look(side(v)?);
            }
            let [w, h] = a.pixels.unwrap_or([1024, 768]).map(|v| v.clamp(64, 4096));
            d.pose();
            c.fit(&d.extent(), w as f64 / h as f64);
            let mut shot = Shot { w, h, rays: a.quality.unwrap_or(48).clamp(1, 1000) as _, ..base };
            if let Some(n) = &a.camera {
                let v = &d.design.model.views[camera(d, n)?];
                c = v.cam;
                if let Some(l) = v.lens {
                    shot.lens = Lens { mm: a.focal_length.unwrap_or(l.mm), blur: a.blur.unwrap_or(l.blur), focus: a.focus.or(l.focus) };
                }
            }
            let bad = "The model could not be rendered.";
            let parts = d.render_parts();
            if a.layers {
                let (names, title) = (d.part_names(), super::cad_stem(&d.title));
                let mut doc = super::studio::picture(beam.as_deref(), &parts, &c, &shot, &title, Some(&names), &|_| true).ok_or(bad)?;
                doc.layers.extend(d.note_layer(&c, w as u32, h as u32, Some(shot.lens.far())));
                app.add_doc(doc, title, None, t("Gerendert", "Rendered"));
                let d = app.docs.last().ok_or(bad)?;
                return Ok(Out::Json(json!({"document": d.uid, "layers": d.doc.layers.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), "saved_selections": d.doc.channels.iter().map(|c| c.name.as_str()).collect::<Vec<_>>()})));
            }
            let b = super::beam::render(beam.as_deref(), &parts, &c, &shot, &|_| true).and_then(|p| PixelBuf::from_raw(w as u32, h as u32, p)).ok_or(bad)?;
            let b = super::mark::stamp(b, d.note_layer(&c, w as u32, h as u32, Some(shot.lens.far())));
            let o = flat::ExportOptions { format: flat::Format::Png, ..Default::default() };
            let b = flat::encode(&b, &Default::default(), &o).map_err(|e| msg(e.message(de())).to_string())?;
            if a.path.as_os_str().is_empty() {
                return Ok(Out::Image(b));
            }
            let p = target(a.path, a.overwrite)?;
            write_atomic(&p, &b).map_err(|e| format!("{}: {}", p.display(), msg(e.message(de()))))?;
            return Ok(Out::Json(json!({"saved": p.display().to_string(), "bytes": b.len()})));
        }
        "line_drawing" => {
            let mut c = d.cam;
            if let Some(v) = a.view.as_deref().filter(|v| *v != "current") {
                c.look(side(v)?);
            }
            let size = a.pixels.unwrap_or([1920, 1280]).map(|v| v.clamp(64, 8000));
            d.pose();
            c.fit(&d.extent(), size[0] as f64 / size[1] as f64);
            if let Some(n) = &a.camera {
                c = d.design.model.views[camera(d, n)?].cam;
            }
            let ask = super::inked::InkAsk { size, wide: a.line_width.unwrap_or(2.5).clamp(0.2, 50.0), hidden: a.hidden.unwrap_or(true), soft: a.soft, paper: !a.transparent, ..Default::default() };
            let (doc, title) = (d.inked(&ask, &c).map_err(say)?, super::cad_stem(&d.title));
            app.add_doc(doc, title, None, super::cmd::CadCmd::Inked.name());
            let d = app.docs.last().ok_or("The drawing could not be made.")?;
            return Ok(Out::Json(json!({"document": d.uid, "layers": d.doc.layers.iter().map(|l| l.name.as_str()).collect::<Vec<_>>()})));
        }
        "set_building" => {
            if a.add_storey {
                let usual = super::building::Plan::default();
                let plan = super::building::Plan { slab: a.slab.as_ref().is_none_or(|t| t.0.trim() != "0"), t: a.slab.clone().filter(|t| t.0.trim() != "0").unwrap_or(usual.t), copy: a.copy_walls.unwrap_or(true) };
                let id = d.floor_add(&plan).map_err(say)?;
                if let Some(n) = &a.name {
                    d.floor_name(id, n);
                }
            } else if let Some(n) = &a.name {
                let p = a.storey.ok_or("Missing argument: storey")?;
                if !d.floors().iter().any(|f| f.plane == p) {
                    return Err(format!("There is no storey {p}."));
                }
                d.floor_name(p, n);
            }
            for r in &a.rooms {
                let st = d.design.state();
                let row = d.rooms().into_iter().find(|x| {
                    st.signs.iter().any(|s| matches!(s, pixelflop_cad::house::Sign::Room { wall, room, .. } if wall.0 == x.wall && room.at == x.at && (r.at[2] - x.at[2]).abs() < x.h && pixelflop_cad::make::inside(&room.rim, d.room_spot(x.wall, r.at))))
                });
                d.room_name(&row.ok_or(format!("There is no room at {:?}.", r.at))?, &r.name);
            }
            d.touch();
            return Ok(Out::Json(building(d)));
        }
        "add_label" => {
            use pixelflop_cad::notes::Sort;
            let color = a.color.as_deref().map(crate::mcp::color).transpose()?.map(|c| [c[0], c[1], c[2]]);
            d.pose();
            if let Some(id) = a.label.filter(|_| a.delete) {
                if !d.design.model.notes.iter().any(|n| n.id == id) {
                    return Err(format!("There is no label {id}."));
                }
                d.note = Some(id);
                d.note_drop();
            } else {
                let sort = a.kind.unwrap_or(if a.to.is_some() { Sort::Size } else { Sort::Text });
                let id = match a.label {
                    Some(id) if d.design.model.notes.iter().any(|n| n.id == id) => id,
                    Some(id) => return Err(format!("There is no label {id}.")),
                    None => {
                        let spot = |p: Option<V3>, n: &str| p.ok_or(format!("Missing argument: {n}")).and_then(|p| d.note_near(p).ok_or_else(|| "There is no visible body.".into()));
                        let first = spot(a.at, "at")?;
                        let second = if sort == Sort::Size { Some(spot(a.to, "to")?) } else { None };
                        let cam = d.cam;
                        d.note_add(sort, first, second, a.text.clone(), &cam)
                    }
                };
                d.design.edit(super::mark::note_name(sort), |m| {
                    if let Some(n) = m.notes.iter_mut().find(|n| n.id == id) {
                        n.text = a.text.unwrap_or_else(|| n.text.clone());
                        n.off = a.offset.unwrap_or(n.off);
                        n.color = color.unwrap_or(n.color);
                        n.size = a.size.map_or(n.size, |v| v.clamp(0.3, 5.0));
                        n.hidden = a.visible.map_or(n.hidden, |v| !v);
                    }
                });
                d.touch();
            }
        }
        "save_animation" => {
            let shot = a.shot()?;
            let p = target(a.path, a.overwrite)?;
            let format = match pixelflop_core::io::extension(&p).as_str() {
                "gif" => flat::Format::Gif,
                "webp" => flat::Format::WebP,
                "png" => flat::Format::Png,
                _ => return Err("Animations can be saved as gif, webp or png.".into()),
            };
            if let Some(k) = a.keys.iter().find(|k| d.design.model.asm.joint(k.joint).is_none()) {
                return Err(format!("There is no joint {}. See describe_model.", k.joint));
            }
            if !a.keys.is_empty() {
                let end = a.keys.iter().map(|k| k.time).fold(0.2, f64::max);
                d.design.edit(t("Bewegungsstudie", "Motion Study"), |m| {
                    let s = &mut m.asm.study;
                    s.keys.clear();
                    (s.len, s.swing) = (a.seconds.unwrap_or(end).clamp(0.2, 120.0), a.swing);
                    for k in a.keys {
                        s.set(k.joint, k.time, std::array::from_fn(|i| k.values.get(i).copied().unwrap_or(0.0)));
                    }
                });
                d.touch();
            }
            let way = match a.motion.as_deref() {
                None | Some("study") => Ride::Study,
                Some("turntable") => Ride::Turn,
                Some("orbit") => Ride::Orbit,
                Some("flight") => Ride::Flight,
                Some(m) => return Err(format!("Unknown motion {m}. Use study, turntable, orbit or flight.")),
            };
            if way == Ride::Flight && d.design.model.views.len() < 2 {
                return Err("A flight needs at least two saved views in the model.".into());
            }
            if way == Ride::Study && d.design.model.asm.study.keys.is_empty() {
                return Err("Give keys: [{\"joint\": number, \"time\": seconds, \"values\": [value]}].".into());
            }
            let mut o = super::assembly::FilmAsk { format, size: a.pixels.unwrap_or([640, 480]).map(|v| v.clamp(64, 1920)), fps: a.fps.unwrap_or(15).clamp(2, 50), ..Default::default() };
            o.opt.transparency = a.transparent;
            (o.way, o.lit, o.round, o.rays) = (way, a.render, a.back_to_start, a.quality.unwrap_or(24).clamp(1, 1000) as _);
            o.secs = a.seconds.unwrap_or(6.0).clamp(0.2, 120.0);
            if !a.cameras.is_empty() {
                let keep = a.cameras.iter().map(|n| camera(d, n)).collect::<Res<Vec<_>>>()?;
                o.skip = (0..d.design.model.views.len()).filter(|i| !keep.contains(i)).collect();
            }
            let mut x = d.twin();
            if let Some(v) = a.view.as_deref().filter(|v| *v != "current") {
                x.cam.look(side(v)?);
            }
            x.cam.fit(&x.extent(), o.size[0] as f64 / o.size[1] as f64 / 1.3);
            super::assembly::film_write(x, &o, &shot, &p, "").map_err(|e| format!("{}: {}", p.display(), msg(e.message(de()))))?;
            return Ok(Out::Json(json!({"saved": p.display().to_string()})));
        }
        "undo_model" => {
            for _ in 0..a.steps.unwrap_or(1).min(200) {
                d.design.undo();
            }
        }
        "save_model" => {
            let p = target(a.path, a.overwrite)?;
            let b = encode(d, &pixelflop_core::io::extension(&p), a.body.as_slice(), a.drawing)?;
            write_atomic(&p, &b).map_err(|e| format!("{}: {}", p.display(), msg(e.message(de()))))?;
            return Ok(Out::Json(json!({"saved": p.display().to_string(), "bytes": b.len()})));
        }
        "add_drawing" => {
            if d.bodies().is_empty() {
                return Err("There is no body to draw yet.".into());
            }
            let base = app.set.sheet.clone().unwrap_or_default();
            let (set, scale) = match a.setup {
                Some(v) => {
                    let own = v.get("scale").is_some();
                    let s = super::paper::setup_in(&base, v)?;
                    let k = own.then_some(s.scale);
                    (s, k)
                }
                None => (base, None),
            };
            let id = super::paper::sheet_new(d, &set, scale);
            let auto = a.auto.unwrap_or_else(|| ["sizes", "center_lines", "holes"].map(String::from).to_vec());
            let r = super::paper::sheet_change(d, id, Edits { name: a.name, table: a.table, auto, ..Default::default() });
            if let Err(e) = r {
                super::paper::sheet_gone(d, id);
                return Err(e);
            }
            app.ctx.request_repaint();
            return super::paper::sheet_json(&app.cad.docs[i], id).map(Out::Json);
        }
        "describe_drawing" => return super::paper::sheet_json(d, a.drawing.unwrap_or_default()).map(Out::Json),
        "view_drawing" => {
            let b = super::paper::encode(d, &[a.drawing.unwrap_or_default()], "svg").map_err(|_| "There is no drawing with this number.")?;
            let b = flat::render_svg(&b, Some(a.max_size.unwrap_or(1600).clamp(64, 4096) as f32)).map_err(|e| msg(e.message(de())).to_string())?;
            let b = flat::encode(&b, &Default::default(), &flat::ExportOptions { format: flat::Format::Png, ..Default::default() }).map_err(|e| msg(e.message(de())).to_string())?;
            return Ok(Out::Image(b));
        }
        "edit_drawing" => {
            let id = a.drawing.unwrap_or_default();
            app.ctx.request_repaint();
            if a.delete {
                super::paper::sheet_json(d, id)?;
                super::paper::sheet_gone(d, id);
                return Ok(Out::Json(json!({"deleted": id})));
            }
            super::paper::sheet_change(d, id, Edits { name: a.name, setup: a.setup, table: a.table, views: a.views, marks: a.marks, auto: a.auto.unwrap_or_default() })?;
            return super::paper::sheet_json(d, id).map(Out::Json);
        }
        "close_model" => {
            app.cad_drop(i);
            return Ok(Out::Json(json!({"closed": a.model})));
        }
        _ => return Err(format!("Unknown tool: {name}")),
    }
    d.touch();
    app.ctx.request_repaint();
    describe(app, false).map(Out::Json)
}

/// Blickrichtung zu einem Namen.
fn side(v: &str) -> Res<V3> {
    Ok(match v {
        "front" => [0.0, -1.0, 0.0],
        "back" => [0.0, 1.0, 0.0],
        "left" => [-1.0, 0.0, 0.0],
        "right" => [1.0, 0.0, 0.0],
        "top" => [0.0, 0.0, 1.0],
        "bottom" => [0.0, 0.0, -1.0],
        "iso_back" => [-1.0, 1.0, 0.8],
        "iso" => [1.0, -1.0, 0.8],
        v => return Err(format!("Unknown view {v}")),
    })
}
/// Prüft, ob an eine Stelle geschrieben werden darf.
fn drawing_path(p: PathBuf, over: bool) -> Res<PathBuf> {
    let p = target(p, over)?;
    if matches!(pixelflop_core::io::extension(&p).as_str(), "dxf" | "svg") { Ok(p) } else { Err("Flat parts can be saved as dxf or svg.".into()) }
}
pub fn store(p: &Path, b: &[u8]) -> Res<()> {
    write_atomic(p, b).map_err(|e| format!("{}: {}", p.display(), msg(e.message(de()))))
}
pub fn target(p: PathBuf, over: bool) -> Res<PathBuf> {
    let p = std::path::absolute(&p).unwrap_or(p);
    if !over && p.exists() {
        return Err(format!("{} {}", t("Die Datei gibt es schon:", "The file already exists:"), p.display()));
    }
    if let Some(d) = p.parent().filter(|d| !d.is_dir()) {
        return Err(format!("{} {}", t("Den Ordner gibt es nicht:", "The folder does not exist:"), d.display()));
    }
    Ok(p)
}
/// Ist das der Name einer 3D-Datei, die sich öffnen lässt?
pub fn is_model(p: &Path) -> bool {
    let e = pixelflop_core::io::kind(p);
    e == cad_io::EXT || cad_io::IN.contains(&e.as_str())
}
/// Endungen, die sich schreiben lassen.
pub fn writes() -> Vec<&'static str> {
    [&[cad_io::EXT][..], &cad_io::OUT, &["zip", "dxf", "svg", "pdf"]].concat()
}
/// Öffnet eine 3D-Datei und wartet darauf. `true`, wenn das Netz Lücken hatte.
pub fn open(app: &mut App, p: &Path) -> Res<bool> {
    let p = std::path::absolute(p).unwrap_or_else(|_| p.into());
    if !is_model(&p) {
        return Err(format!("This is not a 3D file. Known: {}, {}.", cad_io::EXT, cad_io::IN.join(", ")));
    }
    let ext = pixelflop_core::io::kind(&p);
    let b = std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?;
    let (m, fixed) = if ext == cad_io::EXT { cad_io::load(&b).map(|m| (m, false)) } else { super::mesh_file(&b, &ext, &p) }.map_err(|e| format!("{}: {}", p.display(), say(e)))?;
    // Wie bei Bildern merkt sich das Programm keinen Pfad: Gespeichert wird nur auf Ansage.
    app.cad_add(m, file_name(&p), None);
    Ok(fixed)
}
/// Inhalt einer Datei nach ihrer Endung: eigenes Format, Netz oder Skizze.
pub fn encode(d: &super::CadDoc, ext: &str, only: &[BodyId], drawing: Option<u32>) -> Res<Vec<u8>> {
    if pixelflop_core::io::current(ext) == cad_io::EXT {
        return cad_io::save(&d.to_save(), d.thumb()).map_err(say);
    }
    let sheets: Vec<u32> = d.design.model.sheets.iter().map(|s| s.id).filter(|i| drawing.is_none_or(|x| x == *i)).collect();
    if ext == "pdf" || matches!(ext, "dxf" | "svg") && drawing != Some(0) && (drawing.is_some() || !sheets.is_empty()) {
        if sheets.is_empty() {
            return Err(t("Es gibt noch keine Zeichnung.", "There is no drawing yet.").into());
        }
        return super::paper::encode(d, &sheets, ext).map_err(say);
    }
    if matches!(ext, "dxf" | "svg") {
        let st = d.design.state();
        let s = st.sketches.values().last().ok_or_else(|| t("Es gibt noch keine Skizze.", "There is no sketch yet.").to_string())?;
        return Ok(if ext == "svg" { cad_io::svg(&s.sketch) } else { cad_io::dxf(&s.sketch) }.into_bytes());
    }
    if ext == "zip" {
        return d.robot().map(|r| r.data).map_err(say);
    }
    if !cad_io::OUT.contains(&ext) {
        return Err(format!("{} {}", t("3D-Modelle lassen sich so speichern:", "3D models can be saved as:"), writes().join(", ")));
    }
    cad_io::write(&d.parts(only), ext).map_err(say)
}

/// Mehrere Schritte der Zeitleiste auf einmal ordnen, kennzeichnen, aussetzen, kopieren oder löschen.
fn arrange(d: &mut super::CadDoc, a: &Args) -> Res<()> {
    let ids = &a.step_numbers;
    let g = &mut d.design;
    if ids.is_empty() {
        return Err("step_numbers is empty. See describe_model.".into());
    }
    if let Some(i) = ids.iter().chain(a.after.iter().filter(|i| **i != 0)).find(|i| g.model.step(**i).is_none()) {
        return Err(format!("There is no step {i}. See describe_model."));
    }
    if a.delete {
        let more = g.doomed(ids);
        if !more.is_empty() && !a.dependents {
            return Err(format!("Steps {more:?} fail without these. Set dependents to delete them too."));
        }
        let all = [ids.as_slice(), &more].concat();
        g.edit(t("Schritt löschen", "Delete Step"), |m| m.take_out(&all));
        return Ok(());
    }
    let say = |s: Stuck| match s {
        Stuck::Needs(a, b) => format!("Step {a} needs step {b} before it. Nothing was moved."),
        Stuck::Fails(a) => format!("Step {a} would fail in this order. Nothing was moved."),
    };
    let label = t("Schritte ordnen", "Arrange Steps");
    if a.copy {
        let b = g.pick_up(ids);
        g.put_down(t("Einfügen", "Paste"), &b, true);
        return Ok(());
    }
    if let Some(s) = a.after {
        let to = g.model.steps.iter().position(|x| x.id == s).map_or(0, |i| i + 1);
        g.shift(label, ids, to, None).map_err(say)?;
    }
    match a.group.as_deref().map(str::trim) {
        None => {}
        Some("") => g.edit(label, |m| {
            m.steps.iter_mut().filter(|s| ids.contains(&s.id)).for_each(|s| s.group = None);
            m.tidy();
        }),
        Some(n) => match g.model.groups.iter().find(|x| x.name == n).map(|x| x.id) {
            Some(id) => {
                let to = g.model.steps.iter().rposition(|s| s.group == Some(id)).map_or(0, |i| i + 1);
                g.shift(label, ids, to, Some(Some(id))).map_err(say)?;
            }
            None => _ = g.bundle(label, ids, n),
        },
    }
    if let Some(c) = a.color.as_deref() {
        let c = if c.trim().is_empty() { None } else { Some(crate::mcp::color(c)?).map(|c| [c[0], c[1], c[2]]) };
        g.edit(t("Kennfarbe", "Color Label"), |m| m.steps.iter_mut().filter(|s| ids.contains(&s.id)).for_each(|s| s.tag = c));
    }
    if let Some(off) = a.suppress {
        g.edit(t("Schritt unterdrücken", "Suppress Step"), |m| m.steps.iter_mut().filter(|s| ids.contains(&s.id)).for_each(|s| s.off = off));
    }
    Ok(())
}
fn rename(d: &mut super::CadDoc, id: u32, name: Option<String>) {
    if let (Some(n), Some(s)) = (name, d.design.model.step_mut(id)) {
        s.name = n;
    }
}
/// Maße einer Skizze ändern: Nummer des Maßes und neuer Wert.
fn dims(k: &mut Kind, c: &Map<String, Value>) -> Res<()> {
    let Kind::Sketch { sketch } = k else { return Ok(()) };
    for (i, v) in c {
        let rule = i.parse().ok().and_then(|i: Id| sketch.rules.get_mut(&i));
        let Some(Rule::Dim { value, .. }) = rule else { return Err(format!("A sketch only accepts new values for its dimensions, by number. There is no dimension {i}.")) };
        *value = read(v.clone())?;
    }
    Ok(())
}

/// Geschosse und Räume.
fn building(d: &super::CadDoc) -> Value {
    let floors = d.floors();
    json!({
        "storeys": floors.iter().map(|f| json!({"storey": f.plane, "name": f.name, "z": r1(f.z), "bodies": f.bodies})).collect::<Vec<_>>(),
        "rooms": d.rooms().iter().map(|r| json!({"name": r.name, "at": r3(r.at), "square_meters": r1(r.area / 1e6), "perimeter": r1(r.round), "height": r1(r.h), "storey": floors[r.floor].plane})).collect::<Vec<_>>(),
    })
}
pub fn describe(app: &App, details: bool) -> Res<Value> {
    let d = app.m().ok_or("")?;
    let g = &d.design;
    let st = g.state();
    let params: Vec<Value> = g.model.params.iter().map(|p| json!({"name": p.name, "expression": p.expr.0, "value": g.vars.0.get(&p.name).map(|v| r1(*v)), "note": p.note})).collect();
    let steps: Vec<Value> = g
        .model
        .steps
        .iter()
        .map(|s| {
            let mut v = json!({"step": s.id, "name": d.step_name(s)});
            if s.off {
                v["suppressed"] = true.into();
            }
            if let Some(n) = s.group.and_then(|i| g.model.group(i)).map(|x| d.group_name(x)) {
                v["group"] = n.into();
            }
            if let Some([r, g, b]) = s.tag {
                v["color"] = format!("#{r:02x}{g:02x}{b:02x}").into();
            }
            if let (true, n) = (details, g.needs(s.id)) {
                v["needs"] = json!(n);
            }
            if let Some(e) = g.error(s.id) {
                v["error"] = say(e.clone()).into();
            }
            match (&s.kind, st.sketches.get(&s.id)) {
                (Kind::Sketch { .. }, Some(p)) => {
                    v["type"] = "sketch".into();
                    v["plane"] = json!({"origin": r3(p.frame.o), "x": r3(p.frame.x), "y": r3(p.frame.y)});
                    v["profiles"] = p.regions.iter().map(|r| json!({"at": RegionRef::to(r).at.map(r1), "area": r1(r.area())})).collect();
                    let dims = p.sketch.rules.iter().filter_map(|(i, r)| if let Rule::Dim { value, gauge, .. } = r { Some((i.to_string(), json!({"value": value.0, "measures": gauge}))) } else { None });
                    v["dimensions"] = Value::Object(dims.collect());
                }
                (Kind::Sketch { .. }, None) => v["type"] = "sketch".into(),
                (k, _) => {
                    v["feature"] = serde_json::to_value(k).unwrap_or_default();
                    if let Some(p) = st.points.get(&s.id) {
                        v["at"] = json!(r3(*p));
                    }
                }
            }
            v
        })
        .collect();
    let bodies: Vec<Value> = st
        .bodies
        .iter()
        .map(|b| {
            let s = &b.solid;
            let (x, m) = (s.bounds(), s.mass());
            let look = g.model.look(b.id);
            let mat = look.map_or(0, |l| l.material);
            let mut v = json!({
                "body": b.id, "name": d.body_name(b.id), "min": r3(x.min), "max": r3(x.max), "size": r3(x.size()), "volume": r1(m.volume), "area": r1(m.area),
                "center_of_mass": r3(m.center), "material": MATERIALS.get(mat).map(|m| m.1), "grams": r1(super::grams(m.volume, mat)), "visible": !d.hidden(b.id),
            });
            if details {
                v["faces"] = s.faces.iter().enumerate().take(400).filter_map(|(i, f)| face(s.face_point(i as u32)?.0, &f.surf, s.face_area(i as u32))).collect();
                v["edges"] = s
                    .edges()
                    .iter()
                    .filter(|e| !e.smooth)
                    .take(600)
                    .map(|e| {
                        let p = s.edge_pts(e);
                        let k = (p.len() - 1) / 2;
                        json!({"at": r3(pixelflop_cad::math::lerp(p[k], p[k + 1], 0.5)), "length": r1(p.windows(2).map(|w| dist(w[0], w[1])).sum()), "closed": e.closed, "convex": e.convex})
                    })
                    .collect();
            }
            v
        })
        .collect();
    let b: Bounds = st.bounds();
    let a = &g.model.asm;
    let fault = |id: u32| d.world.pose.errors.get(&id).map(|e| say(e.clone()));
    let comps: Vec<Value> = a
        .comps
        .iter()
        .map(|c| {
            let m = d.world.pose.maps.get(&c.id).copied().unwrap_or(pixelflop_cad::math::Map::ONE);
            json!({"component": c.id, "name": d.comp_name(c.id), "bodies": a.members(c.id), "copy_of": c.of, "fixed": c.fixed, "visible": !c.hidden, "position": c.shift, "rotation": c.turn, "moved_by": r3(m.t), "error": fault(c.id)})
        })
        .collect();
    let joints: Vec<Value> = a
        .joints
        .iter()
        .map(|j| {
            let n = j.way.free().len();
            let now = d.world.pose.values.get(&j.id).copied().unwrap_or_default();
            json!({"joint": j.id, "name": d.joint_name(j.id), "type": j.way, "against": j.a, "moving": j.b, "values": &now.map(r1)[..n], "units": j.way.free().iter().map(|a| if *a { "degrees" } else { "mm" }).collect::<Vec<_>>(), "min": &j.min[..n], "max": &j.max[..n], "follows": j.follow, "suppressed": j.off, "error": fault(j.id)})
        })
        .collect();
    let variants: Vec<Value> = g.model.variants.iter().enumerate().map(|(i, v)| json!({"name": v.name, "values": v.values, "current": g.model.variant() == Some(i)})).collect();
    Ok(json!({
        "components": comps, "joints": joints, "variants": variants,
        "labels": g.model.notes.iter().map(|n| json!({"label": n.id, "kind": n.sort, "text": n.text, "length": d.note_length(n).map(r1), "visible": !n.hidden})).collect::<Vec<_>>(),
        "building": if st.signs.is_empty() && g.model.storeys.is_empty() { Value::Null } else { building(d) },
        "drawings": g.model.sheets.iter().map(|s| json!({"drawing": s.id, "name": s.name, "views": s.views.len()})).collect::<Vec<_>>(),
        "model": d.uid, "name": d.title, "units": "mm", "size": if b.is_empty() { Value::Null } else { json!(r3(b.size())) }, "parameters": params, "steps": steps, "bodies": bodies,
        "unsaved_changes": d.dirty(), "can_undo": g.can_undo().is_some(),
    }))
}
fn face(at: V3, s: &Surf, area: f64) -> Option<Value> {
    let mut v = match s {
        Surf::Plane { n, .. } => json!({"kind": "plane", "normal": r3(*n)}),
        Surf::Cylinder { a, r, o } => json!({"kind": "cylinder", "axis": r3(*a), "through": r3(*o), "diameter": r1(r * 2.0)}),
        Surf::Cone { a, .. } => json!({"kind": "cone", "axis": r3(*a)}),
        Surf::Sphere { c, r } => json!({"kind": "sphere", "center": r3(*c), "diameter": r1(r * 2.0)}),
        Surf::Torus { c, .. } => json!({"kind": "torus", "center": r3(*c)}),
        Surf::Free => json!({"kind": "free"}),
    };
    v["at"] = json!(r3(at));
    v["area"] = r1(area).into();
    Some(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_example_can_be_read() {
        let list = features();
        for f in list.as_array().unwrap() {
            feature(f.clone()).unwrap_or_else(|e| panic!("{f}: {e}"));
        }
        // Zu jedem Schritt, der sich so anlegen lässt, gibt es ein Beispiel.
        for (tag, ..) in Kind::NAMES {
            assert!(matches!(tag, "sketch" | "mesh" | "cloud" | "relief" | "canvas" | "link") || list.as_array().unwrap().iter().any(|f| f["type"] == tag), "{tag}");
        }
        let v = Vars([("height".into(), 5.0), ("depth".into(), 20.0)].into());
        for s in shapes().as_array().unwrap() {
            let mut p = Pen { sk: Sketch::default(), v: &v, st: None };
            p.draw(serde_json::from_value(s.clone()).unwrap()).unwrap_or_else(|e| panic!("{s}: {e:?}"));
            let old = p.sk.points.clone();
            p.sk.solve(&v).unwrap_or_else(|e| panic!("{s}: {e:?}"));
            assert!(old.iter().all(|(i, q)| dist2(*q, p.sk.pt(*i)) < 1e-4), "{s} verrutscht");
        }
        assert!(feature(json!({"type": "fillet", "edges": [], "r": 2, "radius": 2})).unwrap_err().contains("radius"));
    }
}
