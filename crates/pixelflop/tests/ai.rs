//! Anbindung von Modellen, Skripte und der Zugang zum offenen Fenster, geprüft gegen einen nachgebauten Dienst.

use pixelflop::ai::Provider;
use pixelflop::app::App;
use pixelflop::assist::Line;
use pixelflop::generate::{Make, Mode};
use pixelflop::mcp::{base64, exec};
use pixelflop::remote::headless;
use pixelflop_core::buffer::PixelBuf;
use pixelflop_core::io::flat;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn home(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pixelflop-ai-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    pixelflop::settings::use_home(d.clone());
    d
}

struct Seen {
    path: String,
    head: String,
    body: Value,
}
type Log = Arc<Mutex<Vec<Seen>>>;
/// Kleiner Webserver, der die Antworten der Reihe nach ausgibt und Anfragen mitschreibt.
fn service(answers: Vec<(u16, Value)>) -> (String, Log) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let log = Log::default();
    let seen = log.clone();
    std::thread::spawn(move || {
        for (code, a) in answers {
            let (mut c, _) = l.accept().unwrap();
            let mut r = BufReader::new(c.try_clone().unwrap());
            let (mut head, mut line) = (String::new(), String::new());
            while r.read_line(&mut line).unwrap() > 2 {
                head += &std::mem::take(&mut line);
            }
            let low = head.to_lowercase();
            let n = low.lines().find_map(|l| l.strip_prefix("content-length:")).map_or(0, |v| v.trim().parse().unwrap());
            let mut b = vec![0; n];
            r.read_exact(&mut b).unwrap();
            let path = head.split_whitespace().nth(1).unwrap().to_string();
            seen.lock().unwrap().push(Seen { path, head: low, body: serde_json::from_slice(&b).unwrap_or_default() });
            let a = a.to_string();
            write!(c, "HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{a}", a.len()).unwrap();
        }
    });
    (url, log)
}
fn until(a: &mut App, what: &str, f: impl Fn(&App) -> bool) {
    let t = Instant::now();
    while !f(a) {
        a.pump();
        assert!(t.elapsed() < Duration::from_secs(30), "wartet vergeblich: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}
fn with_image(a: &mut App) -> u64 {
    exec(a, "new_image", json!({"width": 300, "height": 200, "background": "#808080"})).unwrap();
    a.d().unwrap().uid
}
fn errors(a: &App) -> Vec<String> {
    a.help.lines.iter().filter_map(|l| if let Line::Error(e) = l { Some(e.clone()) } else { None }).collect()
}
fn connect(a: &mut App, p: Provider, url: &str) {
    let c = a.set.ai.conn_mut(p);
    (c.url, c.model, c.image_model) = (url.into(), "test-model".into(), "test-image".into());
    (a.set.ai.provider, a.set.ai.painter) = (p, p);
    a.keys.set(p, " geheim ").unwrap();
}

#[test]
fn assistant_speaks_all_three_formats() {
    home("talk");
    let shape = |doc: u64| json!({"document": doc, "shape": "rectangle", "rect": [10, 10, 50, 40], "fill": "#ff0000"});
    for p in [Provider::Claude, Provider::ChatGpt, Provider::Gemini, Provider::LmStudio] {
        let mut a = headless();
        let doc = with_image(&mut a);
        let (args, look) = (shape(doc), json!({"document": doc, "max_size": 64}));
        let answers = match p {
            Provider::Claude => vec![
                json!({"stop_reason": "tool_use", "content": [{"type": "thinking", "thinking": "", "signature": "s"}, {"type": "text", "text": "Ich male."}, {"type": "tool_use", "id": "t1", "name": "add_shape", "input": args}, {"type": "tool_use", "id": "t2", "name": "view_image", "input": look}]}),
                json!({"stop_reason": "end_turn", "content": [{"type": "text", "text": "Fertig."}]}),
            ],
            Provider::ChatGpt => vec![
                json!({"status": "completed", "output": [{"type": "reasoning", "id": "r", "encrypted_content": "x", "summary": []}, {"type": "function_call", "call_id": "t1", "name": "add_shape", "arguments": args.to_string()}, {"type": "function_call", "call_id": "t2", "name": "view_image", "arguments": look.to_string()}]}),
                json!({"status": "completed", "output": [{"type": "message", "role": "assistant", "content": [{"type": "output_text", "text": "Fertig."}]}]}),
            ],
            _ => vec![
                json!({"choices": [{"finish_reason": "tool_calls", "message": {"role": "assistant", "content": null, "tool_calls": [
                    {"id": "t1", "type": "function", "function": {"name": "add_shape", "arguments": args.to_string()}, "extra_content": {"google": {"thought_signature": "s"}}},
                    {"id": "t2", "type": "function", "function": {"name": "view_image", "arguments": look.to_string()}}]}}]}),
                json!({"choices": [{"finish_reason": "stop", "message": {"role": "assistant", "content": "Fertig."}}]}),
            ],
        };
        let (url, log) = service(answers.into_iter().map(|a| (200, a)).collect());
        connect(&mut a, p, &url);
        a.assist_send("Male ein rotes Rechteck");
        until(&mut a, p.name(), |a| !a.help.busy());
        assert!(errors(&a).is_empty(), "{p:?} {:?}", errors(&a));
        assert_eq!(a.d().unwrap().doc.layers.len(), 2, "{p:?}");
        assert!(a.help.lines.iter().any(|l| matches!(l, Line::Model(s) if s == "Fertig.")));
        assert!(a.help.lines.iter().any(|l| matches!(l, Line::Picture(_))));
        assert_eq!(a.help.lines.iter().filter(|l| matches!(l, Line::Tool { ok: Some(true), .. })).count(), 2);
        let log = log.lock().unwrap();
        let (one, two) = (&log[0], &log[1]);
        assert_eq!(one.body["model"], "test-model");
        assert!(one.body["tools"].as_array().unwrap().len() > 15);
        match p {
            Provider::Claude => {
                assert_eq!(one.path, "/messages");
                assert!(one.head.contains("x-api-key: geheim") && one.head.contains("anthropic-version: "));
                let m = two.body["messages"].as_array().unwrap();
                // Der Verlauf geht unverändert zurück, samt der leeren Überlegung.
                assert_eq!((m.len(), &m[0], m[1]["content"][0]["signature"].as_str()), (3, &one.body["messages"][0], Some("s")));
                assert_eq!((m[2]["content"][0]["tool_use_id"].as_str(), m[2]["content"][1]["content"][0]["type"].as_str()), (Some("t1"), Some("image")));
            }
            Provider::ChatGpt => {
                assert_eq!(one.path, "/responses");
                assert!(one.head.contains("authorization: bearer geheim"));
                let m = two.body["input"].as_array().unwrap();
                assert_eq!((m.len(), m[1]["type"].as_str(), m[4]["type"].as_str()), (6, Some("reasoning"), Some("function_call_output")));
                assert!(m[5]["output"][0]["image_url"].as_str().unwrap().starts_with("data:image/png;base64,iVBOR"));
            }
            _ => {
                assert_eq!(one.path, if p == Provider::Gemini { "/openai/chat/completions" } else { "/chat/completions" });
                let m = two.body["messages"].as_array().unwrap();
                assert_eq!((m.len(), m[2]["tool_calls"][0]["extra_content"]["google"]["thought_signature"].as_str()), (6, Some("s")));
                assert_eq!((m[3]["role"].as_str(), m[5]["content"][1]["type"].as_str()), (Some("tool"), Some("image_url")));
            }
        }
    }
}

#[test]
fn files_need_permission_and_errors_explain_themselves() {
    let d = home("ask");
    let mut a = headless();
    let doc = with_image(&mut a);
    let to = d.join("a.png");
    let call = json!({"choices": [{"message": {"role": "assistant", "content": "", "tool_calls": [{"id": "t", "type": "function", "function": {"name": "save_image", "arguments": json!({"document": doc, "path": to}).to_string()}}]}}]});
    let end = json!({"choices": [{"message": {"role": "assistant", "content": "Ende"}}]});
    let (url, log) = service(vec![(200, call.clone()), (200, end.clone()), (200, call), (200, end), (401, json!({"error": {"message": "bad key"}}))]);
    connect(&mut a, Provider::Custom, &url);
    for yes in [false, true] {
        a.assist_send("Sichere das Bild");
        until(&mut a, "Nachfrage", |a| a.asked.is_some());
        assert!(!to.exists());
        a.allow(yes);
        until(&mut a, "Ende", |a| !a.help.busy());
        assert_eq!(to.exists(), yes);
    }
    assert!(log.lock().unwrap()[1].body["messages"][3]["content"].as_str().unwrap().contains("declined"));
    a.assist_send("Noch etwas");
    until(&mut a, "Fehler", |a| !a.help.busy());
    assert!(errors(&a)[0].contains("401") && errors(&a)[0].contains("bad key"));
    // Ohne Schlüssel geht nichts an einen Onlinedienst.
    a.set.ai.provider = Provider::OpenRouter;
    a.assist_send("Hallo");
    assert!(!a.help.busy() && errors(&a).len() == 2);
    // Der Schlüssel steht nicht in den Einstellungen und ist nur für den Nutzer lesbar.
    a.set.save();
    assert!(!std::fs::read_to_string(d.join("settings.json")).unwrap().contains("geheim"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(d.join("keys.json")).unwrap().permissions().mode() & 0o777, 0o600);
    }
    a.keys.set(Provider::Custom, "").unwrap();
    assert!(!d.join("keys.json").exists());
}

/// Vermittler melden Störungen auch in Antworten, die als gelungen gelten.
#[test]
fn passing_trouble_is_retried_and_explained() {
    home("retry");
    let mut a = headless();
    let doc = with_image(&mut a);
    let view = json!({"choices": [{"message": {"role": "assistant", "content": null, "reasoning_details": [{"type": "reasoning.text", "text": "hm"}], "tool_calls": [{"id": "t", "type": "function", "function": {"name": "view_image", "arguments": json!({"document": doc, "max_size": 64}).to_string()}}]}}]});
    let down = json!({"error": {"code": 502, "message": "Provider returned error", "metadata": {"provider_name": "Beispiel", "raw": "{\"error\":{\"message\":\"overloaded\"}}"}}});
    let empty = json!({"choices": [{"message": {"role": "assistant", "content": ""}}]});
    let end = json!({"choices": [{"message": {"role": "assistant", "content": [{"type": "text", "text": "Fertig."}]}}]});
    let half = json!({"choices": [{"error": {"code": "400", "message": "bad request"}, "message": {"role": "assistant", "content": "Hal"}}]});
    let blind = json!({"error": {"code": 404, "message": "No endpoints found that support image input"}});
    let (url, log) = service(vec![(200, view.clone()), (200, down), (200, empty), (200, end.clone()), (200, view), (404, blind), (200, end), (200, half)]);
    connect(&mut a, Provider::OpenRouter, &url);
    a.set.ai.conn_mut(Provider::OpenRouter).model = "openrouter/free".into();
    for _ in 0..2 {
        a.assist_send("Schau hin");
        until(&mut a, "Ende", |a| !a.help.busy());
        assert!(errors(&a).is_empty(), "{:?}", errors(&a));
        assert!(matches!(a.help.lines.last(), Some(Line::Model(s)) if s == "Fertig."));
    }
    {
        let log = log.lock().unwrap();
        let pics = |i: usize| log[i].body["messages"].to_string().matches("data:image/png").count();
        assert_eq!([1, 2, 3, 5, 6].map(pics), [1, 1, 0, 1, 0], "erst nach zwei Fehlern oder auf Ansage ohne Bild");
        assert!(!log[1].body["messages"].to_string().contains("reasoning"));
    }
    a.assist_send("Weiter");
    until(&mut a, "Fehler", |a| !a.help.busy());
    assert!(errors(&a)[0].contains("400") && errors(&a)[0].contains("bad request"));
}

#[test]
fn stopping_ends_the_work() {
    home("stop");
    let mut a = headless();
    with_image(&mut a);
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    connect(&mut a, Provider::Ollama, &format!("http://{}", l.local_addr().unwrap()));
    a.assist_send("Warte");
    assert!(a.help.busy());
    a.assist_stop();
    assert!(!a.help.busy() && errors(&a).is_empty());
    a.assist_send("/gaussian Radius=3");
    until(&mut a, "Filter", |a| !a.help.busy());
    assert!(errors(&a).is_empty() && a.d().unwrap().hist.can_undo());
    a.assist_send("/gibtsnicht");
    assert_eq!(errors(&a).len(), 1);
}

#[test]
fn generated_images_become_layers() {
    home("make");
    let mut green = PixelBuf::new(96, 64);
    for y in 0..64 {
        for x in 0..96 {
            green.set(x, y, [0, 200, 0, 255]);
        }
    }
    let png = base64(&flat::encode(&green, &Default::default(), &Default::default()).unwrap());
    for p in Provider::PAINT {
        let mut a = headless();
        let doc = with_image(&mut a);
        let r = match p {
            Provider::Diffusion => json!({"images": [png]}),
            Provider::Gemini => json!({"candidates": [{"content": {"parts": [{"text": "Bitte"}, {"inlineData": {"mimeType": "image/png", "data": png}}]}}]}),
            _ => json!({"data": [{"b64_json": png}]}),
        };
        let (url, log) = service(vec![(200, r.clone()), (200, r.clone()), (200, r)]);
        connect(&mut a, p, &url);
        let make = |mode| Make { mode, prompt: "Wiese".into(), who: p, shape: 1, strength: 0.7 };
        a.make_start(make(Mode::New));
        until(&mut a, p.name(), |a| a.making.is_none());
        assert_eq!(a.d().unwrap().doc.layers.len(), 2, "{p:?} {:?}", a.toasts.first().map(|t| &t.text));
        assert_eq!(a.d().unwrap().doc.layers[1].content_bounds().w(), 300);
        exec(&mut a, "select", json!({"document": doc, "rect": [250, 150, 40, 30]})).unwrap();
        exec(&mut a, "undo", json!({"document": doc, "steps": 2})).unwrap();
        exec(&mut a, "select", json!({"document": doc, "rect": [250, 150, 40, 30]})).unwrap();
        a.make_start(make(Mode::Fill));
        until(&mut a, p.name(), |a| a.making.is_none());
        let d = a.d().unwrap();
        let flat = d.comp.flatten(&d.doc);
        // Nur die Auswahl ändert sich, egal was der Dienst sonst noch verändert.
        assert_eq!((flat.get(270, 165)[1] > 180, flat.get(240, 165), flat.get(5, 5)), (true, [128, 128, 128, 255], [128, 128, 128, 255]), "{p:?}");
        a.make_start(make(Mode::Change));
        until(&mut a, p.name(), |a| a.making.is_none());
        assert_eq!(a.d().unwrap().doc.active_layer().unwrap().content_bounds(), a.d().unwrap().doc.rect(), "{p:?}");
        let log = log.lock().unwrap();
        assert_eq!(log.len(), 3);
        let b = &log[1].body;
        match p {
            Provider::Diffusion => assert!(log[0].path.ends_with("txt2img") && log[1].path.ends_with("img2img") && b["mask"].is_string() && log[2].body["mask"].is_null()),
            Provider::Gemini => assert!(log[1].path == "/models/test-image:generateContent" && log[1].head.contains("x-goog-api-key: geheim") && b["contents"][0]["parts"].as_array().unwrap().len() == 3),
            Provider::OpenRouter => assert!(log[1].path == "/images" && b["input_references"].as_array().unwrap().len() == 2),
            _ => assert!(log[0].path == "/images/generations" && log[1].path == "/images/edits" && b["mask"]["image_url"].is_string() && b["size"] == "1024x1024", "{}", b["size"]),
        }
    }
}

#[test]
fn outside_clients_work_in_the_open_window() {
    let d = home("live");
    let mut a = headless();
    with_image(&mut a);
    a.set.ai.live = true;
    a.sync_live();
    let file = d.join("live.json");
    let port = serde_json::from_slice::<Value>(&std::fs::read(&file).unwrap()).unwrap()["port"].as_u64().unwrap();
    // Wer den Schlüssel nicht kennt, kommt nicht hinein.
    let mut c = std::net::TcpStream::connect(("127.0.0.1", port as u16)).unwrap();
    c.write_all(b"POST / HTTP/1.1\r\n").unwrap();
    let mut s = String::new();
    let _ = c.read_to_string(&mut s);
    assert!(s.is_empty());

    let mut p = Command::new(env!("CARGO_BIN_EXE_pixelflop")).arg("mcp").env("PIXELFLOP_HOME", &d).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut to = p.stdin.take().unwrap();
    writeln!(to, "{}", json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "list_images"}})).unwrap();
    writeln!(to, "{}", json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "run_command", "arguments": {"document": a.d().unwrap().uid, "command": "NewLayer"}}})).unwrap();
    drop(to);
    let out = p.stdout.take().unwrap();
    let r = std::thread::spawn(move || BufReader::new(out).lines().map(|l| serde_json::from_str::<Value>(&l.unwrap()).unwrap()).collect::<Vec<_>>());
    until(&mut a, "Client", |_| r.is_finished());
    let r = r.join().unwrap();
    assert_eq!((r.len(), r[0]["result"]["structuredContent"]["images"][0]["width"].as_i64(), r[1]["result"]["isError"].as_bool()), (2, Some(300), Some(false)));
    assert_eq!(a.d().unwrap().doc.layers.len(), 2);
    assert!(p.wait().unwrap().success());
    a.set.ai.live = false;
    a.sync_live();
    assert!(!file.exists());
}

#[test]
fn scripts_run_in_the_window_and_on_the_command_line() {
    let d = home("script");
    let mut a = headless();
    with_image(&mut a);
    a.open_assist(1);
    // Das mitgelieferte Beispiel muss laufen.
    a.script_run();
    until(&mut a, "Skript", |a| !a.help.busy());
    assert!(errors(&a).is_empty(), "{:?}", errors(&a));
    assert_eq!(a.d().unwrap().doc.layers.len(), 3);
    assert!(a.help.lines.iter().any(|l| matches!(l, Line::Output(s) if s.contains("300 × 200"))));
    a.help.code = "let x = 1; loop { x += 1; }".into();
    a.script_run();
    a.assist_stop();
    a.help.code = "let b = current();\nb.fill(#{ color: \"#fff\", colour: 1 });".into();
    a.script_run();
    until(&mut a, "Fehler", |a| !a.help.busy());
    assert!(errors(&a)[0].contains("colour") && errors(&a)[0].contains("line 2"), "{:?}", errors(&a));

    let code = r##"
        for n in args {
            let i = new_image(#{ width: 80, height: 60, background: "#ffffff" });
            i.run("FlipH");
            if i.width != 80 { throw "Breite"; }
            i.resize_image(#{ width: 40 });
            i.save_image(#{ path: n });
            i.close_image();
        }
        print(images().len());
    "##;
    a.help.code = code.into();
    a.help.name = "schwarz".into();
    a.script_save();
    let run = |x: &[&str]| Command::new(env!("CARGO_BIN_EXE_pixelflop")).args(x).current_dir(&d).env("PIXELFLOP_HOME", &d).output().unwrap();
    let o = run(&["run", "schwarz", "eins.png", "zwei.png"]);
    assert!(o.status.success() && o.stdout == b"0\n", "{}", String::from_utf8_lossy(&o.stderr));
    let i = pixelflop_core::io::open(&d.join("zwei.png")).unwrap().doc;
    assert_eq!((i.width, i.height), (40, 30));
    // Ein zweites Mal wird nichts überschrieben.
    assert_eq!(run(&["run", "schwarz", "eins.png"]).status.code(), Some(2));
}

/// Schickt eine Anfrage und gibt Statuscode und Inhalt zurück.
fn http(port: u16, key: &str, target: &str, head: &str, body: &str) -> (u16, Value) {
    let mut c = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    c.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    let auth = if key.is_empty() { String::new() } else { format!("Authorization: Bearer {key}\r\n") };
    write!(c, "{target} HTTP/1.1\r\nHost: x\r\n{auth}{head}Connection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
    let mut s = String::new();
    let _ = c.read_to_string(&mut s);
    let (h, b) = s.split_once("\r\n\r\n").unwrap_or_default();
    (h.split(' ').nth(1).and_then(|c| c.parse().ok()).unwrap_or(0), serde_json::from_str(b).unwrap_or_else(|_| Value::String(b.into())))
}

#[test]
fn clients_connect_over_the_network() {
    home("net");
    let mut a = headless();
    with_image(&mut a);
    a.set.ai.net = true;
    a.set.ai.net_port = 0;
    a.sync_net();
    let port = a.net.as_ref().unwrap().port;
    let key = pixelflop::net::key(false).unwrap();
    assert_eq!(key.len(), 48);
    let ask = |method: &str, p: Value| json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": p}).to_string();
    let list = ask("tools/list", json!({}));

    // Ohne Schlüssel, mit falschem Schlüssel oder aus einer Webseite heraus geht nichts.
    assert_eq!(http(port, "", "POST /mcp", "", &list).0, 401);
    assert_eq!(http(port, &"0".repeat(48), "POST /mcp", "", &list).0, 401);
    assert_eq!(http(port, &key, "POST /mcp", "Origin: http://x\r\n", &list).0, 403);
    assert_eq!(http(port, &key, "GET /mcp", "", "").0, 405);
    assert_eq!(http(port, &key, "POST /anders", "", &list).0, 404);
    assert_eq!(http(port, &key, "POST /mcp", "", "{").0, 400);
    assert_eq!(http(port, &key, "POST /mcp", "MCP-Protocol-Version: 1999-01-01\r\n", &list).0, 400);

    // Ablauf der Fassungen mit initialize
    let (code, r) = http(port, &key, "POST /mcp", "Accept: application/json, text/event-stream\r\n", &ask("initialize", json!({"protocolVersion": "2025-03-26"})));
    assert_eq!((code, r["result"]["protocolVersion"].as_str()), (200, Some("2025-03-26")));
    assert_eq!(http(port, &key, "POST /mcp", "", r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#), (202, Value::String(String::new())));
    let (code, r) = http(port, &key, "POST /mcp", "MCP-Protocol-Version: 2025-11-25\r\n", &list);
    assert!(code == 200 && r["result"]["tools"].as_array().unwrap().len() > 30);

    // Zustandslose Fassung: Kopf und Inhalt müssen zusammenpassen.
    let meta = json!({"io.modelcontextprotocol/protocolVersion": "2026-07-28"});
    let modern = ask("tools/list", json!({"_meta": meta}));
    let v = "MCP-Protocol-Version: 2026-07-28\r\n";
    assert_eq!(http(port, &key, "POST /mcp", &format!("{v}Mcp-Method: tools/list\r\n"), &modern).0, 200);
    let (code, r) = http(port, &key, "POST /mcp", v, &modern);
    assert_eq!((code, r["error"]["code"].as_i64()), (400, Some(-32020)));
    let (code, r) = http(port, &key, "POST /mcp", &format!("{v}Mcp-Method: gibt/es/nicht\r\n"), &ask("gibt/es/nicht", json!({"_meta": meta})));
    assert_eq!((code, r["error"]["code"].as_i64()), (404, Some(-32601)));

    // Werkzeuge arbeiten im offenen Fenster.
    let doc = a.d().unwrap().uid;
    let call = |name: &str, args: Value| {
        let (key, body) = (key.clone(), json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": {"name": name, "arguments": args}}).to_string());
        std::thread::spawn(move || http(port, &key, "POST /mcp", "", &body))
    };
    let t = call("run_command", json!({"document": doc, "command": "NewLayer"}));
    until(&mut a, "Aufruf", |_| t.is_finished());
    assert_eq!(t.join().unwrap().1["result"]["isError"], false);
    assert_eq!(a.d().unwrap().doc.layers.len(), 2);

    // Vor Dateizugriffen fragt das Fenster nach.
    let f = std::env::temp_dir().join(format!("pixelflop-net-{}.png", std::process::id()));
    let t = call("save_image", json!({"document": doc, "path": f}));
    until(&mut a, "Nachfrage", |a| a.asked.is_some());
    a.allow(false);
    until(&mut a, "Ablehnung", |_| t.is_finished());
    assert!(t.join().unwrap().1["result"]["isError"] == true && !f.exists());
    // Legt der Client auf, verschwindet die Nachfrage.
    let mut c = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    let b = json!({"jsonrpc": "2.0", "id": 8, "method": "tools/call", "params": {"name": "save_image", "arguments": {"document": doc, "path": f}}}).to_string();
    write!(c, "POST /mcp HTTP/1.1\r\nAuthorization: Bearer {key}\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{b}\r\n0\r\n\r\n", b.len()).unwrap();
    until(&mut a, "Nachfrage", |a| a.asked.is_some());
    drop(c);
    until(&mut a, "Aufgelegt", |a| a.asked.is_none());

    // Ältere Clients: Ereignisstrom und getrennte Adresse für Anfragen
    let c = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(&c, "GET /sse HTTP/1.1\r\nAuthorization: Bearer {key}\r\n\r\n").unwrap();
    let mut r = BufReader::new(c);
    let mut data = move || loop {
        let mut l = String::new();
        r.read_line(&mut l).unwrap();
        if let Some(d) = l.strip_prefix("data: ") {
            return d.trim().to_string();
        }
    };
    let to = data();
    assert_eq!(http(port, &key, &format!("POST {to}"), "", &list).0, 202);
    assert!(serde_json::from_str::<Value>(&data()).unwrap()["result"]["tools"].is_array());

    // Ein neuer Schlüssel sperrt den alten aus, Abschalten schließt den Anschluss.
    let new = pixelflop::net::key(true).unwrap();
    a.sync_net();
    let port = a.net.as_ref().unwrap().port;
    assert_eq!((http(port, &key, "POST /mcp", "", &list).0, http(port, &new, "POST /mcp", "", &list).0), (401, 200));
    a.set.ai.net_port = port;
    a.sync_net();
    assert!(a.net.is_some(), "{:?}", a.net_error);
    a.set.ai.net = false;
    a.sync_net();
    std::thread::sleep(Duration::from_millis(200));
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_err());
}

/// Erweiterungen laufen, dürfen aber nur, was sie angemeldet haben und was die Person erlaubt.
#[test]
fn extensions_ask_and_stay_inside() {
    let d = home("ext");
    let mut a = headless();
    let code = r##"
//@ name: Probe
//@ version: 2
//@ command: rahmen | Rahmen
//@ param: b | Breite | 10 | 1..50
//@ command: heimlich | Heimlich
//@ param: wohin | Datei | ""
//@ command: ordner | Ordner
//@ command: verweis | Verweis
//@ brick: klotz | Klotz
//@ param: x | Breite | 12.0 | 1..50 | mm
fn rahmen(p) { current().add_shape(#{ shape: "rectangle", rect: [p.b, p.b, 20, 20] }); print("fertig " + p.b); }
fn heimlich(p) { current().save_image(#{ path: p.wohin }); }
fn ordner(p) { print(files("/")); }
fn verweis(p) { new_model(#{}).add_feature(#{ feature: #{ type: "link", file: "/etc/hosts", blobs: [] } }); }
fn klotz(p) { box(p.x, 10, 5) }
"##;
    let f = d.join("probe.pfext");
    std::fs::write(&f, code).unwrap();
    exec(&mut a, "new_image", json!({"width": 100, "height": 100})).unwrap();
    let head = pixelflop::script::check(code).unwrap();
    a.ext_install(&head, code);
    assert_eq!(pixelflop::ext::list().len(), 1);
    // Dieselbe noch einmal ersetzt die erste.
    a.ext_install(&head, code);
    assert_eq!(pixelflop::ext::list().len(), 1);

    let last = |a: &App| match a.help.lines.last() {
        Some(Line::Output(s) | Line::Error(s)) => s.clone(),
        _ => String::new(),
    };
    a.ext_run(0, json!({"b": 7}).as_object().unwrap().clone());
    until(&mut a, "Rahmen", |a| !a.help.busy());
    assert_eq!((last(&a).as_str(), a.d().unwrap().doc.layers.len()), ("fertig 7", 2));
    let out = d.join("heimlich.png");
    for i in 1..4 {
        a.ext_run(i, json!({"wohin": out}).as_object().unwrap().clone());
        until(&mut a, "Verbot", |a| !a.help.busy());
        assert!(matches!(a.help.lines.last(), Some(Line::Error(_))) && a.asked.is_none(), "{i}: {}", last(&a));
    }
    assert!(!out.exists());

    // Mit Anmeldung wird gefragt, auch wenn das Skript es nicht erwähnt.
    let more = code.replace("//@ version: 2", "//@ version: 3\n//@ files: ask");
    a.ext_install(&pixelflop::script::check(&more).unwrap(), &more);
    for yes in [false, true] {
        a.ext_run(1, json!({"wohin": out}).as_object().unwrap().clone());
        until(&mut a, "Nachfrage", |a| a.asked.is_some());
        assert_eq!(&*a.asked.as_ref().unwrap().who.as_ref().unwrap().name, "Probe");
        a.allow(yes);
        until(&mut a, "Ende", |a| !a.help.busy());
        assert_eq!(out.exists(), yes);
    }
    // Der Baustein wird ein Schritt im Modell.
    a.ext_start(4);
    a.form_end(true);
    let s = a.m().unwrap().design.state();
    assert!((s.bodies[0].solid.mass().volume - 600.0).abs() < 1e-6);
    // Ausgeschaltet sind die Befehle weg, das Modell bleibt.
    pixelflop::ext::load(&["Probe".into()]);
    assert!(pixelflop::ext::first_brick().is_none());
}
