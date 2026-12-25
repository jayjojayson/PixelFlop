//! Bedient den 3D-Bereich mit Maus und Tastatur, ohne Fenster.
//!
//! Mit `PIXELFLOP_SHOTS=<Ordner>` entstehen Bildschirmfotos.

use eframe::egui::*;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use pixelflop::app::App;
use pixelflop::cad::cmd::CadCmd;
use pixelflop::cad::{Mode, Pick, view};
use pixelflop::commands::Cmd;
use pixelflop::settings::Settings;
use pixelflop::theme::Theme;
use pixelflop_cad::math::V3;
use pixelflop_cad::model::Kind;
use std::sync::Once;

type H = Harness<'static, App>;

fn app(theme: Theme) -> H {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let d = std::env::temp_dir().join(format!("pixelflop-cad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        pixelflop::settings::use_home(d);
    });
    let mut h = Harness::builder().with_size(vec2(1440.0, 900.0)).with_pixels_per_point(1.0).wgpu().build_eframe(move |cc| {
        let set = Settings { theme, lang: Some(pixelflop::lang::Lang::De), check_updates: false, ..Default::default() };
        App::new(&cc.egui_ctx, set)
    });
    h.run_steps(3);
    h
}
fn shot(h: &mut H, name: &str) {
    calm(h);
    let Some(dir) = std::env::var_os("PIXELFLOP_SHOTS") else { return };
    std::fs::create_dir_all(&dir).unwrap();
    h.render().unwrap().save(std::path::Path::new(&dir).join(format!("{name}.png"))).unwrap();
}
/// Wartet, bis Kamerafahrt und Hintergrundarbeit vorbei sind.
fn calm(h: &mut H) {
    for _ in 0..600 {
        h.step();
        if h.state().busy.is_empty() && h.state().m().is_none_or(|d| d.goal.is_none()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(3));
    }
    h.run_steps(3);
}
fn at(h: &H, p: V3) -> Pos2 {
    view::screen(h.state(), p).expect("liegt hinter der Kamera")
}
fn press(h: &mut H, a: Pos2, b: Pos2) {
    h.event(Event::PointerMoved(a));
    h.run_steps(2);
    h.event(Event::PointerButton { pos: a, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    if a != b {
        for i in 1..=6 {
            h.event(Event::PointerMoved(a.lerp(b, i as f32 / 6.0)));
            h.step();
        }
    }
    h.event(Event::PointerButton { pos: b, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.run_steps(3);
    // Kein Doppelklick mit dem nächsten Klick
    std::thread::sleep(std::time::Duration::from_millis(1));
    h.run_steps(30);
}
fn click(h: &mut H, p: V3) {
    let q = at(h, p);
    press(h, q, q);
}
fn typed(h: &mut H, s: &str) {
    for c in s.chars() {
        h.event(Event::Text(c.to_string()));
        h.step();
    }
}
fn key(h: &mut H, k: Key) {
    h.key_press(k);
    h.run_steps(3);
}
fn volume(h: &H) -> f64 {
    h.state().m().unwrap().design.state().bodies.iter().map(|b| b.solid.mass().volume).sum()
}
fn new_model(theme: Theme) -> H {
    let mut h = app(theme);
    h.get_by_label("Neues 3D-Modell").click();
    calm(&mut h);
    assert!(h.state().m().is_some());
    h
}

#[test]
fn sketch_extrude_fillet_and_undo() {
    let mut h = app(Theme::Dark);
    shot(&mut h, "cad-start");
    h.get_by_label("Neues 3D-Modell").click();
    shot(&mut h, "cad-empty");

    // Skizze auf der Grundebene: Rechteck aufziehen, Maße tippen
    key(&mut h, Key::S);
    shot(&mut h, "cad-place");
    h.get_by_label("Grundebene").click();
    calm(&mut h);
    assert!(matches!(h.state().m().unwrap().mode, Mode::Sketch(_)));
    key(&mut h, Key::R);
    click(&mut h, [0.0, 0.0, 0.0]);
    let q = at(&h, [22.0, 13.0, 0.0]);
    h.event(Event::PointerMoved(q));
    h.run_steps(2);
    typed(&mut h, "40");
    key(&mut h, Key::Tab);
    typed(&mut h, "25");
    shot(&mut h, "cad-sketch");
    key(&mut h, Key::Enter);
    key(&mut h, Key::C);
    click(&mut h, [20.0, 12.5, 0.0]);
    h.event(Event::PointerMoved(at(&h, [25.0, 12.5, 0.0])));
    h.run_steps(2);
    typed(&mut h, "8");
    key(&mut h, Key::Enter);
    shot(&mut h, "cad-sketch2");
    h.get_by_label("Skizze fertig").click();
    calm(&mut h);
    let d = h.state().m().unwrap();
    let st = d.design.state();
    let s = st.sketches.values().next().unwrap();
    assert_eq!(s.regions.len(), 2, "Rechteck mit Loch und Kreis");
    h.state_mut().cad_run(CadCmd::Home);
    calm(&mut h);

    // Extrudieren: Bereich mit Loch wählen, Höhe tippen
    key(&mut h, Key::E);
    click(&mut h, [4.0, 4.0, 0.0]);
    shot(&mut h, "cad-extrude");
    let Mode::Form(f) = &h.state().m().unwrap().mode else { panic!("kein Formular") };
    assert!(matches!(&f.kind, Kind::Extrude { profiles, .. } if profiles.len() == 1), "{:?}", f.kind);
    h.get_by_label("Fertig").click();
    calm(&mut h);
    let hole = std::f64::consts::PI * 16.0;
    let v = volume(&h);
    assert!((v - (1000.0 - hole) * 10.0).abs() < 30.0, "{v}");

    // Verrunden über eine angeklickte Kante
    key(&mut h, Key::F);
    click(&mut h, [40.0, 0.0, 5.0]);
    shot(&mut h, "cad-fillet");
    key(&mut h, Key::Enter);
    let small = volume(&h);
    assert!(small < v - 5.0, "{small} {v}");
    h.state_mut().run(Cmd::Undo);
    calm(&mut h);
    assert!((volume(&h) - v).abs() < 1e-6);
    h.state_mut().run(Cmd::Redo);
    calm(&mut h);
    assert!((volume(&h) - small).abs() < 1e-6);

    // Körper anklicken und Eigenschaften zeigen
    h.get_by_label("Körper 1").click();
    shot(&mut h, "cad-body");
    assert!(matches!(h.state().m().unwrap().sel[..], [(Pick::Body(_), _)]));
}

/// Gehäuseschale mit Bohrungen, über dieselben Schritte wie in der Oberfläche.
fn case(h: &mut H) {
    let d = h.state_mut().mm().unwrap();
    let v: Vec<Kind> = serde_json::from_value(serde_json::json!([
        {"type": "primitive", "shape": "box", "at": [0, 0, 0], "size": ["breite", 50, 24], "op": "new"},
    ]))
    .unwrap();
    d.design.edit("p", |m| m.params.push(pixelflop_cad::expr::Param { name: "breite".into(), expr: "8 cm".into(), note: String::new() }));
    for k in v {
        d.design.add("x", k).unwrap();
    }
    d.touch();
    h.state_mut().cad_run(CadCmd::Home);
    calm(h);
}

#[test]
fn every_command_opens_and_closes() {
    let mut h = new_model(Theme::Modern);
    case(&mut h);
    let v = volume(&h);
    assert!((v - 80.0 * 50.0 * 24.0).abs() < 1e-6);
    use CadCmd::*;
    let files = [ImportMesh, ImportLines, Canvas, Relief, ExportStl, Export3mf, ExportObj, ExportPly, ExportSketch, ToImage];
    let around = |h: &mut H, c: CadCmd| {
        h.state_mut().cad_run(c);
        h.run_steps(3);
        for _ in 0..3 {
            key(h, Key::Escape);
        }
        h.run_steps(2);
    };
    for c in CadCmd::ALL.iter().copied().filter(|c| !files.contains(c) && !c.draws()) {
        around(&mut h, c);
        if matches!(h.state().m().unwrap().mode, Mode::Sketch(_)) {
            h.state_mut().sketch_done(false);
        }
        assert!(matches!(h.state().m().unwrap().mode, Mode::Idle), "{c:?} bleibt offen");
        assert!((volume(&h) - v).abs() < 1e-6, "{c:?} hat das Modell verändert");
        if matches!(c, Persp | Edges | Wire | Origin | Section | PrintCheck) {
            h.state_mut().cad_run(c);
        }
    }
    h.state_mut().cad_run(Home);
    calm(&mut h);

    // Alle Zeichenwerkzeuge auf der Oberseite, mit je drei Klicks
    h.state_mut().cad_run(Sketch);
    h.run_steps(2);
    let top = at(&h, [0.0, 0.0, 24.0]);
    press(&mut h, top, top);
    shot(&mut h, "cad-face");
    let Mode::Sketch(s) = &h.state().m().unwrap().mode else { panic!("Skizze auf Fläche") };
    assert!((s.frame.o[2] - 24.0).abs() < 1e-9);
    let draw: Vec<CadCmd> = CadCmd::ALL.iter().copied().filter(|c| c.group() == pixelflop::cad::cmd::Group::Draw && !matches!(c, DrawSelect | Project)).collect();
    for (i, c) in draw.into_iter().enumerate() {
        h.state_mut().cad_run(c);
        let (x, y) = (-36.0 + (i % 5) as f64 * 15.0, -21.0 + (i / 5) as f64 * 14.0);
        for p in [[x, y], [x + 7.0, y + 1.0], [x + 5.0, y + 6.0]] {
            click(&mut h, [p[0], p[1], 24.0]);
        }
        key(&mut h, Key::Escape);
        let Mode::Sketch(s) = &h.state().m().unwrap().mode else { panic!() };
        assert!(!s.sk.is_empty(), "{c:?} zeichnet nichts");
    }
    shot(&mut h, "cad-tools");
    for c in CadCmd::ALL.iter().copied().filter(|c| c.draws()) {
        around(&mut h, c);
    }
    h.state_mut().sketch_done(true);
    calm(&mut h);
    shot(&mut h, "cad-tools2");
}

#[test]
fn faces_shell_holes_and_checks() {
    let mut h = new_model(Theme::Light);
    case(&mut h);
    let v = volume(&h);
    // Oben offen aushöhlen
    h.state_mut().cad_run(CadCmd::Shell);
    h.run_steps(2);
    click(&mut h, [0.0, 0.0, 24.0]);
    shot(&mut h, "cad-shell");
    key(&mut h, Key::Enter);
    assert!(volume(&h) < v * 0.4, "{}", volume(&h));
    // Bohrung in die Vorderseite
    key(&mut h, Key::H);
    click(&mut h, [-20.0, -25.0, 12.0]);
    click(&mut h, [20.0, -25.0, 12.0]);
    shot(&mut h, "cad-hole");
    key(&mut h, Key::Enter);
    let d = h.state().m().unwrap();
    assert!(d.design.errors.iter().all(Option::is_none), "{:?}", d.design.errors);
    let Kind::Hole { .. } = d.design.model.steps.last().unwrap().kind else { panic!("{:?}", d.design.model.steps.last()) };
    // Fläche ziehen über den Griff
    let a = volume(&h);
    key(&mut h, Key::Q);
    click(&mut h, [-40.0, 0.0, 12.0]);
    shot(&mut h, "cad-push");
    key(&mut h, Key::Enter);
    assert!((volume(&h) - a).abs() > 10.0);
    // Messen, Druckprüfung, Schnitt
    h.state_mut().cad_run(CadCmd::Measure);
    click(&mut h, [-10.0, -25.0, 20.0]);
    click(&mut h, [0.0, 25.0, 24.0]);
    shot(&mut h, "cad-measure");
    key(&mut h, Key::Escape);
    h.state_mut().cad_run(CadCmd::PrintCheck);
    h.state_mut().cad_run(CadCmd::Section);
    shot(&mut h, "cad-check");
    h.state_mut().cad_run(CadCmd::Section);
    h.state_mut().cad_run(CadCmd::PrintCheck);
    // Parameter ändern: das Gehäuse wird breiter
    h.state_mut().cad_run(CadCmd::Params);
    h.run_steps(2);
    let wide = h.state().m().unwrap().bounds().max[0];
    let d = h.state_mut().mm().unwrap();
    d.design.edit("p", |m| m.params[0].expr = "10 cm".into());
    d.touch();
    shot(&mut h, "cad-params");
    assert!((h.state().m().unwrap().bounds().max[0] - wide - 10.0).abs() < 1e-6);
    // Zeitleiste zurück und wieder vor
    h.get_by_label("An den Anfang").click();
    h.run_steps(3);
    assert!(h.state().m().unwrap().design.state().bodies.is_empty());
    h.get_by_label("Ans Ende").click();
    h.run_steps(3);
    assert_eq!(h.state().m().unwrap().design.state().bodies.len(), 1);
}

#[test]
fn timeline_plays_the_construction() {
    let mut h = new_model(Theme::Dark);
    bracket(&mut h);
    calm(&mut h);
    let n = h.state().m().unwrap().design.model.steps.len();
    let old = h.state().m().unwrap().design.model.clone();
    h.get_by_label("Aufbau abspielen").click();
    let mut seen = vec![];
    for _ in 0..400 {
        h.step();
        let d = h.state().m().unwrap();
        if d.play.is_none() && !seen.is_empty() {
            break;
        }
        if d.play.is_some() && seen.last() != Some(&d.marker()) {
            seen.push(d.marker());
            // Die erste Skizze ist im fertigen Modell ausgeblendet, hier aber zu sehen.
            if d.marker() == 1 {
                assert!(d.shown().bodies.is_empty() && d.shown().sketches.len() == 1 && d.seen(d.design.model.steps[0].id));
            }
        }
        if seen.len() == 4 && !std::env::var("PIXELFLOP_SHOTS").unwrap_or_default().is_empty() {
            h.render().unwrap().save(std::path::Path::new(&std::env::var("PIXELFLOP_SHOTS").unwrap()).join("cad-play.png")).unwrap();
        }
    }
    // Jeder Schritt der Reihe nach, am Ende das unveränderte Modell ohne neuen Eintrag im Verlauf.
    assert_eq!(seen, (1..n).collect::<Vec<_>>());
    let d = h.state().m().unwrap();
    assert_eq!((d.marker(), d.shown().bodies.len()), (n, 1));
    assert!(d.design.model == old);
    // Anhalten lässt die Zeitmarke stehen, danach geht es von dort weiter.
    h.step();
    h.get_by_label("Aufbau abspielen").click();
    while h.state().m().unwrap().marker() != 3 {
        h.step();
    }
    h.get_by_label("Anhalten").click();
    h.run_steps(2);
    let d = h.state().m().unwrap();
    assert!(d.play.is_none() && d.design.model.upto == Some(3));
    h.get_by_label("Aufbau abspielen").click();
    h.run_steps(2);
    assert!(h.state().m().unwrap().play.is_some_and(|p| p.at >= 3));
    key(&mut h, Key::Escape);
    h.run_steps(2);
    let d = h.state().m().unwrap();
    assert!(d.play.is_none() && d.marker() == n);
}

#[test]
fn floating_boxes_catch_clicks_and_fold() {
    let mut h = new_model(Theme::Dark);
    bracket(&mut h);
    calm(&mut h);
    let boxes = h.state().cad.cards.clone();
    assert_eq!(boxes.len(), 3);
    let view = h.state().ui.canvas.unwrap();
    assert!(view.width() > 1430.0 && boxes.iter().all(|b| view.contains_rect(*b) && b.height() < 400.0));
    // Ziehen und Rollen auf einer Box bewegt das Modell dahinter nicht.
    let cam = h.state().m().unwrap().cam;
    let p = boxes[1].center();
    press(&mut h, p, p + vec2(-30.0, 40.0));
    h.event(Event::PointerMoved(p));
    h.event(Event::MouseWheel { unit: MouseWheelUnit::Point, delta: vec2(0.0, 80.0), phase: TouchPhase::Move, source: MouseWheelSource::Wheel, modifiers: Modifiers::NONE });
    h.run_steps(8);
    assert!(h.state().m().unwrap().cam == cam);
    h.get_by_label("Browser").click();
    h.run_steps(3);
    assert!(h.state().cad.cards[0].height() < 45.0);
    // „Parameter“ im Menü klappt die Box auf.
    let low = h.state().cad.cards[2].height();
    h.state_mut().cad_run(CadCmd::Params);
    h.run_steps(3);
    assert!(h.state().cad.cards[2].height() > low + 40.0);
}

/// Halter mit Skizze, Bohrungen und Rundungen für die Bilder.
fn bracket(h: &mut H) {
    use pixelflop::cad::tools::run;
    let a = h.state_mut();
    let m = a.m().unwrap().uid;
    let mut go = |n: &str, mut v: serde_json::Value| {
        v["model"] = m.into();
        match run(a, n, v).unwrap_or_else(|e| panic!("{n}: {e}")) {
            pixelflop::mcp::Out::Json(v) => v,
            _ => unreachable!(),
        }
    };
    use serde_json::json;
    for (n, v) in [("breite", "80"), ("tiefe", "50"), ("wand", "6")] {
        go("set_parameter", json!({"name": n, "value": v}));
    }
    let last = |v: &serde_json::Value| v["steps"].as_array().unwrap().last().unwrap()["step"].clone();
    let v = go("add_sketch", json!({"shapes": [{"type": "rectangle", "width": "breite", "height": "tiefe", "radius": 8}, {"type": "circle", "center": ["breite/2-12", -13], "diameter": 7}, {"type": "circle", "center": ["12-breite/2", -13], "diameter": 7}]}));
    go("add_feature", json!({"feature": {"type": "extrude", "sketch": last(&v), "extent": {"dist": "wand"}}}));
    let v = go("add_sketch", json!({"plane": {"at": [0, 25, 3]}, "shapes": [{"type": "path", "points": [[-28, 6], [28, 6], [28, 30], [-28, 30]], "closed": true}]}));
    let sk = &v["steps"].as_array().unwrap().last().unwrap()["plane"].clone();
    assert!(sk["origin"].is_array());
    go("add_feature", json!({"feature": {"type": "extrude", "sketch": last(&v), "extent": {"dist": 8}, "flip": true, "op": "join"}}));
    let v = go("describe_model", json!({"details": true}));
    let top = v["bodies"][0]["max"][2].as_f64().unwrap();
    go("add_feature", json!({"feature": {"type": "fillet", "edges": [{"at": [-28, 21, top]}, {"at": [28, 21, top]}], "r": 9}}));
    go("add_feature", json!({"feature": {"type": "hole", "spots": {"on": {"plane": {"face": {"at": [0, 17, 18]}}, "at": [[0, 18]]}}, "d": 14}}));
    go("add_feature", json!({"feature": {"type": "fillet", "edges": [{"at": [0, 17, 6]}], "r": 4}}));
    let b = go("describe_model", json!({}))["bodies"][0]["body"].clone();
    go("set_body", json!({"body": b, "name": "Halter", "color": "#4f8cff"}));
    h.state_mut().cad_run(CadCmd::Home);
    calm(h);
}

#[test]
fn saves_opens_and_recovers() {
    let mut h = new_model(Theme::Dark);
    bracket(&mut h);
    shot(&mut h, "cad-bracket");
    let v = volume(&h);
    let dir = std::env::temp_dir().join(format!("pixelflop-cad-files-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("halter.pixelflop3d");
    assert!(h.state().m().unwrap().dirty());
    assert!(h.state_mut().cad_save_to(0, p.clone()));
    assert!(!h.state().m().unwrap().dirty());
    // Noch einmal öffnen führt zum offenen Modell, nach dem Schließen zur Datei
    h.state_mut().open_path(p.clone());
    calm(&mut h);
    assert_eq!(h.state().cad.docs.len(), 1);
    h.state_mut().cad_close(0);
    assert!(h.state().cad.docs.is_empty() && h.state().dialog.is_none());
    h.state_mut().open_path(p);
    calm(&mut h);
    let d = h.state().m().unwrap();
    assert!((volume(&h) - v).abs() < 1e-6 && d.design.model.params.len() == 3 && !d.dirty());

    // Ungesichertes fragt nach, eine Sicherung überlebt den Absturz
    h.state_mut().mm().unwrap().design.edit("p", |m| m.params[0].expr = "90".into());
    h.state_mut().mm().unwrap().touch();
    h.state_mut().cad_close(0);
    h.run_steps(3);
    assert!(h.state().dialog.is_some());
    shot(&mut h, "cad-unsaved");
    h.state_mut().dialog = None;
    h.state_mut().last_autosave = -1e9;
    h.state_mut().autosave_tick();
    calm(&mut h);
    let d = h.state().m().unwrap();
    assert_eq!(d.autosaved, d.rev);

    // Bild und Modell nebeneinander: Umschalter, Reiter und Übernahme als Relief
    h.state_mut().add_doc(pixelflop_core::document::Document::new(300, 200, 72.0, Some([90, 140, 200, 255]), "Hintergrund"), "Bild".into(), None, "Neu");
    h.run_steps(3);
    assert!(h.state().m().is_none());
    h.state_mut().run(Cmd::X(pixelflop::more::Extra::ToRelief));
    calm(&mut h);
    shot(&mut h, "cad-relief");
    key(&mut h, Key::Enter);
    let b = h.state().m().unwrap().bounds();
    assert!((b.size()[0] - 80.0).abs() < 1e-6, "{b:?}");
    h.get_by_label("Bild").click();
    h.run_steps(3);
}

#[test]
fn looks_right_in_every_theme() {
    for (theme, name) in [(Theme::Dark, "dark"), (Theme::Light, "light"), (Theme::Lite, "lite"), (Theme::LiteDark, "litedark"), (Theme::Modern, "modern")] {
        let mut h = new_model(theme);
        bracket(&mut h);
        h.state_mut().set.simple = name == "lite";
        if name == "litedark" {
            h.set_size(vec2(960.0, 640.0));
        }
        shot(&mut h, &format!("cad-theme-{name}"));
    }
}

#[test]
fn forced_quit_keeps_models() {
    drop(app(Theme::Dark));
    pixelflop::settings::use_home(std::env::temp_dir().join(format!("pixelflop-cad-recovery-{}", std::process::id())));
    let mut h = new_model(Theme::Dark);
    bracket(&mut h);
    let v = volume(&h);
    h.state_mut().leave();
    drop(h);
    let mut other = app(Theme::Dark);
    other.state_mut().offer_recovery();
    other.run_steps(3);
    shot(&mut other, "cad-recover");
    other.get_by_label("Wiederherstellen").click();
    calm(&mut other);
    let d = other.state().m().unwrap();
    assert!(d.dirty() && (volume(&other) - v).abs() < 1e-6);
}
