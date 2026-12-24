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
