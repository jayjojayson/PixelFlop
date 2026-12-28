//! Fotos für Assistent, MCP und Kommandozeile.

use super::{pictures, write_one};
use crate::app::App;
use crate::lang::{de, msg};
use crate::mcp::{Out, read};
use crate::remote::Res;
use pixelflop_core::area::{Area, Form, LOCAL, Stroke};
use pixelflop_core::io::flat;
use pixelflop_core::meta::LABELS;
use pixelflop_core::output::{Preset, Size, Watermark};
use pixelflop_core::shelf::{self, Filter, Pattern, Photo, Sort};
use pixelflop_core::{filters, photo};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub const NAMES: [&str; 5] = ["list_photos", "view_photo", "mark_photos", "rename_photos", "export_photos"];

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Args {
    path: PathBuf,
    paths: Vec<PathBuf>,
    subfolders: bool,
    find: String,
    stars: Option<u8>,
    label: Option<String>,
    limit: Option<usize>,
    max_size: Option<u32>,
    reject: Option<bool>,
    add_keywords: Vec<String>,
    remove_keywords: Vec<String>,
    title: Option<String>,
    develop: Option<serde_json::Map<String, Value>>,
    areas: Option<Vec<Local>>,
    reset: bool,
    pattern: Option<String>,
    start: Option<u32>,
    preset: Option<String>,
    folder: Option<PathBuf>,
    size: Option<u32>,
    watermark: Option<String>,
}
/// Ein Bereich, wie ihn ein Werkzeugaufruf beschreibt. Orte und Größen als Anteil des Fotos.
#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Local {
    #[serde(rename = "type")]
    kind: String,
    from: Option<[f32; 2]>,
    to: Option<[f32; 2]>,
    center: Option<[f32; 2]>,
    size: Option<[f32; 2]>,
    angle: f32,
    points: Vec<[f32; 2]>,
    width: Option<f32>,
    feather: Option<f32>,
    invert: bool,
    edges: bool,
    amount: Option<f32>,
    develop: serde_json::Map<String, Value>,
}
impl Local {
    fn form(&self) -> Res<Area> {
        let soft = self.feather.unwrap_or(50.0) / 100.0;
        let form = match (self.kind.as_str(), self.from, self.to, self.center) {
            ("gradient", Some(from), Some(to), _) => Form::Line { from, to },
            ("radial", _, _, Some(mid)) => Form::Round { mid, size: self.size.unwrap_or([0.2; 2]), turn: self.angle, soft },
            ("brush", ..) if !self.points.is_empty() => Form::Brush { strokes: vec![Stroke { size: self.width.unwrap_or(0.1) / 2.0, soft, flow: 1.0, erase: false, at: self.points.clone() }] },
            _ => return Err("An area needs type gradient with from and to, radial with center, or brush with points; positions from 0 to 1.".into()),
        };
        Ok(Area { invert: self.invert, edges: self.edges, amount: self.amount.unwrap_or(1.0), ..Area::new(form) })
    }
}
fn label(s: &str) -> Res<u8> {
    if s.is_empty() || s.eq_ignore_ascii_case("none") {
        return Ok(0);
    }
    LABELS.iter().position(|l| l.eq_ignore_ascii_case(s)).map(|i| i as u8).ok_or_else(|| format!("Unknown label {s}. Use none, red, yellow, green, blue or purple."))
}
/// Fotos eines Ordners samt Angaben, gefiltert und nach Aufnahmezeit.
pub fn find(dir: &Path, deep: bool, f: &Filter) -> Res<(Vec<Photo>, Vec<shelf::Group>)> {
    use rayon::prelude::*;
    if !dir.is_dir() {
        return Err(format!("{}: not a folder", dir.display()));
    }
    let cache = crate::settings::dirs().map(|d| d.data.join("thumbs"));
    let mut v: Vec<Photo> = pictures(dir, deep)
        .into_par_iter()
        .map(|p| {
            let mut q = Photo::new(p);
            q.facts = super::glance(&q.path, q.changed, cache.as_deref().filter(|c| c.is_dir())).map(|g| g.0);
            q
        })
        .collect();
    shelf::sort(&mut v, Sort::Taken, false);
    let g = shelf::groups(&v, 2);
    v.retain(|p| f.holds(p, g.iter().any(|g| g.items.contains(&p.path))));
    Ok((v, g))
}
/// Eine Aufnahme als JSON.
pub fn about(p: &Photo) -> Value {
    let m = p.marks();
    let mut o = json!({"path": p.path, "stars": m.info.rating});
    if let Some(f) = &p.facts {
        o["size"] = json!([f.w, f.h]);
        o["sharpness"] = json!((f.sharp * 100.0).round() / 100.0);
    }
    if m.label > 0 {
        o["label"] = json!(LABELS[m.label as usize].to_lowercase());
    }
    if m.reject {
        o["rejected"] = json!(true);
    }
    if m.develop.is_some() {
        o["developed"] = json!(true);
        if let Some(n) = m.develop.as_ref().map(|r| r.areas.len()).filter(|n| *n > 0) {
            o["areas"] = json!(n);
        }
    }
    if !m.info.keywords.is_empty() {
        o["keywords"] = json!(m.info.keywords);
    }
    if !m.info.title.is_empty() {
        o["title"] = json!(m.info.title);
    }
    if let Some(s) = p.shot() {
        let [y, mo, d, h, mi, sec] = shelf::date(p.when());
        o["taken"] = json!(format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{sec:02}"));
        o["camera"] = json!(s.model);
        o["exposure"] = json!(super::view::exposure_text(s));
    }
    o
}
/// Vorgabe nach Namen, auch ein eindeutiger Anfang genügt.
pub fn preset(app: &App, name: Option<&str>) -> Res<Preset> {
    let all = app.set.photo.presets();
    let Some(n) = name else { return Ok(all[0].clone()) };
    let low = n.to_lowercase();
    let hit = all.iter().find(|p| p.name.to_lowercase() == low).or_else(|| {
        let v: Vec<&Preset> = all.iter().filter(|p| p.name.to_lowercase().starts_with(&low)).collect();
        if let [p] = v[..] { Some(p) } else { None }
    });
    hit.cloned().ok_or_else(|| format!("Unknown preset {n}. Available: {}", all.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join("; ")))
}

pub fn run(app: &mut App, name: &str, v: Value) -> Res<Out> {
    let a: Args = read(v)?;
    let fail = |e: pixelflop_core::io::Error| msg(e.message(de())).to_string();
    if let Some(p) = a.paths.iter().find(|p| !p.is_file()) {
        return Err(format!("{}: no such file", p.display()));
    }
    let done = match name {
        "list_photos" => {
            let labels = a.label.as_deref().map(label).transpose()?.map_or(0, |l| 1 << l);
            let f = Filter { text: a.find, stars: a.stars.unwrap_or(0), labels, rejects: 1, ..Default::default() };
            let (v, g) = find(&a.path, a.subfolders, &f)?;
            let n = a.limit.unwrap_or(200).clamp(1, 2000);
            let groups: Vec<Value> = g.iter().take(200).map(|g| json!({"kind": if g.kind == shelf::Kind::Burst { "burst" } else { "bracket" }, "photos": g.items, "best": g.items[g.best]})).collect();
            json!({"count": v.len(), "photos": v.iter().take(n).map(about).collect::<Vec<_>>(), "series": groups})
        }
        "view_photo" => {
            let d = std::fs::read(&a.path).map_err(|e| format!("{}: {e}", a.path.display()))?;
            let side = shelf::side(&a.path);
            let (p, _) = shelf::picture(&a.path, &d, side.as_ref().and_then(|s| s.develop.as_ref()), a.max_size.unwrap_or(1024).clamp(64, 4096)).map_err(fail)?;
            return flat::encode(&p, &Default::default(), &flat::ExportOptions { format: flat::Format::Png, ..Default::default() }).map(Out::Image).map_err(fail);
        }
        "mark_photos" => {
            let l = a.label.as_deref().map(label).transpose()?;
            let f = filters::find("develop").ok_or("")?;
            let read = |m: &serde_json::Map<String, Value>, local: bool| -> Res<Vec<(usize, f32)>> {
                let list = &f.params[..if local { LOCAL } else { photo::COUNT }];
                m.iter().map(|(k, v)| {
                    let i = list.iter().position(|p| p.en.eq_ignore_ascii_case(k)).ok_or_else(|| format!("Unknown develop value {k}. Available: {}", list.iter().map(|p| format!("{} ({} to {})", p.en, if local { -p.max } else { p.min }, p.max)).collect::<Vec<_>>().join(", ")))?;
                    let v = v.as_f64().ok_or_else(|| format!("{k} must be a number"))? as f32;
                    Ok((i, v.clamp(if local { -list[i].max } else { list[i].min }, list[i].max)))
                }).collect()
            };
            let dev = a.develop.as_ref().map(|m| read(m, false)).transpose()?.unwrap_or_default();
            let areas = a.areas.map(|l| {
                l.into_iter().map(|l| {
                    let mut o = l.form()?;
                    read(&l.develop, true)?.into_iter().for_each(|(i, x)| o.v[i] = x);
                    Ok(o.tidy())
                }).collect::<Res<Vec<Area>>>()
            }).transpose()?;
            for p in &a.paths {
                let q = Photo::new(p.clone());
                let data = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
                let mut s = q.side.unwrap_or_else(|| pixelflop_core::meta::Side { info: pixelflop_core::meta::read(&data), ..Default::default() });
                s.info.rating = a.stars.unwrap_or(s.info.rating).min(5);
                s.label = l.unwrap_or(s.label);
                s.reject = a.reject.unwrap_or(s.reject);
                if let Some(t) = &a.title {
                    s.info.title = t.clone();
                }
                s.info.keywords.retain(|k| !a.remove_keywords.contains(k));
                for k in &a.add_keywords {
                    if !s.info.keywords.contains(k) {
                        s.info.keywords.push(k.clone());
                    }
                }
                if a.reset {
                    s.develop = None;
                }
                if !dev.is_empty() || areas.is_some() {
                    let mut r = match s.develop.take() {
                        Some(r) => r,
                        None if shelf::is_raw(p) => shelf::base(p, &data, 1024).map_err(fail)?.start.into(),
                        None => vec![0.0; photo::COUNT].into(),
                    };
                    dev.iter().for_each(|(i, x)| r.v[*i] = *x);
                    r.areas = areas.clone().unwrap_or(r.areas);
                    s.develop = Some(r).filter(|r| shelf::is_raw(p) || !r.is_plain());
                }
                s.own = true;
                s.info.shot = None;
                shelf::set_side(p, &s).map_err(fail)?;
            }
            if app.pics.on {
                app.photo_reload();
            }
            json!({"changed": a.paths.len()})
        }
        "rename_photos" => {
            let v: Vec<Photo> = a.paths.iter().map(|p| {
                let mut q = Photo::new(p.clone());
                q.facts = super::glance(p, q.changed, None).map(|g| g.0);
                q
            }).collect();
            let mut pattern = Pattern { start: a.start.unwrap_or(1), ..Default::default() };
            pattern.text = a.pattern.unwrap_or(pattern.text);
            let plan = shelf::plan(&v.iter().collect::<Vec<_>>(), &pattern);
            shelf::rename(&plan).map_err(|e| e.to_string())?;
            if app.pics.on {
                app.photo_reload();
            }
            json!({"renamed": plan.iter().map(|(a, b)| json!([a, b])).collect::<Vec<_>>()})
        }
        "export_photos" => {
            let mut p = preset(app, a.preset.as_deref())?;
            if let Some(n) = a.size {
                p.size = Size::Long(n.clamp(16, 30_000));
            }
            if let Some(w) = a.watermark {
                p.mark = Some(Watermark { text: w, ..p.mark.unwrap_or_default() });
            }
            let pattern = Pattern { text: a.pattern.unwrap_or_else(|| "{name}".into()), start: a.start.unwrap_or(1), ..Default::default() };
            let mut out = vec![];
            for (i, f) in a.paths.iter().enumerate() {
                out.push(write_one(f, &p, a.folder.as_deref(), &pattern, pattern.start + i as u32)?);
            }
            json!({"written": out})
        }
        _ => return Err(format!("Unknown tool {name}")),
    };
    Ok(Out::Json(done))
}
