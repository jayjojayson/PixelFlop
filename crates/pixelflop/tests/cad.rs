//! Bedient den 3D-Bereich mit Maus und Tastatur, ohne Fenster.
//!
//! Mit `PIXELFLOP_SHOTS=<Ordner>` entstehen Bildschirmfotos.

use eframe::egui::*;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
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
    app_with(theme, 1.0)
}
/// Mit größerer Schrift, so breit wie auf anderen Systemen.
fn app_with(theme: Theme, font_size: f32) -> H {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let d = std::env::temp_dir().join(format!("pixelflop-cad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        pixelflop::settings::use_home(d);
    });
    let mut h = Harness::builder().with_size(vec2(1440.0, 900.0)).with_pixels_per_point(1.0).wgpu().build_eframe(move |cc| {
        let set = Settings { theme, lang: Some(pixelflop::lang::Lang::De), check_updates: false, monitor: "-".into(), ..Default::default() };
        let mut set = set;
        set.look.font_size = font_size;
        let mut a = App::new(&cc.egui_ctx, set);
        a.use_gpu(cc.wgpu_render_state.as_ref());
        a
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
    // `Send` öffnet ein echtes Programm und hat einen eigenen Test mit einem Ersatz dafür.
    let files = [ImportMesh, ImportCloud, ImportBoard, ExportRobot, ImportLines, Canvas, Relief, ExportStl, Export3mf, ExportStep, ExportObj, ExportPly, ExportGlb, ExportUsd, ExportSketch, ToImage, Send, Link, SheetOut];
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
        if matches!(h.state().m().unwrap().mode, Mode::Sheet(_)) {
            h.state_mut().cad_run(Drawing);
        }
        assert!(matches!(h.state().m().unwrap().mode, Mode::Idle), "{c:?} bleibt offen");
        assert!((volume(&h) - v).abs() < 1e-6, "{c:?} hat das Modell verändert");
        if matches!(c, Persp | Edges | Wire | Origin | Section | PrintCheck | Mass | Zebra | Bend | Reach | Explode | Quad) {
            calm(&mut h);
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
    // Die gerenderte Ansicht ist noch an. Ihr Knopf darf beim Skizzieren nicht im Weg liegen.
    assert!(h.state().m().unwrap().live.is_some() && h.query_by_label("Licht und Kamera …").is_none());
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

    // An der Kopfzeile gezogen, geht jede Box mit. Unten rechts klappt sie nach oben auf, die Kopfzeile bleibt stehen.
    h.get_by_label("Browser").click();
    h.run_steps(3);
    let grab = |h: &H, i: usize| h.state().cad.cards[i].min + vec2(60.0, 16.0);
    let a = grab(&h, 0);
    press(&mut h, a, a + vec2(420.0, 60.0));
    let b = h.state().cad.cards[0];
    assert!((b.min - boxes[0].min - vec2(420.0, 60.0)).length() < 2.0 && b.height() > 100.0, "{b:?}");
    let a = grab(&h, 1);
    press(&mut h, a, a + vec2(-420.0, 250.0));
    // Die Parameter rücken nach, weil ihr Nachbar weg ist.
    let c = h.state().cad.cards.clone();
    assert!((c[2].min.y - boxes[1].min.y).abs() < 2.0, "{c:?}");
    let a = grab(&h, 2);
    press(&mut h, a, view.max - vec2(100.0, 24.0));
    shot(&mut h, "cad-boxen");
    let c = h.state().cad.cards[2];
    assert!(c.height() > 100.0 && (c.max.y - view.max.y + 10.0).abs() < 2.0, "{c:?}");
    let q = c.left_bottom() + vec2(60.0, -16.0);
    press(&mut h, q, q);
    let shut = h.state().cad.cards[2];
    assert!(shut.height() < 45.0 && (shut.max.y - c.max.y).abs() < 2.0, "{shut:?} {c:?} {q:?}");
    std::thread::sleep(std::time::Duration::from_millis(400));
    press(&mut h, q, q);
    assert!((h.state().cad.cards[2].min.y - c.min.y).abs() < 2.0);
    // Ein Doppelklick stellt sie zurück.
    let a = shut.center();
    h.run_steps(6);
    h.event(Event::PointerMoved(a));
    h.step();
    for _ in 0..2 {
        // Beide in einem Bild, sonst liegt zwischen den Klicks zu viel Zeit.
        h.input_mut().events.extend([true, false].map(|pressed| Event::PointerButton { pos: a, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }));
        h.step();
    }
    h.run_steps(3);
    assert!((h.state().cad.cards[2].min.y - boxes[1].min.y).abs() < 2.0);
}

#[test]
fn bodies_turn_by_dragging_a_ring() {
    use pixelflop::cad::rings::spot;
    use serde_json::json;
    let mut h = scene(json!([boxed([20.0, 0.0, 0.0], [40.0, 20.0, 10.0])]));
    let id = h.state().m().unwrap().design.state().bodies[0].id;
    h.state_mut().mm().unwrap().sel = vec![(Pick::Body(id), [0.0; 3])];
    h.state_mut().cad_run(CadCmd::Move);
    calm(&mut h);
    shot(&mut h, "cad-ringe");
    let size = |h: &H| h.state().m().unwrap().design.state().bodies[0].solid.bounds();
    let was = size(&h);
    let spin = |h: &H| {
        let d = h.state().m().unwrap();
        let Mode::Form(f) = &d.mode else { panic!() };
        let Kind::Move { spin, .. } = &f.kind else { panic!() };
        spin.each_ref().map(|n| n.plain().unwrap())
    };
    let cam = h.state().m().unwrap().cam;
    // Ein Viertelkreis um Z: Der Zug endet auf dem Ring, dazwischen läuft er quer durch.
    let turn = |h: &mut H, i: usize, from: f32, to: f32| {
        let p = |h: &H, t: f32| spot(h.state(), i, t).unwrap();
        h.event(Event::PointerMoved(p(h, from)));
        h.step();
        h.event(Event::PointerButton { pos: p(h, from), button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
        h.step();
        for k in 1..=8 {
            h.event(Event::PointerMoved(p(h, from + (to - from) * k as f32 / 8.0)));
            h.step();
        }
        h.event(Event::PointerButton { pos: p(h, to), button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
        h.run_steps(4);
    };
    turn(&mut h, 2, 0.1, 0.8);
    let w = spin(&h);
    assert!(w[2].abs() > 40.0 && w[0].abs() < 1e-6 && w[1].abs() < 1e-6, "{w:?}");
    let now = size(&h);
    assert!((0..3).all(|i| (now.center()[i] - was.center()[i]).abs() < 1e-3), "die Mitte bleibt stehen");
    assert!((now.size()[1] - was.size()[1]).abs() > 5.0 && (now.size()[2] - was.size()[2]).abs() < 1e-6);
    assert!(h.state().m().unwrap().cam == cam, "die Ansicht dreht nicht mit");
    // Danach um die feste X-Achse, obwohl der Körper schon schräg liegt.
    turn(&mut h, 0, 0.2, 0.6);
    let tilted = size(&h);
    assert!(tilted.size()[2] > was.size()[2] + 3.0 && (tilted.size()[0] - now.size()[0]).abs() < 1e-2, "{:?} {:?}", tilted.size(), now.size());
    shot(&mut h, "cad-ringe2");
    key(&mut h, Key::Enter);
    assert!(matches!(h.state().m().unwrap().mode, Mode::Idle));
    h.state_mut().run(Cmd::Undo);
    h.run_steps(3);
    assert!((size(&h).size()[1] - was.size()[1]).abs() < 1e-6);
}

#[test]
fn both_sides_of_an_extrusion_have_an_arrow() {
    use pixelflop_cad::model::Extent;
    let mut h = new_model(Theme::Dark);
    sketch_of(&mut h, 0.0, |s| _ = s.add_rect([0.0, 0.0], [40.0, 30.0]));
    h.state_mut().cad_run(CadCmd::Extrude);
    calm(&mut h);
    if let Mode::Form(f) = &mut h.state_mut().mm().unwrap().mode {
        let Kind::Extrude { extent, .. } = &mut f.kind else { panic!() };
        *extent = Extent::Both("12".into(), "8".into());
        f.stale = true;
    }
    let cam = h.state().m().unwrap().cam;
    h.state_mut().mm().unwrap().goal = Some(pixelflop_cad::view::Camera { pitch: 0.15, span: 110.0, ..cam });
    calm(&mut h);
    shot(&mut h, "cad-zwei-seiten");
    let both = |h: &H| {
        let Mode::Form(f) = &h.state().m().unwrap().mode else { panic!() };
        let Kind::Extrude { extent: Extent::Both(a, b), flip: false, .. } = &f.kind else { panic!() };
        [a.plain().unwrap(), b.plain().unwrap()]
    };
    let grip = |h: &H, i: usize| {
        let d = h.state().m().unwrap();
        let Mode::Form(f) = &d.mode else { panic!() };
        let l = pixelflop::cad::form::handles(&f.kind, &d.design.before(f.id), &d.design.vars);
        assert_eq!(l.len(), 2);
        let x = l[i];
        let p = |v: f64| at(h, std::array::from_fn(|k| x.o[k] + x.dir[k] * v));
        let u = (p(x.v + 1.0) - p(x.v)).normalized();
        (p(x.v) + u * 24.0, u)
    };
    let (p, u) = grip(&h, 1);
    assert!(u.y > 0.5, "Seite 2 zeigt nach unten");
    press(&mut h, p, p + u * 60.0);
    let [a, b] = both(&h);
    assert!((a - 12.0).abs() < 1e-9 && b > 12.0, "{a} {b}");
    // Seite 1 lässt sich nicht durch die Skizze hindurch ziehen.
    let (p, u) = grip(&h, 0);
    press(&mut h, p, p - u * 300.0);
    assert_eq!(both(&h), [0.0, b]);
}

#[test]
fn boxes_make_room_for_each_other() {
    let mut h = new_model(Theme::Dark);
    bracket(&mut h);
    calm(&mut h);
    let view = h.state().ui.canvas.unwrap();
    let mid = |h: &H| {
        let a = h.get_by_role_and_label(egui::accesskit::Role::Button, CadCmd::Home.name()).rect();
        let b = h.get_by_role_and_label(egui::accesskit::Role::Button, CadCmd::Live.name()).rect();
        (a.min.x + b.max.x) / 2.0
    };
    assert!((mid(&h) - view.center().x).abs() < 2.0, "{} {view:?}", mid(&h));
    // Beide Boxen rechts nach unten ziehen, die Parameter auf die Eigenschaften
    let a = h.state().cad.cards[1].min + vec2(60.0, 16.0);
    press(&mut h, a, pos2(a.x, view.max.y - 26.0));
    let p = h.state().cad.cards[1];
    let a = h.state().cad.cards[2].min + vec2(60.0, 16.0);
    press(&mut h, a, p.center() - vec2(20.0, 0.0));
    let apart = |h: &H| {
        let c = &h.state().cad.cards;
        assert!(!c[1].intersects(c[2]) && view.contains_rect(c[1]) && view.contains_rect(c[2]), "{c:?}");
    };
    apart(&h);
    assert!(h.state().cad.cards[2].max.y < h.state().cad.cards[1].min.y + 1.0, "nach oben gerückt");
    shot(&mut h, "cad-boxen-frei");
    h.state_mut().cad_run(CadCmd::Params);
    h.run_steps(4);
    apart(&h);
    // Ein offener Schritt ist höher als die Eigenschaften.
    h.state_mut().cad_run(CadCmd::Move);
    h.run_steps(4);
    apart(&h);
    h.state_mut().cad_run(CadCmd::Lighten);
    h.run_steps(4);
    apart(&h);
    shot(&mut h, "cad-boxen-schritt");
    // Der Browser schiebt die Leiste in der Mitte nicht weg.
    let a = h.state().cad.cards[0].min + vec2(60.0, 16.0);
    let was = mid(&h);
    press(&mut h, a, a + vec2(25.0, 0.0));
    assert!((mid(&h) - was).abs() < 0.5);
}

#[test]
fn toolbar_tabs_start_tools_with_one_click() {
    let mut h = new_model(Theme::Dark);
    // Ohne aufgeklapptes Menü: Quader liegt offen und fragt sofort nach seinen Maßen.
    let top = h.get_all_by_role_and_label(egui::accesskit::Role::Button, "Quader").min_by(|a, b| a.rect().min.y.total_cmp(&b.rect().min.y)).unwrap();
    assert!(top.rect().max.y < 150.0);
    top.click();
    h.run_steps(3);
    assert!(matches!(h.state().m().unwrap().mode, pixelflop::cad::Mode::Form(_)));
    h.state_mut().cad_rest();
    h.run_steps(3);
    assert!(h.query_by_role_and_label(egui::accesskit::Role::Button, "Grundriss").is_none());
    h.get_by_role_and_label(egui::accesskit::Role::Tab, "Gebäude").click();
    h.run_steps(3);
    assert!(h.query_by_role_and_label(egui::accesskit::Role::Button, "Grundriss").is_some());
    // Eingeklappt bleiben nur die Reiter, ein Klick auf einen anderen holt die Werkzeuge zurück.
    h.get_by_label("Werkzeuge einklappen").click();
    h.run_steps(3);
    assert!(h.query_by_role_and_label(egui::accesskit::Role::Button, "Grundriss").is_none());
    h.get_by_label("Werkzeuge zeigen").click();
    h.run_steps(3);
    assert!(h.query_by_role_and_label(egui::accesskit::Role::Button, "Grundriss").is_some());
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
    let p = dir.join("halter.pf3d");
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

/// Im Test steht ein kleines Skript für das Druckprogramm.
#[cfg(unix)]
#[test]
fn hands_over_to_a_slicer() {
    use std::os::unix::fs::PermissionsExt;
    let mut h = new_model(Theme::Dark);
    case(&mut h);
    let dir = std::env::temp_dir().join(format!("pixelflop-cad-slicer-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (exe, out) = (dir.join("OrcaSlicer"), dir.join("got"));
    std::fs::write(&exe, format!("#!/bin/sh\nprintf %s \"$1\" > '{0}.tmp' && mv '{0}.tmp' '{0}'\n", out.display())).unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    h.state_mut().set.slicer = exe;
    h.state_mut().cad_run(CadCmd::Send);
    calm(&mut h);
    for _ in 0..200 {
        if out.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let got = std::path::PathBuf::from(std::fs::read_to_string(&out).unwrap());
    let (s, _) = pixelflop_cad::io::read(&std::fs::read(&got).unwrap(), "3mf", 1).unwrap();
    assert!((s.mass().volume - 96_000.0).abs() < 1.0);
    let _ = std::fs::remove_dir_all(&dir);
}

fn sketch(h: &H) -> &pixelflop::cad::sketch::SketchEdit {
    let Mode::Sketch(s) = &h.state().m().unwrap().mode else { panic!("keine Skizze offen") };
    s
}
fn start_sketch(h: &mut H) {
    h.state_mut().sketch_new(pixelflop_cad::refs::PlaneRef::Xy);
    calm(h);
}
fn tool(h: &mut H, c: CadCmd, pts: &[[f64; 2]]) {
    h.state_mut().cad_run(c);
    for p in pts {
        click(h, [p[0], p[1], 0.0]);
    }
}

/// Kreis aus Mitte und Rand, ohne weitere Mitten zu sammeln.
fn ring(h: &mut H, pts: &[[f64; 2]]) {
    h.state_mut().cad_run(CadCmd::DrawCircle);
    let many = |h: &mut H, on: bool| if let Mode::Sketch(s) = &mut h.state_mut().mm().unwrap().mode { s.opt.many = on };
    many(h, false);
    tool(h, CadCmd::DrawCircle, pts);
    many(h, true);
}

#[test]
fn new_sketch_tools_draw_what_they_promise() {
    use pixelflop_cad::math::{cross2, len2, sub2};
    use pixelflop_cad::sketch::{Rule, Shape};
    let mut h = new_model(Theme::Dark);
    start_sketch(&mut h);

    // Linie, dann Bogen ohne Knick mit der Taste A
    tool(&mut h, CadCmd::DrawLine, &[[-20.0, -10.0], [0.0, -10.0]]);
    h.key_down(Key::A);
    h.run_steps(2);
    h.key_up(Key::A);
    h.run_steps(2);
    h.event(Event::PointerMoved(at(&h, [8.0, -2.0, 0.0])));
    h.run_steps(2);
    shot(&mut h, "cad-bend");
    click(&mut h, [8.0, -2.0, 0.0]);
    key(&mut h, Key::Escape);
    let s = &sketch(&h).sk;
    assert!(s.curves.values().any(|c| matches!(c.shape, Shape::Arc { .. })), "{:?}", s.curves);
    assert!(s.rules.values().any(|r| matches!(r, Rule::Tangent(..))));

    // Kreis an drei Linien
    let mut h = new_model(Theme::Dark);
    start_sketch(&mut h);
    tool(&mut h, CadCmd::DrawLine, &[[-20.0, -12.0], [21.0, -12.0], [-20.0, 14.0], [-20.0, -12.0]]);
    key(&mut h, Key::Escape);
    tool(&mut h, CadCmd::CircleTan3, &[[2.0, -12.0], [-20.0, 1.5], [3.0, 0.0]]);
    let s = &sketch(&h).sk;
    let (c, r) = s.curves.values().find_map(|k| if let Shape::Circle { c, r } = k.shape { Some((s.pt(c), r)) } else { None }).expect("kein Kreis");
    for i in s.curves.keys() {
        if let Some((a, b)) = s.line(*i) {
            let d = sub2(b, a);
            assert!((cross2(d, sub2(c, a)).abs() / len2(d) - r).abs() < 1e-6);
        }
    }
    shot(&mut h, "cad-tangent");

    // Ziehen mit der Schere trennt alles, was auf dem Weg liegt
    let mut h = new_model(Theme::Dark);
    start_sketch(&mut h);
    for x in [-15.0, -5.0, 5.0, 15.0] {
        tool(&mut h, CadCmd::DrawLine, &[[x, -15.0], [x, 15.0]]);
        key(&mut h, Key::Escape);
    }
    h.state_mut().cad_run(CadCmd::Trim);
    let (a, b) = (at(&h, [-19.0, 6.0, 0.0]), at(&h, [9.0, 6.0, 0.0]));
    press(&mut h, a, b);
    assert_eq!(sketch(&h).sk.curves.len(), 1, "nur die rechte Linie bleibt");
    h.state_mut().run(Cmd::Undo);
    h.run_steps(3);
    assert_eq!(sketch(&h).sk.curves.len(), 4);

    // Ausrichtungslinie: Der neue Punkt übernimmt die Höhe eines alten
    let mut h = new_model(Theme::Dark);
    start_sketch(&mut h);
    tool(&mut h, CadCmd::DrawPoint, &[[-13.0, 7.0]]);
    let y = sketch(&h).sk.points.values().find(|p| p[0] < -5.0).unwrap()[1];
    h.state_mut().cad_run(CadCmd::DrawLine);
    let q = at(&h, [12.0, y, 0.0]) + vec2(0.0, 3.0);
    h.event(Event::PointerMoved(q));
    h.run_steps(3);
    shot(&mut h, "cad-guides");
    press(&mut h, q, q);
    let end = at(&h, [16.0, -12.0, 0.0]);
    press(&mut h, end, end);
    key(&mut h, Key::Escape);
    let s = &sketch(&h).sk;
    assert!(s.points.values().any(|p| p[0] > 10.0 && (p[1] - y).abs() < 1e-9), "{:?}", s.points);
}

#[test]
fn sizes_stand_on_lines_and_change_with_a_click() {
    use pixelflop_cad::sketch::{Gauge, Rule};
    let mut h = new_model(Theme::Dark);
    start_sketch(&mut h);
    // Quadrat ohne getippte Werte
    key(&mut h, Key::R);
    click(&mut h, [0.0, 0.0, 0.0]);
    let q = at(&h, [20.0, 20.0, 0.0]);
    h.event(Event::PointerMoved(q));
    h.run_steps(2);
    shot(&mut h, "cad-sizes-draw");
    click(&mut h, [20.0, 20.0, 0.0]);
    let side = |h: &H, i: usize| -> Gauge { sketch(h).sk.lengths()[i].1 };
    assert_eq!(sketch(&h).sizes.len(), 4);
    let (a, b) = (side(&h, 0), side(&h, 1));
    let val = |h: &H, g: Gauge| sketch(h).sk.measure(&g);
    let old = val(&h, b);
    // Zahl anklicken, auch wenn das Werkzeug noch an ist, und neu tippen
    let edit = |h: &mut H, g: Gauge, s: &str| {
        let p = sketch(h).size_spot(g).unwrap();
        press(h, p, p);
        typed(h, s);
        key(h, Key::Enter);
        h.run_steps(3);
    };
    edit(&mut h, a, "45");
    assert!((val(&h, a) - 45.0).abs() < 1e-6 && (val(&h, b) - old).abs() < 1e-6, "aus dem Quadrat wird ein Rechteck");
    assert!(sketch(&h).sk.rules.values().filter(|r| matches!(r, Rule::Dim { .. })).all(|r| matches!(r, Rule::Dim { quiet: true, .. })), "keine Bemaßung für die Zeichnung");
    let c = side(&h, 2);
    edit(&mut h, c, "38");
    assert!((val(&h, a) - 38.0).abs() < 1e-6, "die Gegenseite geht mit");
    // Winkel zwischen zwei gezeichneten Linien
    key(&mut h, Key::Escape);
    key(&mut h, Key::L);
    for p in [[-40.0, 0.0, 0.0], [-10.0, 0.0, 0.0]] {
        click(&mut h, p);
    }
    let q = at(&h, [-26.0, 18.0, 0.0]);
    h.event(Event::PointerMoved(q));
    h.run_steps(2);
    shot(&mut h, "cad-sizes-line");
    click(&mut h, [-26.0, 18.0, 0.0]);
    key(&mut h, Key::Escape);
    let w = sketch(&h).sk.corners();
    assert_eq!(w.len(), 1);
    edit(&mut h, w[0].1, "60");
    assert!((val(&h, w[0].1) - 60.0).abs() < 1e-6);
    shot(&mut h, "cad-sizes");
    // Beim Ändern steht die Einheit neben dem Feld, auch in hellen Themes gut lesbar.
    h.state_mut().set_theme(Theme::Light);
    h.run_steps(2);
    let p = sketch(&h).size_spot(a).unwrap();
    press(&mut h, p, p);
    typed(&mut h, "38");
    shot(&mut h, "cad-sizes-hell");
    key(&mut h, Key::Escape);
    h.get_by_label("Maße an den Linien").click();
    h.run_steps(3);
    assert!(sketch(&h).sizes.is_empty());
}

#[test]
fn patterns_tolerances_and_parameters_in_open_sketches() {
    use pixelflop_cad::sketch::Rule;
    let mut h = new_model(Theme::Light);
    h.state_mut().mm().unwrap().design.edit("p", |m| m.params.push(pixelflop_cad::expr::Param { name: "loch".into(), expr: "6".into(), note: String::new() }));
    start_sketch(&mut h);
    key(&mut h, Key::C);
    click(&mut h, [-20.0, 0.0, 0.0]);
    h.event(Event::PointerMoved(at(&h, [-16.0, 0.0, 0.0])));
    h.run_steps(2);
    typed(&mut h, "6");
    key(&mut h, Key::Enter);
    key(&mut h, Key::Escape);
    let dim = |h: &H| sketch(h).sk.rules.iter().find_map(|(i, r)| if let Rule::Dim { .. } = r { Some(*i) } else { None }).unwrap();
    let id = dim(&h);
    let radius = |h: &H| sketch(h).sk.curves.values().find_map(|c| if let pixelflop_cad::sketch::Shape::Circle { r, .. } = c.shape { Some(r) } else { None }).unwrap();
    // Maß an einen Parameter hängen und ihn bei offener Skizze ändern
    if let Mode::Sketch(s) = &mut h.state_mut().mm().unwrap().mode {
        s.set_dim(id, "loch");
    }
    h.state_mut().mm().unwrap().edit_params("x", |m| m.params[0].expr = "8".into());
    h.run_steps(3);
    assert!((radius(&h) - 4.0).abs() < 1e-6);
    assert!(h.state_mut().mm().unwrap().rename_param(0, "bohrung"));
    h.run_steps(3);
    assert!((radius(&h) - 4.0).abs() < 1e-6);
    // Muster im Kreis
    h.state_mut().cad_run(CadCmd::RingCopy);
    click(&mut h, [-16.0, 0.0, 0.0]);
    shot(&mut h, "cad-ring");
    key(&mut h, Key::Enter);
    assert_eq!(sketch(&h).sk.curves.len(), 6);
    // Toleranz am Maß und nur zur Anzeige
    let id = dim(&h);
    if let Mode::Sketch(s) = &mut h.state_mut().mm().unwrap().mode {
        s.sel = vec![id];
        if let Some(Rule::Dim { tol, .. }) = s.sk.rules.get_mut(&id) {
            *tol = Some([0.1, -0.1]);
        }
    }
    shot(&mut h, "cad-tolerance");
    h.get_by_label("Nur anzeigen, in Klammern").click();
    h.run_steps(3);
    assert!(sketch(&h).sk.rules.values().any(|r| matches!(r, Rule::Dim { driven: true, tol: Some(_), .. })));
    h.state_mut().sketch_done(true);
    calm(&mut h);
    assert_eq!(h.state().m().unwrap().design.model.params[0].expr.0, "8");
    // Erst die Skizze, dann der Name, dann der Wert
    for _ in 0..3 {
        h.state_mut().run(Cmd::Undo);
        h.run_steps(2);
    }
    let m = &h.state().m().unwrap().design.model;
    assert!(m.steps.is_empty() && m.params[0].name == "loch" && m.params[0].expr.0 == "6");
}

#[test]
fn parts_ribs_walls_and_print_helpers() {
    use pixelflop_cad::parts::Stock;
    let mut h = new_model(Theme::Dark);
    case(&mut h);
    let v = volume(&h);
    // Normteil auf der Oberseite
    h.state_mut().cad_run(CadCmd::Part);
    click(&mut h, [20.0, 10.0, 24.0]);
    click(&mut h, [-20.0, -10.0, 24.0]);
    shot(&mut h, "cad-part");
    let d = h.state().m().unwrap();
    assert_eq!(d.design.state().bodies.len(), 3);
    h.get_by_label("Fertig").click();
    calm(&mut h);
    assert!(matches!(h.state().m().unwrap().mode, Mode::Idle));
    // Die Bohrung ist größer als die Schraube, also fehlt etwas.
    assert!(volume(&h) < v);
    if let Kind::Part { kind, .. } = &h.state().m().unwrap().design.model.steps.last().unwrap().kind {
        assert_eq!(*kind, Stock::Socket);
    }
    h.state_mut().run(Cmd::Undo);
    calm(&mut h);

    // Lage für den Druck
    h.state_mut().cad_run(CadCmd::Orient);
    h.run_steps(3);
    shot(&mut h, "cad-orient");
    let Mode::Form(f) = &h.state().m().unwrap().mode else { panic!() };
    assert!(!f.poses.is_empty() && f.poses[0].overhang < 1.0);
    h.get_by_label("Fertig").click();
    calm(&mut h);
    assert!(matches!(h.state().m().unwrap().mode, Mode::Idle));
    h.state_mut().run(Cmd::Undo);
    calm(&mut h);

    // Zu groß für den Drucker: wird mit Stiften geteilt, ein Schritt zurück macht alles rückgängig
    h.state_mut().set.print3d.room = [50.0, 60.0, 60.0];
    h.state_mut().cad_run(CadCmd::SplitFit);
    calm(&mut h);
    let st = h.state().m().unwrap().design.state();
    assert_eq!(st.bodies.iter().filter(|b| b.solid.mass().volume > 1000.0).count(), 2);
    assert!(st.bodies.iter().all(|b| b.solid.bounds().size()[0] <= 50.0 + 6.5));
    shot(&mut h, "cad-pins");
    h.state_mut().run(Cmd::Undo);
    calm(&mut h);
    assert!((volume(&h) - v).abs() < 1e-6);

    // Offene Linien werden zur dünnen Wand
    let mut h = new_model(Theme::Dark);
    start_sketch(&mut h);
    tool(&mut h, CadCmd::DrawLine, &[[-20.0, -10.0], [20.0, -10.0], [20.0, 12.0]]);
    key(&mut h, Key::Escape);
    h.state_mut().sketch_done(true);
    h.state_mut().cad_run(CadCmd::Home);
    calm(&mut h);
    h.state_mut().cad_run(CadCmd::Extrude);
    h.run_steps(3);
    shot(&mut h, "cad-wall");
    let Mode::Form(f) = &h.state().m().unwrap().mode else { panic!() };
    assert!(matches!(&f.kind, Kind::Extrude { thin: Some(_), .. }));
    h.get_by_label("Fertig").click();
    calm(&mut h);
    assert!((volume(&h) - 62.0 * 2.0 * 10.0).abs() < 25.0, "{}", volume(&h));
}

/// Leeres Modell mit fertigen Schritten, dann Blick von schräg oben.
fn scene(steps: serde_json::Value) -> H {
    let mut h = new_model(Theme::Dark);
    add(&mut h, steps);
    h
}
fn add(h: &mut H, steps: serde_json::Value) {
    let d = h.state_mut().mm().unwrap();
    for k in serde_json::from_value::<Vec<Kind>>(steps).unwrap() {
        d.design.add("x", k).unwrap();
    }
    d.touch();
    h.state_mut().cad_run(CadCmd::Home);
    calm(h);
}
fn sketch_of(h: &mut H, z: f64, draw: impl Fn(&mut pixelflop_cad::sketch::Sketch)) {
    sketch_on(h, pixelflop_cad::refs::PlaneRef::Free(pixelflop_cad::math::Frame { o: [0.0, 0.0, z], ..pixelflop_cad::math::Frame::XY }), draw);
}
fn sketch_on(h: &mut H, on: pixelflop_cad::refs::PlaneRef, draw: impl Fn(&mut pixelflop_cad::sketch::Sketch)) {
    let mut sketch = pixelflop_cad::sketch::Sketch::new(on);
    draw(&mut sketch);
    let d = h.state_mut().mm().unwrap();
    d.design.add("x", Kind::Sketch { sketch }).unwrap();
    d.touch();
    h.state_mut().cad_run(CadCmd::Home);
    calm(h);
}
fn sound(h: &H) {
    let d = h.state().m().unwrap();
    assert!(d.design.errors.iter().all(Option::is_none), "{:?} {:?}", d.design.errors, d.design.model.steps.last());
}
/// Befehl aufrufen, Stellen anklicken, übernehmen.
fn pick(h: &mut H, c: CadCmd, at: &[V3], name: &str) {
    h.state_mut().cad_run(c);
    h.run_steps(2);
    for p in at {
        click(h, *p);
    }
    calm(h);
    if !name.is_empty() {
        shot(h, name);
    }
    key(h, Key::Enter);
    calm(h);
    assert!(matches!(h.state().m().unwrap().mode, Mode::Idle), "{c:?} bleibt offen: {:?}", h.state().m().unwrap().design.errors);
    sound(h);
}
fn boxed(at: [f64; 3], size: [f64; 3]) -> serde_json::Value {
    serde_json::json!({"type": "primitive", "shape": "box", "at": at, "size": size, "op": "new"})
}

#[test]
fn face_commands_work_by_clicking() {
    use serde_json::json;
    let block = || scene(json!([boxed([0.0; 3], [40.0, 30.0, 20.0])]));
    let v = 24_000.0;
    let mut h = block();
    pick(&mut h, CadCmd::Dome, &[[0.0, 0.0, 20.0]], "cad-dome");
    assert!(volume(&h) > v + 100.0);
    let mut h = block();
    pick(&mut h, CadCmd::Corner, &[[20.0, -15.0, 20.0], [-20.0, -15.0, 20.0]], "cad-corner");
    assert!((volume(&h) - (v - 2.0 * 125.0 / 6.0)).abs() < 1e-3, "{}", volume(&h));
    // Rundung mit zwei Radien, danach die Rundung wieder löschen
    let mut h = block();
    add(&mut h, json!([{"type": "fillet", "edges": [{"at": [20, 0, 20]}], "r": 3, "r2": 6}]));
    assert!(volume(&h) < v);
    pick(&mut h, CadCmd::DeleteFace, &[[18.7, 0.0, 18.7]], "cad-delface");
    assert!((volume(&h) - v).abs() < 1.0, "{}", volume(&h));
    // Teilen an einer Ebene, dann nur die eine Hälfte ziehen
    let mut h = block();
    pick(&mut h, CadCmd::SplitFace, &[[5.0, 5.0, 20.0]], "");
    h.state_mut().cad_run(CadCmd::PushPull);
    h.run_steps(2);
    click(&mut h, [5.0, -8.0, 20.0]);
    calm(&mut h);
    key(&mut h, Key::Enter);
    sound(&h);
    let d = volume(&h) - v;
    assert!(d.abs() > 100.0 && (d / 600.0).fract().abs() < 1e-6, "{d}");
    // Prägen auf eine runde Wand
    let mut h = scene(json!([{"type": "primitive", "shape": "cylinder", "at": [0, 0, 0], "size": [40, 40, 40], "op": "new"}]));
    let a = volume(&h);
    sketch_on(&mut h, pixelflop_cad::refs::PlaneRef::Xz, |s| _ = s.add_circle([0.0, 20.0], 6.0));
    pick(&mut h, CadCmd::Emboss, &[[0.0, -20.0, 5.0]], "cad-emboss");
    let e = volume(&h) - a;
    assert!((e - std::f64::consts::PI * 36.0).abs() < 12.0, "{e}");
}

#[test]
fn bodies_joints_and_parts_work_by_clicking() {
    use serde_json::json;
    let two = || scene(json!([boxed([0.0; 3], [60.0, 40.0, 4.0]), boxed([0.0, 18.0, 0.0], [60.0, 4.0, 40.0])]));
    let mut h = two();
    pick(&mut h, CadCmd::Fingers, &[], "cad-fingers");
    let d = h.state().m().unwrap();
    assert_eq!(d.design.state().bodies.len(), 2);
    let mut h = scene(json!([boxed([0.0; 3], [30.0, 30.0, 30.0]), boxed([20.0, 0.0, 0.0], [30.0, 20.0, 20.0])]));
    pick(&mut h, CadCmd::Cells, &[], "");
    assert_eq!(h.state().m().unwrap().design.state().bodies.len(), 3);
    let mut h = scene(json!([boxed([0.0; 3], [10.0, 10.0, 10.0]), boxed([40.0, 0.0, 0.0], [10.0, 10.0, 10.0])]));
    pick(&mut h, CadCmd::Hull, &[[0.0, 0.0, 10.0], [40.0, 0.0, 10.0]], "");
    assert!((volume(&h) - 2000.0 - 5000.0).abs() < 1.0, "{}", volume(&h));
    // Schraubdom und Schnapphaken auf einer Platte
    let mut h = scene(json!([boxed([0.0; 3], [80.0, 50.0, 3.0])]));
    let v = volume(&h);
    pick(&mut h, CadCmd::Boss, &[[-20.0, 0.0, 3.0]], "cad-boss");
    assert!(volume(&h) > v + 200.0);
    let v = volume(&h);
    pick(&mut h, CadCmd::SnapHook, &[[20.0, 0.0, 3.0]], "cad-snap");
    assert!(volume(&h) > v + 100.0);
    assert_eq!(h.state().m().unwrap().design.state().bodies.len(), 1);
    // Falz am Rand einer offenen Schale
    let mut h = scene(json!([boxed([0.0; 3], [60.0, 40.0, 20.0]), {"type": "shell", "body": [1, 0], "open": [{"at": [0, 0, 20]}], "t": 2}]));
    let v = volume(&h);
    pick(&mut h, CadCmd::Lip, &[[29.0, 0.0, 20.0]], "cad-lip");
    assert!(volume(&h) > v + 100.0);
    // Fräsecken in einer Tasche
    let mut h = scene(json!([boxed([0.0; 3], [60.0, 40.0, 10.0]), {"type": "primitive", "shape": "box", "at": [0, 0, 0], "size": [30, 20, 10], "op": "cut"}]));
    let v = volume(&h);
    pick(&mut h, CadCmd::Dogbone, &[[-15.0, 10.0, 7.0], [15.0, 10.0, 7.0]], "cad-dogbone");
    assert!(volume(&h) < v - 10.0);
    // Zapfen an einer Platte, Schlitze in der anderen
    let mut h = scene(json!([boxed([0.0, 0.0, 4.0], [4.0, 60.0, 40.0]), boxed([0.0; 3], [60.0, 80.0, 4.0])]));
    let v = volume(&h);
    add(&mut h, json!([{"type": "tabs", "face": {"at": [0, 0, 4]}, "into": [2, 0], "n": 2, "w": 10, "len": 0, "play": 0.1}]));
    sound(&h);
    assert!((volume(&h) - v).abs() < 60.0);
    shot(&mut h, "cad-tabs");
}

#[test]
fn gears_patterns_and_grids_work_by_clicking() {
    use serde_json::json;
    let mut h = new_model(Theme::Dark);
    pick(&mut h, CadCmd::Gear, &[], "cad-gear");
    let x = h.state().m().unwrap().bounds();
    assert!((x.size()[0] - 44.0).abs() < 0.3, "{:?}", x.size());
    for (c, n) in [(CadCmd::Pulley, "cad-pulley"), (CadCmd::Splined, "cad-splined")] {
        let mut h = new_model(Theme::Dark);
        pick(&mut h, c, &[], n);
        assert!(volume(&h) > 500.0);
    }
    // Wabengitter aus einem Skizzenkreis in einer Platte
    let mut h = scene(json!([boxed([0.0; 3], [80.0, 80.0, 4.0])]));
    sketch_of(&mut h, 4.0, |s| _ = s.add_circle([0.0, 0.0], 32.0));
    let v = volume(&h);
    pick(&mut h, CadCmd::Grid, &[], "cad-grid");
    assert!(volume(&h) < v * 0.8, "{}", volume(&h));
    // Muster auf Punkten und entlang eines Bogens
    let mut h = scene(json!([boxed([0.0; 3], [6.0, 6.0, 6.0])]));
    sketch_of(&mut h, 0.0, |s| {
        for p in [[0.0, 0.0], [20.0, 5.0], [35.0, -10.0]] {
            s.point(p);
        }
    });
    pick(&mut h, CadCmd::PatPoints, &[], "");
    assert_eq!(h.state().m().unwrap().design.state().bodies.len(), 3);
    let mut h = scene(json!([boxed([0.0; 3], [6.0, 6.0, 6.0])]));
    sketch_of(&mut h, 0.0, |s| {
        s.add_line([0.0, 0.0], [30.0, 0.0]);
        let b = *s.points.iter().find(|p| *p.1 == [30.0, 0.0]).unwrap().0;
        s.add_line(pixelflop_cad::sketch::At::Old(b), [30.0, 30.0]);
    });
    pick(&mut h, CadCmd::PatPath, &[], "cad-patpath");
    assert_eq!(h.state().m().unwrap().design.state().bodies.len(), 5);
}

#[test]
fn points_planes_and_axes_work_by_clicking() {
    use serde_json::json;
    let mut h = scene(json!([boxed([0.0; 3], [40.0, 30.0, 20.0]), {"type": "primitive", "shape": "cylinder", "at": [50, 0, 0], "size": [20, 20, 20], "op": "new"}]));
    pick(&mut h, CadCmd::PlaneThrough, &[[-20.0, -15.0, 20.0], [20.0, -15.0, 0.0], [20.0, 15.0, 20.0]], "cad-plane3");
    let made = |h: &H| h.state().m().unwrap().design.model.steps.last().unwrap().id;
    let f = h.state().m().unwrap().design.state().planes[&made(&h)];
    assert!(f.n().iter().all(|x| x.abs() > 0.3), "{:?}", f.n());
    pick(&mut h, CadCmd::PlaneTangent, &[[50.0, -10.0, 10.0]], "");
    let f = h.state().m().unwrap().design.state().planes[&made(&h)];
    assert!((pixelflop_cad::math::dot(f.n(), [0.0, 0.0, 1.0])).abs() < 1e-6);
    pick(&mut h, CadCmd::Point, &[[20.0, -15.0, 20.0]], "");
    let p = made(&h);
    assert_eq!(h.state().m().unwrap().design.state().points[&p].map(f64::round), [20.0, -15.0, 20.0]);
    // Der eigene Punkt lässt sich wieder anklicken.
    pick(&mut h, CadCmd::AxisPoints, &[[20.0, -15.0, 20.0], [-20.0, -15.0, 20.0]], "cad-axis2");
    let (_, d) = h.state().m().unwrap().design.state().axes[&made(&h)];
    assert!(d[0].abs() > 0.999);
    pick(&mut h, CadCmd::AxisPlanes, &[[0.0, 0.0, 20.0], [0.0, -15.0, 10.0]], "");
    sketch_of(&mut h, 0.0, |s| {
        s.add_line([0.0, -30.0], [60.0, -40.0]);
    });
    pick(&mut h, CadCmd::PlanePath, &[[30.0, -35.0, 0.0]], "");
}

#[test]
fn step_files_come_back_with_names() {
    let mut h = new_model(Theme::Dark);
    bracket(&mut h);
    let v = volume(&h);
    let b = pixelflop_cad::io::write(&h.state().m().unwrap().parts(&[]), "step").unwrap();
    let p = std::env::temp_dir().join(format!("pixelflop-cad-{}.step", std::process::id()));
    std::fs::write(&p, b).unwrap();
    let mut h = new_model(Theme::Light);
    pixelflop::cad::tools::run(h.state_mut(), "open_model", serde_json::json!({"path": p})).map_err(|e| e.to_string()).unwrap();
    calm(&mut h);
    let _ = std::fs::remove_file(&p);
    assert!((volume(&h) - v).abs() < v * 2e-3, "{} {v}", volume(&h));
    h.get_by_label("Halter");
    shot(&mut h, "cad-step");
}

/// Grafikkarte und Prozessor müssen dasselbe Bild ergeben.
#[test]
fn graphics_card_draws_the_same_picture() {
    use pixelflop_cad::view::{Camera, render};
    let mut h = new_model(Theme::Dark);
    bracket(&mut h);
    let Some(mut card) = h.state_mut().cad.card.take() else { return };
    assert!(card.runs > 0, "Die Ansicht nutzt die Grafikkarte nicht");
    let k = pixelflop::theme::tk();
    let size = [700, 500];
    for (n, persp, cut, ghost) in [(0, true, false, false), (1, false, false, false), (2, true, true, false), (3, false, true, false), (4, true, false, true), (5, true, false, false), (6, false, true, false), (7, true, false, false), (8, true, false, false), (9, true, true, false), (10, true, false, false), (11, false, false, false), (12, true, false, false)] {
        let d = h.state_mut().mm().unwrap();
        let mut s = view::scene(d, &d.design.state(), &k, false);
        s.items[0].tint = vec![(0, [1.0, 0.0, 0.0], 0.6), (3, [0.0, 1.0, 0.0], 0.4)];
        s.items[0].ghost = ghost;
        s.cap = [1.0, 0.6, 0.2];
        // Textur mit Glanz, danach Zebrastreifen
        if matches!(n, 1 | 5 | 6 | 8) {
            use pixelflop_cad::skin::Grain;
            let skin = pixelflop_cad::skin::Skin { grain: match n { 1 => Grain::Turned, 5 => Grain::Wood, 6 => Grain::Checker, _ => Grain::Sunburst }, size: 30.0 };
            s.items[0].tex = Some((d.tex(&skin, [180, 120, 70], &s.items[0].solid.bounds()).unwrap(), pixelflop_cad::math::Map::shift([3.0, 0.0, 1.0])));
            s.items[0].gloss = 0.9;
        }
        s.items[0].metal = matches!(n, 1 | 6 | 12);
        // Glas vor und hinter einem festen Körper
        if n > 9 {
            s.items[0].clear = if n == 10 { 0.2 } else { 0.7 };
            s.items.push(pixelflop_cad::view::Item::new(pixelflop_cad::make::primitive(pixelflop_cad::make::Prim::Sphere, [30.0; 3], &pixelflop_cad::math::Frame::XY, 1).unwrap().into(), [0.9, 0.3, 0.1]));
        }
        s.zebra = n == 7;
        // Offene Fläche, von beiden Seiten zu sehen
        if matches!(n, 8 | 9) {
            let b = &s.items[0].solid;
            let keep: Vec<usize> = (0..b.tris.len()).filter(|i| b.of[*i] % 3 != 1).collect();
            let open = pixelflop_cad::solid::Solid::sheet(b.verts.clone(), keep.iter().map(|i| b.tris[*i]).collect(), keep.iter().map(|i| b.of[*i]).collect(), b.faces.clone()).unwrap();
            assert!(open.is_open());
            s.items[0].solid = open.into();
        }
        if cut {
            s.clip = Some(([0.0, 0.6, 0.8], 9.0));
        }
        s.lines.push(pixelflop_cad::view::Line { a: [-40.0, 0.0, 3.0], b: [40.0, 0.0, 3.0], color: [0.2, 0.9, 1.0, 1.0], width: 4.0, over: true });
        let mut c = Camera { persp, ..d.cam };
        c.yaw += n as f64;
        card.load(9, None, &s).unwrap();
        card.draw(0, &c, size, &[]).unwrap();
        let (a, b) = (card.read().unwrap(), render(&s, &c, size[0], size[1], 3).rgba);
        assert!(b.chunks(4).filter(|p| p[3] > 0).count() > 20_000);
        let far = a.iter().zip(&b).filter(|(a, b)| a.abs_diff(**b) > 60).count() as f64 / a.len() as f64;
        let mean = a.iter().zip(&b).map(|(a, b)| a.abs_diff(*b) as f64).sum::<f64>() / a.len() as f64;
        if let Ok(dir) = std::env::var("PIXELFLOP_SHOTS") {
            for (n, v) in [(format!("card-{n}-a"), &a), (format!("card-{n}-b"), &b)] {
                std::fs::write(std::path::Path::new(&dir).join(n + ".rgba"), v).unwrap();
            }
        }
        // Verdeckte Vorderseiten im Glas zeigt nur der Prozessor.
        let (most, usual) = if n > 9 { (0.03, 3.0) } else { (0.004, 0.8) };
        assert!(far < most && mean < usual, "Bild {n}: {far:.4} weit daneben, im Mittel {mean:.2}");
    }
}

/// Tür mit Zapfen in einem Rahmen: zwei Körper, deren Achsen nicht aufeinander liegen.
fn hinge() -> H {
    use serde_json::json;
    scene(json!([
        boxed([0.0; 3], [80.0, 60.0, 6.0]),
        {"type": "primitive", "shape": "cylinder", "at": [-30, 0, 6], "size": [10, 10, 10], "op": "join"},
        boxed([10.0, 50.0, 0.0], [60.0, 16.0, 6.0]),
        {"type": "primitive", "shape": "cylinder", "at": [-12, 50, 0], "size": [10.4, 10.4, 6], "op": "cut"},
    ]))
}
fn model(h: &H) -> &pixelflop::cad::CadDoc {
    h.state().m().unwrap()
}
#[test]
fn joints_move_parts_and_studies_play() {
    let mut h = hinge();
    assert_eq!(model(&h).design.state().bodies.len(), 2);
    let v = volume(&h);
    h.state_mut().cad_run(CadCmd::Joint);
    calm(&mut h);
    let Mode::Join(j) = &mut h.state_mut().mm().unwrap().mode else { panic!("Gelenk") };
    j.keep = false;
    // Bohrung oben an der Tür, dann der Zapfen
    click(&mut h, [-12.0 + 5.2, 50.0, 6.0]);
    let Mode::Join(j) = &model(&h).mode else { panic!("noch offen") };
    assert!(j.first.is_some());
    shot(&mut h, "asm-join");
    click(&mut h, [-30.0, 0.0, 16.0]);
    calm(&mut h);
    let a = model(&h).design.model.asm.clone();
    assert_eq!((a.comps.len(), a.joints.len()), (2, 1));
    assert!(a.comps.iter().any(|c| c.fixed));
    let id = a.joints[0].id;
    assert_eq!(model(&h).sel[0].0, Pick::Joint(id));
    let place = |h: &H| model(h).world.state.bodies[1].solid.mass().center;
    let c = place(&h);
    assert!((c[1]).abs() < 1e-6 && c[2] > 6.0, "{c:?}");
    shot(&mut h, "asm-joint");
    // Von Hand um 90° drehen
    h.state_mut().mm().unwrap().drive(id, 0, 90.0);
    calm(&mut h);
    let e = place(&h);
    assert!((e[0] + 30.0).abs() < 1e-6 && (e[1].abs() - (c[0] + 30.0)).abs() < 1e-6, "{e:?}");
    assert_eq!(model(&h).design.model.asm.joints[0].value[0].0, "90");
    assert!((volume(&h) - v).abs() < 1e-6, "Gelenke rechnen das Modell nicht um");
    // Studie: Marken bei 0 und am Ende, dann abspielen
    h.state_mut().cad_run(CadCmd::Study);
    let d = h.state_mut().mm().unwrap();
    d.drive(id, 0, 0.0);
    let end = d.design.model.asm.study.len;
    d.film_to(end);
    d.drive(id, 0, 120.0);
    d.film_to(end / 2.0);
    assert!((d.world.pose.values[&id][0] - 60.0).abs() < 1.0, "{:?}", d.world.pose.values);
    calm(&mut h);
    shot(&mut h, "asm-study");
    h.state_mut().film_play();
    calm(&mut h);
    for _ in 0..3 {
        h.step();
    }
    let f = model(&h).film.as_ref().unwrap();
    assert!(f.since.is_some() && (f.t - end / 2.0).abs() > 0.1, "{:?} {}", f.since, f.t);
    // Ausgabe als bewegtes Bild
    let p = std::env::temp_dir().join(format!("pixelflop-cad-{}", std::process::id())).join("studie.gif");
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    let ask = pixelflop::cad::assembly::FilmAsk { size: [160, 120], fps: 4, ..Default::default() };
    pixelflop::cad::assembly::film_write(model(&h).twin(), &ask, &Default::default(), &p, "").unwrap();
    let n = pixelflop_core::anim::decode(&std::fs::read(&p).unwrap()).unwrap().layers.len();
    assert_eq!(n, (end * 4.0) as usize);
    h.state_mut().cad_run(CadCmd::Study);
    assert!((place(&h)[1] - e[1]).abs() < 1e-6, "Nach der Studie gilt wieder die gestellte Lage");
    // Löschen lässt die Körper stehen
    h.state_mut().mm().unwrap().sel = vec![(Pick::Joint(id), [0.0; 3])];
    key(&mut h, Key::Delete);
    assert!(model(&h).design.model.asm.joints.is_empty() && model(&h).design.state().bodies.len() == 2);
    key(&mut h, Key::Escape);
}

#[test]
fn components_copy_explode_and_make_a_parts_list() {
    let mut h = hinge();
    let b = model(&h).design.state().bodies[1].id;
    h.state_mut().mm().unwrap().sel = vec![(Pick::Body(b), [0.0; 3])];
    h.state_mut().cad_run(CadCmd::CompCopy);
    h.state_mut().cad_run(CadCmd::CompCopy);
    calm(&mut h);
    let d = model(&h);
    assert_eq!((d.design.model.asm.comps.len(), d.world.state.bodies.len(), d.design.state().bodies.len()), (3, 4, 2));
    let l = pixelflop::cad::assembly::parts_list(d);
    assert_eq!(l.iter().map(|l| l.count).collect::<Vec<_>>().iter().sum::<usize>(), 4);
    assert!(l.iter().any(|l| l.count == 3));
    h.state_mut().cad_run(CadCmd::PartList);
    h.run_steps(2);
    h.get_by_label("Nummern in der Ansicht zeigen").click();
    shot(&mut h, "asm-parts");
    key(&mut h, Key::Escape);
    // Auseinanderziehen ändert nur die Ansicht
    let far = |h: &H| pixelflop_cad::math::len(model(h).extent().size());
    let was = far(&h);
    h.state_mut().cad_run(CadCmd::Explode);
    calm(&mut h);
    assert!(far(&h) > was * 1.1);
    shot(&mut h, "asm-explode");
    // Eine Fläche der Kopie steht für die am Vorbild
    let copy = model(&h).world.state.bodies.last().unwrap().id;
    h.state_mut().mm().unwrap().sel = vec![(Pick::Face(copy, 0), [0.0; 3])];
    h.state_mut().cad_run(CadCmd::PushPull);
    h.run_steps(2);
    assert!(model(&h).flat());
    key(&mut h, Key::Escape);
    h.state_mut().cad_run(CadCmd::Explode);
    calm(&mut h);
    assert!((far(&h) - was).abs() < 1e-6);
    // Sichern, laden, alles noch da
    let d = model(&h);
    let (m, past) = pixelflop_cad::io::load_all(&pixelflop_cad::io::save_all(&d.design.model, None, &d.past).unwrap()).unwrap();
    assert_eq!((m.asm.comps.len(), past.len()), (3, d.past.len()));
}

#[test]
fn variants_links_and_history() {
    use serde_json::json;
    let dir = std::env::temp_dir().join(format!("pixelflop-cad-{}", std::process::id()));
    let mut h = scene(json!([]));
    let d = h.state_mut().mm().unwrap();
    d.design.edit("x", |m| m.params.push(serde_json::from_value(json!({"name": "breite", "expr": "20"})).unwrap()));
    d.touch();
    add(&mut h, json!([{"type": "primitive", "shape": "box", "at": [0, 0, 0], "size": ["breite", 10, 10], "op": "new"}]));
    h.state_mut().cad_run(CadCmd::Variants);
    h.run_steps(2);
    h.get_by_label("Variante hinzufügen").click();
    h.run_steps(3);
    h.get_by_label("Variante hinzufügen").click();
    h.run_steps(3);
    let d = h.state_mut().mm().unwrap();
    d.edit_params("x", |m| {
        m.variants[1].values.insert("breite".into(), "50".into());
        m.use_variant(1);
    });
    shot(&mut h, "asm-variants");
    assert!((volume(&h) - 5000.0).abs() < 1e-6);
    key(&mut h, Key::Escape);
    let out = dir.join("varianten");
    std::fs::create_dir_all(&out).unwrap();
    assert_eq!(pixelflop::cad::assembly::variants_write(&model(&h).design.model, "Leiste", &out, "stl").unwrap(), 2);
    assert_eq!(std::fs::read_dir(&out).unwrap().count(), 2);

    // Verknüpfte Datei: folgt der Datei, sobald die sich ändert
    let part = dir.join("teil.stl");
    let write = |w: f64| {
        let mut m = pixelflop_cad::model::Design::default();
        m.add("x", serde_json::from_value(boxed([0.0; 3], [w, 10.0, 10.0])).unwrap()).unwrap();
        let solid = m.state().bodies[0].solid.clone();
        std::fs::write(&part, pixelflop_cad::io::write(&[pixelflop_cad::io::Part { name: "a".into(), solid, color: [9; 3], finish: Default::default() }], "stl").unwrap()).unwrap();
    };
    write(10.0);
    let v = volume(&h);
    h.state_mut().cad_link(&part);
    calm(&mut h);
    assert!((volume(&h) - v - 1000.0).abs() < 1e-3);
    shot(&mut h, "asm-link");
    write(30.0);
    h.state_mut().cad_links(true);
    calm(&mut h);
    assert!((volume(&h) - v - 3000.0).abs() < 1e-3, "{}", volume(&h));
    std::fs::remove_file(&part).unwrap();
    h.state_mut().cad_links(true);
    assert!((volume(&h) - v - 3000.0).abs() < 1e-3);

    // Verlauf: Stand festhalten, ändern, vergleichen, zurückholen
    h.state_mut().cad_run(CadCmd::History);
    h.run_steps(2);
    h.get_by_label("Name für diesen Stand").click();
    h.run_steps(2);
    typed(&mut h, "Erster");
    h.get_by_label("Stand festhalten").click();
    h.run_steps(3);
    assert_eq!(model(&h).past.len(), 1);
    shot(&mut h, "asm-history");
    key(&mut h, Key::Escape);
    let v = volume(&h);
    add(&mut h, json!([{"type": "primitive", "shape": "cylinder", "at": [0, 0, 10], "size": [6, 10, 0], "op": "new"}]));
    h.state_mut().compare_done(pixelflop::cad::looks::With::Past(0));
    calm(&mut h);
    let x = model(&h).diff.as_ref().expect("Vergleich");
    assert!((x.sizes[0] - 282.7).abs() < 5.0 && x.sizes[1].abs() < 1.0, "{:?}", x.sizes);
    assert_eq!(x.steps.len(), 1);
    shot(&mut h, "asm-compare");
    key(&mut h, Key::Escape);
    assert!(model(&h).diff.is_none());
    let m = model(&h).past[0].model.clone();
    h.state_mut().mm().unwrap().restore(m);
    assert!((volume(&h) - v).abs() < 1e-6);
}

#[test]
fn finishes_views_and_probes() {
    let mut h = new_model(Theme::Dark);
    case(&mut h);
    let b = model(&h).design.state().bodies[0].id;
    h.state_mut().mm().unwrap().sel = vec![(Pick::Body(b), [0.0; 3])];
    let d = h.state_mut().mm().unwrap();
    d.design.edit("x", |m| {
        let l = m.look_mut(b);
        l.skin = Some(pixelflop_cad::skin::Skin { grain: pixelflop_cad::skin::Grain::Wood, size: 40.0 });
        l.gloss = Some(0.7);
    });
    d.touch();
    h.state_mut().cad.unfold = Some(0);
    shot(&mut h, "look-wood");
    if std::env::var_os("PIXELFLOP_SHOTS").is_some() {
        use pixelflop_cad::skin::{Grain, Skin};
        for g in [Grain::Turned, Grain::Sunburst, Grain::Pearled, Grain::Striped] {
            let d = h.state_mut().mm().unwrap();
            d.design.edit("x", |m| {
                let l = m.look_mut(b);
                (l.material, l.skin) = (8, Some(Skin { grain: g, size: g.usual() }));
            });
            d.touch();
            shot(&mut h, &format!("look-{g:?}").to_lowercase());
        }
    }
    // Eigenes Bild als Textur
    let mut img = pixelflop_core::buffer::PixelBuf::new(8, 8);
    (0..8).for_each(|i| img.set(i, i, [255, 0, 0, 255]));
    h.state_mut().skin_image(&[b], &img);
    calm(&mut h);
    assert!(matches!(model(&h).look(b).unwrap().skin.as_ref().unwrap().grain, pixelflop_cad::skin::Grain::Image(_)));
    // Ansicht merken, verdrehen, zurückholen
    let cam = model(&h).cam;
    h.state_mut().cad_run(CadCmd::SaveView);
    h.run_steps(2);
    key(&mut h, Key::Enter);
    assert_eq!(model(&h).design.model.views.len(), 1);
    h.state_mut().cad_run(CadCmd::Top);
    calm(&mut h);
    assert!((model(&h).cam.pitch - cam.pitch).abs() > 0.1);
    h.get_by_label("Ansicht 1").click();
    calm(&mut h);
    assert!((model(&h).cam.pitch - cam.pitch).abs() < 1e-6);
    // Vier Ansichten; Klicks gelten der unter der Maus
    h.state_mut().cad_run(CadCmd::Quad);
    shot(&mut h, "look-quad");
    let r = h.state().ui.canvas.unwrap();
    h.event(Event::PointerMoved(r.max + vec2(80.0, -80.0)));
    h.run_steps(3);
    assert_eq!(model(&h).quad.as_ref().unwrap().at, 1);
    h.state_mut().cad_run(CadCmd::Quad);
    h.state_mut().cad_run(CadCmd::Home);
    calm(&mut h);
    // Prüfungen
    for (c, n) in [(CadCmd::Bend, "look-bend"), (CadCmd::Reach, "look-reach"), (CadCmd::Zebra, "look-zebra"), (CadCmd::Mass, "look-mass")] {
        h.state_mut().mm().unwrap().sel.clear();
        h.state_mut().cad_run(c);
        shot(&mut h, n);
        assert_eq!(model(&h).probe.is_some(), matches!(c, CadCmd::Bend | CadCmd::Reach), "{c:?}");
        h.state_mut().cad_run(c);
        calm(&mut h);
    }
    // Kantenzug und gleiche Kanten, dann als Auswahlsatz
    h.state_mut().mm().unwrap().sel = vec![(Pick::Edge(b, 0), [0.0; 3])];
    h.state_mut().cad_run(CadCmd::Alike);
    let n = model(&h).sel.len();
    assert!(n > 1);
    h.state_mut().cad_run(CadCmd::KeepSet);
    h.run_steps(2);
    key(&mut h, Key::Enter);
    h.state_mut().mm().unwrap().sel.clear();
    h.run_steps(2);
    h.get_by_label("Auswahl 1").click();
    h.run_steps(3);
    assert_eq!(model(&h).sel.len(), n + 1);
    shot(&mut h, "look-set");
    // Rendern: Vorschau im Fenster, dann als neues Bild
    h.state_mut().cad_run(CadCmd::Render);
    for _ in 0..200 {
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    shot(&mut h, "look-render");
    let shot = pixelflop_cad::trace::Shot { w: 160, h: 120, rays: 4, ..Default::default() };
    h.state_mut().cad.shot = shot.clone();
    key(&mut h, Key::Escape);
    let docs = h.state().docs.len();
    h.state_mut().cad_ask_done(pixelflop::cad::looks::CadAsk::Render(Box::new(pixelflop::cad::studio::RenderAsk::new(shot))));
    calm(&mut h);
    assert_eq!(h.state().docs.len(), docs + 1);
    assert_eq!((h.state().docs[docs].doc.width, h.state().docs[docs].doc.height), (160, 120));
}

#[test]
fn rendering_has_lights_cameras_and_movies() {
    use pixelflop::cad::looks::CadAsk;
    use pixelflop::cad::studio::{Page, RenderAsk, Ride};
    use pixelflop::dialogs::Dialog;
    use pixelflop::more::Ask;
    fn ask(h: &mut H) -> &mut RenderAsk {
        match &mut h.state_mut().dialog {
            Some(Dialog::Ask(Ask::Cad(CadAsk::Render(r)))) => r,
            _ => panic!("Fenster fehlt"),
        }
    }
    /// Wartet, bis die Vorschau da ist.
    fn look(h: &mut H, name: &str) {
        for _ in 0..150 {
            h.step();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        shot(h, name);
    }
    let mut h = new_model(Theme::Dark);
    case(&mut h);
    let dir = std::env::temp_dir().join(format!("pixelflop-studio-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    h.state_mut().cad_run(CadCmd::Render);
    h.run_steps(3);
    look(&mut h, "studio-picture");
    // Leuchten über das Menü, die Stärke wirkt in der Vorschau
    h.get_by_label("Licht").click();
    h.run_steps(3);
    for n in ["Flächenlicht", "Strahler"] {
        h.get_by_label("+ Leuchte").click();
        h.run_steps(3);
        h.get_by_label(n).click();
        h.run_steps(3);
    }
    assert_eq!(ask(&mut h).shot.lamps.len(), 2);
    let s = &mut ask(&mut h).shot;
    (s.power, s.glow) = (0.0, 0.25);
    (s.lamps[0].color, s.lamps[1].color) = ([255, 190, 120], [90, 150, 255]);
    s.lamps[1].power = 2.0;
    look(&mut h, "studio-light");
    // Ein Klick ins Bild richtet die gewählte Leuchte aus
    let mid = h.get_by_label("Ins Bild klicken, wohin die Leuchte zeigen soll.").rect();
    let spot = pos2(mid.min.x + 200.0, mid.min.y - 150.0);
    press(&mut h, spot, spot);
    h.run_steps(3);
    let aim = ask(&mut h).shot.lamps[1].aim;
    assert!(aim.is_some());
    // Kamera merken: Sie steht danach als Ansicht im Modell
    h.get_by_label("Kamera").click();
    h.run_steps(3);
    let l = &mut ask(&mut h).shot.lens;
    (l.mm, l.blur, l.focus) = (85.0, 0.6, aim);
    look(&mut h, "studio-camera");
    h.get_by_label("Als Kamera merken").click();
    h.run_steps(3);
    assert_eq!(model(&h).design.model.views[0].lens.unwrap().mm, 85.0);
    // Eigenes Umgebungsbild
    let sky = dir.join("raum.png");
    let mut b = pixelflop_core::buffer::PixelBuf::new(128, 64);
    for y in 0..64 {
        for x in 0..128 {
            b.set(x, y, if (x - 40).abs() < 10 && (y - 20).abs() < 8 { [255, 240, 200, 255] } else if y < 32 { [40, 60, 110, 255] } else { [50, 44, 40, 255] });
        }
    }
    std::fs::write(&sky, pixelflop_core::io::flat::encode(&b, &Default::default(), &pixelflop_core::io::flat::ExportOptions { format: pixelflop_core::io::flat::Format::Png, ..Default::default() }).unwrap()).unwrap();
    h.get_by_label("Umgebung").click();
    ask(&mut h).shot.pano = Some(sky);
    ask(&mut h).shot.back = None;
    look(&mut h, "studio-around");
    assert!(ask(&mut h).shot.sky.is_some());
    // Film: Drehteller und Fahrt
    let mut v = model(&h).design.model.views[0].clone();
    (v.cam.yaw, v.cam.span, v.name) = (v.cam.yaw + 1.2, v.cam.span * 0.6, "Nah".into());
    h.state_mut().mm().unwrap().design.edit("x", |m| m.views.push(v));
    ask(&mut h).page = Page::Film;
    look(&mut h, "studio-turn");
    ask(&mut h).film.way = Ride::Flight;
    ask(&mut h).at = 0.5;
    look(&mut h, "studio-flight");
    let (shot0, base) = (ask(&mut h).shot.clone(), ask(&mut h).film.clone());
    let p = dir.join("a.gif");
    let read = |p: &std::path::Path| pixelflop_core::anim::decode(&std::fs::read(p).unwrap()).unwrap().layers;
    for (way, lit) in [(Ride::Turn, true), (Ride::Orbit, true), (Ride::Flight, true), (Ride::Turn, false)] {
        let a = pixelflop::cad::assembly::FilmAsk { way, lit, size: [96, 72], fps: 4, secs: 2.0, rays: 4, ..base.clone() };
        pixelflop::cad::assembly::film_write(model(&h).twin(), &a, &shot0, &p, "").unwrap();
        assert_eq!(read(&p).len(), 8, "{way:?}");
        // Abbrechen lässt nichts zurück
        std::fs::remove_file(&p).unwrap();
        assert!(!pixelflop::cad::assembly::film_make(None, model(&h).twin(), &a, &shot0, None, &p, "", &|x| x < 0.3).unwrap());
        assert!(!p.exists());
    }
    // Dasselbe als Video, soweit das System eines schreiben kann
    for v in [pixelflop::film::Kind::H264, pixelflop::film::Kind::Avi].into_iter().filter(|v| v.works()) {
        let p = dir.join(format!("a.{}", v.ext()));
        let a = pixelflop::cad::assembly::FilmAsk { way: Ride::Turn, lit: true, size: [160, 120], fps: 4, secs: 1.0, rays: 2, video: Some(v), ..base.clone() };
        pixelflop::cad::assembly::film_write(model(&h).twin(), &a, &shot0, &p, "").unwrap();
        assert!(std::fs::metadata(&p).unwrap().len() > 500);
    }
    // Beim Rendern merkt sich das Modell sein Licht
    key(&mut h, Key::Escape);
    let r = RenderAsk::new(pixelflop_cad::trace::Shot { w: 120, h: 90, rays: 4, ..shot0 });
    h.state_mut().cad_ask_done(CadAsk::Render(Box::new(r)));
    calm(&mut h);
    h.state_mut().set_space(true);
    h.run_steps(2);
    let b = pixelflop_cad::io::save(&model(&h).to_save(), None).unwrap();
    let m = pixelflop_cad::io::load(&b).unwrap();
    assert_eq!(m.shot.unwrap().lamps.len(), 2);
    assert_eq!(m.views.len(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rendering_stands_on_a_realistic_ground() {
    use pixelflop::cad::looks::CadAsk;
    use pixelflop::cad::studio::{RenderAsk, Ride};
    use pixelflop::dialogs::Dialog;
    use pixelflop::more::Ask;
    use pixelflop_cad::scene::Place;
    fn ask(h: &mut H) -> &mut RenderAsk {
        match &mut h.state_mut().dialog {
            Some(Dialog::Ask(Ask::Cad(CadAsk::Render(r)))) => r,
            _ => panic!("Fenster fehlt"),
        }
    }
    let wait = |h: &mut H, name: &str| {
        for _ in 0..300 {
            h.step();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        shot(h, name);
    };
    let mut h = new_model(Theme::Dark);
    case(&mut h);
    let dir = std::env::temp_dir().join(format!("pixelflop-kulisse-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    h.state_mut().cad_run(CadCmd::Render);
    h.run_steps(3);
    h.get_by_label("Umgebung").click();
    h.run_steps(3);
    ask(&mut h).shot.transparent = true;
    h.run_steps(2);
    for (from, to, place) in [("Farbe oder Umgebung", "Tisch im Raum", Place::Table), ("Tisch im Raum", "Wiese", Place::Meadow)] {
        h.get_by_value(from).click();
        h.run_steps(3);
        h.get_by_label(to).click();
        h.run_steps(3);
        let s = &ask(&mut h).shot;
        assert_eq!((s.scene.place, s.transparent), (Some(place), false));
        wait(&mut h, &format!("kulisse-fenster-{place:?}"));
    }
    // Beim Drehteller steht der Himmel still, kreist die Kamera, zieht er vorbei.
    ask(&mut h).shot.scene.place = Some(Place::Table);
    let mut shot0 = ask(&mut h).shot.clone();
    let p = dir.join("a.png");
    let mut moved = |way| {
        let a = pixelflop::cad::assembly::FilmAsk { way, lit: true, format: pixelflop_core::io::flat::Format::Png, size: [96, 72], fps: 4, secs: 1.0, rays: 24, ..ask(&mut h).film.clone() };
        pixelflop::cad::assembly::film_write(model(&h).twin(), &a, &shot0, &p, "").unwrap();
        let l = pixelflop_core::anim::decode(&std::fs::read(&p).unwrap()).unwrap().layers;
        assert_eq!(l.len(), 4);
        let at = |i: usize, x: i32, y: i32| l[i].pixels.get(x, y)[1] as f32;
        (0..96).flat_map(|x| (0..8).map(move |y| (x, y))).map(|(x, y)| (at(0, x, y) - at(1, x, y)).abs()).sum::<f32>() / 768.0
    };
    let (still, round) = (moved(Ride::Turn), moved(Ride::Orbit));
    assert!(round > still * 3.0, "{still} {round}");
    ask(&mut h).page = pixelflop::cad::studio::Page::Film;
    for (way, at) in [(Ride::Turn, 0.0), (Ride::Turn, 0.2), (Ride::Orbit, 0.2), (Ride::Orbit, 0.6)] {
        (ask(&mut h).film.way, ask(&mut h).at) = (way, at);
        wait(&mut h, &format!("kulisse-film-{way:?}-{}", (at * 10.0) as i32));
    }
    ask(&mut h).page = pixelflop::cad::studio::Page::Around;
    // Eigenes Foto: Die Ecken des Bildes sind genau das Foto
    let file = dir.join("foto.png");
    let mut b = pixelflop_core::buffer::PixelBuf::new(64, 48);
    for y in 0..48 {
        for x in 0..64 {
            b.set(x, y, if y < 24 { [120, 170, 220, 255] } else { [90, 80, 70, 255] });
        }
    }
    std::fs::write(&file, pixelflop_core::io::flat::encode(&b, &Default::default(), &pixelflop_core::io::flat::ExportOptions { format: pixelflop_core::io::flat::Format::Png, ..Default::default() }).unwrap()).unwrap();
    ask(&mut h).shot.scene.place = None;
    ask(&mut h).shot.scene.photo = Some(file);
    wait(&mut h, "kulisse-fenster-foto");
    assert!(ask(&mut h).shot.scene.image.is_some());
    shot0 = pixelflop_cad::trace::Shot { w: 64, h: 48, rays: 4, ..ask(&mut h).shot.clone() };
    key(&mut h, Key::Escape);
    let n = h.state().docs.len();
    h.state_mut().cad_ask_done(CadAsk::Render(Box::new(RenderAsk::new(shot0))));
    calm(&mut h);
    let px = h.state().docs[n].doc.layers[0].pixels.get(1, 1);
    assert_eq!(px, [120, 170, 220, 255]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn extensions_bring_commands_and_parts() {
    let mut h = new_model(Theme::Dark);
    let code = pixelflop::ext::example();
    h.state_mut().help.code = code.into();
    h.state_mut().ext_from_editor();
    h.run_steps(3);
    shot(&mut h, "ext-install");
    h.get_by_label("Installieren").click();
    h.run_steps(5);
    assert!(h.state().dialog.is_none());
    h.state_mut().ext_manage();
    h.run_steps(3);
    shot(&mut h, "ext-manage");
    h.state_mut().dialog = None;
    // Der Baustein öffnet seinen Schritt mit den Angaben aus dem Kopf des Skripts.
    h.state_mut().cad_run(CadCmd::Brick);
    calm(&mut h);
    shot(&mut h, "ext-brick");
    h.state_mut().form_end(true);
    calm(&mut h);
    sound(&h);
    assert!(volume(&h) > 500.0);
    h.state_mut().ext_start(0);
    h.run_steps(3);
    shot(&mut h, "ext-run");
}

#[test]
fn drawing_sheet_from_start_to_file() {
    use pixelflop_cad::sheet::{Look, Sheet, What};
    let mut h = new_model(Theme::Dark);
    case(&mut h);
    let v = volume(&h);
    fn sheet(h: &H) -> &Sheet {
        let d = h.state().m().unwrap();
        let Mode::Sheet(e) = &d.mode else { panic!("kein Blatt") };
        d.design.model.sheets.iter().find(|s| s.id == e.id).unwrap()
    }
    fn paper(h: &H, p: [f64; 2]) -> Pos2 {
        let Mode::Sheet(e) = &h.state().m().unwrap().mode else { panic!("kein Blatt") };
        e.screen(p).unwrap()
    }
    let tap = |h: &mut H, p: [f64; 2]| {
        let q = paper(h, p);
        press(h, q, q);
    };
    h.state_mut().cad_run(CadCmd::Drawing);
    calm(&mut h);
    shot(&mut h, "sheet-new");
    assert_eq!(sheet(&h).views.len(), 4);
    h.state_mut().cad_run(CadCmd::SheetAuto);
    shot(&mut h, "sheet-auto");
    let n = sheet(&h).marks.len();
    assert!(n >= 3, "{n}");
    // Ein Maß von Hand: Unterkante der Vorderansicht
    let front = sheet(&h).views[0].id;
    let (k, _) = sheet(&h).map(front);
    let c = sheet(&h).place(front);
    key(&mut h, Key::D);
    tap(&mut h, [c[0] + 3.0, c[1] - 12.0 * k]);
    let q = paper(&h, [c[0] + 3.0, c[1] - 12.0 * k - 18.0]);
    h.event(Event::PointerMoved(q));
    shot(&mut h, "sheet-dim");
    press(&mut h, q, q);
    assert_eq!(sheet(&h).marks.len(), n + 1);
    assert!(matches!(sheet(&h).marks[n].what, What::Length { .. }));
    // Schnitt durch die Mitte der Draufsicht
    let top = sheet(&h).views[1].id;
    let (at, k) = (sheet(&h).place(top), sheet(&h).map(top).0);
    h.state_mut().cad_run(CadCmd::ViewCut);
    tap(&mut h, [at[0] - 45.0 * k, at[1]]);
    tap(&mut h, [at[0] + 45.0 * k, at[1]]);
    key(&mut h, Key::Enter);
    let to = [at[0], at[1] - 38.0];
    let q = paper(&h, to);
    h.event(Event::PointerMoved(q));
    shot(&mut h, "sheet-cut");
    press(&mut h, q, q);
    shot(&mut h, "sheet-section");
    assert!(matches!(sheet(&h).views[4].look, Look::Section { .. }));
    // Einzelheit an einer Ecke
    h.state_mut().cad_run(CadCmd::ViewZoom);
    tap(&mut h, [c[0] - 40.0 * k, c[1] + 12.0 * k]);
    tap(&mut h, [c[0] - 40.0 * k + 8.0, c[1] + 12.0 * k]);
    tap(&mut h, [370.0, 200.0]);
    assert!(matches!(sheet(&h).views[5].look, Look::Detail { .. }));
    // Text, Zeichen und Positionsnummer an der Vorderansicht
    for (i, t) in [CadCmd::SheetText, CadCmd::SheetRough, CadCmd::SheetWeld, CadCmd::SheetFrame, CadCmd::SheetDatum, CadCmd::SheetBalloon].into_iter().enumerate() {
        let n = sheet(&h).marks.len();
        h.state_mut().cad_run(t);
        let x = c[0] - 30.0 * k + i as f64 * 10.0 * k;
        tap(&mut h, [x, c[1] + 12.0 * k]);
        tap(&mut h, [x + 4.0, c[1] + 12.0 * k + 12.0 + (i % 3) as f64 * 9.0]);
        assert_eq!(sheet(&h).marks.len(), n + 1, "{t:?}");
        shot(&mut h, &format!("sheet-mark{i}"));
    }
    h.state_mut().cad_run(CadCmd::SheetTable);
    key(&mut h, Key::Escape);
    key(&mut h, Key::Escape);
    shot(&mut h, "sheet-full");
    // Ziehen verschiebt eine Ansicht, Entf löscht sie, Rückgängig holt sie wieder.
    let iso = sheet(&h).views[3].clone();
    let p = sheet(&h).place(iso.id);
    let (a, b) = (paper(&h, p), paper(&h, [p[0] + 12.0, p[1] + 6.0]));
    press(&mut h, a, b);
    assert!((sheet(&h).view(iso.id).unwrap().at[0] - iso.at[0] - 12.0).abs() < 1.5);
    key(&mut h, Key::Delete);
    assert!(sheet(&h).view(iso.id).is_none());
    h.state_mut().run(Cmd::Undo);
    h.run_steps(3);
    assert!(sheet(&h).view(iso.id).is_some());
    // Ausgabe
    let dir = std::env::temp_dir().join(format!("pixelflop-sheet-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let id = sheet(&h).id;
    for (ext, start) in [("pdf", &b"%PDF"[..]), ("svg", b"<svg"), ("dxf", b"0")] {
        let p = dir.join(format!("blatt.{ext}"));
        h.state_mut().sheet_save(id, &p, ext);
        let b = std::fs::read(&p).unwrap();
        assert!(b.len() > 2000 && b.trim_ascii_start().starts_with(start), "{ext}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
    h.state_mut().cad_run(CadCmd::Drawing);
    assert!(matches!(h.state().m().unwrap().mode, Mode::Idle));
    assert!((volume(&h) - v).abs() < 1e-6);
}

/// Ein Teil aus der Praxis: Flansch mit Bohrungen, Schnitt und Einzelheit.
#[test]
fn drawing_of_a_real_part() {
    use serde_json::json;
    let mut h = new_model(Theme::Dark);
    let m = h.state().m().unwrap().uid;
    let run = |h: &mut H, name: &str, v: serde_json::Value| match pixelflop::cad::tools::run(h.state_mut(), name, v) {
        Ok(pixelflop::mcp::Out::Json(v)) => v,
        x => panic!("{name}: {x:?}"),
    };
    for f in [
        json!({"type": "primitive", "shape": "box", "at": [0, 0, 0], "size": [90, 60, 12], "op": "new"}),
        json!({"type": "fillet", "edges": [{"at": [45, 30, 6]}, {"at": [-45, 30, 6]}, {"at": [45, -30, 6]}, {"at": [-45, -30, 6]}], "r": 10}),
        json!({"type": "primitive", "shape": "cylinder", "at": [0, 0, 12], "size": [40, 28, 0], "op": "join"}),
        json!({"type": "hole", "spots": {"on": {"plane": {"face": {"at": [0, 0, 40]}}, "at": [[0, 0]]}}, "d": 24}),
        json!({"type": "hole", "spots": {"on": {"plane": {"face": {"at": [33, 0, 12]}}, "at": [[33, 18], [-33, 18], [33, -18], [-33, -18]]}}, "d": 7, "depth": null, "kind": {"sink": {"d": 13, "angle": 90}}}),
        json!({"type": "chamfer", "edges": [{"at": [20, 0, 40]}], "a": 1.5}),
    ] {
        run(&mut h, "add_feature", json!({"model": m, "feature": f}));
    }
    let v = run(&mut h, "add_drawing", json!({"model": m, "setup": {"scale": "1:1", "fields": {"title": "Flansch", "number": "PF-0815", "company": "Musterwerk", "author": "M. Muster"}}}));
    let (id, top, front) = (v["drawing"].clone(), v["views"][1]["view"].clone(), v["views"][0]["view"].clone());
    let v = run(&mut h, "edit_drawing", json!({"model": m, "drawing": id, "table": true,
        "views": [{"section": top, "line": [[-52, 18], [0, 18], [0, 0], [52, 0]], "at": [100, 38]}, {"detail": front, "center": [20, 38], "radius": 6, "at": [380, 235], "scale": "2:1"}],
        "marks": [{"type": "roughness", "view": front, "on": [[-10, 40]], "at": [-22, 32], "values": {"text": "Ra 1,6"}}]}));
    assert!(v["marks"].as_array().unwrap().iter().all(|m| m.get("lost").is_none()));
    h.state_mut().cad_run(CadCmd::Drawing);
    shot(&mut h, "sheet-part");
    // Ändert sich das Teil, folgt die Zeichnung, und der Schnitt bleibt an seiner Stelle.
    let old = v["views"][4]["shows"]["section"]["line"].clone();
    let step = h.state().m().unwrap().design.model.steps[0].id;
    run(&mut h, "edit_step", json!({"model": m, "step": step, "changes": {"size": [100, 60, 12], "at": [5, 0, 0]}}));
    h.run_steps(3);
    let v = run(&mut h, "describe_drawing", json!({"model": m, "drawing": id}));
    assert_eq!((&v["views"][0]["min"][0], &v["views"][0]["max"][0]), (&json!(-45.0), &json!(55.0)), "{v}");
    assert_eq!((&old, &old[0]), (&v["views"][4]["shows"]["section"]["line"], &json!([-52.0, 18.0])));
}

/// Öffnet ein Fenster der Fertigung und wartet, bis es fertig gerechnet hat.
fn window(h: &mut H, c: CadCmd, name: &str) {
    h.state_mut().cad_run(c);
    for _ in 0..40 {
        h.run_steps(2);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    h.run_steps(4);
    shot(h, name);
}
#[test]
fn sheet_metal_works_by_clicking() {
    let mut h = new_model(Theme::Dark);
    // Winkel aus zwei Linien
    sketch_on(&mut h, pixelflop_cad::refs::PlaneRef::Xz, |s| {
        s.add_line([0.0, 0.0], [60.0, 0.0]);
        let b = *s.points.iter().find(|p| *p.1 == [60.0, 0.0]).unwrap().0;
        s.add_line(pixelflop_cad::sketch::At::Old(b), [60.0, 40.0]);
    });
    pick(&mut h, CadCmd::Metal, &[], "metal-strip");
    let b = h.state().m().unwrap().bounds();
    assert!((b.size()[0] - 60.0).abs() < 1.6 && (b.size()[2] - 40.0).abs() < 1.6, "{b:?}");
    // Lasche an der freien Kante links oben
    let v = volume(&h);
    let e = {
        let st = h.state().m().unwrap().design.state();
        let s = &st.bodies[0].solid;
        let x = b.min[0];
        let i = (0..s.edges().len()).filter(|i| s.edge_pts(&s.edges()[*i]).iter().all(|p| (p[0] - x).abs() < 1e-6)).max_by(|a, b| {
            let g = |i: usize| s.edge_pts(&s.edges()[i]).iter().map(|p| p[2]).fold(f64::INFINITY, f64::min) + (s.edge_pts(&s.edges()[i])[0][1] - s.edge_pts(&s.edges()[i])[1][1]).abs();
            g(*a).total_cmp(&g(*b))
        });
        (Pick::Edge(st.bodies[0].id, i.unwrap()), s.edge_pts(&s.edges()[i.unwrap()])[0])
    };
    h.state_mut().mm().unwrap().sel = vec![e];
    pick(&mut h, CadCmd::Flange, &[], "metal-flange");
    assert!(volume(&h) > v + 500.0);
    window(&mut h, CadCmd::FlatOut, "metal-flat");
    assert!(h.query_by_label_contains("Schnittlänge").is_some());
    key(&mut h, Key::Escape);
    let n = h.state().m().unwrap().design.state().bodies.len();
    let st = h.state().m().unwrap().design.state();
    let f = pixelflop_cad::metal::main_face(&st.bodies[0].solid).unwrap();
    let p = st.bodies[0].solid.face_point(f).unwrap().0;
    h.state_mut().mm().unwrap().sel = vec![(Pick::Face(st.bodies[0].id, f), p)];
    pick(&mut h, CadCmd::Unfold, &[], "metal-unfold");
    assert_eq!(h.state().m().unwrap().design.state().bodies.len(), n + 1);
}
#[test]
fn frames_pipes_and_cut_list_work_by_clicking() {
    let mut h = new_model(Theme::Light);
    sketch_of(&mut h, 0.0, |s| _ = s.add_rect([-300.0, -200.0], [300.0, 200.0]));
    pick(&mut h, CadCmd::Frame, &[], "metal-frame");
    assert_eq!(h.state().m().unwrap().design.state().members.len(), 4);
    sketch_on(&mut h, pixelflop_cad::refs::PlaneRef::Xz, |s| {
        s.add_line([-300.0, 40.0], [-300.0, 300.0]);
        let b = *s.points.iter().find(|p| *p.1 == [-300.0, 300.0]).unwrap().0;
        s.add_line(pixelflop_cad::sketch::At::Old(b), [200.0, 300.0]);
    });
    pick(&mut h, CadCmd::Route, &[], "metal-route");
    window(&mut h, CadCmd::CutList, "metal-cutlist");
    assert!(h.query_by_label_contains("Auf Stangen").is_some());
}
#[test]
fn nesting_and_welds_work_by_clicking() {
    use serde_json::json;
    let plate = |x: f64, w: f64, d: f64| boxed([x, 0.0, 0.0], [w, d, 4.0]);
    let mut h = scene(json!([plate(0.0, 180.0, 90.0), plate(200.0, 120.0, 200.0), plate(400.0, 60.0, 160.0), plate(500.0, 60.0, 160.0), boxed([-300.0, 0.0, 0.0], [50.0; 3])]));
    h.state_mut().set.shop.stock.size = [400.0, 250.0];
    window(&mut h, CadCmd::Nest, "metal-nest");
    assert!(h.query_by_label_contains("Platte 1 von").is_some());
    let mut h = scene(json!([boxed([0.0; 3], [80.0, 60.0, 6.0]), boxed([0.0, 0.0, 6.0], [80.0, 6.0, 40.0])]));
    let st = h.state().m().unwrap().design.state();
    let s = &st.bodies[1].solid;
    let i = (0..s.edges().len()).find(|i| s.edge_pts(&s.edges()[*i]).iter().all(|p| (p[2] - 6.0).abs() < 1e-6 && p[1] < 0.0)).unwrap();
    h.state_mut().mm().unwrap().sel = vec![(Pick::Edge(st.bodies[1].id, i), [0.0, -3.0, 6.0])];
    pick(&mut h, CadCmd::Weld, &[], "metal-weld");
    assert_eq!(h.state().m().unwrap().design.state().welds.len(), 1);
}
/// Ziehen mit der Maus ohne Klickpause.
fn drag(h: &mut H, a: Pos2, b: Pos2) {
    press(h, a, b);
    calm(h);
}
fn form(h: &H) -> &pixelflop::cad::form::Form {
    let Mode::Form(f) = &h.state().m().unwrap().mode else { panic!("kein Schritt offen") };
    f
}
#[test]
fn surfaces_work_by_clicking() {
    use pixelflop_cad::refs::PlaneRef;
    let area = |h: &H| h.state().m().unwrap().design.state().bodies.iter().map(|b| b.solid.mass().area).sum::<f64>();
    let mut h = new_model(Theme::Dark);
    // Rohr aus einem Kreis, Deckel mit Wölbung, Boden, vernähen
    sketch_of(&mut h, 0.0, |s| _ = s.add_circle([0.0, 0.0], 20.0));
    pick(&mut h, CadCmd::SkinPull, &[], "skin-pull");
    assert!(h.state().m().unwrap().design.state().bodies[0].solid.is_open());
    h.state_mut().cad_run(CadCmd::SkinFill);
    h.run_steps(3);
    h.get_by_label("Kanten").click();
    h.run_steps(3);
    let s2 = 200f64.sqrt();
    click(&mut h, [s2, -s2, 20.0]);
    calm(&mut h);
    let Mode::Form(f) = &mut h.state_mut().mm().unwrap().mode else { panic!() };
    let Kind::SkinFill { rise, edges, .. } = &mut f.kind else { panic!() };
    assert_eq!(edges.len(), 1);
    *rise = 8.0.into();
    f.stale = true;
    calm(&mut h);
    shot(&mut h, "skin-fill");
    key(&mut h, Key::Enter);
    let sk = h.state().m().unwrap().design.model.steps[0].id;
    add(&mut h, serde_json::json!([{"type": "skin_fill", "sketch": sk}]));
    assert_eq!(h.state().m().unwrap().design.state().bodies.len(), 3);
    pick(&mut h, CadCmd::SkinStitch, &[], "skin-stitch");
    assert_eq!(h.state().m().unwrap().design.state().bodies.len(), 1);
    assert!(volume(&h) > 25_000.0);
    // Fläche abnehmen, an einem Körper stutzen, verdicken
    let mut h = new_model(Theme::Light);
    sketch_on(&mut h, PlaneRef::Xz, |s| {
        s.add_arc3([-30.0, 0.0], [30.0, 0.0], [0.0, 14.0]).unwrap();
    });
    pick(&mut h, CadCmd::SkinPull, &[], "");
    let a = area(&h);
    h.state_mut().cad_run(CadCmd::SkinTrim);
    h.run_steps(3);
    click(&mut h, [0.0, -10.0, 14.0]);
    assert_eq!(form(&h).part, pixelflop::cad::form::Part::Plane);
    view::feed(h.state_mut().mm().unwrap(), Pick::Plane(PlaneRef::Yz));
    calm(&mut h);
    shot(&mut h, "skin-trim");
    key(&mut h, Key::Enter);
    sound(&h);
    assert!((area(&h) - a / 2.0).abs() < 0.01 * a, "{} {a}", area(&h));
    let mut h = new_model(Theme::Light);
    sketch_on(&mut h, PlaneRef::Xz, |s| {
        s.add_arc3([-30.0, 0.0], [30.0, 0.0], [0.0, 14.0]).unwrap();
    });
    pick(&mut h, CadCmd::SkinPull, &[], "");
    pick(&mut h, CadCmd::SkinThick, &[], "skin-thick");
    assert!(volume(&h) > 2000.0);
}
#[test]
fn free_forms_work_by_dragging() {
    use pixelflop::cad::free::{Act, Job, Level};
    let mut h = new_model(Theme::Dark);
    h.state_mut().cad_run(CadCmd::FreeForm);
    calm(&mut h);
    h.state_mut().cad_run(CadCmd::Fit);
    calm(&mut h);
    shot(&mut h, "free-start");
    let v = volume(&h);
    // Deckfläche wählen und am blauen Pfeil ziehen
    click(&mut h, [10.0, -10.0, 20.0]);
    assert_eq!(form(&h).free.grip.faces.len(), 1);
    let q = at(&h, [10.0, -10.0, 20.0]);
    let up = (at(&h, [10.0, -10.0, 30.0]) - q).normalized();
    drag(&mut h, q + up * 30.0, q + up * 130.0);
    assert!(volume(&h) > v * 1.05, "{} {v}", volume(&h));
    shot(&mut h, "free-pull");
    // Rückgängig nimmt genau diesen Zug zurück
    h.state_mut().run(Cmd::Undo);
    calm(&mut h);
    assert!((volume(&h) - v).abs() < 1e-6 && matches!(h.state().m().unwrap().mode, Mode::Form(_)));
    h.state_mut().run(Cmd::Redo);
    calm(&mut h);
    let n = |h: &H| if let Kind::Cage { cage, .. } = &form(h).kind { cage.faces.len() } else { 0 };
    assert_eq!(n(&h), 24);
    h.get_by_label("Herausziehen").click();
    calm(&mut h);
    assert_eq!(n(&h), 28);
    h.get_by_label("Einrücken").click();
    calm(&mut h);
    assert_eq!(n(&h), 32);
    sound(&h);
    // Größe und Drehen über die Griffe
    for (a, name) in [(Act::Size, "free-size"), (Act::Turn, "free-turn")] {
        let Mode::Form(f) = &mut h.state_mut().mm().unwrap().mode else { panic!() };
        f.free.act = a;
        let Kind::Cage { cage, .. } = &f.kind else { panic!() };
        let (o, was) = (cage.pivot(&f.free.grip).unwrap().0, cage.clone());
        h.run_steps(3);
        let c = at(&h, o);
        let from = if a == Act::Size { c } else {
            let eye = h.state().m().unwrap().cam.span / f64::from(h.state().ui.canvas.unwrap().height()) * 62.0;
            at(&h, [o[0] + eye * 0.8, o[1] - eye * 0.6, o[2]])
        };
        drag(&mut h, from, from + vec2(60.0, -30.0));
        let Kind::Cage { cage, .. } = &form(&h).kind else { panic!() };
        assert!(*cage != was, "{a:?}");
        shot(&mut h, name);
    }
    sound(&h);
    // Kante doppelt anklicken nimmt den Zug, Escape löst nur die Auswahl
    let Mode::Form(f) = &mut h.state_mut().mm().unwrap().mode else { panic!() };
    (f.free.level, f.free.act) = (Level::Edge, Act::Move);
    f.free.grip = pixelflop_cad::cage::Grip::default();
    h.run_steps(3);
    click(&mut h, [-20.0, -20.0, 10.0]);
    assert_eq!(form(&h).free.grip.edges.len(), 1);
    let Mode::Form(f) = &mut h.state_mut().mm().unwrap().mode else { panic!() };
    pixelflop::cad::free::run(f, Job::Slice);
    calm(&mut h);
    assert!(n(&h) > 32);
    key(&mut h, Key::Escape);
    assert!(form(&h).free.grip.is_empty());
    key(&mut h, Key::Escape);
    assert!(matches!(h.state().m().unwrap().mode, Mode::Form(_)), "Escape verwirft keine Arbeit");
    key(&mut h, Key::Enter);
    calm(&mut h);
    sound(&h);
    assert!(matches!(h.state().m().unwrap().mode, Mode::Idle));
    shot(&mut h, "free-done");
}
#[test]
fn clay_works_by_brushing() {
    use serde_json::json;
    let mut h = scene(json!([{"type": "primitive", "shape": "sphere", "size": [50, 0, 0]}]));
    let v = volume(&h);
    h.state_mut().cad_run(CadCmd::Sculpt);
    calm(&mut h);
    let b = h.state().m().unwrap().bounds();
    let c = b.center();
    let on = |x: f64, y: f64| { let d: f64 = 25.0f64.powi(2) - x * x - y * y; [c[0] + x, c[1] + y, c[2] + d.sqrt()] };
    let cam = h.state().m().unwrap().cam;
    let (a, e) = (at(&h, on(-10.0, -8.0)), at(&h, on(10.0, -8.0)));
    drag(&mut h, a, e);
    let s = |h: &H| if let Kind::Clay { strokes, .. } = &form(h).kind { strokes.clone() } else { vec![] };
    assert!(s(&h).len() == 1 && s(&h)[0].p.len() > 4, "{:?}", s(&h));
    assert!(volume(&h) > v + 20.0);
    assert_eq!(h.state().m().unwrap().cam, cam, "Ein Strich dreht die Ansicht nicht");
    shot(&mut h, "clay-pull");
    h.get_by_label("Greifen").click();
    h.run_steps(2);
    let q = at(&h, on(0.0, 0.0));
    drag(&mut h, q, q + vec2(0.0, -70.0));
    h.get_by_label("Glätten").click();
    h.run_steps(2);
    let q = at(&h, on(0.0, -10.0));
    drag(&mut h, q, q + vec2(20.0, 0.0));
    assert_eq!(s(&h).len(), 3);
    shot(&mut h, "clay-grab");
    h.state_mut().run(Cmd::Undo);
    calm(&mut h);
    assert_eq!(s(&h).len(), 2);
    key(&mut h, Key::Enter);
    calm(&mut h);
    sound(&h);
    assert!(matches!(h.state().m().unwrap().mode, Mode::Idle));
}
/// Der Umschalter sitzt in jedem Bereich an derselben Stelle, auch im schmalsten Fenster.
#[test]
fn area_switch_stays_in_place() {
    let mut h = new_model(Theme::Dark);
    let names = ["Zur Bildbearbeitung", "Zu den Fotos", "Zum 3D-Bereich"];
    for w in [1440.0, 900.0] {
        h.set_size(vec2(w, 700.0));
        h.run_steps(4);
        let mut seen = vec![];
        for (n, name) in [("Zu den Fotos", "switch-fotos"), ("Zum 3D-Bereich", "switch-3d")] {
            h.get_by_label(n).click();
            calm(&mut h);
            h.run_steps(4);
            let r = names.map(|n| h.get_by_label(n).rect());
            assert!(r[0].max.x <= r[1].min.x + 0.5 && r[1].max.x <= r[2].min.x + 0.5 && r[2].max.x < w - 90.0, "{r:?}");
            assert_eq!(h.state().m().is_some(), n == "Zum 3D-Bereich");
            seen.push(r);
            shot(&mut h, &format!("{name}-{w}"));
        }
        assert_eq!(seen[0], seen[1]);
    }
}
/// Wartet auf eine Rechnung im Hintergrund.
fn worked(h: &mut H) {
    for _ in 0..12_000 {
        h.step();
        if model(h).bench.as_ref().is_none_or(|b| !b.busy()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    h.run_steps(4);
    calm(h);
}
fn press_text(h: &mut H, s: &str) {
    let r = h.get_by_label(s).rect().center();
    press(h, r, r);
}
fn face_up(h: &H, z: f64) -> (Pick, V3) {
    let st = model(h).design.state();
    let s = &st.bodies[0].solid;
    let f = (0..s.faces.len() as u32).find(|f| s.face_point(*f).is_some_and(|(p, n)| (p[2] - z).abs() < 1e-6 && n[2].abs() > 0.9)).unwrap();
    (Pick::Face(st.bodies[0].id, f), s.face_point(f).unwrap().0)
}
fn pocketed() -> H {
    use serde_json::json;
    let cut = |at: [f64; 3], size: [f64; 3]| json!({"type": "primitive", "shape": "box", "at": at, "size": size, "op": "cut"});
    scene(json!([boxed([0.0; 3], [80.0, 50.0, 12.0]), cut([-15.0, 0.0, 5.0], [36.0, 30.0, 20.0]), cut([25.0, 8.0, 5.0], [16.0, 16.0, 20.0])]))
}
#[test]
fn milling_shows_paths_and_removal() {
    let mut h = pocketed();
    h.state_mut().cad_run(CadCmd::Mill);
    calm(&mut h);
    press_text(&mut h, "Vorschlag");
    worked(&mut h);
    let b = model(&h).bench.as_ref().unwrap();
    let Some(pixelflop::cad::bench::Out::Mill(m)) = b.result() else { panic!("keine Bahnen") };
    assert!(m.plan.paths.len() >= 3, "{}", m.plan.paths.len());
    assert!(b.drawn().is_some_and(|d| !d.items.is_empty() && d.lines.len() > 100));
    shot(&mut h, "work-mill");
    h.state_mut().mm().unwrap().bench.as_mut().unwrap().upto = 0.4;
    worked(&mut h);
    shot(&mut h, "work-mill-half");
    // Ein geändertes Modell wirft das Ergebnis weg.
    let old = model(&h).design.model.works.clone();
    assert_eq!(old.mill.ops.len(), 6);
    h.state_mut().cad_run(CadCmd::Mill);
    assert!(model(&h).bench.is_none());
}
#[test]
fn slicing_shows_layers() {
    let mut h = pocketed();
    h.state_mut().cad_run(CadCmd::Slice);
    calm(&mut h);
    shot(&mut h, "work-slice-start");
    press_text(&mut h, "Jetzt berechnen");
    worked(&mut h);
    let b = model(&h).bench.as_ref().unwrap();
    let Some(pixelflop::cad::bench::Out::Print(j)) = b.result() else { panic!("keine Schichten") };
    assert!((55..=65).contains(&j.job.layers.len()), "{}", j.job.layers.len());
    let b = h.state_mut().mm().unwrap().bench.as_mut().unwrap();
    b.layer = 50;
    b.redraw();
    calm(&mut h);
    shot(&mut h, "work-slice");
}
#[test]
fn studies_color_the_part() {
    use pixelflop_cad::fem;
    let mut h = pocketed();
    h.state_mut().cad_run(CadCmd::Stress);
    calm(&mut h);
    let st = model(&h).design.state();
    let s = st.bodies[0].solid.clone();
    let side = |x: f64| (0..s.faces.len() as u32).find(|f| s.face_point(*f).is_some_and(|(p, n)| (p[0] - x).abs() < 1e-6 && n[0].abs() > 0.9)).unwrap();
    let id = st.bodies[0].id;
    h.state_mut().mm().unwrap().sel = vec![(Pick::Face(id, side(-40.0)), [0.0; 3])];
    h.run_steps(3);
    press_text(&mut h, "Gewählte Flächen halten");
    h.state_mut().mm().unwrap().sel = vec![(Pick::Face(id, side(40.0)), [0.0; 3])];
    h.run_steps(3);
    press_text(&mut h, "Gewählte Flächen belasten");
    let w = &model(&h).design.model.works.study;
    assert_eq!((w.holds.len(), w.loads.len()), (1, 1));
    assert_eq!(w.loads[0].push, fem::Push::Force([-100.0, 0.0, 0.0]));
    h.state_mut().mm().unwrap().design.edit("Last", |m| m.works.study.loads[0].push = fem::Push::Force([0.0, 0.0, -300.0]));
    h.state_mut().mm().unwrap().touch();
    shot(&mut h, "work-load-start");
    press_text(&mut h, "Jetzt berechnen");
    worked(&mut h);
    let Some(pixelflop::cad::bench::Out::Study(r)) = model(&h).bench.as_ref().unwrap().result() else { panic!("kein Ergebnis") };
    assert!(r.stress > 0.1 && r.most > 0.0 && r.safety > 1.0, "{} {}", r.stress, r.most);
    shot(&mut h, "work-load");
    h.state_mut().cad_run(CadCmd::Lighten);
    h.state_mut().mm().unwrap().design.edit("Fein", |m| m.works.study.cells = 4000);
    h.state_mut().mm().unwrap().touch();
    calm(&mut h);
    press_text(&mut h, "Jetzt berechnen");
    worked(&mut h);
    shot(&mut h, "work-lean");
    h.get_by_label("Als neuen Körper übernehmen").scroll_to_me();
    h.run_steps(20);
    press_text(&mut h, "Als neuen Körper übernehmen");
    calm(&mut h);
    let d = model(&h);
    assert_eq!(d.design.state().bodies.len(), 2);
    assert!(d.hidden(id) && d.bench.is_none());
}
#[test]
fn heat_starts_from_faces() {
    let mut h = pocketed();
    h.state_mut().cad_run(CadCmd::Warm);
    calm(&mut h);
    let f = face_up(&h, 0.0);
    h.state_mut().mm().unwrap().sel = vec![f];
    h.run_steps(3);
    press_text(&mut h, "Gewählte Flächen erwärmen");
    press_text(&mut h, "Luft rundum");
    shot(&mut h, "work-warm-start");
    press_text(&mut h, "Jetzt berechnen");
    worked(&mut h);
    let Some(pixelflop::cad::bench::Out::Study(r)) = model(&h).bench.as_ref().unwrap().result() else { panic!("kein Ergebnis") };
    assert!(r.range[1] <= 60.5 && r.range[0] > 19.0 && r.range[0] < 60.0, "{:?}", r.range);
    shot(&mut h, "work-heat");
}
#[test]
fn laser_cuts_parts_and_sketches() {
    use serde_json::json;
    let plate = |x: f64, w: f64, d: f64| boxed([x, 0.0, 0.0], [w, d, 4.0]);
    let mut h = scene(json!([plate(0.0, 180.0, 90.0), plate(200.0, 120.0, 200.0), plate(400.0, 60.0, 160.0)]));
    h.state_mut().set.shop.stock.size = [400.0, 250.0];
    window(&mut h, CadCmd::Laser, "work-laser");
    assert!(h.query_by_label_contains("Schnitte: 3").is_some());
}

/// Jeder Werkstoff sieht in der Zeichenansicht anders aus, und die Durchsicht wächst mit dem Regler.
#[test]
fn materials_show_in_the_drawing() {
    use pixelflop_cad::model::MATERIALS;
    use pixelflop_cad::view::render;
    use serde_json::json;
    let mut steps = vec![];
    for i in 0..MATERIALS.len() {
        let (x, y) = ((i % 6) as f64 * 34.0, (i / 6) as f64 * -40.0);
        steps.push(boxed([x, y, 0.0], [24.0, 24.0, 6.0]));
        steps.push(json!({"type": "primitive", "shape": "cylinder", "at": [x, y, 6.0], "size": [18, 18, 14], "op": "join"}));
    }
    let mut h = scene(json!(steps));
    let ids: Vec<_> = h.state().m().unwrap().design.state().bodies.iter().map(|b| b.id).collect();
    assert_eq!(ids.len(), MATERIALS.len());
    let d = h.state_mut().mm().unwrap();
    d.design.edit("x", |m| ids.iter().enumerate().for_each(|(i, b)| m.look_mut(*b).dress(i)));
    d.touch();
    shot(&mut h, "cad-werkstoffe");
    let k = pixelflop::theme::tk();
    let mean = |h: &mut H, b: usize| {
        let d = h.state_mut().mm().unwrap();
        let mut s = view::scene(d, &d.design.state(), &k, true);
        s.items = vec![s.items[b].clone()];
        s.lines.clear();
        let mut c = d.cam;
        c.fit(&s.items[0].solid.bounds(), 1.0);
        let p = render(&s, &c, 160, 160, 1).rgba;
        (0..4).map(|i| p.iter().skip(i).step_by(4).map(|v| *v as f64).sum::<f64>() / 25_600.0).collect::<Vec<_>>()
    };
    let all: Vec<_> = (0..MATERIALS.len()).map(|i| mean(&mut h, i)).collect();
    for (a, b) in [(0, 8), (8, 9), (9, 10), (10, 11), (8, 12), (0, 13), (0, 6), (0, 1), (13, 14), (15, 16), (16, 17)] {
        let far: f64 = all[a].iter().zip(&all[b]).map(|(a, b)| (a - b).abs()).sum();
        assert!(far > 4.0, "{} und {} sehen gleich aus: {far:.1}", MATERIALS[a].0, MATERIALS[b].0);
    }
    // Stufenlos: Jeder Schritt am Regler lässt mehr hindurch.
    let mut last = f64::MAX;
    for p in 0..=10 {
        let d = h.state_mut().mm().unwrap();
        d.design.edit("x", |m| m.look_mut(ids[0]).clear = Some(p as f32 / 10.0));
        d.touch();
        let a = mean(&mut h, 0)[3];
        assert!(a < last - 2.0, "{p}: {a} nach {last}");
        last = a;
    }
    // Der Haken allein ändert schon das Bild.
    let was = mean(&mut h, 2);
    let d = h.state_mut().mm().unwrap();
    d.design.edit("x", |m| m.look_mut(ids[2]).metal = Some(true));
    d.touch();
    let now = mean(&mut h, 2);
    assert!(was.iter().zip(&now).map(|(a, b)| (a - b).abs()).sum::<f64>() > 4.0);
    // Auch Metall lässt sich stufenlos durchsichtig machen.
    let mut last = f64::MAX;
    for p in 0..=10 {
        let d = h.state_mut().mm().unwrap();
        d.design.edit("x", |m| m.look_mut(ids[2]).clear = Some(p as f32 / 10.0));
        d.touch();
        let a = mean(&mut h, 2)[3];
        assert!(a < last - 2.0, "Metall {p}: {a} nach {last}");
        last = a;
        if p == 6 {
            shot(&mut h, "cad-metall-durchsichtig");
        }
    }
}

fn rooms(h: &mut H) {
    sketch_of(h, 0.0, |s| {
        s.add_rect([0.0, 0.0], [7000.0, 5000.0]);
        s.add_line([4000.0, 0.0], [4000.0, 5000.0]);
    });
    h.state_mut().cad_run(CadCmd::Wall);
    calm(h);
    shot(h, "cad-waende");
    key(h, Key::Enter);
    calm(h);
    sound(h);
}
#[test]
fn a_house_from_sketch_to_floor_plan() {
    use pixelflop_cad::house::Sign;
    use pixelflop_cad::sheet::Look;
    let mut h = new_model(Theme::Dark);
    rooms(&mut h);
    let v = volume(&h);
    pick(&mut h, CadCmd::Door, &[[1500.0, -120.0, 1200.0]], "cad-tuer");
    assert!(volume(&h) < v);
    pick(&mut h, CadCmd::Window, &[[5500.0, -120.0, 1500.0]], "cad-fenster");
    let d = h.state().m().unwrap();
    assert_eq!(d.bodies().iter().map(|b| d.body_name(b.0)).collect::<Vec<_>>().len(), 6);
    let signs = &d.design.state().signs;
    assert_eq!(signs.iter().filter(|s| matches!(s, Sign::Door { .. })).count(), 1);
    assert_eq!(signs.iter().filter(|s| matches!(s, Sign::Room { .. })).count(), 2);
    h.state_mut().cad_run(CadCmd::Home);
    calm(&mut h);
    shot(&mut h, "cad-haus");
    h.state_mut().cad_run(CadCmd::FloorPlan);
    calm(&mut h);
    shot(&mut h, "cad-grundriss");
    let d = h.state().m().unwrap();
    let s = d.sheet().unwrap();
    assert!(matches!(s.views[..], [ref v] if matches!(v.look, Look::Plan { h } if h == 1000.0)));
    assert!(s.marks.len() >= 2, "{}", s.marks.len());
    let id = s.id;
    let svg = String::from_utf8(pixelflop::cad::tools::encode(d, "svg", &[], Some(id)).unwrap()).unwrap();
    assert!(svg.contains("m²"));
}

#[test]
fn clouds_boards_and_robots() {
    use serde_json::json;
    let dir = std::env::temp_dir().join(format!("pixelflop-cad-in-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let open = |h: &mut H, name: &str, data: &[u8]| {
        std::fs::write(dir.join(name), data).unwrap();
        pixelflop::cad::tools::run(h.state_mut(), "open_model", json!({"path": dir.join(name)})).map_err(|e| e.to_string()).unwrap();
        calm(h);
    };
    // Eine Kugel aus 20 000 Messpunkten, in Metern gemessen
    let mut xyz = String::new();
    for i in 0..20_000 {
        let z = 1.0 - (2 * i + 1) as f64 / 20_000.0;
        let (r, a) = ((1.0 - z * z).sqrt(), i as f64 * 2.399_963);
        xyz += &format!("{} {} {}\n", 0.02 * r * a.cos(), 0.02 * r * a.sin(), 0.02 * z);
    }
    let mut h = new_model(Theme::Dark);
    let t0 = std::time::Instant::now();
    open(&mut h, "kugel.xyz", xyz.as_bytes());
    eprintln!("Wolke: {:?}", t0.elapsed());
    let want = 4.0 / 3.0 * std::f64::consts::PI * 8000.0;
    assert!((volume(&h) - want).abs() < want * 0.03, "{} {want}", volume(&h));
    let id = h.state().m().unwrap().design.model.steps[0].id;
    h.state_mut().form_edit(id);
    calm(&mut h);
    shot(&mut h, "cad-wolke");
    key(&mut h, Key::Escape);
    calm(&mut h);

    let pcb = r#"(kicad_pcb (version 20240108) (general (thickness 1.6))
  (gr_rect (start 100 100) (end 160 140) (layer "Edge.Cuts"))
  (footprint "Package_SO:SOIC-8" (layer "F.Cu") (at 115 115) (property "Reference" "U1") (fp_rect (start -2 -2.5) (end 2 2.5) (layer "F.Fab")) (pad "1" smd rect (at -2.7 0) (size 1.5 0.6) (layers "F.Cu")))
  (footprint "Capacitor_THT:CP_Radial" (layer "F.Cu") (at 140 120 90) (property "Reference" "C1") (fp_circle (center 0 0) (end 4 0) (layer "F.Fab")) (pad "1" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (layers "*.Cu")))
)"#;
    open(&mut h, "lampe.kicad_pcb", pcb.as_bytes());
    shot(&mut h, "cad-platine");
    assert_eq!(h.state().m().unwrap().bodies().len(), 3);
    h.get_by_label("U1");

    let h = hinge();
    let z = pixelflop::cad::tools::encode(h.state().m().unwrap(), "zip", &[], None).unwrap();
    assert_eq!(&z[..2], b"PK");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn ribbon_holds_everything_the_menu_had() {
    let mut h = scene(serde_json::json!([boxed([0.0, 0.0, 0.0], [30.0, 20.0, 10.0])]));
    // Oben stehen nur noch Datei, Bearbeiten und Hilfe.
    for n in ["Skizze", "Erstellen", "Ändern", "Muster", "Konstruktion", "Berechnen", "Zeichnung"] {
        assert!(h.query_by(|x| x.label().as_deref() == Some(n) && x.role() == accesskit::Role::Button).is_none(), "{n}");
    }
    // Jeder Befehl steht in einem Reiter, die zum Zeichnen in den Leisten von Skizze und Blatt.
    h.state_mut().set.simple = false;
    let mut seen = std::collections::HashSet::new();
    let look = |h: &mut H, seen: &mut std::collections::HashSet<String>, tab: &str| {
        h.get_by_role_and_label(accesskit::Role::Tab, tab).click();
        h.run_steps(4);
        let groups: Vec<String> = h.query_all_by(|x| x.role() == accesskit::Role::Button && x.label().is_some_and(|l| l.ends_with(" …"))).filter_map(|x| x.accesskit_node().label()).collect();
        for g in groups {
            h.get_by_role_and_label(accesskit::Role::Button, &g).click();
            h.run_steps(4);
            seen.extend(h.query_all_by(|x| x.role() == accesskit::Role::Button).filter_map(|x| x.accesskit_node().label()));
            key(h, Key::Escape);
        }
    };
    let tabs = ["Modell", "Freiform", "Bauteile", "Metallbau", "Gebäude", "Baugruppe", "Prüfen", "Fertigen und Ausgeben", "Einfügen", "Ansicht"];
    tabs.iter().for_each(|n| look(&mut h, &mut seen, n));
    shot(&mut h, "cad-reiter-ansicht");
    let missing: Vec<_> = CadCmd::ALL.iter().filter(|c| !c.draws() && !c.paper() && !seen.contains(c.name())).collect();
    assert!(missing.is_empty(), "{missing:?}");
    for c in [Cmd::ZoomIn, Cmd::ZoomOut, Cmd::HidePanels, Cmd::Fullscreen] {
        assert!(seen.iter().any(|s| s.starts_with(&c.name())), "{c:?}");
    }
    // Das Theme lässt sich im Reiter „Ansicht“ wechseln.
    h.get_by_label("Theme: Dark").click();
    h.run_steps(4);
    h.get_by_role_and_label(accesskit::Role::Button, "Light").click();
    h.run_steps(4);
    assert!(h.state().set.theme == Theme::Light);
    // Beim Skizzieren bleiben die anderen Reiter erreichbar, der eigene steht vorn.
    h.state_mut().set_theme(Theme::Dark);
    h.state_mut().cad_run(CadCmd::Sketch);
    if let Mode::Place = h.state().m().unwrap().mode {
        h.state_mut().sketch_new(pixelflop_cad::refs::PlaneRef::Xy);
    }
    h.run_steps(6);
    let on = |h: &H, n: &str| h.get_by_role_and_label(accesskit::Role::Tab, n).accesskit_node().toggled() == Some(accesskit::Toggled::True);
    assert!(on(&h, "Skizze zeichnen") && !on(&h, "Ansicht"));
    shot(&mut h, "cad-reiter-skizze");
    look(&mut h, &mut seen, "Ansicht");
    assert!(on(&h, "Ansicht") && !on(&h, "Skizze zeichnen"));
    assert!(matches!(h.state().m().unwrap().mode, Mode::Sketch(_)));
    look(&mut h, &mut seen, "Skizze zeichnen");
    let missing: Vec<_> = CadCmd::ALL.iter().filter(|c| c.draws() && !seen.contains(c.name())).collect();
    assert!(missing.is_empty(), "{missing:?}");
}

#[test]
fn a_section_becomes_a_sketch() {
    use pixelflop_cad::sketch::Shape as Sk;
    let mut h = scene(serde_json::json!([boxed([0.0, 0.0, 0.0], [60.0, 40.0, 20.0])]));
    {
        let d = h.state_mut().mm().unwrap();
        d.design.add("", serde_json::from_value(serde_json::json!({"type": "hole", "spots": {"on": {"plane": {"face": {"at": [0, 0, 20]}}, "at": [[10, 5]]}}, "d": 12, "depth": null})).unwrap()).unwrap();
        d.design.add("", serde_json::from_value(serde_json::json!({"type": "fillet", "edges": [{"at": [30, 20, 10]}, {"at": [-30, -20, 10]}], "r": 6})).unwrap()).unwrap();
    }
    h.state_mut().mm().unwrap().touch();
    calm(&mut h);
    // Ohne gewählte Ebene erscheint erst der Schieber des Schnitts.
    h.state_mut().cad_run(CadCmd::CutSketch);
    calm(&mut h);
    shot(&mut h, "cad-schnitt-skizze");
    assert_eq!(h.state().m().unwrap().section.unwrap().axis, 2);
    h.state_mut().mm().unwrap().section.as_mut().unwrap().at = 7.0;
    h.run_steps(2);
    h.get_by_role_and_label(accesskit::Role::Button, "Skizze").click();
    calm(&mut h);
    let d = h.state().m().unwrap();
    assert!(d.section.is_none());
    let Mode::Sketch(s) = &d.mode else { panic!() };
    assert!((s.frame.o[2] - 7.0).abs() < 1e-9);
    let n = |f: fn(&Sk) -> bool| s.sk.curves.values().filter(|c| f(&c.shape)).count();
    assert_eq!([n(|s| matches!(s, Sk::Line { .. })), n(|s| matches!(s, Sk::Arc { .. })), n(|s| matches!(s, Sk::Circle { r, .. } if (r - 6.0).abs() < 0.02))], [4, 2, 1]);
    shot(&mut h, "cad-schnitt-skizze2");
    h.state_mut().sketch_done(true);
    h.run_steps(3);
    assert!(matches!(h.state().m().unwrap().design.model.steps.last().unwrap().kind, Kind::Sketch { .. }));
    // Eine Ebene neben dem Körper gibt nichts her.
    let far = pixelflop_cad::math::Frame { o: [0.0, 0.0, 90.0], ..pixelflop_cad::math::Frame::XY };
    h.state_mut().sketch_new(pixelflop_cad::refs::PlaneRef::Free(far));
    h.state_mut().cad_run(CadCmd::TakeCut);
    let Mode::Sketch(s) = &h.state().m().unwrap().mode else { panic!() };
    assert!(s.sk.is_empty());
}

#[test]
fn left_turns_right_moves_and_the_wheel_only_zooms() {
    let mut h = scene(serde_json::json!([boxed([0.0, 0.0, 0.0], [30.0, 20.0, 10.0])]));
    let cam = |h: &H| h.state().m().unwrap().cam;
    let drag = |h: &mut H, button: PointerButton| {
        let a = pos2(500.0, 420.0);
        h.event(Event::PointerMoved(a));
        h.step();
        h.event(Event::PointerButton { pos: a, button, pressed: true, modifiers: Modifiers::NONE });
        h.step();
        for i in 1..=5 {
            h.event(Event::PointerMoved(a + vec2(12.0, 6.0) * i as f32));
            h.step();
        }
        h.event(Event::PointerButton { pos: a + vec2(60.0, 30.0), button, pressed: false, modifiers: Modifiers::NONE });
        h.run_steps(3);
    };
    let a = cam(&h);
    drag(&mut h, PointerButton::Primary);
    let b = cam(&h);
    assert!(b.yaw != a.yaw && b.pitch != a.pitch && b.target == a.target);
    drag(&mut h, PointerButton::Secondary);
    let c = cam(&h);
    assert!(c.yaw == b.yaw && c.pitch == b.pitch && c.target != b.target);
    drag(&mut h, PointerButton::Middle);
    assert!(cam(&h) == c);
    // Ein Rechtsklick ohne Ziehen öffnet weiter das Menü.
    let id = h.state().m().unwrap().design.state().bodies[0].id;
    h.state_mut().mm().unwrap().sel = vec![(Pick::Body(id), [0.0; 3])];
    let at = at(&h, [0.0, 0.0, 10.0]);
    h.event(Event::PointerMoved(at));
    h.run_steps(2);
    for pressed in [true, false] {
        h.event(Event::PointerButton { pos: at, button: PointerButton::Secondary, pressed, modifiers: Modifiers::NONE });
        h.step();
    }
    h.run_steps(3);
    assert!(h.query_by_label("Löschen").is_some());
}

/// Zieht mit links und gehaltener Zusatztaste.
fn band(h: &mut H, a: Pos2, b: Pos2, modifiers: Modifiers) {
    h.event(Event::PointerMoved(a));
    h.run_steps(2);
    h.event(Event::ModifiersChanged(modifiers));
    h.event(Event::PointerButton { pos: a, button: PointerButton::Primary, pressed: true, modifiers });
    h.step();
    for i in 1..=6 {
        h.event(Event::PointerMoved(a.lerp(b, i as f32 / 6.0)));
        h.step();
        if i == 5 && b.x > a.x {
            shot(h, "cad-auswahlrahmen");
        }
    }
    h.event(Event::PointerButton { pos: b, button: PointerButton::Primary, pressed: false, modifiers });
    h.step();
    h.event(Event::ModifiersChanged(Modifiers::NONE));
    h.event(Event::PointerMoved(b));
    h.run_steps(3);
}
#[test]
fn command_drag_selects_with_a_box() {
    let mut h = scene(serde_json::json!([boxed([-30.0, 0.0, 0.0], [20.0, 20.0, 10.0]), boxed([30.0, 0.0, 0.0], [20.0, 20.0, 10.0])]));
    let ids: Vec<_> = h.state().m().unwrap().design.state().bodies.iter().map(|b| b.id).collect();
    let around = |h: &H, x: [f64; 2], z: [f64; 2]| {
        let mut r = Rect::NOTHING;
        for (x, y, z) in [0, 1, 2, 3, 4, 5, 6, 7].map(|i| (x[i & 1], [-10.0, 10.0][i >> 1 & 1], z[i >> 2])) {
            r.extend_with(at(h, [x, y, z]));
        }
        r.expand(6.0)
    };
    let sel = |h: &H| h.state().m().unwrap().sel.iter().map(|s| s.0.clone()).collect::<Vec<_>>();
    let (cam, cmd) = (h.state().m().unwrap().cam, Modifiers::COMMAND);
    // Nach rechts zählt nur, was ganz im Rahmen liegt.
    let r = around(&h, [-40.0, -20.0], [0.0, 10.0]);
    band(&mut h, r.min, r.max, cmd);
    assert_eq!(sel(&h), [Pick::Body(ids[0])]);
    // Mit Umschalt kommt etwas dazu, nach links reicht eine Berührung.
    let c = at(&h, [30.0, 0.0, 10.0]);
    band(&mut h, c + vec2(8.0, 8.0), c - vec2(8.0, 8.0), cmd | Modifiers::SHIFT);
    assert_eq!(sel(&h), [Pick::Body(ids[0]), Pick::Body(ids[1])]);
    // Ohne ganzen Körper sind es seine Flächen.
    let r = around(&h, [-40.0, -20.0], [10.0, 10.0]);
    band(&mut h, r.min, r.max, cmd);
    assert!(matches!(sel(&h)[..], [Pick::Face(b, _)] if b == ids[0]), "{:?}", sel(&h));
    assert!(h.state().m().unwrap().cam == cam);
    // Ein offener Schritt nimmt nur, was er braucht: hier die vier oberen Kanten und die beiden senkrechten außen, die hintere ist verdeckt.
    h.state_mut().mm().unwrap().sel.clear();
    h.state_mut().cad_run(CadCmd::Fillet);
    calm(&mut h);
    band(&mut h, r.min, r.max, cmd);
    calm(&mut h);
    let Mode::Form(f) = &h.state().m().unwrap().mode else { panic!() };
    let Kind::Fillet { edges, .. } = &f.kind else { panic!() };
    assert_eq!(edges.len(), 6);
}

#[test]
fn tools_are_arranged_by_dragging() {
    let mut h = new_model(Theme::Dark);
    let button = accesskit::Role::Button;
    let place = |h: &H, n: &str, low: bool| h.query_all_by(|x| x.role() == button && x.label().as_deref() == Some(n)).map(|x| x.rect()).find(|r| (r.min.y > 175.0) == low);
    let pull = |h: &mut H, a: Pos2, b: Pos2| {
        h.event(egui::Event::PointerMoved(a));
        h.run_steps(2);
        h.event(egui::Event::PointerButton { pos: a, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
        h.run_steps(2);
        for i in 1..=5 {
            h.event(egui::Event::PointerMoved(a.lerp(b, i as f32 / 5.0)));
            h.run_steps(1);
        }
        shot(h, "cad-leiste-ziehen");
        h.event(egui::Event::PointerButton { pos: b, button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
        h.run_steps(4);
    };
    // Vom Menü in die Leiste: Ring vor den Quader.
    let quader = place(&h, "Quader", false).unwrap();
    assert!(place(&h, "Kegel", false).is_none() || h.state().set.ribbon.is_empty());
    h.get_by_role_and_label(button, "Erstellen …").click();
    h.run_steps(4);
    shot(&mut h, "cad-leiste-menue");
    let ring = place(&h, "Ring", true).unwrap();
    assert!(ring.width() < 260.0, "das Menü ist nur so breit wie nötig: {}", ring.width());
    pull(&mut h, ring.center(), quader.left_center() + egui::vec2(3.0, -10.0));
    let (r, q) = (place(&h, "Ring", false).unwrap(), place(&h, "Quader", false).unwrap());
    assert!(r.max.x <= q.min.x + 1.0 && matches!(h.state().m().unwrap().mode, Mode::Idle));
    // Im Menü nach ganz oben.
    if place(&h, "Kugel", true).is_none() {
        h.get_by_role_and_label(button, "Erstellen …").click();
        h.run_steps(4);
    }
    let (a, b) = (place(&h, "Kugel", true).unwrap(), place(&h, "Extrudieren", true).unwrap());
    pull(&mut h, a.center(), b.center_top() + egui::vec2(0.0, 2.0));
    assert!(place(&h, "Kugel", true).unwrap().min.y < place(&h, "Extrudieren", true).unwrap().min.y);
    key(&mut h, Key::Escape);
    // Aus der Leiste heraus nach unten nimmt es wieder weg, im Menü bleibt es.
    let r = place(&h, "Ring", false).unwrap();
    pull(&mut h, r.center(), pos2(600.0, 500.0));
    assert!(place(&h, "Ring", false).is_none());
    // In eine andere Gruppe und über einen Reiter in einen anderen Bereich.
    let (e, f) = (place(&h, "Extrudieren", false).unwrap(), place(&h, "Fase", false).unwrap());
    pull(&mut h, e.center(), f.left_center());
    assert!(place(&h, "Extrudieren", false).unwrap().min.x > place(&h, "Verrunden", false).unwrap().min.x);
    let e = place(&h, "Extrudieren", false).unwrap();
    h.event(egui::Event::PointerMoved(e.center()));
    h.run_steps(2);
    let tab = h.get_by_role_and_label(accesskit::Role::Tab, "Metallbau").rect().center();
    h.event(egui::Event::PointerButton { pos: e.center(), button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.run_steps(2);
    for p in [e.center().lerp(tab, 0.5), tab, tab] {
        h.event(egui::Event::PointerMoved(p));
        h.run_steps(2);
    }
    let blech = place(&h, "Blech", false).unwrap();
    h.event(egui::Event::PointerMoved(blech.left_center()));
    h.run_steps(2);
    h.event(egui::Event::PointerButton { pos: blech.left_center(), button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.run_steps(4);
    let e = place(&h, "Extrudieren", false).unwrap();
    assert!(e.max.x <= place(&h, "Blech", false).unwrap().min.x + 1.0);
    // Die Anordnung übersteht das Sichern, unbekannte Namen stören nicht.
    let mut kept: pixelflop::settings::Settings = serde_json::from_str(&serde_json::to_string(&h.state().set).unwrap()).unwrap();
    assert!(kept.ribbon == h.state().set.ribbon && kept.ribbon.len() == 3);
    kept.ribbon.get_mut("Metal").unwrap().quick.as_mut().unwrap().push("Gibtsnicht".into());
    h.state_mut().set.ribbon = kept.ribbon;
    h.run_steps(3);
    // Ein Klick startet weiterhin, ein Rechtsklick setzt alles zurück.
    place(&h, "Extrudieren", false).unwrap();
    h.get_by_role_and_label(button, "Metallbau …").click_secondary();
    h.run_steps(4);
    h.get_by_role_and_label(button, "Ganze Leiste zurücksetzen").click();
    h.run_steps(4);
    assert!(h.state().set.ribbon.is_empty() && place(&h, "Extrudieren", false).is_none());
}
#[test]
fn bolts_are_suggested_and_inserted() {
    use serde_json::json;
    let mut h = scene(json!([
        boxed([0.0; 3], [80.0, 50.0, 6.0]),
        {"type": "hole", "spots": {"on": {"plane": {"face": {"at": [0, 0, 6]}}, "at": [[-25, 0], [25, 0]]}}, "d": 5.5},
        boxed([0.0, 0.0, 6.0], [80.0, 50.0, 8.0]),
        {"type": "hole", "spots": {"on": {"plane": {"face": {"at": [0, 0, 14]}}, "at": [[-25, 0], [25, 0]]}}, "d": 5.5},
    ]));
    h.state_mut().cad_run(CadCmd::Bolts);
    calm(&mut h);
    let Some(pixelflop::dialogs::Dialog::Ask(pixelflop::more::Ask::Cad(pixelflop::cad::looks::CadAsk::Bolts(a)))) = &h.state().dialog else { panic!("Vorschläge fehlen: {:?}, {} Körper", h.state().toasts.iter().map(|t| &t.text).collect::<Vec<_>>(), model(&h).world.state.bodies.len()) };
    assert_eq!(a.list.len(), 2);
    assert!(a.list.iter().all(|x| x.2 && x.1.as_ref().is_some_and(|b| b.size == "M5")));
    shot(&mut h, "schrauben-vorschlag");
    let n = model(&h).design.model.steps.len();
    h.get_by_label("Einsetzen").click();
    calm(&mut h);
    let d = model(&h);
    // Zwei Scheiben, Schraube und Mutter, je ein Schritt für beide Stellen.
    assert_eq!((d.design.model.steps.len(), d.design.state().bodies.len()), (n + 4, 2 + 8));
    assert!(d.design.model.steps.iter().all(|s| d.design.error(s.id).is_none()));
    shot(&mut h, "schrauben-fertig");
}
#[test]
fn joint_sweep_reports_and_limits() {
    let mut h = hinge();
    h.state_mut().cad_run(CadCmd::Joint);
    calm(&mut h);
    let Mode::Join(j) = &mut h.state_mut().mm().unwrap().mode else { panic!("Gelenk") };
    j.keep = false;
    click(&mut h, [-12.0 + 5.2, 50.0, 6.0]);
    click(&mut h, [-30.0, 0.0, 16.0]);
    calm(&mut h);
    let id = model(&h).design.model.asm.joints[0].id;
    // Ein Pfosten auf der Platte steht der Tür im Weg.
    let d = h.state_mut().mm().unwrap();
    d.design.add("Pfosten", Kind::Primitive { shape: pixelflop_cad::make::Prim::Box, on: Default::default(), at: [(-20.0).into(), 40.0.into(), 0.0.into()], size: [8.0.into(), 8.0.into(), 60.0.into()], turn: 0.0.into(), op: Default::default(), targets: vec![] }).unwrap();
    d.touch();
    h.state_mut().cad.air = 1.0;
    h.state_mut().cad_run(CadCmd::SweepJoint);
    calm(&mut h);
    let s = model(&h).swept(id).expect("Ergebnis").list[0].clone();
    let (near, hit) = (s.near[1].or(s.near[0]).unwrap(), s.hit[1].or(s.hit[0]).unwrap());
    assert!(near.gap > 0.5 && near.at.abs() < hit.at.abs(), "{s:?}");
    h.state_mut().mm().unwrap().go_meet(id, 0, hit);
    calm(&mut h);
    let d = model(&h);
    assert!((d.world.pose.values[&id][0] - hit.at).abs() < 1e-3 && d.mark.is_some() && d.swept(id).is_some());
    shot(&mut h, "gelenk-fahrt");
    let f = s.free(true);
    h.state_mut().mm().unwrap().limit_joint(id, &[(0, f)]);
    let r = model(&h).design.model.asm.joint(id).unwrap().range(0, &Default::default());
    assert!(r[0].unwrap() >= f[0] && r[1].unwrap() <= f[1]);
}

#[test]
fn a_camera_flight_is_made_in_the_render_window() {
    use pixelflop::cad::looks::CadAsk;
    use pixelflop::cad::studio::{Page, RenderAsk, Ride};
    use pixelflop::dialogs::Dialog;
    use pixelflop::more::Ask;
    fn ask(h: &mut H) -> &mut RenderAsk {
        match &mut h.state_mut().dialog {
            Some(Dialog::Ask(Ask::Cad(CadAsk::Render(r)))) => r,
            _ => panic!("Fenster fehlt"),
        }
    }
    fn look(h: &mut H, name: &str) {
        for _ in 0..100 {
            h.step();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        shot(h, name);
    }
    let click = |h: &mut H, n: &str| {
        h.get_by_label(n).click();
        h.run_steps(3);
    };
    let ready = |h: &H| !h.get_by_label("Film ausgeben …").accesskit_node().is_disabled();
    let mut h = new_model(Theme::Dark);
    case(&mut h);
    h.state_mut().cad_run(CadCmd::Render);
    h.run_steps(3);
    let r = ask(&mut h);
    (r.page, r.film.way) = (Page::Film, Ride::Flight);
    r.shot.scene.place = Some(pixelflop_cad::scene::Place::Table);
    look(&mut h, "fahrt-leer");
    assert!(!ready(&h));
    let window = model(&h).cam;
    // Station anlegen, Blick ziehen, zweite Station anlegen: Schon geht es los.
    click(&mut h, "+ Station aus diesem Blick");
    click(&mut h, "+ Station aus diesem Blick");
    assert_eq!(model(&h).design.model.views.len(), 1, "derselbe Blick zählt nur einmal");
    let mid = h.get_by_label_contains("Blick ändern").rect().min + vec2(200.0, -210.0);
    press(&mut h, mid, mid + vec2(90.0, 20.0));
    let c = ask(&mut h).look.unwrap();
    assert!((c.yaw - window.yaw).abs() > 0.4 && c.pitch > window.pitch);
    assert!(h.query_by_label("Kamera 1 anpassen").is_some());
    click(&mut h, "+ Station aus diesem Blick");
    assert!(ready(&h) && model(&h).design.model.views[1].cam == c);
    look(&mut h, "fahrt-zwei");
    // Station zeigen, zoomen und anpassen
    h.get_all_by_label("Kamera 1").find(|n| n.rect().min.x > 700.0).unwrap().click();
    h.run_steps(3);
    assert!(ask(&mut h).still && ask(&mut h).cam == Some(0));
    h.event(Event::PointerMoved(mid));
    h.event(Event::MouseWheel { unit: MouseWheelUnit::Point, delta: vec2(0.0, 80.0), phase: TouchPhase::Move, source: MouseWheelSource::Wheel, modifiers: Modifiers::NONE });
    h.run_steps(12);
    click(&mut h, "Kamera 1 anpassen");
    let v = &model(&h).design.model.views;
    assert!(v.len() == 2 && v[0].cam.span < window.span * 0.95 && v[0].cam.yaw == window.yaw);
    // Fahrt ansehen, dann beide löschen und eine vorschlagen lassen
    click(&mut h, "Fahrt ansehen");
    assert!(!ask(&mut h).still);
    for _ in 0..2 {
        h.get_all_by_label("Kamera löschen").next().unwrap().click();
        h.run_steps(3);
    }
    assert!(!ready(&h) && model(&h).design.model.views.is_empty());
    click(&mut h, "Fahrt vorschlagen");
    assert!(ready(&h) && model(&h).design.model.views.len() == 3);
    for at in [0.0, 0.5, 1.0] {
        ask(&mut h).at = at;
        look(&mut h, &format!("fahrt-vorschlag-{}", (at * 10.0) as i32));
    }
    // Auch auf den anderen Seiten lässt sich der Blick ziehen und zurücksetzen.
    ask(&mut h).page = Page::Picture;
    h.run_steps(3);
    let c = ask(&mut h).look;
    press(&mut h, mid, mid + vec2(-60.0, 0.0));
    assert!(ask(&mut h).look != c && !ask(&mut h).still);
    look(&mut h, "fahrt-bild");
    click(&mut h, "Blick zurücksetzen");
    assert!(ask(&mut h).look.is_none() && model(&h).cam == window);
}

#[test]
fn mouse_presets_change_the_3d_view() {
    use pixelflop::mouse::{self, Mouse, Tap};
    let mut h = new_model(Theme::Dark);
    case(&mut h);
    let r = h.state().ui.canvas.unwrap();
    let at = r.center() + vec2(0.0, 150.0);
    let cam = |h: &H| h.state().m().unwrap().cam;
    let drag = |h: &mut H, button: PointerButton, a: Pos2, by: Vec2, modifiers: Modifiers| {
        h.event(Event::ModifiersChanged(modifiers));
        h.event(Event::PointerMoved(a));
        h.run_steps(2);
        h.event(Event::PointerButton { pos: a, button, pressed: true, modifiers });
        h.step();
        for i in (1..=6).filter(|_| by != Vec2::ZERO) {
            h.event(Event::PointerMoved(a + by * (i as f32 / 6.0)));
            h.step();
        }
        h.event(Event::PointerButton { pos: a + by, button, pressed: false, modifiers });
        h.event(Event::ModifiersChanged(Modifiers::NONE));
        h.run_steps(3);
    };
    let mut m = Mouse::preset(1);
    m.taps[1] = Tap::Full;
    h.state_mut().set.mouse = m.clone();
    mouse::apply(&m);
    let was = cam(&h);
    drag(&mut h, PointerButton::Middle, at, vec2(60.0, 0.0), Modifiers::NONE);
    assert!(cam(&h).yaw != was.yaw && cam(&h).target == was.target);
    let was = cam(&h);
    drag(&mut h, PointerButton::Middle, at, vec2(60.0, 0.0), Modifiers::SHIFT);
    assert!(cam(&h).yaw == was.yaw && cam(&h).target != was.target);
    let was = cam(&h);
    drag(&mut h, PointerButton::Middle, at, vec2(0.0, -60.0), Modifiers::COMMAND);
    assert!(cam(&h).yaw == was.yaw && cam(&h).span < was.span);
    // Links zieht jetzt ohne Zusatztaste den Auswahlrahmen auf.
    let was = cam(&h);
    h.state_mut().mm().unwrap().sel.clear();
    let k = r.shrink2(vec2(330.0, 90.0));
    drag(&mut h, PointerButton::Primary, k.min, k.size(), Modifiers::NONE);
    assert_eq!((cam(&h).yaw, cam(&h).target), (was.yaw, was.target));
    assert!(!h.state().m().unwrap().sel.is_empty());
    // Ein Klick mit der mittleren Taste führt zur Grundansicht.
    drag(&mut h, PointerButton::Middle, at, Vec2::ZERO, Modifiers::NONE);
    calm(&mut h);
    assert!((cam(&h).yaw - was.yaw).abs() > 1e-3);
    // Die Hinweise unten nennen die neue Belegung.
    assert!(mouse::help(mouse::Place::Model, true).starts_with("Drehen: Mitte oder "), "{}", mouse::help(mouse::Place::Model, true));
    // Zwei Finger verschieben mit der Trackpad-Vorlage.
    mouse::apply(&Mouse::preset(4));
    let was = cam(&h);
    h.event(Event::MouseWheel { unit: MouseWheelUnit::Point, delta: vec2(30.0, 20.0), phase: TouchPhase::Move, modifiers: Modifiers::NONE, source: MouseWheelSource::Wheel });
    h.run_steps(20);
    assert!(cam(&h).span == was.span && cam(&h).target != was.target);
}
/// Rechtsklick an einer Stelle der Ansicht.
fn right(h: &mut H, p: V3) {
    let q = at(h, p);
    h.event(egui::Event::PointerMoved(q));
    h.run_steps(3);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton { pos: q, button: egui::PointerButton::Secondary, pressed, modifiers: Modifiers::NONE });
        h.run_steps(1);
    }
    h.run_steps(4);
}
fn entry(h: &mut H, name: &str) {
    h.get_by_role_and_label(accesskit::Role::Button, name).click();
    h.run_steps(5);
}
#[test]
fn bodies_have_a_full_context_menu() {
    use pixelflop::cad::menu::Job;
    use serde_json::json;
    let mut h = scene(json!([boxed([0.0; 3], [40.0, 30.0, 20.0]), boxed([60.0, 0.0, 0.0], [20.0, 20.0, 20.0])]));
    h.run_steps(5);
    let ids: Vec<_> = model(&h).design.state().bodies.iter().map(|b| b.id).collect();
    let (a, b) = (ids[0], ids[1]);
    // In der Ansicht wählt der Rechtsklick, was darunter liegt.
    right(&mut h, [0.0, 0.0, 20.0]);
    assert!(matches!(model(&h).sel[..], [(Pick::Face(x, _), _)] if x == a), "{:?}", model(&h).sel);
    for n in ["Weitere für die Fläche", "Verschieben/Kopieren", "Bauteil aus Körper erstellen", "Werkstoff", "Erscheinungsbild", "Kennfarbe", "Eigenschaften", "Als Netz speichern", "An Druckprogramm übergeben", "Exportieren …", "Ausschneiden", "Kopieren", "Einfügen", "Löschen", "Samt Schritten entfernen", "Umbenennen", "Ausblenden", "Deckkraft", "Sperren", "Kantenlinien ausblenden", "Isolieren", "Auf Auswahl zoomen", "Kollisionsgeometrie", "Im Verlauf suchen", "Verlauf entfernen", "Benannte Auswahl speichern"] {
        assert!(h.query_all_by_label(n).next().is_some(), "{n} fehlt");
    }
    shot(&mut h, "koerper-menue-ansicht");
    // Untermenü öffnen und daraus wählen.
    entry(&mut h, "Werkstoff");
    shot(&mut h, "koerper-menue-werkstoff");
    entry(&mut h, "Messing");
    assert_eq!(model(&h).look(a).unwrap().material, 10);
    // Dasselbe Menü im Browser; die Zeile wird dabei gewählt.
    let row = model(&h).body_name(b);
    h.get_by_role_and_label(accesskit::Role::Button, &row).click_secondary();
    h.run_steps(5);
    assert!(matches!(model(&h).sel[..], [(Pick::Body(x), _)] if x == b));
    shot(&mut h, "koerper-menue-browser");
    entry(&mut h, "Isolieren");
    assert!(model(&h).hidden(a) && !model(&h).hidden(b) && !model(&h).dirty() || model(&h).solo == [a]);
    shot(&mut h, "koerper-isoliert");
    entry(&mut h, "Isolieren beenden");
    assert!(!model(&h).hidden(a));

    let select = |h: &mut H, l: &[pixelflop_cad::refs::BodyId]| {
        let l = l.iter().map(|b| (Pick::Body(*b), [0.0; 3])).collect();
        h.state_mut().mm().unwrap().sel = l;
        h.run_steps(2);
    };
    let job = |h: &mut H, j: Job| {
        h.state_mut().cad_job(j);
        h.run_steps(3);
    };
    // Tasten
    select(&mut h, &[b]);
    key(&mut h, egui::Key::V);
    assert!(model(&h).hidden(b));
    key(&mut h, egui::Key::V);
    assert!(!model(&h).hidden(b));
    key(&mut h, egui::Key::F2);
    h.run_steps(3);
    typed(&mut h, "Klotz");
    key(&mut h, egui::Key::Enter);
    h.run_steps(3);
    assert!(model(&h).body_name(b).contains("Klotz"), "{}", model(&h).body_name(b));
    // Gesperrt: kein Treffer in der Ansicht und kein Löschen.
    job(&mut h, Job::Lock);
    click(&mut h, [60.0, 0.0, 20.0]);
    assert!(model(&h).sel.is_empty());
    select(&mut h, &[b]);
    job(&mut h, Job::Delete);
    assert_eq!(model(&h).design.state().bodies.len(), 2);
    select(&mut h, &[b]);
    job(&mut h, Job::Lock);
    // Kopieren und Einfügen im selben Modell: ein verbundener Schritt, der das Aussehen mitbringt.
    job(&mut h, Job::Tag(Some([224, 74, 74])));
    job(&mut h, Job::Coat(pixelflop::cad::menu::Coat::Color([1, 2, 3])));
    select(&mut h, &[b]);
    h.event(egui::Event::Copy);
    h.run_steps(3);
    h.event(egui::Event::Paste("Klotz".into()));
    h.run_steps(5);
    assert!(matches!(model(&h).mode, pixelflop::cad::Mode::Form(_)));
    shot(&mut h, "koerper-eingefuegt");
    h.state_mut().form_end(true);
    h.run_steps(3);
    let c = model(&h).design.state().bodies[2].id;
    assert_eq!((model(&h).color(c), model(&h).body_name(c)), ([1, 2, 3], format!("{} Kopie", model(&h).body_name(b))));
    // Der Verlauf von b wird noch von der Kopie gebraucht.
    select(&mut h, &[b]);
    job(&mut h, Job::Bake);
    assert_eq!(model(&h).design.model.steps.len(), 3);
    // Der von a nicht.
    select(&mut h, &[a]);
    job(&mut h, Job::Trace);
    assert_eq!(model(&h).sel.len(), 1);
    select(&mut h, &[a]);
    job(&mut h, Job::Bake);
    let d = model(&h);
    let Pick::Body(new) = d.sel[0].0 else { panic!() };
    assert!(d.design.model.steps.len() == 3 && d.look(new).unwrap().material == 10 && new != a);
    // In ein anderes Modell kommt der Körper als feste Form.
    select(&mut h, &[new]);
    job(&mut h, Job::Cut);
    assert_eq!(model(&h).design.state().bodies.len(), 2);
    h.state_mut().run(pixelflop::commands::Cmd::X(pixelflop::more::Extra::NewModel));
    h.run_steps(3);
    job(&mut h, Job::Paste);
    let d = model(&h);
    assert!(d.design.state().bodies.len() == 1 && (d.design.state().bodies[0].solid.mass().volume - 24000.0).abs() < 1.0);
    job(&mut h, Job::Uproot);
    assert!(model(&h).design.model.steps.is_empty());
}
#[test]
fn origin_planes_stay_small_and_easy_to_hit() {
    use pixelflop::cad::view::base_size;
    let b = |s: [f64; 3]| pixelflop_cad::math::Bounds { min: [0.0; 3], max: s };
    assert_eq!(base_size(&b([410.0, 125.8, 78.0])), 25.0);
    assert!(base_size(&b([10.0, 10.0, 10.0])) < 6.0 && base_size(&b([4000.0, 3000.0, 2500.0])) > 200.0);
    let mut h = scene(serde_json::json!([boxed([0.0; 3], [410.0, 125.0, 78.0])]));
    h.state_mut().cad_run(CadCmd::Origin);
    calm(&mut h);
    shot(&mut h, "ursprung-klein");
    // Die Ebenen liegen im Bild über dem Körper und sind dort auch zu treffen.
    click(&mut h, [8.0, 8.0, 0.0]);
    assert!(matches!(model(&h).sel[..], [(Pick::Plane(_), _)]), "{:?}", model(&h).sel);
    click(&mut h, [150.0, 0.0, 78.0]);
    assert!(matches!(model(&h).sel[..], [(Pick::Face(..), _)]), "{:?}", model(&h).sel);
    // Blendet ein Befehl die Ebenen nur vorübergehend ein, gewinnt die Fläche davor.
    h.state_mut().cad_run(CadCmd::Origin);
    h.state_mut().cad_run(CadCmd::Sketch);
    calm(&mut h);
    click(&mut h, [10.0, 10.0, 78.0]);
    let Mode::Sketch(s) = &model(&h).mode else { panic!("Skizze auf Fläche") };
    assert!((s.frame.o[2] - 78.0).abs() < 1e-9);
}
/// Holz zeigt auf Längsseiten Maserung, auf Stirnseiten Ringe, in der Ansicht und beim Rendern.
#[test]
fn wood_looks_like_wood() {
    let mut h = scene(serde_json::json!([
        boxed([0.0; 3], [410.0, 125.0, 78.0]),
        boxed([0.0, 170.0, 0.0], [60.0, 60.0, 60.0]),
        {"type": "primitive", "shape": "cylinder", "at": [160, 190, 0], "size": [80, 80, 50], "op": "new"},
    ]));
    let ids: Vec<_> = model(&h).design.state().bodies.iter().map(|b| b.id).collect();
    let d = h.state_mut().mm().unwrap();
    d.design.edit("x", |m| ids.iter().for_each(|b| m.look_mut(*b).dress(13)));
    d.touch();
    h.state_mut().cad_run(CadCmd::Home);
    calm(&mut h);
    shot(&mut h, "holz-ansicht");
    let d = h.state_mut().mm().unwrap();
    let s = view::scene(d, &d.design.state(), &pixelflop::theme::tk(), false);
    let cam = d.cam;
    let parts: Vec<_> = s.items.iter().map(|i| pixelflop_cad::trace::Part { item: i.clone(), finish: pixelflop_cad::skin::Finish { gloss: i.gloss, metal: false, clear: 0.0 } }).collect();
    let r = pixelflop_cad::trace::render(&parts, &cam, &pixelflop_cad::trace::Shot { w: 900, h: 600, rays: 24, ..Default::default() }, &|_| true).unwrap();
    if let Ok(dir) = std::env::var("PIXELFLOP_SHOTS") {
        // Aus der Nähe und auf die Stirnseite.
        let near = pixelflop_cad::view::Camera { span: cam.span * 0.35, yaw: cam.yaw - 0.9, ..cam };
        std::fs::write(std::path::Path::new(&dir).join("holz-nah.rgba"), pixelflop_cad::view::render(&s, &near, 900, 600, 2).rgba).unwrap();
        std::fs::write(std::path::Path::new(&dir).join("holz-rendern.rgba"), &r).unwrap();
    }
}

fn circles(h: &H) -> Vec<f64> {
    sketch(h).sk.curves.values().filter_map(|c| if let pixelflop_cad::sketch::Shape::Circle { r, .. } = c.shape { Some(r * 2.0) } else { None }).collect()
}
fn lengths(h: &H) -> Vec<f64> {
    let s = &sketch(h).sk;
    s.lengths().iter().map(|l| s.measure(&l.1)).collect()
}

#[test]
fn fields_stay_open_while_a_shape_is_made() {
    let mut h = new_model(Theme::Dark);
    start_sketch(&mut h);
    // Mit gedrückter Taste aufziehen und loslassen: Die Felder bleiben, ohne dass etwas gehalten wird.
    key(&mut h, Key::R);
    let (a, b) = (at(&h, [-20.0, -10.0, 0.0]), at(&h, [10.0, 12.0, 0.0]));
    press(&mut h, a, b);
    assert!(sketch(&h).pending() && sketch(&h).sk.curves.is_empty());
    h.event(Event::PointerMoved(at(&h, [25.0, -15.0, 0.0])));
    h.run_steps(3);
    typed(&mut h, "50");
    key(&mut h, Key::Tab);
    typed(&mut h, "30");
    shot(&mut h, "cad-felder");
    // Zurück ins erste Feld mit der Maus
    let q = sketch(&h).box_spot(0).unwrap();
    press(&mut h, q, q);
    key(&mut h, Key::Backspace);
    typed(&mut h, "5");
    key(&mut h, Key::Enter);
    assert!(!sketch(&h).pending());
    let l = lengths(&h);
    assert!(l.len() == 4 && (l[0] - 55.0).abs() < 1e-6 && (l[1] - 30.0).abs() < 1e-6, "{l:?}");
    // Ein Klick daneben übernimmt ebenso und beginnt nichts Neues.
    let (a, b) = (at(&h, [-25.0, -20.0, 0.0]), at(&h, [-22.0, -14.0, 0.0]));
    press(&mut h, a, b);
    assert!(sketch(&h).pending());
    click(&mut h, [0.0, -18.0, 0.0]);
    assert!(!sketch(&h).pending() && !sketch(&h).busy());
    assert_eq!(sketch(&h).sk.curves.len(), 8);
    // Verlässt die Maus die Ansicht, bleiben Form und Felder; rechts stehen sie noch einmal.
    key(&mut h, Key::C);
    click(&mut h, [0.0, 5.0, 0.0]);
    h.event(Event::PointerMoved(at(&h, [4.0, 5.0, 0.0])));
    h.run_steps(2);
    h.event(Event::PointerMoved(pos2(1430.0, 890.0)));
    h.run_steps(3);
    shot(&mut h, "cad-felder-rechts");
    h.get_by_role_and_label(egui::accesskit::Role::TextInput, "Durchmesser").focus();
    h.run_steps(2);
    typed(&mut h, "14");
    key(&mut h, Key::Enter);
    assert!((circles(&h)[0] - 14.0).abs() < 1e-6, "{:?}", circles(&h));
    // Esc verwirft eine offene Form, Fertig übernimmt sie.
    key(&mut h, Key::R);
    let (a, b) = (at(&h, [15.0, -20.0, 0.0]), at(&h, [22.0, -14.0, 0.0]));
    press(&mut h, a, b);
    key(&mut h, Key::Escape);
    assert_eq!(sketch(&h).sk.curves.len(), 9);
    press(&mut h, a, b);
    h.state_mut().sketch_done(true);
    calm(&mut h);
    let Kind::Sketch { sketch: s } = &h.state().m().unwrap().design.model.steps[0].kind else { panic!() };
    assert_eq!(s.curves.len(), 13);
}

#[test]
fn the_side_box_edits_the_selection() {
    let mut h = new_model(Theme::Light);
    start_sketch(&mut h);
    tool(&mut h, CadCmd::DrawRect, &[[-20.0, -10.0], [20.0, 10.0]]);
    h.state_mut().cad_run(CadCmd::DrawSelect);
    click(&mut h, [-8.0, -10.0, 0.0]);
    assert_eq!(sketch(&h).sel.len(), 1);
    shot(&mut h, "cad-auswahl-mass");
    h.get_by_role_and_label(egui::accesskit::Role::TextInput, "Länge").focus();
    h.run_steps(2);
    typed(&mut h, "33,5");
    key(&mut h, Key::Enter);
    let l = lengths(&h);
    assert!((l[0] - 33.5).abs() < 1e-6, "{l:?}");
    // Kreis: Durchmesser und Radius
    ring(&mut h, &[[0.0, 0.0], [4.0, 0.0]]);
    h.state_mut().cad_run(CadCmd::DrawSelect);
    click(&mut h, [0.0, 4.0, 0.0]);
    h.get_by_role_and_label(egui::accesskit::Role::TextInput, "Durchmesser");
    h.get_by_role_and_label(egui::accesskit::Role::TextInput, "Radius").focus();
    h.run_steps(2);
    typed(&mut h, "6");
    key(&mut h, Key::Enter);
    assert!((circles(&h)[0] - 12.0).abs() < 1e-6, "{:?}", circles(&h));
}

#[test]
fn several_points_share_one_size() {
    let mut h = new_model(Theme::Dark);
    start_sketch(&mut h);
    tool(&mut h, CadCmd::DrawRect, &[[-25.0, -12.0], [25.0, 12.0]]);
    let c: Vec<[f64; 2]> = vec![[-25.0, -12.0], [25.0, -12.0], [25.0, 12.0], [-25.0, 12.0]];
    // Nacheinander angeklickte Ecken werden Mitten, dann gilt ein Durchmesser für alle.
    tool(&mut h, CadCmd::DrawCircle, &c);
    assert_eq!(sketch(&h).centers(), 4);
    typed(&mut h, "8");
    shot(&mut h, "cad-kreise");
    key(&mut h, Key::Enter);
    let d = circles(&h);
    assert!(d.len() == 4 && d.iter().all(|d| (d - 8.0).abs() < 1e-6), "{d:?}");
    // Später genügt ein Kreis, die Gruppe geht mit.
    h.state_mut().cad_run(CadCmd::DrawSelect);
    click(&mut h, [21.0, -12.0, 0.0]);
    click(&mut h, [25.0, -16.0, 0.0]);
    shot(&mut h, "cad-gruppe");
    h.get_by_role_and_label(egui::accesskit::Role::TextInput, "Durchmesser").focus();
    h.run_steps(2);
    typed(&mut h, "11");
    key(&mut h, Key::Enter);
    assert!(circles(&h).iter().all(|d| (d - 11.0).abs() < 1e-6), "{:?}", circles(&h));
    h.get_by_label("Aus Gruppe lösen").click();
    h.run_steps(3);
    h.get_by_role_and_label(egui::accesskit::Role::TextInput, "Durchmesser").focus();
    h.run_steps(2);
    typed(&mut h, "5");
    key(&mut h, Key::Enter);
    let mut d = circles(&h);
    d.sort_by(f64::total_cmp);
    assert!((d[0] - 5.0).abs() < 1e-6 && d[1..].iter().all(|d| (d - 11.0).abs() < 1e-6), "{d:?}");

    // Ein einzelner Kreis geht weiter mit zwei Klicks.
    ring(&mut h, &[[0.0, 0.0], [3.0, 0.0]]);
    assert_eq!(circles(&h).len(), 5);
    // Beim Zeichnen geht auch der Radius.
    tool(&mut h, CadCmd::DrawCircle, &c[..2]);
    h.get_by_role_and_label(egui::accesskit::Role::TextInput, "Radius").focus();
    h.run_steps(2);
    typed(&mut h, "7");
    key(&mut h, Key::Enter);
    assert_eq!(circles(&h).iter().filter(|d| (*d - 14.0).abs() < 1e-6).count(), 2, "{:?}", circles(&h));

    // Ecken verrunden: erst wählen, dann bemaßen
    let mut h = new_model(Theme::Dark);
    start_sketch(&mut h);
    tool(&mut h, CadCmd::DrawRect, &[[-25.0, -12.0], [25.0, 12.0]]);
    tool(&mut h, CadCmd::Round, &c);
    typed(&mut h, "4");
    shot(&mut h, "cad-ecken");
    key(&mut h, Key::Enter);
    let arcs = |h: &H| -> Vec<f64> { sketch(h).sk.curves.iter().filter(|c| matches!(c.1.shape, pixelflop_cad::sketch::Shape::Arc { .. })).map(|c| sketch(h).sk.round(*c.0).unwrap().1).collect() };
    let r = arcs(&h);
    assert!(r.len() == 4 && r.iter().all(|r| (r - 4.0).abs() < 1e-6), "{r:?}");
    if let Mode::Sketch(s) = &mut h.state_mut().mm().unwrap().mode {
        let i = *s.sk.curves.iter().find(|c| matches!(c.1.shape, pixelflop_cad::sketch::Shape::Arc { .. })).unwrap().0;
        s.set_size(pixelflop_cad::sketch::Gauge::Radius(i), "6");
    }
    h.run_steps(2);
    assert!(arcs(&h).iter().all(|r| (r - 6.0).abs() < 1e-6), "{:?}", arcs(&h));
}

#[test]
fn a_right_click_in_the_sketch_moves_shapes() {
    let mut h = new_model(Theme::Dark);
    start_sketch(&mut h);
    tool(&mut h, CadCmd::DrawRect, &[[-20.0, -10.0], [0.0, 5.0]]);
    ring(&mut h, &[[15.0, -5.0], [19.0, -5.0]]);
    h.state_mut().cad_run(CadCmd::DrawSelect);
    // Auf leerer Fläche stehen Werkzeuge, auf einer Linie die Befehle dafür.
    right(&mut h, [25.0, 15.0, 0.0]);
    shot(&mut h, "cad-menue-leer");
    h.get_by_label("Alles auswählen").click();
    h.run_steps(4);
    assert_eq!(sketch(&h).sel.len(), 5);
    right(&mut h, [-13.0, -10.0, 0.0]);
    assert_eq!(sketch(&h).sel.len(), 5, "eine Auswahl bleibt beim Rechtsklick stehen");
    shot(&mut h, "cad-menue");
    h.get_by_label("Verschieben").click();
    h.run_steps(4);
    assert_eq!((sketch(&h).tool, sketch(&h).sel.len()), (CadCmd::Shift, 5));
    let mid = |h: &H| sketch(h).sk.middle(&sketch(h).sk.curves.keys().copied().collect::<Vec<_>>());
    let old = mid(&h);
    typed(&mut h, "10");
    key(&mut h, Key::Tab);
    typed(&mut h, "-4");
    shot(&mut h, "cad-verschieben");
    key(&mut h, Key::Enter);
    let new = mid(&h);
    assert!((new[0] - old[0] - 10.0).abs() < 1e-6 && (new[1] - old[1] + 4.0).abs() < 1e-6, "{old:?} {new:?}");
    // Ein einzelnes Element ziehen
    click(&mut h, [-25.0, 15.0, 0.0]);
    right(&mut h, [29.0, -9.0, 0.0]);
    h.get_by_label("Verschieben").click();
    h.run_steps(4);
    assert_eq!(sketch(&h).sel.len(), 1);
    // Neben den Pfeilen, die gehen am Mittelpunkt vor.
    let (a, b) = (at(&h, [27.83, -11.83, 0.0]), at(&h, [27.83, -1.83, 0.0]));
    press(&mut h, a, b);
    assert!(sketch(&h).pending());
    // Ein anderes Werkzeug übernimmt den Weg.
    h.state_mut().cad_run(CadCmd::DrawLine);
    h.run_steps(3);
    let c = sketch(&h).sk.curves.keys().find_map(|i| sketch(&h).sk.round(*i)).unwrap().0;
    assert!((c[1] - 1.0).abs() < 0.6 && (c[0] - 25.0).abs() < 0.6, "{c:?}");
}

#[test]
fn guides_start_where_the_pointer_has_been() {
    let mut h = new_model(Theme::Dark);
    start_sketch(&mut h);
    tool(&mut h, CadCmd::DrawLine, &[[-20.0, -10.0], [-8.0, -4.0]]);
    key(&mut h, Key::Escape);
    h.state_mut().cad_run(CadCmd::DrawCircle);
    // Das Ende der Linie berühren, dann in ihrer Verlängerung weiter
    let e = sketch(&h).sk.points.values().copied().find(|p| p[0] > -10.0 && p[0] < -5.0).unwrap();
    h.event(Event::PointerMoved(at(&h, [e[0], e[1], 0.0])));
    h.run_steps(3);
    let q = at(&h, [12.0, 6.0, 0.0]) + vec2(0.0, 3.0);
    h.event(Event::PointerMoved(q));
    h.run_steps(3);
    shot(&mut h, "cad-verlaengerung");
    press(&mut h, q, q);
    key(&mut h, Key::Enter);
    let s = &sketch(&h).sk;
    let c = s.curves.keys().find_map(|i| s.round(*i)).unwrap().0;
    let (a, b) = s.curves.keys().find_map(|i| s.line(*i)).unwrap();
    let off = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    assert!(off.abs() < 1e-6, "{c:?} liegt nicht auf der Geraden");
}

#[test]
fn edges_are_picked_first_and_sized_together() {
    let mut h = new_model(Theme::Dark);
    case(&mut h);
    let v = volume(&h);
    h.state_mut().cad_run(CadCmd::Chamfer);
    calm(&mut h);
    for p in [[0.0, -25.0, 24.0], [40.0, 0.0, 24.0], [40.0, -25.0, 12.0]] {
        click(&mut h, p);
    }
    let edges = |h: &H| if let Mode::Form(f) = &h.state().m().unwrap().mode { if let Kind::Chamfer { edges, .. } = &f.kind { edges.len() } else { 0 } } else { 0 };
    assert_eq!(edges(&h), 3);
    // Das Maß ist nach dem letzten Klick bereit, ohne das Feld anzufassen.
    typed(&mut h, "3");
    calm(&mut h);
    shot(&mut h, "cad-fase");
    key(&mut h, Key::Enter);
    let d = h.state().m().unwrap();
    assert_eq!(d.design.model.steps.len(), 2, "ein Schritt für alle Kanten");
    let Kind::Chamfer { a, .. } = &d.design.model.steps[1].kind else { panic!() };
    assert_eq!(a.0, "3");
    assert!(volume(&h) < v - 600.0, "{} {v}", volume(&h));
}

#[test]
fn bodies_are_bent_and_twisted() {
    use pixelflop_cad::warp::Warp;
    let mut h = new_model(Theme::Dark);
    let v: Kind = serde_json::from_value(serde_json::json!({"type": "primitive", "shape": "box", "size": [20, 10, 80]})).unwrap();
    h.state_mut().mm().unwrap().design.add("x", v).unwrap();
    h.state_mut().mm().unwrap().touch();
    h.state_mut().cad_run(CadCmd::Home);
    calm(&mut h);
    h.state_mut().cad_run(CadCmd::Warp);
    calm(&mut h);
    typed(&mut h, "70");
    calm(&mut h);
    shot(&mut h, "cad-biegen");
    assert!((volume(&h) - 16_000.0).abs() < 60.0);
    // Am Griff ziehen ändert das Maß.
    let form = |h: &H| if let Mode::Form(f) = &h.state().m().unwrap().mode { f.kind.clone() } else { panic!() };
    let l = pixelflop::cad::form::handles(&form(&h), &h.state().m().unwrap().design.before(2), &h.state().m().unwrap().design.vars);
    let tip = |v: f64| std::array::from_fn(|i| l[0].o[i] + l[0].dir[i] * v);
    let (a, b) = (at(&h, tip(l[0].v)), at(&h, tip(30.0)));
    press(&mut h, a, b);
    calm(&mut h);
    let Kind::Warp { v, how, .. } = form(&h) else { panic!() };
    assert!(how == Warp::Bend && (v.plain().unwrap() - 30.0).abs() < 6.0, "{v:?}");
    if let Mode::Form(f) = &mut h.state_mut().mm().unwrap().mode {
        if let Kind::Warp { how, v, .. } = &mut f.kind {
            (*how, *v) = (Warp::Twist, "180".into());
        }
        f.stale = true;
    }
    calm(&mut h);
    shot(&mut h, "cad-verdrehen");
    key(&mut h, Key::Enter);
    assert_eq!(h.state().m().unwrap().design.model.steps.len(), 2);
}

#[test]
fn a_side_is_dragged_to_resize() {
    let mut h = new_model(Theme::Dark);
    start_sketch(&mut h);
    tool(&mut h, CadCmd::DrawRect, &[[-20.0, -10.0], [20.0, 10.0]]);
    h.state_mut().cad_run(CadCmd::DrawSelect);
    // Getippte Breite, danach an der rechten Seite ziehen
    click(&mut h, [-8.0, -10.0, 0.0]);
    h.get_by_role_and_label(egui::accesskit::Role::TextInput, "Länge").focus();
    h.run_steps(2);
    typed(&mut h, "40");
    key(&mut h, Key::Enter);
    click(&mut h, [20.0, 4.0, 0.0]);
    let (a, b) = (at(&h, [20.0, 4.0, 0.0]), at(&h, [30.0, 9.0, 0.0]));
    press(&mut h, a, b);
    let l = lengths(&h);
    assert!((l[0] - 50.0).abs() < 1.01 && (l[1] - 20.0).abs() < 1e-6, "{l:?}");
    let b = sketch(&h).sk.points.values().fold([f64::INFINITY; 2], |m, p| [m[0].min(p[0]), m[1].min(p[1])]);
    assert!((b[0] + 20.0).abs() < 1e-6 && (b[1] + 10.0).abs() < 1e-6, "{b:?}");
    shot(&mut h, "cad-seite-ziehen");
    // Die ganze Form gewählt: sie wandert.
    let all: Vec<_> = sketch(&h).sk.curves.keys().copied().collect();
    if let Mode::Sketch(s) = &mut h.state_mut().mm().unwrap().mode {
        s.sel = all;
    }
    h.run_steps(2);
    let (a, b) = (at(&h, [-20.0, 4.0, 0.0]), at(&h, [-30.0, 4.0, 0.0]));
    press(&mut h, a, b);
    let m = lengths(&h);
    assert!((m[0] - l[0]).abs() < 1e-6 && (m[1] - l[1]).abs() < 1e-6);
    let x = sketch(&h).sk.points.values().fold(f64::INFINITY, |m, p| m.min(p[0]));
    assert!((x + 30.0).abs() < 1.01, "{x}");
}

#[test]
fn the_circle_tool_collects_places() {
    let text = egui::accesskit::Role::TextInput;
    let mut h = new_model(Theme::Dark);
    start_sketch(&mut h);
    // Freie Stellen und vorhandene Ecken, ohne Wechsel des Werkzeugs
    tool(&mut h, CadCmd::DrawRect, &[[-25.0, -12.0], [25.0, 12.0]]);
    tool(&mut h, CadCmd::DrawCircle, &[[-25.0, -12.0], [25.0, -12.0], [0.0, 0.0], [10.0, 5.0], [25.0, 12.0]]);
    assert_eq!((sketch(&h).centers(), circles(&h).len()), (5, 0));
    // Ein zweiter Klick nimmt eine Stelle heraus, Rückgängig die letzte.
    h.run_steps(30);
    click(&mut h, [10.0, 5.0, 0.0]);
    assert_eq!(sketch(&h).centers(), 4);
    h.get_by_role_and_label(text, "Radius").focus();
    h.run_steps(2);
    typed(&mut h, "4");
    shot(&mut h, "cad-kreise-sammeln");
    h.get_by_label("Form übernehmen").click();
    h.run_steps(3);
    let d = circles(&h);
    assert!(d.len() == 4 && d.iter().all(|d| (d - 8.0).abs() < 1e-6), "{d:?}");
    // Aufziehen geht weiter, danach bekommen weitere Klicks dieselbe Größe; der Werkzeugwechsel übernimmt.
    h.run_steps(30);
    let (a, b) = (at(&h, [-10.0, 25.0, 0.0]), at(&h, [-7.0, 25.0, 0.0]));
    press(&mut h, a, b);
    click(&mut h, [10.0, 25.0, 0.0]);
    assert_eq!(sketch(&h).centers(), 2);
    h.state_mut().cad_run(CadCmd::DrawSelect);
    h.run_steps(2);
    assert_eq!(circles(&h).len(), 6);
    let d = circles(&h);
    assert!((d[4] - d[5]).abs() < 1e-6 && (d[4] - 6.0).abs() < 0.6, "{d:?}");
    // Vielecke und Rechtecke um ihre Mitte
    tool(&mut h, CadCmd::DrawRectMid, &[[-20.0, -30.0], [20.0, -30.0]]);
    typed(&mut h, "12");
    key(&mut h, Key::Tab);
    typed(&mut h, "6");
    let n = sketch(&h).sk.curves.len();
    key(&mut h, Key::Enter);
    assert_eq!(sketch(&h).sk.curves.len(), n + 10);
    let l = lengths(&h);
    assert_eq!(l.iter().filter(|l| (*l - 12.0).abs() < 1e-6).count(), 4, "{l:?}");
    assert_eq!(l.iter().filter(|l| (*l - 6.0).abs() < 1e-6).count(), 6, "{l:?}");
}

#[test]
fn edges_become_a_frame() {
    let mut h = new_model(Theme::Dark);
    case(&mut h);
    let v = volume(&h);
    h.state_mut().cad_run(CadCmd::Struts);
    calm(&mut h);
    assert!(matches!(form(&h).kind, Kind::Struts { .. }));
    shot(&mut h, "cad-geruest");
    key(&mut h, Key::Enter);
    calm(&mut h);
    assert!(volume(&h) > 1.0 && volume(&h) < v * 0.8);
}

#[test]
fn fields_never_swallow_the_next_point() {
    for size in [1.0, 1.4] {
        let mut h = app_with(Theme::Dark, size);
        h.get_by_label("Neues 3D-Modell").click();
        calm(&mut h);
        start_sketch(&mut h);
        // Kurze Linien in alle Richtungen
        let mut n = 0;
        for l in [4.0, 7.0, 10.0, 13.0, 16.0, 20.0] {
            for w in 0..8 {
                let (y, x) = (f64::from(w) * 45.0 + 10.0).to_radians().sin_cos();
                tool(&mut h, CadCmd::DrawLine, &[[-3.0, 2.0], [-3.0 + l * x, 2.0 + l * y]]);
                key(&mut h, Key::Escape);
                n += 1;
                assert_eq!(sketch(&h).sk.curves.len(), n, "Schrift {size}, Länge {l}, Richtung {w}");
                h.run_steps(30);
            }
        }
        // Dicht liegende Mitten, auch unter dem Eingabefeld
        let pts: Vec<[f64; 2]> = (0..12).map(|i| [f64::from(i % 4) * 5.0 + 20.0, f64::from(i / 4) * 5.0 - 15.0]).collect();
        tool(&mut h, CadCmd::DrawCircle, &pts);
        assert_eq!(sketch(&h).centers(), 12);
    }
}

// ---- 0.3.8 ----

/// Drei Körper nebeneinander, mit Glanz und Metall.
fn stand(h: &mut H) {
    use pixelflop_cad::make::Prim;
    h.state_mut().cad_new();
    let d = h.state_mut().mm().unwrap();
    for (i, (shape, size, at)) in [(Prim::Box, [30.0, 30.0, 20.0], [0.0; 3]), (Prim::Sphere, [22.0, 0.0, 0.0], [32.0, -12.0, 11.0]), (Prim::Cylinder, [20.0, 30.0, 0.0], [-32.0, -6.0, 0.0])].into_iter().enumerate() {
        d.design.add("Körper", Kind::Primitive { shape, on: Default::default(), at: at.map(Into::into), size: size.map(Into::into), turn: 0.0.into(), op: pixelflop_cad::solid::Op::New, targets: vec![] }).unwrap();
        let b = d.design.state().bodies.last().unwrap().id;
        d.design.model.look_mut(b).color = Some([[210, 210, 205], [230, 170, 60], [60, 110, 220]][i]);
    }
    d.touch();
    d.cam.fit(&d.bounds(), 1.6);
    h.run_steps(3);
    assert_eq!(model(h).design.state().bodies.len(), 3);
}
#[test]
fn the_rendered_view_refines_and_follows_the_camera() {
    let mut h = app(Theme::Dark);
    stand(&mut h);
    h.state_mut().cad.shot = pixelflop_cad::trace::Shot { rays: 48, ..Default::default() };
    h.state_mut().cad_run(CadCmd::Live);
    let done = |h: &mut H| {
        for _ in 0..3000 {
            h.step();
            if model(h).live.as_ref().is_some_and(|l| l.rays >= 48) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("Das Bild wird nicht fertig");
    };
    done(&mut h);
    shot(&mut h, "live");
    // Drehen beginnt von vorn, ohne dass die Ansicht leer wird.
    h.state_mut().mm().unwrap().cam.yaw += 0.6;
    h.run_steps(2);
    assert!(model(&h).live.as_ref().unwrap().tex.is_some());
    std::thread::sleep(std::time::Duration::from_millis(200));
    h.run_steps(2);
    assert!(model(&h).live.as_ref().unwrap().rays < 48 || cfg!(target_os = "macos"));
    done(&mut h);
    let b = model(&h).design.state().bodies[0].id;
    h.state_mut().mm().unwrap().sel = vec![(Pick::Body(b), [0.0; 3])];
    shot(&mut h, "live-turned");
    // Beim Skizzieren gilt das gewohnte Bild, danach geht es weiter.
    h.state_mut().mm().unwrap().mode = Mode::Place;
    h.run_steps(2);
    assert!(!model(&h).lit());
    h.state_mut().mm().unwrap().mode = Mode::Idle;
    h.run_steps(2);
    assert!(model(&h).lit());
    h.state_mut().cad_run(CadCmd::Live);
    h.run_steps(2);
    assert!(model(&h).live.is_none());
}
#[test]
fn a_rendered_picture_comes_in_layers() {
    let mut h = app(Theme::Light);
    stand(&mut h);
    h.state_mut().cad_run(CadCmd::Render);
    for _ in 0..150 {
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    shot(&mut h, "render-layers-ask");
    key(&mut h, Key::Escape);
    let shot0 = pixelflop_cad::trace::Shot { w: 480, h: 360, rays: 24, ..Default::default() };
    let mut r = pixelflop::cad::studio::RenderAsk::new(shot0);
    r.layers = true;
    h.state_mut().cad_ask_done(pixelflop::cad::looks::CadAsk::Render(Box::new(r)));
    calm(&mut h);
    let d = &h.state().docs.last().unwrap().doc;
    let names: Vec<&str> = d.layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["Hintergrund", "Schatten", "Spiegelung", "Farbe", "Glanz", "Tiefe"]);
    assert!(!d.layers[5].visible);
    assert_eq!(d.channels.len(), 3);
    shot(&mut h, "render-layers");
}
#[test]
fn a_view_becomes_a_line_drawing() {
    use pixelflop_core::document::LayerKind;
    let mut h = app(Theme::Modern);
    stand(&mut h);
    h.state_mut().cad_run(CadCmd::Inked);
    h.run_steps(3);
    shot(&mut h, "ink-ask");
    h.get_by_label("Als Bild öffnen").click();
    h.run_steps(4);
    let d = &h.state().docs.last().unwrap().doc;
    assert_eq!(d.layers.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["Papier", "Verdeckte Linien", "Kanten", "Umriss"]);
    assert!(d.layers[1..].iter().all(|l| matches!(l.kind, LayerKind::Shape(_)) && l.pixels.w > 200));
    shot(&mut h, "ink");
}
#[test]
fn a_surface_from_the_library_lands_on_the_body() {
    let mut h = app(Theme::Modern);
    stand(&mut h);
    h.state_mut().cad_run(CadCmd::Coats);
    h.run_steps(70);
    shot(&mut h, "shelf");
    let doc = |h: &Harness<App>| h.state().m().unwrap().design.model.looks.clone();
    let before = doc(&h);
    // Ziehen: von der Box auf den Quader in der Mitte
    let from = h.get_by_label("Edelstahl gebürstet").rect().center();
    let d = h.state().m().unwrap();
    let id = d.here().bodies[0].id;
    let to = pixelflop::cad::view::screen(h.state(), d.here().body(id).unwrap().solid.bounds().center()).unwrap();
    h.event(egui::Event::PointerMoved(from));
    h.event(egui::Event::PointerButton { pos: from, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() });
    h.run_steps(1);
    for i in 1..=6 {
        h.event(egui::Event::PointerMoved(from + (to - from) * (i as f32 / 6.0)));
        h.run_steps(1);
    }
    shot(&mut h, "shelf-drag");
    h.event(egui::Event::PointerButton { pos: to, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() });
    h.run_steps(3);
    let c = pixelflop_cad::coats::Coat::find("Brushed stainless steel").unwrap();
    let now = doc(&h);
    assert!(now != before && now.iter().filter(|l| c.on(l)).count() == 1);
    // Anklicken: gilt für das, was gewählt ist
    let d = h.state_mut().mm().unwrap();
    d.sel = vec![(Pick::Body(id), [0.0; 3])];
    d.rev += 1;
    h.run_steps(2);
    h.get_by_label("Chrom").click();
    h.run_steps(3);
    assert!(pixelflop_cad::coats::Coat::find("Chrome").unwrap().on(h.state().m().unwrap().look(id).unwrap()));
    shot(&mut h, "shelf-chrome");
}
#[test]
fn labels_stay_on_the_model_and_reach_the_picture() {
    use pixelflop_core::document::LayerKind;
    let mut h = app(Theme::Modern);
    stand(&mut h);
    let corner = |h: &Harness<App>, f: &dyn Fn(&pixelflop_cad::math::Bounds) -> [f64; 3]| {
        let d = h.state().m().unwrap();
        pixelflop::cad::view::screen(h.state(), f(&d.here().bodies[0].solid.bounds())).unwrap()
    };
    let click = |h: &mut Harness<App>, p: egui::Pos2| {
        h.event(egui::Event::PointerMoved(p));
        h.run_steps(2);
        for pressed in [true, false] {
            h.event(egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() });
            h.run_steps(1);
        }
        h.run_steps(2);
    };
    // Maß über die vordere Oberkante: Der Zeiger liegt knapp daneben und rastet an den Ecken ein.
    h.state_mut().cad_run(CadCmd::NoteSize);
    h.run_steps(2);
    let (a, b) = (corner(&h, &|b| [b.min[0], b.min[1], b.max[2]]), corner(&h, &|b| [b.max[0], b.min[1], b.max[2]]));
    let into = (b - a).normalized() * 3.0 + egui::vec2(0.0, 3.0);
    click(&mut h, a + into);
    click(&mut h, b - into + egui::vec2(0.0, 6.0));
    let n = h.state().m().unwrap().design.model.notes.clone();
    assert_eq!(n.len(), 1);
    assert!((h.state().m().unwrap().note_length(&n[0]).unwrap() - 30.0).abs() < 1e-6);
    h.state_mut().cad_run(CadCmd::NoteNumber);
    h.run_steps(2);
    for i in 0..2 {
        let p = corner(&h, &|b| [b.min[0] + 8.0 + 12.0 * f64::from(i), b.min[1], b.min[2] + 8.0]);
        click(&mut h, p);
    }
    h.state_mut().cad_run(CadCmd::NoteText);
    h.run_steps(2);
    let p = corner(&h, &|b| [b.max[0], b.max[1] - 4.0, b.max[2] - 4.0]);
    click(&mut h, p);
    h.event(egui::Event::Text("Sichtseite".into()));
    h.run_steps(3);
    let all: Vec<String> = h.state().m().unwrap().design.model.notes.iter().map(|n| n.text.clone()).collect();
    assert_eq!(all, ["", "1", "2", "Sichtseite"]);
    shot(&mut h, "labels");
    // Gedreht hängen sie an denselben Stellen, und das gerenderte Bild trägt sie als eigene Gruppe.
    let d = h.state_mut().mm().unwrap();
    d.cam.yaw += 0.7;
    d.note = None;
    h.run_steps(3);
    shot(&mut h, "labels-turned");
    let d = h.state().m().unwrap();
    let ask = pixelflop::cad::inked::InkAsk::default();
    let doc = d.inked(&ask, &d.cam).unwrap();
    let g = doc.layers.last().unwrap();
    assert!(matches!(&g.kind, LayerKind::Group { children, .. } if children.iter().filter(|l| matches!(l.kind, LayerKind::Text(_))).count() == 4));
    h.state_mut().add_doc(doc, "Beschriftet".into(), None, "");
    h.run_steps(4);
    shot(&mut h, "labels-ink");
    // Nach dem Sichern ist alles noch da.
    let m = &h.state().cad.docs[0].design.model;
    let back = pixelflop_cad::io::load(&pixelflop_cad::io::save(m, None).unwrap()).unwrap();
    assert_eq!(back.notes, m.notes);
}

#[test]
fn a_house_with_storeys_roof_stairs_and_furniture() {
    use pixelflop_cad::furnish::Piece;
    use pixelflop_cad::model::Kind;
    use pixelflop_cad::refs::PlaneRef;
    let mut h = new_model(Theme::Dark);
    rooms(&mut h);
    pick(&mut h, CadCmd::Window, &[[5500.0, -120.0, 1500.0]], "cad-geschoss-fenster");
    h.state_mut().cad_run(CadCmd::Storeys);
    calm(&mut h);
    h.get_by_label("Geschoss darüber").click();
    calm(&mut h);
    sound(&h);
    let d = h.state_mut().mm().unwrap();
    let f = d.floors();
    assert_eq!(f.iter().map(|f| (f.name.as_str(), f.z)).collect::<Vec<_>>(), [("Erdgeschoss", 0.0), ("1. Obergeschoss", 2700.0)]);
    assert_eq!(d.rooms().iter().map(|r| r.floor).collect::<Vec<_>>(), [0, 0, 1, 1]);
    let row = d.rooms()[0].clone();
    d.room_name(&row, "Wohnzimmer");
    assert_eq!(d.rooms()[0].name, "Wohnzimmer");
    // Der Name bleibt am Raum, auch wenn der sich ändert.
    let wall = row.wall;
    d.design.edit("x", |m| if let Some(s) = m.steps.iter_mut().find(|s| s.id == wall) { if let Kind::Wall { t, .. } = &mut s.kind { *t = "200".into(); } });
    d.touch();
    assert_eq!(d.rooms()[0].name, "Wohnzimmer");
    // Die Treppe öffnet die Decke und reicht bis zum nächsten Geschoss.
    d.floor = 0;
    let deck = |h: &H| h.state().m().unwrap().design.state().bodies.iter().find(|b| h.state().m().unwrap().body_name(b.id) == "Decke").unwrap().solid.mass().volume;
    let was = deck(&h);
    h.state_mut().cad_run(CadCmd::Stairs);
    if let Mode::Form(f) = &mut h.state_mut().mm().unwrap().mode {
        let Kind::Stairs { at, rise, .. } = &mut f.kind else { panic!() };
        assert_eq!(rise.0, "2700");
        *at = ["300".into(), "4300".into(), "0".into()];
        f.stale = true;
    }
    calm(&mut h);
    shot(&mut h, "cad-treppe");
    key(&mut h, Key::Enter);
    calm(&mut h);
    sound(&h);
    assert!(deck(&h) < was);
    // Möbel an die Wand klicken.
    h.state_mut().cad_run(CadCmd::Furnish);
    for _ in 0..30 {
        h.step();
    }
    shot(&mut h, "cad-moebel");
    key(&mut h, Key::Enter);
    calm(&mut h);
    let d = h.state_mut().mm().unwrap();
    for (p, at, turn) in [(Piece::Sofa, [6880.0, 2000.0], 270.0), (Piece::DoubleBed, [5400.0, 4850.0], 0.0), (Piece::Stove, [700.0, 150.0], 180.0)] {
        d.design.add("x", Kind::Furnish { piece: p, on: PlaneRef::Xy, at: [at[0].into(), at[1].into(), 0.0.into()], turn: Into::into(turn), size: p.size().map(Into::into) }).unwrap();
    }
    d.touch();
    let ground = d.floors()[0].bodies.len();
    assert!(ground > 10, "{ground}");
    d.floor_solo(0);
    calm(&mut h);
    h.state_mut().cad_run(CadCmd::Home);
    calm(&mut h);
    shot(&mut h, "cad-erdgeschoss");
    // Ein Klick auf die Innenseite einer Wand stellt das Stück mit dem Rücken daran.
    h.state_mut().cad_run(CadCmd::Furnish);
    h.run_steps(3);
    click(&mut h, [2500.0, 4900.0, 2000.0]);
    calm(&mut h);
    let Mode::Form(f) = &h.state().m().unwrap().mode else { panic!() };
    let Kind::Furnish { at, turn, .. } = &f.kind else { panic!() };
    let v = [&at[0], &at[1], turn].map(|n| n.plain().unwrap());
    assert!((v[0] - 2500.0).abs() < 30.0 && (v[1] - 4900.0).abs() < 1.0 && v[2] == 0.0, "{v:?}");
    shot(&mut h, "cad-moebel-wand");
    h.state_mut().cad_rest();
    calm(&mut h);
    h.state_mut().mm().unwrap().floor_solo(0);
    h.state_mut().cad_run(CadCmd::Roof);
    calm(&mut h);
    shot(&mut h, "cad-dach");
    key(&mut h, Key::Enter);
    calm(&mut h);
    sound(&h);
    assert!(h.state().m().unwrap().design.state().bounds().max[2] > 7000.0);
    // Je Geschoss ein Blatt, mit dem Namen des Raums.
    h.state_mut().cad_run(CadCmd::FloorPlan);
    calm(&mut h);
    shot(&mut h, "cad-grundriss-geschoss");
    let d = h.state().m().unwrap();
    assert_eq!(d.design.model.sheets.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Grundriss: Erdgeschoss", "Grundriss: 1. Obergeschoss"]);
    let svg = String::from_utf8(pixelflop::cad::tools::encode(d, "svg", &[], Some(d.design.model.sheets[0].id)).unwrap()).unwrap();
    assert!(svg.contains("m²"));
    // Alles übersteht das Speichern.
    let m = pixelflop_cad::io::load(&pixelflop_cad::io::save(&d.design.model, None).unwrap()).unwrap();
    assert_eq!((m.storeys.len(), m.rooms.len(), m.steps.len()), (1, 1, d.design.model.steps.len()));
}

/// Mitte eines Knopfs mit diesem Namen.
fn middle(h: &H, name: &str) -> Pos2 {
    h.get_all_by_label(name).last().unwrap_or_else(|| panic!("{name}")).rect().center()
}
fn step_ids(h: &H) -> Vec<u32> {
    model(h).design.model.steps.iter().map(|s| s.id).collect()
}
/// Mausklick mit gehaltenen Tasten.
fn click_with(h: &mut H, q: Pos2, button: PointerButton, modifiers: Modifiers) {
    h.event(Event::PointerMoved(q));
    h.run_steps(2);
    h.event_modifiers(Event::PointerButton { pos: q, button, pressed: true, modifiers }, modifiers);
    h.step();
    h.event_modifiers(Event::PointerButton { pos: q, button, pressed: false, modifiers }, modifiers);
    h.run_steps(30);
}
/// Vier Quader nacheinander, der letzte verrundet den ersten.
fn row_of_steps() -> H {
    use serde_json::json;
    let mut h = scene(json!([boxed([0.0; 3], [40.0, 30.0, 20.0]), boxed([60.0, 0.0, 0.0], [20.0, 20.0, 30.0]), boxed([-50.0, 0.0, 0.0], [20.0, 20.0, 10.0]), {"type": "fillet", "edges": [{"at": [20, 0, 20]}], "r": 3}]));
    let d = h.state_mut().mm().unwrap();
    for (s, n) in d.design.model.steps.iter_mut().zip(["Platte", "Turm", "Fuß", "Rundung"]) {
        s.name = n.into();
    }
    d.touch();
    h.run_steps(3);
    h
}

#[test]
fn timeline_marker_and_steps_follow_the_mouse() {
    let mut h = row_of_steps();
    let ids = step_ids(&h);
    // Marke zwischen Turm und Fuß ziehen
    let from = middle(&h, "Zeitmarke");
    let to = middle(&h, "Turm") + vec2(17.5, 0.0);
    press(&mut h, from, to);
    assert_eq!(model(&h).marker(), 2);
    shot(&mut h, "time-mark");
    key(&mut h, Key::Escape);
    let (a, b) = (middle(&h, "Zeitmarke"), middle(&h, "Rundung") + vec2(40.0, 0.0));
    press(&mut h, a, b);
    assert_eq!(model(&h).marker(), 4);
    // Ein Klick und einer mit Umschalt wählen den ganzen Bereich.
    let (a, b) = (middle(&h, "Turm"), middle(&h, "Fuß"));
    press(&mut h, a, a);
    click_with(&mut h, b, PointerButton::Primary, Modifiers::SHIFT);
    assert_eq!(model(&h).picked_steps(), ids[1..3]);
    shot(&mut h, "time-range");
    // Beide zusammen an den Anfang
    let first = middle(&h, "Platte") - vec2(17.0, 0.0);
    press(&mut h, b, first);
    assert_eq!(step_ids(&h), [ids[1], ids[2], ids[0], ids[3]]);
    // Die Rundung braucht die Platte und bleibt liegen.
    h.state_mut().course(pixelflop::cad::timeline::Do::Order(vec![ids[3]], 0, Some(None)));
    assert_eq!(step_ids(&h)[3], ids[3]);
    assert!(h.state().toasts.iter().any(|t| t.text.contains("„Rundung“ braucht „Platte“")));
}
#[test]
fn timeline_folders_lists_and_large_view() {
    let mut h = row_of_steps();
    let ids = step_ids(&h);
    h.state_mut().course(pixelflop::cad::timeline::Do::Choose(ids[1..3].to_vec()));
    h.run_steps(2);
    h.event_modifiers(Event::Key { key: Key::G, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND }, Modifiers::COMMAND);
    h.run_steps(4);
    assert!(h.state().cad.naming.is_some(), "ein neuer Ordner fragt gleich nach dem Namen");
    typed(&mut h, "Stützen");
    shot(&mut h, "time-naming");
    key(&mut h, Key::Enter);
    let m = &model(&h).design.model;
    assert_eq!((m.groups.len(), m.groups[0].name.as_str(), m.inside(m.groups[0].id)), (1, "Stützen", ids[1..3].to_vec()));
    shot(&mut h, "time-folder");
    for (c, n) in [(CadCmd::StepsList, "time-list"), (CadCmd::StepsWide, "time-large")] {
        h.state_mut().cad_run(c);
        h.run_steps(4);
        shot(&mut h, n);
    }
    // Zuklappen am Pfeil der Liste, der Ordner zeigt dann nur noch seinen Namen.
    let r = h.get_all_by_label("Stützen").last().unwrap().rect();
    press(&mut h, r.left_center() + vec2(16.0, 0.0), r.left_center() + vec2(16.0, 0.0));
    assert!(model(&h).design.model.groups[0].shut);
    shot(&mut h, "time-shut");
    h.state_mut().course(pixelflop::cad::timeline::Do::Choose(vec![ids[3]]));
    h.run_steps(3);
    shot(&mut h, "time-props");
    // Rechtsklick auf die Rundung
    let q = middle(&h, "Rundung");
    click_with(&mut h, q, PointerButton::Secondary, Modifiers::NONE);
    h.get_by_label("In Fase umwandeln");
    shot(&mut h, "time-menu");
    h.get_by_label("In Fase umwandeln").click();
    h.run_steps(4);
    assert!(matches!(model(&h).design.model.steps[3].kind, Kind::Chamfer { .. }));
    // Was die Platte braucht, wird vor dem Löschen gezeigt.
    h.state_mut().course(pixelflop::cad::timeline::Do::Del(vec![ids[0]]));
    h.run_steps(3);
    shot(&mut h, "time-delete");
    assert_eq!(step_ids(&h).len(), 4);
    h.get_all_by_label("Löschen").last().unwrap().click();
    h.run_steps(4);
    assert_eq!(step_ids(&h), ids[1..3]);
}
#[test]
fn timeline_shows_components_and_copies_steps() {
    use pixelflop::cad::timeline::Do;
    let mut h = hinge();
    h.state_mut().cad_run(CadCmd::Joint);
    calm(&mut h);
    click(&mut h, [-12.0 + 5.2, 50.0, 6.0]);
    click(&mut h, [-30.0, 0.0, 16.0]);
    calm(&mut h);
    h.state_mut().cad_run(CadCmd::StepsWide);
    let id = step_ids(&h)[3];
    if !matches!(model(&h).mode, Mode::Idle) {
        h.state_mut().cad_rest();
    }
    let first = step_ids(&h)[0];
    h.state_mut().course(Do::Tag(vec![first], Some([224, 74, 74])));
    h.state_mut().course(Do::Choose(vec![id]));
    h.run_steps(3);
    shot(&mut h, "time-parts");
    assert_eq!(model(&h).design.homes().iter().flatten().collect::<std::collections::BTreeSet<_>>().len(), 2);
    // Skizze und Körper kopieren: Die Kopie beruht auf der neuen Skizze.
    let mut h = new_model(Theme::Light);
    bracket(&mut h);
    calm(&mut h);
    let ids = step_ids(&h);
    h.state_mut().course(Do::Choose(vec![ids[1]]));
    h.run_steps(3);
    assert!(model(&h).design.needs(ids[1]).contains(&ids[0]));
    shot(&mut h, "time-kin");
    h.state_mut().course(Do::Choose(ids[..2].to_vec()));
    h.state_mut().cad_job(pixelflop::cad::menu::Job::Copy);
    h.state_mut().cad_job(pixelflop::cad::menu::Job::Paste);
    h.run_steps(3);
    let new = step_ids(&h)[ids.len()..].to_vec();
    assert_eq!((new.len(), model(&h).design.needs(new[1])), (2, vec![new[0]]));
    assert_eq!(model(&h).picked_steps(), new);
    // Ein Maß der Skizze direkt in den Eigenschaften ändern
    h.state_mut().course(Do::Sizes(ids[0]));
    h.run_steps(4);
    shot(&mut h, "time-sizes");
}
/// Klickt einen Eintrag eines offenen Menüs, dessen Name so beginnt.
fn choose(h: &mut H, name: &str) {
    let q = h.query_all_by(|x| x.role() == accesskit::Role::Button && x.label().is_some_and(|l| l == name || l.starts_with(name) && name.ends_with(':'))).last().unwrap_or_else(|| panic!("{name}")).rect().center();
    click_with(h, q, PointerButton::Primary, Modifiers::NONE);
}
fn bar(h: &H, n: &str, low: bool) -> Option<egui::Rect> {
    h.query_all_by(|x| x.role() == accesskit::Role::Button && x.label().as_deref() == Some(n)).map(|x| x.rect()).find(|r| (r.min.y > 120.0) == low)
}

#[test]
fn tools_offer_options_on_right_click() {
    let mut h = scene(serde_json::json!([boxed([0.0; 3], [40.0, 30.0, 20.0])]));
    let second = |h: &mut H, r: egui::Rect| click_with(h, r.center(), PointerButton::Secondary, Modifiers::NONE);
    let fillet = |h: &H| bar(h, "Verrunden", false).unwrap();
    let r = fillet(&h);
    second(&mut h, r);
    shot(&mut h, "cad-werkzeug-menue");
    // Startwert wählen; der nächste Schritt fängt damit an.
    choose(&mut h, "Startwert:");
    shot(&mut h, "cad-werkzeug-startwert");
    choose(&mut h, "5 mm");
    assert_eq!(h.state().set.ways.start["Fillet"].size.as_deref(), Some("5"));
    assert!(bar(&h, "Favorit", true).is_none(), "das Menü ist zu");
    h.state_mut().cad_run(CadCmd::Fillet);
    calm(&mut h);
    let Mode::Form(f) = &model(&h).mode else { panic!() };
    assert!(matches!(&f.kind, Kind::Fillet { r, .. } if r.0 == "5"));
    h.state_mut().form_end(false);
    calm(&mut h);
    // Klein zeigen, als Favorit anheften, aus der Leiste nehmen.
    for n in ["Klein anzeigen", "Favorit", "Aus der Leiste nehmen"] {
        let r = fillet(&h);
        second(&mut h, r);
        choose(&mut h, n);
        if n == "Klein anzeigen" {
            assert!(fillet(&h).width() < 40.0);
        }
    }
    assert!(bar(&h, "Verrunden", false).is_none() && bar(&h, "Favorit: Verrunden", false).is_some());
    shot(&mut h, "cad-werkzeug-favorit");
    // Im Aufklappmenü erscheinen die Optionen an derselben Stelle; der Weg zurück führt zur Liste.
    h.get_by_role_and_label(accesskit::Role::Button, "Ändern …").click();
    h.run_steps(4);
    let r = bar(&h, "Verrunden", true).unwrap();
    second(&mut h, r);
    shot(&mut h, "cad-werkzeug-liste");
    choose(&mut h, "Zurück zur Liste");
    let r = bar(&h, "Verrunden", true).unwrap();
    second(&mut h, r);
    choose(&mut h, "In die Leiste legen");
    assert!(bar(&h, "Verrunden", false).is_some() && h.state().cad.options.is_none());
    // Verwandte Werkzeuge starten sofort.
    let r = fillet(&h);
    second(&mut h, r);
    choose(&mut h, "Verwandte Werkzeuge");
    choose(&mut h, "Fase");
    assert!(matches!(&model(&h).mode, Mode::Form(f) if matches!(f.kind, Kind::Chamfer { .. })));
    h.state_mut().form_end(false);
    calm(&mut h);
    // Ein fester Verbund gilt für neue Körper und bleibt beim Ändern der Auswahl stehen.
    h.state_mut().tool_do(pixelflop::cad::ribbon::For::Op(CadCmd::Box, Some(pixelflop_cad::solid::Op::New)));
    h.state_mut().cad_run(CadCmd::Box);
    calm(&mut h);
    assert!(matches!(&model(&h).mode, Mode::Form(f) if matches!(f.kind, Kind::Primitive { op: pixelflop_cad::solid::Op::New, .. })));
    h.state_mut().form_end(false);
    // Eigener Wert mit Rechnung, ein Unsinn lässt sich nicht bestätigen.
    h.state_mut().tool_do(pixelflop::cad::ribbon::For::Ask(CadCmd::Shell));
    h.run_steps(5);
    shot(&mut h, "cad-werkzeug-wert");
    h.state_mut().dialog = None;
    // Alles übersteht das Sichern.
    let kept: pixelflop::settings::Settings = serde_json::from_str(&serde_json::to_string(&h.state().set).unwrap()).unwrap();
    assert!(kept.ways == h.state().set.ways && kept.ways.is_small(CadCmd::Fillet));
}

#[test]
fn tool_keys_are_changed_from_the_menu() {
    let mut h = scene(serde_json::json!([boxed([0.0; 3], [40.0, 30.0, 20.0])]));
    let r = bar(&h, "Verrunden", false).unwrap();
    click_with(&mut h, r.center(), PointerButton::Secondary, Modifiers::NONE);
    choose(&mut h, "Taste ändern …");
    assert_eq!(h.state().cust.rec.as_deref(), Some("Cad.Fillet"));
    shot(&mut h, "cad-werkzeug-taste");
    // Die Taste gehörte dem Extrudieren und wechselt.
    key(&mut h, Key::E);
    h.run_steps(3);
    assert_eq!((CadCmd::Fillet.key(), CadCmd::Extrude.key()), ("E", ""));
    h.state_mut().dialog = None;
    h.run_steps(3);
    key(&mut h, Key::E);
    calm(&mut h);
    assert!(matches!(&model(&h).mode, Mode::Form(f) if matches!(f.kind, Kind::Fillet { .. })));
    h.state_mut().set.keys.clear();
    pixelflop::custom::apply(&h.state().set);
    assert_eq!(CadCmd::Extrude.key(), "E");
}

#[test]
fn view_menu_helps_while_a_tool_runs() {
    let mut h = scene(serde_json::json!([boxed([0.0; 3], [40.0, 30.0, 20.0])]));
    h.state_mut().set.simple = false;
    let second = |h: &mut H, q: Pos2| click_with(h, q, PointerButton::Secondary, Modifiers::NONE);
    // Fläche: der Schritt, aus dem sie stammt.
    let top = at(&h, [5.0, 5.0, 20.0]);
    second(&mut h, top);
    shot(&mut h, "cad-menue-flaeche");
    choose(&mut h, "Schritt „Grundkörper 1“");
    shot(&mut h, "cad-menue-herkunft");
    choose(&mut h, "Bearbeiten");
    assert!(matches!(model(&h).mode, Mode::Form(_)));
    h.state_mut().form_end(false);
    h.state_mut().mm().unwrap().sel.clear();
    h.state_mut().cad_run(CadCmd::Fillet);
    calm(&mut h);
    let edge = at(&h, [0.0, -15.0, 20.0]);
    click_with(&mut h, edge, PointerButton::Primary, Modifiers::NONE);
    let held = |h: &H| match &model(h).mode {
        Mode::Form(f) => match &f.kind {
            Kind::Fillet { edges, .. } => edges.len(),
            _ => 99,
        },
        _ => 99,
    };
    assert_eq!(held(&h), 1);
    second(&mut h, top);
    shot(&mut h, "cad-menue-werkzeug");
    choose(&mut h, "Auswahl leeren");
    assert_eq!(held(&h), 0);
    click_with(&mut h, edge, PointerButton::Primary, Modifiers::NONE);
    second(&mut h, top);
    choose(&mut h, "Fertig");
    calm(&mut h);
    assert!(matches!(model(&h).mode, Mode::Idle) && model(&h).design.model.steps.len() == 2);
    h.state_mut().cad_run(CadCmd::Shell);
    calm(&mut h);
    second(&mut h, top);
    choose(&mut h, "Abbrechen");
    assert!(matches!(model(&h).mode, Mode::Idle) && model(&h).design.model.steps.len() == 2);
    // Leerer Raum: Favoriten, Rückgängig und der Tausch der Sichtbarkeit.
    h.state_mut().tool_do(pixelflop::cad::ribbon::For::Like(CadCmd::Hole));
    h.state_mut().mm().unwrap().sel.clear();
    second(&mut h, pos2(330.0, 680.0));
    shot(&mut h, "cad-menue-leer");
    assert!(bar(&h, "Bohrung", true).is_some());
    choose(&mut h, "Ein- und Ausgeblendetes tauschen");
    let id = model(&h).design.state().bodies[0].id;
    assert!(model(&h).look(id).unwrap().hidden);
}
