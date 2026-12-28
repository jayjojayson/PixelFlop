//! Skripte: wiederholbare Abläufe mit Bedingungen und Schleifen, in der kleinen Sprache Rhai.
//!
//! Skripte benutzen dieselben Werkzeuge wie MCP-Clients. Dateien erreichen sie nur über
//! `open_image`, `place_image`, `save_image`, `open_model`, `save_model` und `files`.

use crate::app::App;
use crate::bridge::{Poster, STOPPED, Stop};
use crate::cli::commands;
use crate::lang::t;
use crate::mcp::{self, Out};
use crate::remote::Res;
use crate::settings::dirs;
use pixelflop_cad::brick;
use pixelflop_core::adjust::Adjustment;
use pixelflop_core::filters::FILTERS;
use rhai::{Dynamic, Engine, EvalAltResult, Map, Position, Scope};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::rc::Rc;

type Out2 = Result<Dynamic, Box<EvalAltResult>>;

/// Ein offenes Bild im Skript.
#[derive(Clone, Copy, PartialEq)]
struct Img(u64);
/// Ein offenes 3D-Modell im Skript.
#[derive(Clone, Copy, PartialEq)]
struct Mdl(u64);

pub fn folder() -> Option<PathBuf> {
    dirs().map(|d| d.config.join("scripts"))
}
/// Gespeicherte Skripte, nach Namen sortiert.
pub fn list() -> Vec<(String, PathBuf)> {
    let Some(d) = folder().and_then(|f| std::fs::read_dir(f).ok()) else { return vec![] };
    let mut v: Vec<(String, PathBuf)> = d
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "rhai"))
        .map(|p| (p.file_stem().unwrap_or_default().to_string_lossy().into_owned(), p))
        .collect();
    v.sort_by_key(|x| x.0.to_lowercase());
    v
}

pub fn example() -> &'static str {
    t(
        "// Rahmen und Schriftzug für das offene Bild.
// Alle Funktionen heißen wie die Werkzeuge im MCP-Server,
// zum Beispiel add_text, apply_filter oder save_image.
let bild = current();
let rand = bild.width / 40;

bild.add_shape(#{ shape: \"rectangle\", rect: [rand, rand, bild.width - 2 * rand, bild.height - 2 * rand],
                  stroke: \"#ffffff\", stroke_width: rand / 6.0 });
bild.add_text(#{ text: \"PixelFlop\", x: 2 * rand, y: 2 * rand, size: rand * 2, color: \"#ffffff\" });
print(`${bild.name}: ${bild.width} × ${bild.height}`);

// Einen ganzen Ordner bearbeiten:
// for datei in files(\"/Pfad/zum/Ordner\") {
//     let b = open(datei);
//     b.resize_image(#{ width: 1600 });
//     b.save_image(#{ path: datei + \".jpg\", quality: 85 });
//     b.close_image();
// }
",
        "// Frame and caption for the open image.
// All functions are named like the tools of the MCP server,
// for example add_text, apply_filter or save_image.
let image = current();
let edge = image.width / 40;

image.add_shape(#{ shape: \"rectangle\", rect: [edge, edge, image.width - 2 * edge, image.height - 2 * edge],
                   stroke: \"#ffffff\", stroke_width: edge / 6.0 });
image.add_text(#{ text: \"PixelFlop\", x: 2 * edge, y: 2 * edge, size: edge * 2, color: \"#ffffff\" });
print(`${image.name}: ${image.width} × ${image.height}`);

// Work through a whole folder:
// for file in files(\"/path/to/folder\") {
//     let i = open(file);
//     i.resize_image(#{ width: 1600 });
//     i.save_image(#{ path: file + \".jpg\", quality: 85 });
//     i.close_image();
// }
",
    )
}

fn oops(e: impl Into<String>) -> Box<EvalAltResult> {
    let e: String = e.into();
    if e == STOPPED { EvalAltResult::ErrorTerminated(Dynamic::UNIT, Position::NONE).into() } else { e.into() }
}
fn to_json(v: &Dynamic) -> Res<Value> {
    if let Some(i) = v.clone().try_cast::<Img>() {
        return Ok(i.0.into());
    }
    if let Some(i) = v.clone().try_cast::<Mdl>() {
        return Ok(i.0.into());
    }
    if let Ok(a) = v.as_array_ref() {
        return a.iter().map(to_json).collect();
    }
    if let Ok(m) = v.as_map_ref() {
        return m.iter().map(|(k, v)| Ok((k.to_string(), to_json(v)?))).collect();
    }
    Ok(if v.is_unit() {
        Value::Null
    } else if let Ok(i) = v.as_int() {
        i.into()
    } else if let Ok(f) = v.as_float() {
        f.into()
    } else if let Ok(b) = v.as_bool() {
        b.into()
    } else if v.is_string() || v.is_char() {
        v.to_string().into()
    } else {
        return Err(format!("A value of type {} is not possible here", v.type_name()));
    })
}
fn from_json(v: &Value) -> Dynamic {
    match v {
        Value::Null => Dynamic::UNIT,
        Value::Bool(b) => (*b).into(),
        Value::Number(n) => n.as_i64().map_or_else(|| Dynamic::from(n.as_f64().unwrap_or(0.0)), Dynamic::from),
        Value::String(s) => s.clone().into(),
        Value::Array(a) => a.iter().map(from_json).collect::<Vec<_>>().into(),
        Value::Object(o) => Dynamic::from_map(o.iter().map(|(k, v)| (k.as_str().into(), from_json(v))).collect::<Map>()),
    }
}

/// Prüft eine Erweiterung, ohne sie auszuführen.
pub fn check(code: &str) -> Res<brick::Head> {
    brick::check(code).map_err(|e| crate::lang::msg(e.message(crate::lang::de())))
}
/// Womit ein Skript beginnt.
pub enum Start {
    /// Das ganze Skript mit den Angaben aus `args`.
    All(Vec<String>),
    /// Eine Funktion einer Erweiterung; sie bekommt weniger Rechte als eigene Skripte.
    Entry(String, Value),
}
/// Führt ein Skript aus; muss in einem eigenen Faden laufen. `say` bekommt jede Ausgabezeile.
pub fn run(code: &str, start: Start, p: Poster, stop: &Stop, say: impl Fn(String) + 'static) -> Res<()> {
    let own = matches!(start, Start::All(_));
    let mut e = Engine::new();
    if !own {
        brick::fence(&mut e);
    }
    // Weder andere Dateien laden noch Text als Programm ausführen.
    e.set_module_resolver(rhai::module_resolvers::DummyModuleResolver::new());
    e.disable_symbol("eval");
    e.set_max_expr_depths(256, 128);
    let s = stop.clone();
    e.on_progress(move |_| s.on().then_some(Dynamic::UNIT));
    let say = Rc::new(say);
    let s = say.clone();
    e.on_print(move |x| s(x.into()));
    e.on_debug(move |x, _, pos| say(format!("{pos:?} {x}")));

    let s = stop.clone();
    let call = Rc::new(move |name: &str, m: &Map| -> Res<Value> {
        match p.call(name, to_json(&Dynamic::from_map(m.clone()))?, false, &s)? {
            Out::Json(v) => Ok(v),
            Out::Image(_) => Ok(Value::Null),
        }
    });
    let img = |v: &Value| v["document"].as_u64().map_or(Dynamic::UNIT, |d| Dynamic::from(Img(d)));
    e.register_type_with_name::<Img>("Image");
    e.register_fn("==", |a: Img, b: Img| a == b);
    e.register_fn("!=", |a: Img, b: Img| a != b);
    e.register_fn("to_string", |a: &mut Img| format!("Image {}", a.0));
    let mdl = |v: &Value| v["model"].as_u64().map_or(Dynamic::UNIT, |d| Dynamic::from(Mdl(d)));
    e.register_type_with_name::<Mdl>("Model");
    e.register_fn("==", |a: Mdl, b: Mdl| a == b);
    e.register_fn("!=", |a: Mdl, b: Mdl| a != b);
    e.register_fn("to_string", |a: &mut Mdl| format!("Model {}", a.0));
    for (name, wants) in mcp::tool_names().filter(|t| !matches!(t.0, "view_image" | "view_model")) {
        // Werkzeuge, die ein Bild oder Modell ergeben, geben es zurück; die übrigen das, was sie berichten.
        let wants_doc = wants == Some("document");
        let reports = matches!(name, "describe_image" | "describe_model" | "check_model" | "parts_list" | "sweep_joint" | "bolt_holes" | "cut_list" | "flat_pattern" | "nest_parts" | "mill_part" | "slice_model" | "laser_cut" | "analyze_part" | "describe_drawing");
        let back = move |v: Value| {
            if reports {
                from_json(&v)
            } else if v["model"].is_number() {
                mdl(&v)
            } else if v["document"].is_number() {
                img(&v)
            } else {
                from_json(&v)
            }
        };
        let c = call.clone();
        e.register_fn(name, move |m: Map| -> Out2 { c(name, &m).map(back).map_err(oops) });
        if wants_doc {
            let c = call.clone();
            e.register_fn(name, move |i: &mut Img, mut m: Map| -> Out2 {
                m.insert("document".into(), Dynamic::from(i.0 as i64));
                c(name, &m).map(back).map_err(oops)
            });
            let c = call.clone();
            e.register_fn(name, move |i: &mut Img| -> Out2 { c(name, &Map::from([("document".into(), Dynamic::from(i.0 as i64))])).map(back).map_err(oops) });
        } else if wants.is_some() {
            let c = call.clone();
            e.register_fn(name, move |i: &mut Mdl, mut m: Map| -> Out2 {
                m.insert("model".into(), Dynamic::from(i.0 as i64));
                c(name, &m).map(back).map_err(oops)
            });
            let c = call.clone();
            e.register_fn(name, move |i: &mut Mdl| -> Out2 { c(name, &Map::from([("model".into(), Dynamic::from(i.0 as i64))])).map(back).map_err(oops) });
        }
    }
    let c = call.clone();
    e.register_fn("open", move |path: &str| -> Out2 { c("open_image", &Map::from([("path".into(), path.into())])).map(|v| img(&v)).map_err(oops) });
    let c = call.clone();
    e.register_fn("images", move || -> Out2 {
        let v = c("list_images", &Map::new()).map_err(oops)?;
        Ok(v["images"].as_array().into_iter().flatten().map(img).collect::<Vec<_>>().into())
    });
    let c = call.clone();
    e.register_fn("current", move || -> Out2 {
        let v = c("list_images", &Map::new()).map_err(oops)?;
        let i = v["images"].as_array().and_then(|a| a.iter().find(|i| i["current"] == true));
        i.map(img).ok_or_else(|| oops(t("Es ist kein Bild geöffnet.", "No image is open.")))
    });
    // Kurzformen: ein Menübefehl oder Filter über seinen Namen.
    let c = call.clone();
    e.register_fn("run", move |i: &mut Img, cmd: &str| -> Out2 {
        c("run_command", &Map::from([("document".into(), Dynamic::from(i.0 as i64)), ("command".into(), cmd.into())])).map(|v| img(&v)).map_err(oops)
    });
    for key in ["name", "width", "height", "dpi", "mode", "depth", "layers", "selection", "active_layer", "channels"] {
        let c = call.clone();
        e.register_get(key, move |i: &mut Img| -> Out2 { c("describe_image", &Map::from([("document".into(), Dynamic::from(i.0 as i64))])).map(|v| from_json(&v[key])).map_err(oops) });
    }
    for key in ["name", "size", "parameters", "steps", "bodies"] {
        let c = call.clone();
        e.register_get(key, move |i: &mut Mdl| -> Out2 { c("describe_model", &Map::from([("model".into(), Dynamic::from(i.0 as i64))])).map(|v| from_json(&v[key])).map_err(oops) });
    }
    let c = call.clone();
    e.register_fn("models", move || -> Out2 {
        let v = c("list_models", &Map::new()).map_err(oops)?;
        Ok(v["models"].as_array().into_iter().flatten().map(mdl).collect::<Vec<_>>().into())
    });
    let c = call.clone();
    e.register_fn("current_model", move || -> Out2 {
        let v = c("list_models", &Map::new()).map_err(oops)?;
        let i = v["models"].as_array().and_then(|a| a.iter().find(|i| i["current"] == true));
        i.map(mdl).ok_or_else(|| oops(t("Es ist kein 3D-Modell geöffnet.", "No 3D model is open.")))
    });
    e.register_fn("files", move |dir: &str| -> Out2 {
        if !own {
            return Err(oops(t("Erweiterungen dürfen keine Ordner auflisten.", "Extensions may not list folders.")));
        }
        let d = std::fs::read_dir(dir).map_err(|e| oops(format!("{dir}: {e}")))?;
        let mut v: Vec<String> = d.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_file()) && !e.file_name().to_string_lossy().starts_with('.')).map(|e| e.path().to_string_lossy().into_owned()).collect();
        v.sort();
        Ok(v.into_iter().map(Dynamic::from).collect::<Vec<_>>().into())
    });
    e.register_fn("file_stem", |p: &str| std::path::Path::new(p).file_stem().unwrap_or_default().to_string_lossy().into_owned());
    e.register_fn("file_name", |p: &str| std::path::Path::new(p).file_name().unwrap_or_default().to_string_lossy().into_owned());

    let mut scope = Scope::new();
    let r = match start {
        Start::All(args) => {
            scope.push_constant("args", args.into_iter().map(Dynamic::from).collect::<Vec<_>>());
            e.run_with_scope(&mut scope, code)
        }
        Start::Entry(key, values) => {
            let ast = e.compile(code).map_err(|e| e.to_string())?;
            let o = rhai::CallFnOptions::new().eval_ast(false);
            e.call_fn_with_options::<Dynamic>(o, &mut scope, &ast, key, (from_json(&values),)).map(|_| ())
        }
    };
    r.map_err(|e| match e.unwrap_inner() {
        EvalAltResult::ErrorTerminated(..) => STOPPED.into(),
        _ => e.to_string(),
    })
}

/// Führt ein Skript ohne Fenster aus.
pub fn run_headless(app: &mut App, code: String, args: Vec<String>) -> Res<()> {
    let p = app.poster();
    let h = std::thread::spawn(move || run(&code, Start::All(args), p, &Stop::default(), |l| println!("{l}")));
    while !h.is_finished() {
        app.pump();
        std::thread::sleep(std::time::Duration::from_micros(300));
    }
    h.join().unwrap_or_else(|_| Err(t("Das Skript ist abgestürzt.", "The script crashed.").into()))
}

/// Eine Zeile der Befehlszeile im Programm: Werkzeug, Menübefehl, Filter oder Korrektur mit `name=wert`.
pub fn console(line: &str, doc: Option<u64>, model: Option<u64>) -> Res<(String, Value)> {
    let w = words(line)?;
    let (head, rest) = w.split_first().ok_or("")?;
    let mut args = serde_json::Map::new();
    for x in rest {
        let (k, v) = x.split_once('=').ok_or_else(|| format!("{} {x}", t("Angaben brauchen die Form name=wert:", "Values need the form name=value:")))?;
        // Zahlen, Listen und Wahrheitswerte gelten als solche, alles andere ist Text.
        args.insert(k.into(), serde_json::from_str(v).unwrap_or_else(|_| v.into()));
    }
    let need = || doc.ok_or_else(|| t("Es ist kein Bild geöffnet.", "No image is open.").to_string());
    if let Some((name, wants)) = mcp::tool_names().find(|t| t.0.eq_ignore_ascii_case(head)) {
        match wants {
            Some("model") if !args.contains_key("model") => _ = args.insert("model".into(), model.ok_or_else(|| t("Es ist kein 3D-Modell geöffnet.", "No 3D model is open.").to_string())?.into()),
            Some("document") if !args.contains_key("document") => _ = args.insert("document".into(), need()?.into()),
            _ => {}
        }
        return Ok((name.into(), args.into()));
    }
    if let Some(c) = commands().into_iter().find(|c| c.key().eq_ignore_ascii_case(head)) {
        return Ok(("run_command".into(), json!({"document": need()?, "command": c.key()})));
    }
    if let Some(f) = FILTERS.iter().find(|f| f.id.eq_ignore_ascii_case(head)) {
        return Ok(("apply_filter".into(), json!({"document": need()?, "filter": f.id, "values": args})));
    }
    let id = Adjustment::catalog().iter().map(crate::remote::adjustment_id).find(|a| a.eq_ignore_ascii_case(head));
    if let Some(id) = id {
        return Ok(("add_adjustment".into(), json!({"document": need()?, "adjustment": id, "values": args})));
    }
    Err(format!("{} {head}", t("Diesen Befehl gibt es nicht:", "There is no such command:")))
}
/// Trennt an Leerzeichen; Anführungszeichen und Klammern halten zusammen.
pub fn words(s: &str) -> Res<Vec<String>> {
    let (mut v, mut w, mut quote, mut deep, mut any) = (vec![], String::new(), None, 0, false);
    for c in s.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => {
                quote = None;
                if deep > 0 {
                    w.push(c);
                }
            }
            (Some(_), c) => w.push(c),
            (None, '"' | '\'') => {
                (quote, any) = (Some(c), true);
                if deep > 0 {
                    w.push(c);
                }
            }
            (None, c) if c.is_whitespace() && deep == 0 => {
                if any || !w.is_empty() {
                    v.push(std::mem::take(&mut w));
                }
                any = false;
            }
            (None, c) => {
                deep += i32::from("[{".contains(c)) - i32::from("]}".contains(c));
                w.push(c);
            }
        }
    }
    if quote.is_some() || deep != 0 {
        return Err(t("Ein Anführungszeichen oder eine Klammer ist nicht geschlossen.", "A quote or bracket is not closed.").into());
    }
    if any || !w.is_empty() {
        v.push(w);
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_become_calls() {
        assert_eq!(words(r#"a b="c d" e=[1, 2] """#).unwrap(), ["a", "b=c d", "e=[1, 2]", ""]);
        assert!(words("a \"b").is_err());
        assert_eq!(console("add_text text='Hallo Welt' x=5 y=6.5", Some(3), None), Ok(("add_text".into(), json!({"text": "Hallo Welt", "x": 5, "y": 6.5, "document": 3}))));
        assert_eq!(console("fliph", Some(1), None).unwrap().0, "run_command");
        assert_eq!(console("gaussian Radius=4", Some(1), None).unwrap().1["values"]["Radius"], 4);
        assert_eq!(console("brightnesscontrast contrast=20", Some(1), None).unwrap().0, "add_adjustment");
        assert!(console("fliph", None, None).is_err() && console("gibtsnicht", Some(1), None).is_err());
    }
}
