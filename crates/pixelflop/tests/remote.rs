//! Kommandozeile und MCP-Server, ohne Fenster und Grafikkarte.

use pixelflop::mcp::Server;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::process::Command;
use std::sync::Once;

fn dir() -> PathBuf {
    static ONCE: Once = Once::new();
    let d = std::env::temp_dir().join(format!("pixelflop-remote-{}", std::process::id()));
    ONCE.call_once(|| {
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        pixelflop::settings::use_home(d.join("home"));
    });
    d
}
fn call(s: &mut Server, name: &str, args: Value) -> Value {
    let q = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}});
    s.answer(&q.to_string()).unwrap()["result"].clone()
}
fn ok(s: &mut Server, name: &str, args: Value) -> Value {
    let r = call(s, name, args);
    assert_eq!(r["isError"], false, "{name}: {r}");
    r["structuredContent"].clone()
}

#[test]
fn speaks_both_protocol_generations() {
    dir();
    let mut s = Server::default();
    let mut ask = |m: &str, p: Value| s.answer(&json!({"jsonrpc": "2.0", "id": "a", "method": m, "params": p}).to_string()).unwrap();
    let r = ask("initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "x", "version": "1"}}));
    assert_eq!((r["result"]["protocolVersion"].as_str(), r["id"].as_str()), (Some("2025-06-18"), Some("a")));
    let meta = |v: &str| json!({"_meta": {"io.modelcontextprotocol/protocolVersion": v, "io.modelcontextprotocol/clientCapabilities": {}}});
    let r = ask("server/discover", meta("2026-07-28"));
    assert_eq!((r["result"]["resultType"].as_str(), r["result"]["supportedVersions"][0].as_str()), (Some("complete"), Some("2026-07-28")));
    let r = ask("tools/list", meta("1900-01-01"));
    assert_eq!((r["error"]["code"].as_i64(), r["error"]["data"]["requested"].as_str()), (Some(-32022), Some("1900-01-01")));
    let r = ask("tools/list", meta("2026-07-28"));
    assert!(r["result"]["tools"].as_array().unwrap().len() > 15 && r["result"]["ttlMs"].is_number());
    assert_eq!(ask("nope", json!({}))["error"]["code"], -32601);
    assert!(s.answer(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).is_none());
    assert_eq!(s.answer("{").unwrap()["error"]["code"], -32700);
}

#[test]
fn edits_an_image_over_mcp() {
    let d = dir();
    let mut s = Server::default();
    let v = ok(&mut s, "new_image", json!({"width": 400, "height": 300, "background": "#ffffff"}));
    let doc = v["document"].clone();
    ok(&mut s, "add_shape", json!({"document": doc, "shape": "ellipse", "rect": [50, 40, 120, 120], "fill": "#d02040"}));
    let v = ok(&mut s, "add_text", json!({"document": doc, "text": "Hallo Welt", "x": 200, "y": 50, "size": 40, "color": "#2040d0"}));
    let l = &v["layers"][0];
    assert_eq!((l["type"].as_str(), l["bounds"][0].as_i64(), l["bounds"][1].as_i64()), (Some("text"), Some(200), Some(50)));
    let text = l["id"].clone();
    ok(&mut s, "set_layer", json!({"document": doc, "layer": text, "opacity": 0.5, "blend": "Multiply", "move_y": 20}));
    let v = ok(&mut s, "run_command", json!({"document": doc, "command": "NewLayer"}));
    let top = v["active_layer"].clone();
    ok(&mut s, "paint", json!({"document": doc, "points": [[20, 250], [380, 250]], "size": 30, "color": "#10a040"}));
    ok(&mut s, "select", json!({"document": doc, "rect": [0, 0, 200, 300]}));
    ok(&mut s, "fill", json!({"document": doc, "color": "#ffcc00", "opacity": 0.3, "layer": top}));
    ok(&mut s, "run_command", json!({"document": doc, "command": "Deselect"}));
    ok(&mut s, "apply_filter", json!({"document": doc, "filter": "gaussian", "values": {"Radius": 2.0}}));
    ok(&mut s, "add_adjustment", json!({"document": doc, "adjustment": "BrightnessContrast", "values": {"contrast": 20}}));
    let v = ok(&mut s, "resize_image", json!({"document": doc, "width": 200}));
    assert_eq!((v["height"].as_i64(), v["layers"].as_array().unwrap().len()), (Some(150), 5));
    let v = ok(&mut s, "undo", json!({"document": doc}));
    assert_eq!(v["width"], 400);
    let r = call(&mut s, "view_image", json!({"document": doc}));
    assert_eq!(r["content"][0]["mimeType"], "image/png");
    if let Some(shots) = std::env::var_os("PIXELFLOP_SHOTS") {
        ok(&mut s, "save_image", json!({"document": doc, "path": PathBuf::from(shots).join("mcp.png"), "overwrite": true}));
    }
    let psd = d.join("a.psd");
    ok(&mut s, "save_image", json!({"document": doc, "path": psd}));
    // Vorhandenes bleibt ohne ausdrückliche Angabe unberührt.
    assert_eq!(call(&mut s, "save_image", json!({"document": doc, "path": psd}))["isError"], true);
    let v = ok(&mut s, "open_image", json!({"path": psd}));
    // Auch die Einstellungsebene steht in der PSD.
    assert_eq!(v["layers"].as_array().unwrap().len(), 5);
    let v = ok(&mut s, "place_image", json!({"document": doc, "path": psd, "width": 100, "x": 5, "y": 6}));
    assert_eq!(v["layers"][0]["bounds"], json!([5, 6, 100, 75]));
    // Fehler erklären sich, statt etwas halb zu tun.
    for (n, a) in [
        ("add_text", json!({"document": doc, "text": "x"})),
        ("fill", json!({"document": doc, "color": "rot"})),
        ("fill", json!({"document": 99_999, "color": "#fff"})),
        ("run_command", json!({"document": doc, "command": "Quit"})),
        ("paint", json!({"document": doc, "points": [[1, 2]], "tool": "Hammer"})),
        ("apply_filter", json!({"document": doc, "filter": "gaussian", "values": {"Foo": 2.0}})),
        ("describe_image", json!({"document": doc, "extra": 1})),
    ] {
        let r = call(&mut s, n, a);
        assert_eq!(r["isError"], true, "{n}");
        assert!(r["content"][0]["text"].as_str().unwrap().len() > 8);
    }
    for k in ["commands", "filters", "adjustments", "blend_modes", "fonts", "actions", "paint_tools", "steps"] {
        assert!(!ok(&mut s, "list_options", json!({"kind": k}))[k].as_array().unwrap().is_empty(), "{k}");
    }
    // Jede Beispielform muss so auch angenommen werden.
    let steps = ok(&mut s, "list_options", json!({"kind": "steps"}))["steps"].clone();
    let few: Vec<Value> = steps.as_array().unwrap().iter().filter(|v| v.get("Layer").is_none()).cloned().collect();
    ok(&mut s, "run_steps", json!({"document": doc, "steps": few}));
    ok(&mut s, "close_image", json!({"document": doc}));
    assert_eq!(ok(&mut s, "list_images", json!({}))["images"].as_array().unwrap().len(), 1);
}

#[test]
fn converts_on_the_command_line() {
    let d = dir().join("cli");
    std::fs::create_dir_all(&d).unwrap();
    let mut s = Server::default();
    let v = ok(&mut s, "new_image", json!({"width": 300, "height": 200, "background": "#336699", "dpi": 300}));
    for n in ["eins.png", "zwei.kra"] {
        ok(&mut s, "save_image", json!({"document": v["document"], "path": d.join(n)}));
    }
    let steps = r#"[{"Cmd":"NewLayer"},{"Colors":{"fg":[255,0,0,255],"bg":[255,255,255,255]}},{"Paint":{"tool":"Brush","points":[[0,100,1],[300,100,1]]}},{"Cmd":"Flatten"}]"#;
    std::fs::write(d.join("strich.json"), steps).unwrap();
    let run = |args: &[&str]| Command::new(env!("CARGO_BIN_EXE_pixelflop")).args(args).current_dir(&d).env("PIXELFLOP_HOME", d.join("home")).output().unwrap();
    let o = run(&["convert", "eins.png", "zwei.kra", "--to", "aus", "--format", "jpg", "--size", "150", "--action", "strich.json"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let img = pixelflop_core::io::open(&d.join("aus/zwei.jpg")).unwrap().doc;
    let (a, b) = (img.layers[0].pixels.get(75, 50), img.layers[0].pixels.get(75, 5));
    assert_eq!((img.width, img.height), (150, 100));
    assert!(a[0] > 200 && a[2] < 60 && b[2] > 130, "{a:?} {b:?}");
    // Ein zweites Mal wird nichts überschrieben, außer man verlangt es.
    assert_eq!(run(&["convert", "eins.png", "--to", "aus/eins.jpg"]).status.code(), Some(1));
    assert!(run(&["convert", "eins.png", "--to", "aus/eins.jpg", "--overwrite"]).status.success());
    assert!(run(&["convert", "eins.png", "--to", "aus/blatt.pdf"]).status.success());
    let o = run(&["info", "zwei.kra", "--json"]);
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!((v[0]["width"].as_i64(), v[0]["dpi"].as_f64()), (Some(300), Some(300.0)));
    assert_eq!(run(&["convert", "eins.png", "--nein"]).status.code(), Some(2));
    assert_eq!(run(&["info", "fehlt.png"]).status.code(), Some(1));
}

#[test]
fn builds_a_model_over_mcp() {
    let d = dir().join("cad");
    std::fs::create_dir_all(&d).unwrap();
    let mut s = Server::default();
    let m = ok(&mut s, "new_model", json!({"name": "Halter"}))["model"].clone();
    for (n, v) in [("breite", "60"), ("wand", "3 mm")] {
        ok(&mut s, "set_parameter", json!({"model": m, "name": n, "value": v}));
    }
    assert_eq!(call(&mut s, "set_parameter", json!({"model": m, "name": "schief", "value": "gibtsnicht + 1"}))["isError"], true);
    let v = ok(
        &mut s,
        "add_sketch",
        json!({"model": m, "shapes": [
            {"type": "rectangle", "width": "breite", "height": 30, "radius": 4},
            {"type": "circle", "center": ["breite / 2 - 8", 0], "diameter": 5},
            {"type": "circle", "center": ["8 - breite / 2", 0], "diameter": 5},
        ]}),
    );
    assert_eq!(v["parameters"].as_array().unwrap().len(), 2, "{v}");
    let sketch = &v["steps"][0];
    assert_eq!(sketch["profiles"].as_array().unwrap().len(), 3, "{sketch}");
    let v = ok(&mut s, "add_feature", json!({"model": m, "name": "Platte", "feature": {"type": "extrude", "sketch": sketch["step"], "extent": {"dist": "wand"}}}));
    let pi = std::f64::consts::PI;
    let plate = |w: f64| (w * 30.0 - (4.0 - pi) * 16.0 - 2.0 * pi * 6.25) * 3.0;
    let vol = |v: &Value| v["bodies"][0]["volume"].as_f64().unwrap();
    assert!((vol(&v) - plate(60.0)).abs() < 5.0, "{v}");
    // Breiter werden: Löcher und Rand folgen
    let v = ok(&mut s, "set_parameter", json!({"model": m, "name": "breite", "value": "80"}));
    assert_eq!(v["size"], json!([80.0, 30.0, 3.0]));
    assert!((vol(&v) - plate(80.0)).abs() < 5.0);
    let v = ok(&mut s, "describe_model", json!({"model": m, "details": true}));
    let holes: Vec<&Value> = v["bodies"][0]["faces"].as_array().unwrap().iter().filter(|f| f["diameter"] == 5.0).collect();
    assert!(holes.len() == 2 && holes.iter().all(|h| h["through"][0].as_f64().unwrap().abs() == 32.0), "{holes:?}");
    // Ein Steg auf der Oberseite, mit Rundung
    let v = ok(&mut s, "add_sketch", json!({"model": m, "plane": {"at": [0, 0, 3]}, "shapes": [{"type": "rectangle", "width": 20, "height": 10}]}));
    let id = v["steps"].as_array().unwrap().last().unwrap()["step"].clone();
    let v = ok(&mut s, "add_feature", json!({"model": m, "feature": {"type": "extrude", "sketch": id, "extent": {"dist": 12}, "op": "join"}}));
    assert_eq!((v["bodies"].as_array().unwrap().len(), &v["size"][2]), (1, &json!(15.0)));
    let last = v["steps"].as_array().unwrap().last().unwrap()["step"].clone();
    ok(&mut s, "add_feature", json!({"model": m, "feature": {"type": "fillet", "edges": [{"at": [0, 5, 3]}], "r": 2}}));
    // Fehler lassen das Modell in Ruhe und nennen den Grund
    let r = call(&mut s, "add_feature", json!({"model": m, "feature": {"type": "fillet", "edges": [{"at": [0, 5, 15]}], "r": 50}}));
    assert_eq!(r["isError"], true);
    assert_eq!(call(&mut s, "add_feature", json!({"model": m, "feature": {"type": "fillet", "edges": [], "radius": 2}}))["isError"], true);
    let v = ok(&mut s, "edit_step", json!({"model": m, "step": last, "changes": {"extent": {"dist": 20}}}));
    assert_eq!((&v["size"][2], v["steps"].as_array().unwrap().len()), (&json!(23.0), 5));
    assert!(v["steps"].as_array().unwrap().iter().all(|s| s.get("error").is_none()), "{v}");
    let v = ok(&mut s, "check_model", json!({"model": m}));
    assert_eq!((&v["bodies"][0]["watertight"], &v["bodies"][0]["fits_printer"]), (&json!(true), &json!(true)), "{v}");
    ok(&mut s, "set_body", json!({"model": m, "body": [2, 0], "color": "#ff8800", "material": "PETG"}));
    let r = call(&mut s, "view_model", json!({"model": m, "view": "iso", "max_size": 400}));
    assert_eq!(r["content"][0]["type"], "image");
    for n in ["halter.stl", "halter.pf3d"] {
        ok(&mut s, "save_model", json!({"model": m, "path": d.join(n)}));
    }
    assert_eq!(call(&mut s, "save_model", json!({"model": m, "path": d.join("halter.stl")}))["isError"], true);
    ok(&mut s, "undo_model", json!({"model": m, "steps": 2}));
    ok(&mut s, "close_model", json!({"model": m}));
    // Ein Bild als Relief
    let i = ok(&mut s, "new_image", json!({"width": 60, "height": 40, "background": "#808080"}));
    let v = ok(&mut s, "to_relief", json!({"document": i["document"], "width": "50"}));
    assert_eq!(v["size"][0], 50.0, "{v}");
    assert_eq!(ok(&mut s, "list_images", json!({}))["images"].as_array().unwrap().len(), 1);

    let run = |args: &[&str]| Command::new(env!("CARGO_BIN_EXE_pixelflop")).args(args).current_dir(&d).env("PIXELFLOP_HOME", d.join("home")).output().unwrap();
    let o = run(&["convert", "halter.pf3d", "--to", "halter.3mf"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let o = run(&["info", "halter.pf3d", "halter.stl", "halter.3mf", "--json"]);
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert!((0..3).all(|i| v[i]["size"] == json!([80.0, 30.0, 23.0])), "{v}");
}

#[test]
fn builds_an_assembly_over_mcp() {
    let d = dir().join("asm");
    std::fs::create_dir_all(&d).unwrap();
    let mut s = Server::default();
    let m = ok(&mut s, "new_model", json!({"name": "Hebel"}))["model"].clone();
    ok(&mut s, "set_parameter", json!({"model": m, "name": "lang", "value": "60"}));
    for f in [
        json!({"type": "primitive", "shape": "box", "at": [0, 0, 0], "size": [80, 60, 6]}),
        json!({"type": "primitive", "shape": "cylinder", "at": [-30, 0, 6], "size": [10, 10, 0], "op": "join"}),
        json!({"type": "primitive", "shape": "box", "at": [10, 50, 0], "size": ["lang", 16, 6]}),
        json!({"type": "primitive", "shape": "cylinder", "at": [-12, 50, 0], "size": [10.4, 6, 0], "op": "cut"}),
    ] {
        ok(&mut s, "add_feature", json!({"model": m, "feature": f}));
    }
    let v = ok(&mut s, "describe_model", json!({"model": m}));
    let (a, b) = (v["bodies"][0]["body"].clone(), v["bodies"][1]["body"].clone());
    let args = json!({"model": m, "way": "turn", "moving": {"body": b, "edge": [-6.8, 50, 6]}, "against": {"body": a, "face": [-30, 0, 16]}, "name": "Achse"});
    let v = ok(&mut s, "add_joint", args);
    let j = &v["joints"][0];
    assert_eq!((v["components"].as_array().unwrap().len(), &j["name"], &j["type"]), (2, &json!("Achse"), &json!("turn")), "{v}");
    let id = j["joint"].clone();
    let v = ok(&mut s, "set_joint", json!({"model": m, "joint": id, "values": [45], "min": [0], "max": [90]}));
    assert_eq!((&v["joints"][0]["values"], &v["joints"][0]["error"]), (&json!([45.0]), &Value::Null), "{v}");
    assert_eq!(call(&mut s, "set_joint", json!({"model": m, "joint": id, "follow": id}))["isError"], true);
    let c = v["joints"][0]["moving"].clone();
    let v = ok(&mut s, "set_component", json!({"model": m, "copy_of": c, "name": "Zweiter", "position": [0, 90, "lang / 2"]}));
    assert_eq!(v["components"].as_array().unwrap().len(), 3);
    // Eine doppelt eingepackte Änderung gilt trotzdem, eine falsche Körperliste erklärt sich.
    ok(&mut s, "edit_step", json!({"model": m, "step": 1, "changes": {"feature": {"size": [80, 60, 7]}}}));
    ok(&mut s, "edit_step", json!({"model": m, "step": 1, "changes": {"size": [80, 60, 6]}}));
    let e = call(&mut s, "set_component", json!({"model": m, "bodies": [[1, 3]]})).to_string();
    assert!(e.contains("[step, index]") && e.contains("[1, 0]"), "{e}");
    let v = ok(&mut s, "sweep_joint", json!({"model": m, "joint": id, "range": [0, 90], "clearance": 0.5}));
    assert_eq!((&v["unit"], &v["range"], &v["start"]), (&json!("degrees"), &json!([0.0, 90.0]), &json!(45.0)), "{v}");
    let v = ok(&mut s, "bolt_holes", json!({"model": m}));
    assert_eq!(v["places"].as_array().unwrap().len(), 0, "{v}");
    let v = ok(&mut s, "parts_list", json!({"model": m}));
    assert_eq!(v["parts"].as_array().unwrap().iter().map(|p| p["quantity"].as_u64().unwrap()).sum::<u64>(), 3, "{v}");
    ok(&mut s, "set_variant", json!({"model": m, "name": "kurz", "values": {"lang": 40}, "use": true}));
    let v = ok(&mut s, "describe_model", json!({"model": m}));
    assert_eq!((&v["parameters"][0]["value"], &v["variants"][0]["current"]), (&json!(40.0), &json!(true)), "{v}");
    ok(&mut s, "set_body", json!({"model": m, "body": b, "texture": "wood", "gloss": 0.6}));
    let r = call(&mut s, "render_model", json!({"model": m, "view": "iso", "pixels": [120, 90], "quality": 4}));
    assert_eq!(r["content"][0]["type"], "image", "{r}");
    let p = d.join("hebel.gif");
    ok(&mut s, "save_animation", json!({"model": m, "path": p, "keys": [{"joint": id, "time": 0, "values": [0]}, {"joint": id, "time": 1, "values": [90]}], "fps": 4, "pixels": [96, 64]}));
    assert!(std::fs::read(&p).unwrap().starts_with(b"GIF8"));
    assert_eq!(call(&mut s, "save_animation", json!({"model": m, "path": p}))["isError"], true);
    ok(&mut s, "save_animation", json!({"model": m, "path": p, "overwrite": true, "motion": "turntable", "render": true, "quality": 2, "seconds": 1, "fps": 4, "pixels": [96, 64], "lights": [{"type": "spot", "color": "#ff8800", "strength": 2}], "blur": 0.3, "focal_length": 85}));
    assert_eq!(call(&mut s, "save_animation", json!({"model": m, "path": p, "overwrite": true, "motion": "flight"}))["isError"], true);
    ok(&mut s, "render_model", json!({"model": m, "pixels": [64, 64], "quality": 2, "lights": [{"direction": 20, "height": 60}], "sunlight": 0, "sun": [10, 40]}));
    ok(&mut s, "render_model", json!({"model": m, "pixels": [64, 48], "quality": 2, "background": "table", "background_blur": 0.2, "background_turn": 40}));
    // Erst nach dem Sichern und Laden zeigt sich, ob alles in der Datei steht.
    let p = d.join("hebel.pf3d");
    ok(&mut s, "save_model", json!({"model": m, "path": p}));
    let v = ok(&mut s, "open_model", json!({"path": p}));
    assert_eq!((v["components"].as_array().unwrap().len(), v["joints"].as_array().unwrap().len(), v["variants"].as_array().unwrap().len()), (3, 1, 1));
}

#[test]
fn draws_a_sheet_over_mcp() {
    let d = dir().join("sheet");
    std::fs::create_dir_all(&d).unwrap();
    let mut s = Server::default();
    let m = ok(&mut s, "new_model", json!({"name": "Platte"}))["model"].clone();
    ok(&mut s, "add_feature", json!({"model": m, "feature": {"type": "primitive", "shape": "box", "at": [0, 0, 0], "size": [80, 50, 10], "op": "new"}}));
    ok(&mut s, "add_feature", json!({"model": m, "feature": {"type": "hole", "spots": {"on": {"plane": {"face": {"at": [0, 0, 10]}}, "at": [[25, 10], [-25, 10]]}}, "d": 8}}));
    let v = ok(&mut s, "add_drawing", json!({"model": m, "setup": {"paper": "A4", "fields": {"number": "PF-7"}}}));
    let id = v["drawing"].clone();
    assert_eq!((v["views"].as_array().unwrap().len(), &v["setup"]["paper"][0]), (4, &json!(297.0)), "{v}");
    assert!(v["marks"].as_array().unwrap().iter().any(|m| m["values"]["type"] == "round"), "{v}");
    let top = v["views"].as_array().unwrap().iter().find(|v| (v["max"][1].as_f64().unwrap() - 25.0).abs() < 1e-6).unwrap()["view"].clone();
    let n = v["marks"].as_array().unwrap().len();
    let v = ok(&mut s, "edit_drawing", json!({"model": m, "drawing": id, "table": true,
        "views": [{"section": top, "line": [[-45, 10], [45, 10]], "at": [90, 60]}, {"detail": top, "center": [25, 10], "radius": 6, "at": [230, 150]}],
        "marks": [
            {"type": "dimension", "view": top, "on": [[25, 10], [-25, 10]], "at": [0, 40], "values": {"text": {"tol": {"even": 0.1}}}},
            {"type": "roughness", "view": top, "on": [[40, 0]], "at": [55, 10], "values": {"text": "Ra 1.6"}},
            {"type": "note", "at": [30, 30], "values": {"text": "Kanten gebrochen"}}]}));
    let marks = v["marks"].as_array().unwrap();
    assert_eq!((v["views"].as_array().unwrap().len(), marks.len()), (6, n + 3), "{v}");
    assert_eq!((&marks[n]["values"]["type"], &marks[n]["values"]["text"]["tol"]["even"]), (&json!("length"), &json!(0.1)), "{v}");
    assert!(marks.iter().all(|m| m.get("lost").is_none()));
    let ids: std::collections::HashSet<u64> = marks.iter().map(|m| m["mark"].as_u64().unwrap()).collect();
    assert_eq!(ids.len(), marks.len());
    // Fehler ändern nichts
    for bad in [json!({"marks": [{"type": "datum", "view": top, "on": [[500, 500]]}]}), json!({"setup": {"papre": 1}}), json!({"views": [{"at": [0, 0]}]})] {
        let mut a = bad;
        (a["model"], a["drawing"]) = (m.clone(), id.clone());
        assert_eq!(call(&mut s, "edit_drawing", a)["isError"], true);
    }
    let r = call(&mut s, "view_drawing", json!({"model": m, "drawing": id}));
    assert_eq!(r["content"][0]["type"], "image");
    if let Some(p) = std::env::var_os("PIXELFLOP_SHOTS") {
        std::fs::write(std::path::Path::new(&p).join("sheet-mcp.png"), pixelflop::mcp::unbase64(r["content"][0]["data"].as_str().unwrap()).unwrap()).unwrap();
    }
    for n in ["platte.pdf", "platte.dxf", "platte.svg", "platte.pf3d"] {
        ok(&mut s, "save_model", json!({"model": m, "path": d.join(n)}));
    }
    assert!(std::fs::read(d.join("platte.pdf")).unwrap().starts_with(b"%PDF"));
    // Das gesicherte Modell bringt sein Blatt mit; auf der Kommandozeile entsteht für andere Dateien ein neues.
    ok(&mut s, "save_model", json!({"model": m, "path": d.join("netz.stl")}));
    for f in ["platte.pf3d", "netz.stl"] {
        let o = Command::new(env!("CARGO_BIN_EXE_pixelflop")).args(["convert", f, "--to", &format!("{f}.pdf")]).current_dir(&d).env("PIXELFLOP_HOME", d.join("home")).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        assert!(std::fs::read(d.join(format!("{f}.pdf"))).unwrap().starts_with(b"%PDF"));
    }
    ok(&mut s, "edit_drawing", json!({"model": m, "drawing": id, "delete": true}));
    assert!(ok(&mut s, "describe_model", json!({"model": m}))["drawings"].as_array().unwrap().is_empty());
}

#[test]
fn metalwork_over_mcp() {
    let d = dir().join("metal");
    std::fs::create_dir_all(&d).unwrap();
    let mut s = Server::default();
    let m = ok(&mut s, "new_model", json!({"name": "Gestell"}))["model"].clone();
    ok(&mut s, "add_sketch", json!({"model": m, "shapes": [{"type": "rectangle", "center": [0, 0], "width": 800, "height": 500}]}));
    ok(&mut s, "add_feature", json!({"model": m, "feature": {"type": "frame", "sketch": 1, "profile": "box", "size": [40, 40, 3, 0]}}));
    ok(&mut s, "add_feature", json!({"model": m, "feature": {"type": "route", "points": [{"free": [0, 0, 100]}, {"free": [0, 0, 300]}, {"free": [200, 0, 300]}], "d": 12, "wall": 1, "r": 30}}));
    let v = ok(&mut s, "cut_list", json!({"model": m, "bar": 2000}));
    let l = v["members"].as_array().unwrap();
    assert_eq!((l.len(), &l[0]["quantity"], &l[0]["length"], &l[0]["cut_angles"], l[2]["bends"].as_array().unwrap().len()), (3, &json!(2), &json!(840.0), &json!([45.0, 45.0]), 1), "{v}");
    assert_eq!(v["bars"][0]["bars"].as_array().unwrap().len(), 2, "{v}");
    // Gebogenes Blech: Abwicklung als Datei
    let m = ok(&mut s, "new_model", json!({"name": "Blech"}))["model"].clone();
    ok(&mut s, "add_sketch", json!({"model": m, "plane": "xz", "shapes": [{"type": "path", "points": [[0, 0], [60, 0], [60, 40]]}]}));
    ok(&mut s, "add_feature", json!({"model": m, "feature": {"type": "sheet", "sketch": 1, "width": 50, "t": 2, "r": 2}}));
    ok(&mut s, "add_feature", json!({"model": m, "feature": {"type": "primitive", "shape": "box", "at": [0, 200, 0], "size": [90, 70, 2]}}));
    let p = d.join("blech.dxf");
    let v = ok(&mut s, "flat_pattern", json!({"model": m, "body": [2, 0], "path": p}));
    assert_eq!((v["bends"].as_array().unwrap().len(), &v["thickness"]), (1, &json!(2.0)), "{v}");
    let dxf = std::fs::read_to_string(&p).unwrap();
    assert!(dxf.contains("BEND_") && dxf.contains("CUT"));
    assert_eq!(call(&mut s, "flat_pattern", json!({"model": m, "body": [2, 0], "path": p}))["isError"], true);
    let p = d.join("platte.svg");
    let v = ok(&mut s, "nest_parts", json!({"model": m, "copies": 3, "sheet": [260, 160], "path": p}));
    let n = v["groups"][0]["sheets"].as_u64().unwrap();
    assert!(n >= 1 && v["groups"][0]["placed"].as_array().unwrap().len() == 6 && v["saved"].as_array().unwrap().len() as u64 == n, "{v}");
    assert_eq!(call(&mut s, "nest_parts", json!({"model": m, "copies": 3, "sheet": [260, 160], "path": p}))["isError"], true);
}

#[test]
fn surfaces_and_soft_shapes_over_mcp() {
    let mut s = Server::default();
    let m = ok(&mut s, "new_model", json!({}))["model"].clone();
    ok(&mut s, "add_sketch", json!({"model": m, "shapes": [{"type": "circle", "center": [0, 0], "diameter": 40}]}));
    let mut add = |f: Value| ok(&mut s, "add_feature", json!({"model": m, "feature": f}));
    add(json!({"type": "skin_pull", "sketch": 1, "a": 20}));
    add(json!({"type": "extend", "edges": [{"at": [20, 0, 20]}], "d": 5}));
    add(json!({"type": "thicken", "bodies": [], "a": 2}));
    add(json!({"type": "cage", "cage": {"shape": "box", "size": [40, 30, 20], "n": [2, 2, 1], "edits": [{"do": "extrude", "faces": [[10, 7, 10]], "d": 15}, {"do": "scale", "faces": [[10, 7, 25]], "by": [0.5, 0.5, 1]}]}}));
    let v = add(json!({"type": "clay", "body": [5, 0], "strokes": [{"tool": "pull", "r": 6, "k": 0.6, "p": [[-10, 0, 8], [-8, 0, 8]]}]}));
    assert!(v["error"].is_null(), "{v}");
    let bad = call(&mut s, "add_feature", json!({"model": m, "feature": {"type": "cage", "cage": {"shape": "box", "size": [40, 30, 20], "edits": [{"do": "extrude", "d": 15}]}}}));
    assert_eq!(bad["isError"], true, "{bad}");
}
#[test]
fn photos_over_mcp_and_command_line() {
    let d = dir().join("fotos");
    std::fs::create_dir_all(&d).unwrap();
    let mut s = Server::default();
    for (n, c) in [("a.jpg", "#d02040"), ("b.jpg", "#2040d0")] {
        let v = ok(&mut s, "new_image", json!({"width": 800, "height": 600, "background": c}));
        ok(&mut s, "save_image", json!({"document": v["document"], "path": d.join(n)}));
    }
    let (a, b) = (d.join("a.jpg"), d.join("b.jpg"));
    let before = std::fs::read(&a).unwrap();
    ok(&mut s, "mark_photos", json!({"paths": [a], "stars": 4, "label": "green", "add_keywords": ["Test"], "develop": {"Exposure": 1.0}}));
    ok(&mut s, "mark_photos", json!({"paths": [a], "areas": [{"type": "gradient", "from": [0.5, 0.0], "to": [0.5, 0.4], "develop": {"Exposure": -1.0}}, {"type": "radial", "center": [0.5, 0.5], "size": [0.1, 0.2], "invert": true, "develop": {"Saturation": -40}}, {"type": "brush", "points": [[0.1, 0.1], [0.4, 0.2]], "edges": true, "develop": {"Sharpness": -20}}]}));
    let r = pixelflop_core::shelf::side(std::path::Path::new(&a)).unwrap().develop.unwrap();
    assert_eq!((r.v[2], r.areas.len(), r.areas[0].v[2], r.areas[2].v[11]), (1.0, 3, -1.0, -20.0));
    let e = call(&mut s, "mark_photos", json!({"paths": [a], "areas": [{"type": "gradient"}]}));
    assert!(e.to_string().contains("from and to"), "{e}");
    let e = call(&mut s, "mark_photos", json!({"paths": [a], "develop": {"Nope": 1}}));
    assert!(e["isError"] == true && e.to_string().contains("Exposure"), "{e}");
    let v = ok(&mut s, "list_photos", json!({"path": d, "stars": 3}));
    assert_eq!((v["count"].as_i64(), v["photos"][0]["label"].as_str(), v["photos"][0]["developed"].as_bool()), (Some(1), Some("green"), Some(true)));
    assert!(call(&mut s, "view_photo", json!({"path": a, "max_size": 200}))["content"][0]["type"] == "image");
    let v = ok(&mut s, "export_photos", json!({"paths": [a, b], "folder": d.join("web"), "size": 200, "watermark": "© Test"}));
    assert_eq!(v["written"].as_array().unwrap().len(), 2);
    let p = pixelflop_core::io::open(&d.join("web/a.jpg")).unwrap().doc;
    assert_eq!((p.width, p.height), (200, 150));
    assert_eq!(std::fs::read(&a).unwrap(), before);
    ok(&mut s, "rename_photos", json!({"paths": [a, b], "pattern": "Bild_{nr}"}));
    assert_eq!(ok(&mut s, "list_photos", json!({"path": d, "find": "test"}))["count"], 1);

    let run = |args: &[&str]| Command::new(env!("CARGO_BIN_EXE_pixelflop")).args(args).env("PIXELFLOP_HOME", dir().join("home")).output().unwrap();
    let f = d.to_string_lossy();
    let o = run(&["photos", &f, "--stars", "4"]);
    assert!(o.status.success() && String::from_utf8_lossy(&o.stdout).contains("Bild_0001.jpg"), "{o:?}");
    let to = d.join("cli");
    let o = run(&["output", &f, "--to", &to.to_string_lossy(), "--size", "100", "--name", "{name}-klein"]);
    assert!(o.status.success(), "{o:?}");
    assert!(to.join("Bild_0002-klein.jpg").exists());
    assert_eq!(run(&["output", &f, "--preset", "gibt es nicht"]).status.code(), Some(2));
}
#[test]
fn making_and_analysis_over_mcp() {
    let d = dir().join("fertigen");
    std::fs::create_dir_all(&d).unwrap();
    let mut s = Server::default();
    let m = ok(&mut s, "new_model", json!({}))["model"].clone();
    for f in [json!({"type": "primitive", "shape": "box", "at": [0, 0, 0], "size": [60, 40, 10], "op": "new"}), json!({"type": "primitive", "shape": "box", "at": [0, 0, 6], "size": [30, 20, 10], "op": "cut"})] {
        ok(&mut s, "add_feature", json!({"model": m, "feature": f}));
    }
    let p = d.join("teil.nc");
    let v = ok(&mut s, "mill_part", json!({"model": m, "operations": [{"work": "pocket", "tool": 1, "faces": [[0, 0, 6]]}, {"work": "outside", "tabs": 2}], "settings": {"up": "+z", "post": "grbl"}, "path": p}));
    assert!(v["minutes"].as_f64().unwrap() > 0.5 && v["too_deep_mm2"] == 0.0 && v["rapid_moves_through_material"] == 0, "{v}");
    assert!(std::fs::read_to_string(&p).unwrap().contains("G1"));
    assert_eq!(call(&mut s, "mill_part", json!({"model": m, "path": p}))["isError"], true);
    assert_eq!(call(&mut s, "mill_part", json!({"model": m, "settings": {"nonsense": 1}}))["isError"], true);
    let v = ok(&mut s, "slice_model", json!({"model": m, "settings": {"infill": 20}, "path": d.join("teil.gcode")}));
    assert!((48..=51).contains(&v["layers"].as_u64().unwrap()) && v["fits_printer"] == true && d.join("teil.gcode").exists(), "{v}");
    let v = ok(&mut s, "analyze_part", json!({"model": m, "kind": "load", "cells": 3000, "holds": [{"faces": [[-30, 0, 5]]}], "loads": [{"faces": [[30, 0, 5]], "force": [0, 0, -50]}]}));
    assert!(v["safety"].as_f64().unwrap() > 1.0 && (v["force_into_holds_n"][2].as_f64().unwrap().abs() - 50.0).abs() < 1.0, "{v}");
    let v = ok(&mut s, "analyze_part", json!({"model": m, "kind": "modes", "cells": 1000, "modes": 3, "holds": [{"faces": [[-30, 0, 5]]}]}));
    assert_eq!(v["frequencies_hz"].as_array().unwrap().len(), 3, "{v}");
    let v = ok(&mut s, "analyze_part", json!({"model": m, "kind": "save", "cells": 1000, "holds": [{"faces": [[-30, 0, 5]]}], "loads": [{"faces": [[30, 0, 5]], "force": [0, 0, -50]}], "add_body": true}));
    assert!(v["new_body"].is_array(), "{v}");
    assert_eq!(call(&mut s, "analyze_part", json!({"model": m, "kind": "load"}))["isError"], true);
    let m = ok(&mut s, "new_model", json!({}))["model"].clone();
    ok(&mut s, "add_feature", json!({"model": m, "feature": {"type": "primitive", "shape": "box", "at": [0, 0, 0], "size": [80, 50, 3], "op": "new"}}));
    let v = ok(&mut s, "laser_cut", json!({"model": m, "copies": 2, "sheet": [200, 120], "settings": {"out": "svg", "kerf": 0.2}, "path": d.join("platte.svg")}));
    assert!(v["sheets"][0]["cuts"] == 2 && d.join("platte.svg").exists(), "{v}");
}

#[test]
fn labels_surfaces_and_drawings_over_mcp() {
    let d = dir();
    let mut s = Server::default();
    let m = ok(&mut s, "new_model", json!({}))["model"].clone();
    let v = ok(&mut s, "add_feature", json!({"model": m, "feature": {"type": "primitive", "shape": "box", "on": "xy", "at": [0, 0, 0], "size": [40, 20, 10], "op": "new"}}));
    let b = v["bodies"][0]["body"].clone();
    ok(&mut s, "set_body", json!({"model": m, "body": b, "surface": "Oak"}));
    assert_eq!(call(&mut s, "set_body", json!({"model": m, "body": b, "surface": "Nope"}))["isError"], true);
    ok(&mut s, "add_label", json!({"model": m, "kind": "text", "at": [20, 10, 10], "text": "Ecke"}));
    ok(&mut s, "add_label", json!({"model": m, "at": [-20, -10, 10], "to": [20, -10, 10]}));
    let v = ok(&mut s, "describe_model", json!({"model": m}));
    let l = v["labels"].as_array().unwrap();
    assert_eq!((l.len(), l[0]["text"].as_str()), (2, Some("Ecke")), "{v}");
    ok(&mut s, "add_label", json!({"model": m, "label": l[1]["label"], "delete": true}));
    assert_eq!(ok(&mut s, "describe_model", json!({"model": m}))["labels"].as_array().unwrap().len(), 1);
    let v = ok(&mut s, "line_drawing", json!({"model": m, "view": "iso", "pixels": [300, 200]}));
    let v = ok(&mut s, "describe_image", json!({"document": v["document"]}));
    assert_eq!((v["width"].as_i64(), v["height"].as_i64()), (Some(300), Some(200)), "{v}");
    assert!(v["layers"].as_array().unwrap().len() >= 3, "{v}");
    let v = ok(&mut s, "render_model", json!({"model": m, "view": "iso", "pixels": [96, 64], "quality": 4, "smooth": 0.8, "layers": true}));
    let v = ok(&mut s, "describe_image", json!({"document": v["document"]}));
    assert!(v["layers"].as_array().unwrap().len() >= 3, "{v}");
    let p = d.join("klein.png");
    ok(&mut s, "render_model", json!({"model": m, "pixels": [64, 48], "quality": 2, "smooth": 0, "path": p}));
    assert!(p.metadata().unwrap().len() > 100);
}

#[test]
fn a_building_over_mcp() {
    dir();
    let mut s = Server::default();
    let m = ok(&mut s, "new_model", json!({}))["model"].clone();
    ok(&mut s, "add_sketch", json!({"model": m, "shapes": [{"type": "rectangle", "corner": [0, 0], "width": 7000, "height": 5000}, {"type": "path", "points": [[4000, 0], [4000, 5000]], "closed": false}]}));
    ok(&mut s, "add_feature", json!({"model": m, "feature": {"type": "wall", "sketch": 1, "t": 240, "h": 2500}}));
    let v = ok(&mut s, "set_building", json!({"model": m, "add_storey": true, "name": "Oben", "rooms": [{"at": [1500, 2500, 100], "name": "Kitchen"}]}));
    assert_eq!((v["storeys"].as_array().unwrap().len(), v["rooms"].as_array().unwrap().len()), (2, 4), "{v}");
    assert!(v.to_string().contains("Oben") && v.to_string().contains("Kitchen"), "{v}");
    for f in [json!({"type": "stairs", "on": "xy", "at": [300, 4300, 0], "rise": 2700, "width": 900, "going": 240}), json!({"type": "furnish", "piece": "sofa", "on": "xy", "at": [1700, 200, 0], "turn": 180}), json!({"type": "roof", "shape": "hip", "pitch": 30, "over": 500, "t": 220})] {
        ok(&mut s, "add_feature", json!({"model": m, "feature": f}));
    }
    assert_eq!(call(&mut s, "set_building", json!({"model": m, "rooms": [{"at": [90000, 0, 0], "name": "x"}]}))["isError"], true);
}

#[test]
fn steps_are_arranged_over_mcp() {
    dir();
    let mut s = Server::default();
    let m = ok(&mut s, "new_model", json!({}))["model"].clone();
    let cube = |x: f64| json!({"type": "primitive", "shape": "box", "on": "xy", "at": [x, 0, 0], "size": [10, 10, 10], "op": "new"});
    for x in [0.0, 20.0, 40.0] {
        ok(&mut s, "add_feature", json!({"model": m, "feature": cube(x)}));
    }
    let v = ok(&mut s, "add_feature", json!({"model": m, "feature": {"type": "fillet", "edges": [{"at": [0, 5, 10]}], "r": 2}}));
    let order = |v: &Value| v["steps"].as_array().unwrap().iter().map(|s| s["step"].as_u64().unwrap()).collect::<Vec<_>>();
    let id = order(&v);
    let go = |s: &mut Server, v: Value| {
        let mut a = json!({"model": m});
        a.as_object_mut().unwrap().extend(v.as_object().unwrap().clone());
        call(s, "arrange_steps", a)
    };
    let look = |s: &mut Server| ok(s, "describe_model", json!({"model": m, "details": true}));
    go(&mut s, json!({"step_numbers": [id[2]], "after": 0, "color": "#ff8800"}));
    go(&mut s, json!({"step_numbers": [id[0], id[1]], "group": "Base"}));
    let v = look(&mut s);
    assert_eq!(order(&v), [id[2], id[0], id[1], id[3]]);
    assert_eq!((&v["steps"][0]["color"], &v["steps"][1]["group"], &v["steps"][3]["needs"]), (&json!("#ff8800"), &json!("Base"), &json!([id[0]])), "{v}");
    // Vor seine Grundlage kommt nichts, und gelöscht wird nichts unbemerkt.
    for a in [json!({"step_numbers": [id[3]], "after": 0}), json!({"step_numbers": [id[0]], "delete": true}), json!({"step_numbers": [99], "after": 0}), json!({"step_numbers": []})] {
        assert_eq!(go(&mut s, a)["isError"], true);
    }
    assert_eq!(look(&mut s)["steps"], v["steps"]);
    go(&mut s, json!({"step_numbers": [id[2]], "group": "Base", "suppress": true}));
    let v = look(&mut s);
    assert_eq!((v["bodies"].as_array().unwrap().len(), v["steps"].as_array().unwrap().iter().filter(|s| s["group"] == "Base").count()), (2, 3), "{v}");
    go(&mut s, json!({"step_numbers": [id[1]], "copy": true}));
    assert_eq!(look(&mut s)["steps"].as_array().unwrap().len(), 5);
    go(&mut s, json!({"step_numbers": [id[0]], "delete": true, "dependents": true}));
    assert_eq!(look(&mut s)["steps"].as_array().unwrap().len(), 3);
}

/// Ein Werkzeug mit ungültigem Schema lehnen viele Dienste ganz ab.
#[test]
fn every_tool_schema_is_valid() {
    fn walk(v: &Value, tool: &str) {
        let good = |t: &Value| matches!(t.as_str(), Some("string" | "number" | "integer" | "boolean" | "object" | "array" | "null"));
        let t = &v["type"];
        assert!(good(t) || t.as_array().is_some_and(|l| l.iter().all(good)), "{tool}: {v}");
        v["properties"].as_object().into_iter().flatten().for_each(|(k, p)| walk(p, &format!("{tool}.{k}")));
        if !v["items"].is_null() {
            walk(&v["items"], tool);
        }
    }
    let l = pixelflop::mcp::tools();
    assert_eq!(l.len(), 67);
    l.iter().for_each(|t| walk(&t["inputSchema"], t["name"].as_str().unwrap()));
}
