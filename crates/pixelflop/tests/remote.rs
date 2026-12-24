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
    // Einstellungsebenen kommen in einer PSD nur ins Gesamtbild.
    assert_eq!(v["layers"].as_array().unwrap().len(), 4);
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
