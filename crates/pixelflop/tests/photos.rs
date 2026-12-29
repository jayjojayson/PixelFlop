//! Der Fotobereich, bedient ohne Fenster: Übersicht, Bewerten, Entwickeln, Serien, Umbenennen, Ausgabe.
//!
//! Mit `PIXELFLOP_SHOTS=<Ordner>` legen die Tests Bildschirmfotos ab.

use eframe::egui::*;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use pixelflop::app::App;
use pixelflop::commands::Cmd;
use pixelflop::dialogs::Dialog;
use pixelflop::more::{Ask, Extra};
use pixelflop::photos::ask::PicsAsk;
use pixelflop::photos::{Half, Place, View};
use pixelflop::settings::Settings;
use pixelflop::theme::Theme;
use pixelflop_core::buffer::PixelBuf;
use pixelflop_core::io::flat;
use pixelflop_core::meta::{FileInfo, Shot};
use pixelflop_core::photo;
use pixelflop_core::shelf::{self, Kind};
use std::path::{Path, PathBuf};
use std::sync::Once;

#[path = "../../pixelflop-core/tests/common/dng.rs"]
mod dng;

type H = Harness<'static, App>;

fn home() -> PathBuf {
    static ONCE: Once = Once::new();
    let d = std::env::temp_dir().join(format!("pixelflop-photos-{}", std::process::id()));
    ONCE.call_once(|| {
        let _ = std::fs::remove_dir_all(&d);
        pixelflop::settings::use_home(d.join("home"));
    });
    d
}
fn app(theme: Theme) -> H {
    home();
    let mut h = Harness::builder().with_size(vec2(1440.0, 900.0)).with_pixels_per_point(1.0).wgpu().build_eframe(move |cc| {
        let set = Settings { theme, lang: Some(pixelflop::lang::Lang::De), check_updates: false, monitor: "-".into(), ..Default::default() };
        let mut a = App::new(&cc.egui_ctx, set);
        a.use_gpu(cc.wgpu_render_state.as_ref());
        a
    });
    h.run_steps(3);
    h
}
/// Wartet, bis alle Fotos gelesen und alle Bilder da sind.
fn settle(h: &mut H) {
    let start = std::time::Instant::now();
    let mut calm = 0;
    while calm < 4 {
        assert!(start.elapsed().as_secs() < 120, "Fotos hängen");
        h.step();
        let a = h.state();
        calm = if a.busy.is_empty() && !(a.pics.on && a.pics.waiting()) { calm + 1 } else { 0 };
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}
fn shot(h: &mut H, name: &str) {
    let Some(dir) = std::env::var_os("PIXELFLOP_SHOTS") else { return };
    h.run_steps(4);
    std::fs::create_dir_all(&dir).unwrap();
    h.render().unwrap().save(Path::new(&dir).join(format!("{name}.png"))).unwrap();
}
fn key(h: &mut H, k: Key, m: Modifiers) {
    h.key_press_modifiers(m, k);
    h.run_steps(3);
}

/// Landschaft mit wechselndem Licht. `gain` belichtet, `blur` macht unscharf.
fn land(seed: i32, gain: f32, blur: f32) -> PixelBuf {
    let (w, h) = if seed % 5 == 3 { (600, 900) } else { (960, 640) };
    let r = |n: i32| pixelflop_core::filters::rnd(seed, n, 11u32);
    let hue = |c: [f32; 3], t: f32| [c[0] * (0.75 + 0.5 * r(1)) + t, c[1] * (0.75 + 0.5 * r(2)) + t, c[2] * (0.75 + 0.5 * r(3)) + t];
    let (top, low, ground) = (hue([70.0, 120.0, 200.0], 0.0), hue([245.0, 190.0, 150.0], 0.0), hue([60.0, 90.0, 60.0], 0.0));
    let (sx, sy) = (w as f32 * (0.2 + 0.6 * r(4)), h as f32 * (0.2 + 0.25 * r(5)));
    let mut b = PixelBuf::new(w, h);
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let (fx, fy) = (x as f32, y as f32 / h as f32);
            let mut c = [0, 1, 2].map(|i| top[i] + (low[i] - top[i]) * (fy / 0.6).min(1.0));
            let d = ((fx - sx).powi(2) + (y as f32 - sy).powi(2)).sqrt();
            c = c.map(|v| v + (255.0 - v) * (1.0 - d / 240.0).max(0.0).powi(2));
            for l in 0..4 {
                let edge = 0.45 + l as f32 * 0.13 + 0.07 * (fx * 0.006 * (1.0 + l as f32) + r(6 + l) * 9.0).sin() + 0.02 * (fx * 0.05 + r(l) * 5.0).sin();
                if fy > edge {
                    let k = 1.0 - l as f32 * 0.22;
                    let n = pixelflop_core::filters::rnd(x / 2, y / 2, (seed + l) as u32) * 26.0;
                    c = [0, 1, 2].map(|i| ground[i] * k + low[i] * 0.25 * k + n * k);
                }
            }
            let c = c.map(|v| (v * gain).clamp(0.0, 255.0) as u8);
            b.set(x, y, [c[0], c[1], c[2], 255]);
        }
    }
    if blur > 0.0 { pixelflop_core::filters::gaussian(&b, blur) } else { b }
}
struct Take<'a> {
    name: &'a str,
    seed: i32,
    at: &'a str,
    time: f64,
    gain: f32,
    blur: f32,
}
fn take<'a>(name: &'a str, seed: i32, at: &'a str) -> Take<'a> {
    Take { name, seed, at, time: 0.004, gain: 1.0, blur: 0.0 }
}
fn write(dir: &Path, t: Take) -> PathBuf {
    let s = Shot { model: "Kamera X".into(), make: "Muster".into(), lens: "24-70mm F2.8".into(), taken: t.at.into(), time: t.time, aperture: 8.0, iso: if t.seed % 2 == 0 { 100 } else { 1600 }, focal: 35.0, ..Default::default() };
    let o = flat::ExportOptions { format: flat::Format::Jpeg, quality: 92, info: FileInfo { shot: Some(Box::new(s)), ..Default::default() }, ..Default::default() };
    let p = dir.join(t.name);
    std::fs::write(&p, flat::encode(&land(t.seed, t.gain, t.blur), &Default::default(), &o).unwrap()).unwrap();
    p
}
/// Ordner mit einer Serie, einer Belichtungsreihe, einzelnen Bildern und einer Kameradatei.
fn folder(name: &str) -> PathBuf {
    let d = home().join(name);
    std::fs::create_dir_all(d.join("Berge")).unwrap();
    write(&d, Take { blur: 2.5, ..take("DSC_0101.jpg", 1, "2025-08-14T09:12:01") });
    write(&d, take("DSC_0102.jpg", 1, "2025-08-14T09:12:01"));
    write(&d, Take { blur: 1.2, ..take("DSC_0103.jpg", 1, "2025-08-14T09:12:02") });
    write(&d, Take { time: 0.002, gain: 0.5, ..take("DSC_0104.jpg", 2, "2025-08-14T10:30:00") });
    write(&d, Take { time: 0.008, ..take("DSC_0105.jpg", 2, "2025-08-14T10:30:00") });
    write(&d, Take { time: 0.033, gain: 1.9, ..take("DSC_0106.jpg", 2, "2025-08-14T10:30:01") });
    for i in 3..10 {
        let (n, t) = (format!("DSC_{:04}.jpg", 104 + i), format!("2025-08-{:02}T1{}:05:00", 12 + i, i % 10));
        write(&d, take(&n, i, &t));
    }
    write(&d.join("Berge"), take("Gipfel.jpg", 20, "2025-08-20T06:00:00"));
    d
}
fn pick(h: &mut H, names: &[&str]) {
    let a = h.state_mut();
    a.pics.sel = a.pics.all.iter().filter(|p| names.contains(&p.name().as_str())).map(|p| p.path.clone()).collect();
    assert_eq!(a.pics.sel.len(), names.len());
    a.pics.cur = a.pics.sel.first().cloned();
    h.run_steps(2);
}

#[test]
fn browse_rate_filter_and_compare() {
    let d = folder("browse");
    let before = std::fs::read(d.join("DSC_0101.jpg")).unwrap();
    let mut h = app(Theme::Dark);
    shot(&mut h, "start");
    h.get_by_label("Fotos verwalten").click();
    h.run_steps(3);
    assert!(h.state().pics.on);
    shot(&mut h, "fotos-leer");
    h.state_mut().photo_folder(d.clone());
    settle(&mut h);
    assert_eq!(h.state().pics.shown.len(), 13);
    let g = &h.state().pics.groups;
    assert_eq!(g.iter().map(|g| (g.kind, g.items.len())).collect::<Vec<_>>(), [(Kind::Burst, 3), (Kind::Bracket, 3)]);
    assert!(g[0].items[g[0].best].ends_with("DSC_0102.jpg"));

    // Mit der Maus und den Tasten bewerten.
    h.get_by_label("DSC_0107.jpg").click();
    h.run_steps(3);
    assert_eq!(h.state().pics.sel.len(), 1);
    key(&mut h, Key::Num4, Modifiers::NONE);
    key(&mut h, Key::Num8, Modifiers::NONE);
    key(&mut h, Key::ArrowRight, Modifiers::NONE);
    key(&mut h, Key::Num5, Modifiers::NONE);
    key(&mut h, Key::ArrowRight, Modifiers::NONE);
    key(&mut h, Key::X, Modifiers::NONE);
    settle(&mut h);
    let m = shelf::side(&d.join("DSC_0107.jpg")).unwrap();
    assert_eq!((m.info.rating, m.label), (4, 3));
    assert_eq!(shelf::side(&d.join("DSC_0108.jpg")).unwrap().info.rating, 5);
    assert_eq!(h.state().pics.shown.len(), 12, "Aussortierte verschwinden");
    key(&mut h, Key::Z, Modifiers::COMMAND);
    settle(&mut h);
    assert_eq!(h.state().pics.shown.len(), 13);
    pick(&mut h, &["DSC_0107.jpg", "DSC_0108.jpg"]);
    h.state_mut().photo_mark(&[d.join("DSC_0107.jpg"), d.join("DSC_0108.jpg")], |s| s.info.keywords = vec!["Küste".into(), "Sommer".into()]);
    settle(&mut h);
    shot(&mut h, "fotos");
    h.state_mut().pics.filter.stars = 5;
    h.state_mut().pics.touch();
    settle(&mut h);
    assert_eq!(h.state().pics.shown.len(), 1);
    h.state_mut().pics.filter = shelf::Filter { text: "iso>800".into(), ..Default::default() };
    h.state_mut().pics.touch();
    settle(&mut h);
    assert!((4..13).contains(&h.state().pics.shown.len()));
    h.state_mut().pics.filter = Default::default();
    h.state_mut().set.photo.stack = true;
    h.state_mut().pics.touch();
    settle(&mut h);
    assert_eq!(h.state().pics.shown.len(), 9);
    h.state_mut().set.photo.stack = false;
    h.state_mut().pics.touch();
    settle(&mut h);

    // Ein Foto einer Serie genügt für den Vergleich.
    pick(&mut h, &["DSC_0102.jpg"]);
    key(&mut h, Key::C, Modifiers::NONE);
    assert!(h.state().pics.view == View::Compare && h.state().pics.sel.len() == 3);
    settle(&mut h);
    shot(&mut h, "fotos-vergleich");
    key(&mut h, Key::Escape, Modifiers::NONE);
    key(&mut h, Key::Enter, Modifiers::NONE);
    assert!(h.state().pics.view == View::Single);
    settle(&mut h);

    // Diaschau
    h.state_mut().set.photo.pause = 0.5;
    key(&mut h, Key::S, Modifiers::NONE);
    for _ in 0..40 {
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let at = h.state().pics.show.as_ref().expect("läuft").at;
    assert!(at > 0, "blättert von selbst");
    shot(&mut h, "fotos-diaschau");
    key(&mut h, Key::Escape, Modifiers::NONE);
    assert!(h.state().pics.show.is_none());

    // Unterordner und zurück zum Bildbereich
    h.state_mut().set.photo.deep = true;
    h.state_mut().run(Cmd::X(Extra::PicsReload));
    settle(&mut h);
    assert_eq!(h.state().pics.all.len(), 14);
    assert_eq!(std::fs::read(d.join("DSC_0101.jpg")).unwrap(), before);
    h.get_by_label("Zur Bildbearbeitung").click();
    h.run_steps(3);
    assert!(!h.state().pics.on);
}

#[test]
fn many_photos_are_developed_together() {
    let d = folder("batch");
    let mut h = app(Theme::Dark);
    h.state_mut().photo_folder(d.clone());
    settle(&mut h);
    let names = ["DSC_0107.jpg", "DSC_0108.jpg", "DSC_0109.jpg", "DSC_0110.jpg"];
    let dev = |n: &str| shelf::side(&d.join(n)).and_then(|s| s.develop).map_or(vec![0.0; photo::COUNT], |r| r.v);
    pick(&mut h, &names);
    h.state_mut().set.photo.thumb = 150.0;
    h.get_by_label("4 Fotos gemeinsam einstellen");
    // Ein Zug am Regler gilt für alle, die Vorschauen gehen schon dabei mit.
    let s = h.get_by_label("Temperatur").rect();
    let a = s.center() + vec2(-115.0, 20.0);
    let b = a + vec2(40.0, 0.0);
    let hold = |h: &mut H, p: Pos2, down: bool| {
        h.event(Event::PointerMoved(p));
        h.run_steps(2);
        h.event(Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: down, modifiers: Modifiers::NONE });
        h.run_steps(2);
    };
    hold(&mut h, a, true);
    h.event(Event::PointerMoved(b));
    settle(&mut h);
    assert!(names.iter().all(|n| dev(n)[0] == 0.0), "erst beim Loslassen in die Datei");
    shot(&mut h, "fotos-stapel");
    hold(&mut h, b, false);
    settle(&mut h);
    let v = dev(names[0])[0];
    assert!(v != 0.0 && names.iter().all(|n| dev(n)[0] == v), "{v}");
    assert_eq!(dev("DSC_0111.jpg")[0], 0.0);
    // Mit Unterschieden wandert jedes Foto um denselben Betrag.
    h.state_mut().photo_develop(vec![d.join(names[1])], { let mut n = vec![0.0; photo::COUNT]; n[0] = v / 2.0; n }, vec![0]);
    h.get_by_label("Unterschiede behalten").click();
    settle(&mut h);
    hold(&mut h, b, true);
    hold(&mut h, b + vec2(10.0, 0.0), false);
    settle(&mut h);
    let (x, y) = (dev(names[0])[0], dev(names[1])[0]);
    assert!(x != v && (x - y - v / 2.0).abs() < 0.02, "{v} {x} {y}");
    // Kopieren und mit einem Schritt in andere einfügen
    pick(&mut h, &names[..1]);
    h.state_mut().run(Cmd::Copy);
    pick(&mut h, &["DSC_0111.jpg", "DSC_0112.jpg"]);
    h.state_mut().run(Cmd::Paste);
    settle(&mut h);
    assert!(dev("DSC_0111.jpg") == dev(names[0]) && dev("DSC_0112.jpg") == dev(names[0]));
    h.state_mut().run(Cmd::Undo);
    settle(&mut h);
    assert!(dev("DSC_0111.jpg")[0] == 0.0 && dev("DSC_0112.jpg")[0] == 0.0);
}

#[test]
fn develop_transfers_and_opens() {
    let d = folder("develop");
    std::fs::write(d.join("RAW_1.dng"), dng::dng(600, 400, 1, |x, y| [0.1 + x as f32 / 1500.0, 0.25, 0.1 + y as f32 / 1200.0])).unwrap();
    let before = std::fs::read(d.join("DSC_0107.jpg")).unwrap();
    let mut h = app(Theme::Modern);
    h.state_mut().photo_folder(d.clone());
    settle(&mut h);
    pick(&mut h, &["DSC_0107.jpg"]);
    key(&mut h, Key::Enter, Modifiers::NONE);
    settle(&mut h);
    let mut v = vec![0.0; photo::COUNT];
    (v[0], v[2], v[4], v[5], v[10]) = (25.0, 0.4, -40.0, 45.0, 35.0);
    h.state_mut().photo_develop(vec![d.join("DSC_0107.jpg")], v.clone(), (0..photo::COUNT).collect());
    settle(&mut h);
    shot(&mut h, "fotos-entwicklung");
    assert_eq!(h.state().photo_values(&d.join("DSC_0107.jpg")).unwrap(), v);

    // Kopieren und nur das Licht übertragen, auch auf eine Kameradatei.
    h.state_mut().run(Cmd::X(Extra::PicsCopy));
    h.state_mut().run(Cmd::X(Extra::PicsGrid));
    pick(&mut h, &["DSC_0108.jpg", "DSC_0109.jpg", "RAW_1.dng"]);
    h.state_mut().run(Cmd::X(Extra::PicsPaste));
    let Some(Dialog::Ask(Ask::Pics(PicsAsk::Paste { on, .. }))) = &mut h.state_mut().dialog else { panic!() };
    *on = [false, true, false, false, false];
    h.run_steps(3);
    shot(&mut h, "fotos-uebertragen");
    h.get_by_label("Übertragen").click();
    settle(&mut h);
    let raw = shelf::side(&d.join("RAW_1.dng")).unwrap().develop.unwrap().v;
    assert_eq!((raw[2], raw[4]), (v[2], v[4]));
    let j = shelf::side(&d.join("DSC_0109.jpg")).unwrap().develop.unwrap().v;
    assert_eq!((j[0], j[2], j[10]), (0.0, v[2], 0.0));
    key(&mut h, Key::Z, Modifiers::COMMAND);
    settle(&mut h);
    assert!(shelf::side(&d.join("DSC_0109.jpg")).is_none_or(|s| s.develop.is_none()), "ein Schritt für alle");
    key(&mut h, Key::Z, Modifiers::COMMAND | Modifiers::SHIFT);
    settle(&mut h);
    assert!(shelf::side(&d.join("DSC_0109.jpg")).unwrap().develop.is_some());

    // Ein entwickeltes JPEG öffnet sich ohne Pfad, die Kameradatei mit ihren Werten.
    pick(&mut h, &["DSC_0107.jpg"]);
    h.state_mut().run(Cmd::X(Extra::PicsEdit));
    settle(&mut h);
    assert!(!h.state().pics.on && h.state().d().unwrap().path.is_none());
    h.state_mut().run(Cmd::X(Extra::Photos));
    settle(&mut h);
    pick(&mut h, &["RAW_1.dng"]);
    h.state_mut().run(Cmd::X(Extra::PicsEdit));
    settle(&mut h);
    assert_eq!(h.state().d().unwrap().raw.as_ref().unwrap().values[2], v[2]);
    assert_eq!(std::fs::read(d.join("DSC_0107.jpg")).unwrap(), before, "Original unverändert");
}

#[test]
fn rename_collect_and_output() {
    let d = folder("output");
    let mut h = app(Theme::Light);
    h.state_mut().photo_folder(d.clone());
    settle(&mut h);
    let all = ["DSC_0104.jpg", "DSC_0105.jpg", "DSC_0106.jpg"];
    pick(&mut h, &all);
    h.state_mut().photo_mark(&[d.join("DSC_0105.jpg")], |s| s.info.rating = 3);
    h.state_mut().run(Cmd::X(Extra::PicsCollect));
    let Some(Dialog::Ask(Ask::Pics(PicsAsk::Collect { name, .. }))) = &mut h.state_mut().dialog else { panic!() };
    *name = "Auswahl".into();
    h.run_steps(2);
    h.get_by_label("OK").click();
    settle(&mut h);
    h.state_mut().run(Cmd::X(Extra::PicsRename));
    h.run_steps(3);
    shot(&mut h, "fotos-umbenennen");
    h.get_by_label("Umbenennen").click();
    settle(&mut h);
    let new = d.join("2025-08-14_0002.jpg");
    assert_eq!(shelf::side(&new).unwrap().info.rating, 3, "die Begleitdatei zieht mit");
    assert!(!d.join("DSC_0105.jpg").exists());
    h.state_mut().photo_place(Place::Collection(0));
    settle(&mut h);
    assert_eq!(h.state().pics.shown.len(), 3, "die Sammlung kennt die neuen Namen");
    h.state_mut().photo_place(Place::Folder(d.clone()));
    settle(&mut h);

    // Ausgabe mit Wasserzeichen
    pick(&mut h, &["DSC_0107.jpg", "DSC_0108.jpg"]);
    h.state_mut().run(Cmd::X(Extra::PicsOutput));
    let to = d.join("Web");
    let Some(Dialog::Ask(Ask::Pics(PicsAsk::Output(o)))) = &mut h.state_mut().dialog else { panic!() };
    o.p.size = pixelflop_core::output::Size::Long(480);
    o.p.mark = Some(pixelflop_core::output::Watermark { text: "© Muster".into(), ..Default::default() });
    o.to = Some(to.clone());
    h.run_steps(4);
    shot(&mut h, "fotos-ausgabe");
    h.get_by_label("Ausgeben").click();
    settle(&mut h);
    let img = pixelflop_core::io::open(&to.join("DSC_0107.jpg")).unwrap().doc;
    assert_eq!(img.width.max(img.height), 480);
    assert_eq!(std::fs::read_dir(&to).unwrap().count(), 2);

    // HDR aus der Belichtungsreihe
    pick(&mut h, &["2025-08-14_0002.jpg"]);
    h.state_mut().run(Cmd::X(Extra::PicsHdr));
    settle(&mut h);
    assert_eq!(h.state().d().unwrap().doc.depth, 32);
    // Das geöffnete Bild lässt sich genauso ausgeben.
    h.state_mut().run(Cmd::X(Extra::Output));
    h.run_steps(3);
    assert!(matches!(h.state().dialog, Some(Dialog::Ask(Ask::Pics(PicsAsk::Output(_))))));
}

#[test]
fn heic_photos_show_up_and_develop() {
    if !pixelflop_core::io::heif::can_write() {
        eprintln!("Dieses System schreibt kein HEIC.");
        return;
    }
    let d = home().join("heic");
    std::fs::create_dir_all(&d).unwrap();
    let o = flat::ExportOptions { format: flat::Format::Heic, quality: 90, info: FileInfo { shot: Some(Box::new(Shot { iso: 640, ..Default::default() })), ..Default::default() }, ..Default::default() };
    std::fs::write(d.join("Handy.heic"), flat::encode(&land(4, 1.0, 0.0), &Default::default(), &o).unwrap()).unwrap();
    let mut h = app(Theme::Dark);
    h.state_mut().photo_folder(d.clone());
    settle(&mut h);
    assert_eq!(h.state().pics.shown.len(), 1);
    shot(&mut h, "fotos-heic");
    let f = h.state().pics.all[0].facts.clone().expect("gelesen");
    assert_eq!(f.info.shot.as_ref().map(|s| s.iso), Some(640));
    assert_eq!((f.w, f.h), (land(4, 1.0, 0.0).w, land(4, 1.0, 0.0).h));
}

#[test]
fn before_and_after_can_be_switched_and_split() {
    let d = folder("before");
    let mut h = app(Theme::Dark);
    h.state_mut().photo_folder(d.clone());
    settle(&mut h);
    pick(&mut h, &["DSC_0107.jpg"]);
    key(&mut h, Key::T, Modifiers::NONE);
    assert!(h.state().pics.half == Half::After, "ohne Bearbeitung gibt es kein Vorher");
    let mut v = vec![0.0; photo::COUNT];
    (v[0], v[2], v[4], v[5], v[10]) = (45.0, 0.6, -40.0, 45.0, 60.0);
    h.state_mut().photo_develop(vec![d.join("DSC_0107.jpg")], v, (0..photo::COUNT).collect());
    settle(&mut h);
    shot(&mut h, "fotos-nachher");
    key(&mut h, Key::B, Modifiers::NONE);
    settle(&mut h);
    assert!(h.state().pics.half == Half::Before);
    shot(&mut h, "fotos-vorher");
    key(&mut h, Key::B, Modifiers::NONE);
    assert!(h.state().pics.half == Half::After);
    h.get_by_label("Geteilt").click();
    settle(&mut h);
    assert!(h.state().pics.half == Half::Split);
    // Die Linie folgt der Maus, auch im vergrößerten Bild.
    let drag = |h: &mut H, by: f32| {
        let a = h.get_by_label("Trennlinie zwischen Original und Bearbeitet").rect().center();
        for (p, down) in [(a, true), (a + vec2(by / 2.0, 0.0), true), (a + vec2(by, 0.0), false)] {
            h.event(Event::PointerMoved(p));
            h.run_steps(2);
            if p == a || !down {
                h.event(Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: down, modifiers: Modifiers::NONE });
                h.run_steps(2);
            }
        }
    };
    drag(&mut h, 150.0);
    let s = h.state().pics.split;
    assert!(s > 0.6 && s < 0.9, "{s}");
    settle(&mut h);
    shot(&mut h, "fotos-geteilt");
    h.state_mut().run(Cmd::ZoomIn);
    h.state_mut().run(Cmd::ZoomIn);
    settle(&mut h);
    drag(&mut h, -300.0);
    assert!(h.state().pics.split < s - 0.2 && h.state().pics.pan == Vec2::ZERO, "die Linie verschiebt nicht das Bild");
    shot(&mut h, "fotos-geteilt-zoom");
    // Die Teilung bleibt beim Blättern, „Original“ nicht.
    h.state_mut().pics.half = Half::Before;
    key(&mut h, Key::ArrowRight, Modifiers::NONE);
    settle(&mut h);
    assert!(h.state().pics.half == Half::After);
}

#[test]
fn photos_go_to_the_editor_and_come_back() {
    let d = folder("round");
    let src = d.join("DSC_0107.jpg");
    let before = std::fs::read(&src).unwrap();
    let mut h = app(Theme::Dark);
    h.state_mut().photo_folder(d.clone());
    settle(&mut h);
    let count = h.state().pics.shown.len();
    h.state_mut().photo_mark(std::slice::from_ref(&src), |s| {
        (s.info.rating, s.label, s.info.keywords) = (4, 3, vec!["Küste".into()]);
        let mut v = vec![0.0; photo::COUNT];
        v[0] = 40.0;
        s.develop = Some(v.into());
    });
    pick(&mut h, &["DSC_0107.jpg"]);
    settle(&mut h);
    shot(&mut h, "fotos-knopf");
    h.get_by_label("Im Bildeditor bearbeiten").click();
    settle(&mut h);
    let a = h.state_mut();
    assert!(!a.pics.on && !a.d().unwrap().dirty());
    let edit = |a: &mut App| {
        let r = a.d().unwrap().doc.rect();
        a.edit("Ebene", |d, _| {
            let mut b = PixelBuf::new(r.w() as u32 / 3, r.h() as u32 / 3);
            for y in 0..b.h as i32 {
                for x in 0..b.w as i32 {
                    b.set(x, y, [230, 40, 40, 255]);
                }
            }
            let l = pixelflop_core::document::Layer::raster("Rot", b, 40, 40);
            d.active = l.id;
            d.layers.push(l);
            true
        })
    };
    assert!(edit(a));
    settle(&mut h);
    shot(&mut h, "editor-zurueck");
    h.get_by_label("Speichern und zurück zu Fotos").click();
    settle(&mut h);
    let copy = d.join("DSC_0107_changed_copy.jpg");
    assert!(copy.is_file() && shelf::layers(&copy).is_file());
    assert_eq!(std::fs::read(&src).unwrap(), before, "Original unverändert");
    let a = h.state();
    assert!(a.pics.on && a.pics.view == View::Single && a.pics.cur.as_ref() == Some(&copy));
    let m = a.pics.photo(&copy).unwrap().marks();
    assert_eq!((m.info.rating, m.label, m.info.keywords.clone(), m.develop.is_none()), (4, 3, vec!["Küste".to_string()], true));
    assert!(m.info.shot.is_some(), "Aufnahmedaten bleiben");
    assert_eq!(a.pics.shown.len(), count, "Original und Fassung liegen als ein Stapel");
    assert_eq!(a.pics.stack(&src), [src.clone(), copy.clone()]);
    key(&mut h, Key::T, Modifiers::NONE);
    settle(&mut h);
    shot(&mut h, "fotos-fassung-geteilt");
    key(&mut h, Key::G, Modifiers::NONE);
    settle(&mut h);
    shot(&mut h, "fotos-gestapelt");
    h.get_by_label("Stapel DSC_0107.jpg").click();
    settle(&mut h);
    assert_eq!(h.state().pics.shown.len(), count + 1);
    shot(&mut h, "fotos-aufgeklappt");

    // Die Fassung öffnet sich wieder mit Ebenen; Speichern erneuert sie, statt eine zweite anzulegen.
    while h.state().docs.iter().any(|_| true) {
        h.state_mut().drop_doc(0);
    }
    h.state_mut().photo_edit(vec![copy.clone()]);
    settle(&mut h);
    assert_eq!(h.state().d().unwrap().doc.layers.len(), 2);
    assert!(edit(h.state_mut()));
    h.state_mut().run(Cmd::Save);
    settle(&mut h);
    assert!(!h.state().pics.on && !h.state().d().unwrap().dirty());
    assert!(!d.join("DSC_0107_changed_copy-2.jpg").exists());
    assert_eq!(pixelflop_core::io::open(&shelf::layers(&copy)).unwrap().doc.layers.len(), 3);
    // Vom Original aus neu begonnen, bleibt die erste Fassung bestehen.
    h.state_mut().photo_edit(vec![src.clone()]);
    settle(&mut h);
    assert!(edit(h.state_mut()));
    h.state_mut().run(Cmd::Save);
    settle(&mut h);
    assert!(d.join("DSC_0107_changed_copy-2.jpg").is_file());
    // Ohne Änderung führt der Knopf nur zurück.
    h.state_mut().photo_edit(vec![d.join("DSC_0108.jpg")]);
    settle(&mut h);
    h.state_mut().run(Cmd::X(Extra::PicsBack));
    settle(&mut h);
    assert!(h.state().pics.on && !d.join("DSC_0108_changed_copy.jpg").exists());
    // Umbenennen nimmt Fassungen und Ebenen mit.
    let to = d.join("Bucht.jpg");
    let photos: Vec<_> = vec![h.state().pics.photo(&src).unwrap().clone()];
    let plan = shelf::plan(&photos.iter().collect::<Vec<_>>(), &shelf::Pattern { text: "Bucht".into(), ..Default::default() });
    h.state_mut().photo_rename(plan);
    settle(&mut h);
    assert!(to.is_file() && d.join("Bucht_changed_copy.jpg").is_file() && d.join("Bucht_changed_copy-2.pfp").is_file());
    assert_eq!(h.state().pics.stack(&to).len(), 3);
}

#[test]
fn areas_are_drawn_adjusted_and_transferred() {
    use pixelflop_core::area::{Form, Recipe};
    let d = folder("areas");
    std::fs::write(d.join("RAW_1.dng"), dng::dng(600, 400, 1, |x, y| [0.1 + x as f32 / 1500.0, 0.25, 0.1 + y as f32 / 1200.0])).unwrap();
    let src = d.join("DSC_0107.jpg");
    let before = std::fs::read(&src).unwrap();
    let mut h = app(Theme::Dark);
    h.set_size(vec2(1440.0, 1500.0));
    h.state_mut().photo_folder(d.clone());
    settle(&mut h);
    let recipe = |n: &str| shelf::side(&d.join(n)).and_then(|s| s.develop).unwrap_or_default();
    fn at(h: &H, x: f32, y: f32) -> Pos2 {
        let r = h.state().pics.local.place;
        r.min + vec2(x, y) * r.size()
    }
    let pull = |h: &mut H, path: &[Pos2]| {
        let press = |h: &mut H, p: Pos2, down: bool| {
            h.event(Event::PointerMoved(p));
            h.step();
            h.event(Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: down, modifiers: Modifiers::NONE });
            h.step();
        };
        press(h, path[0], true);
        for p in path {
            h.event(Event::PointerMoved(*p));
            h.step();
        }
        settle(h);
        press(h, path[path.len() - 1], false);
        settle(h);
    };
    let turn = |h: &mut H, name: &str, by: f32| {
        let s = h.get_by_label(name).rect().center() + vec2(0.0, 20.0);
        let c = Pos2::new(h.get_by_label("Neuer Bereich: Kreis").rect().center().x, s.y);
        pull(h, &[c, c + vec2(by, 0.0)]);
    };
    // Verlauf aus der Übersicht heraus: Das Werkzeug öffnet das Einzelbild.
    pick(&mut h, &["DSC_0107.jpg"]);
    settle(&mut h);
    h.get_by_label("Neuer Bereich: Verlauf").click();
    settle(&mut h);
    assert!(h.state().pics.view == View::Single);
    let (a, b) = (at(&h, 0.5, 0.05), at(&h, 0.5, 0.5));
    pull(&mut h, &[a, b]);
    shot(&mut h, "bereich-verlauf-neu");
    let r = recipe("DSC_0107.jpg");
    let Form::Line { from, to } = r.areas[0].form else { panic!() };
    assert!((from[1] - 0.05).abs() < 0.01 && (to[1] - 0.5).abs() < 0.01 && h.state().pics.local.sel == Some(r.areas[0].id));
    turn(&mut h, "Belichtung", -35.0);
    turn(&mut h, "Temperatur", -30.0);
    let r = recipe("DSC_0107.jpg");
    assert!(r.areas[0].v[photo::EXPOSURE] < -0.5 && r.areas[0].v[0] < -10.0 && r.v.iter().all(|v| *v == 0.0), "{r:?}");
    shot(&mut h, "bereich-verlauf");
    // Der Griff verschiebt das Ende, der mittlere den ganzen Verlauf.
    let (a, b) = (at(&h, 0.5, 0.5), at(&h, 0.5, 0.6));
    pull(&mut h, &[a, b]);
    let Form::Line { from, to } = recipe("DSC_0107.jpg").areas[0].form else { panic!() };
    assert!((from[1] - 0.05).abs() < 0.01 && (to[1] - 0.6).abs() < 0.01);
    // Kreis
    h.get_by_label("Neuer Bereich: Kreis").click();
    h.run_steps(2);
    let (a, b) = (at(&h, 0.6, 0.65), at(&h, 0.8, 0.85));
    pull(&mut h, &[a, b]);
    turn(&mut h, "Belichtung", 35.0);
    turn(&mut h, "Sättigung", 40.0);
    shot(&mut h, "bereich-kreis");
    // Pinsel: Auftragen, dann im selben Bereich radieren
    h.get_by_label("Neuer Bereich: Pinsel").click();
    h.run_steps(2);
    let path: Vec<Pos2> = (0..30).map(|i| at(&h, 0.08 + i as f32 * 0.012, 0.8 + (i as f32 * 0.4).sin() * 0.05)).collect();
    pull(&mut h, &path);
    shot(&mut h, "bereich-pinsel-neu");
    h.get_by_label("Radieren").click();
    h.run_steps(2);
    pull(&mut h, &path[..4]);
    turn(&mut h, "Belichtung", 40.0);
    let r = recipe("DSC_0107.jpg");
    let Form::Brush { strokes } = &r.areas[2].form else { panic!() };
    assert!(r.areas.len() == 3 && strokes.len() == 2 && strokes[0].at.len() > 10 && strokes[1].erase);
    shot(&mut h, "bereich-pinsel");
    key(&mut h, Key::M, Modifiers::NONE);
    settle(&mut h);
    shot(&mut h, "bereich-rot");
    key(&mut h, Key::M, Modifiers::NONE);
    key(&mut h, Key::Escape, Modifiers::NONE);
    settle(&mut h);
    assert!(h.state().pics.view == View::Single && h.state().pics.local.sel.is_none());
    shot(&mut h, "bereich-ganzes");
    // Klick auf den Punkt wählt den Bereich, Entf löscht ihn, ein Schritt zurück holt ihn wieder.
    let p = at(&h, 0.6, 0.65);
    pull(&mut h, &[p]);
    assert_eq!(h.state().pics.local.sel, Some(r.areas[1].id));
    key(&mut h, Key::Delete, Modifiers::NONE);
    assert_eq!(recipe("DSC_0107.jpg").areas.len(), 2);
    h.state_mut().run(Cmd::Undo);
    settle(&mut h);
    assert_eq!(recipe("DSC_0107.jpg"), r);
    // Nur die Bereiche auf andere Fotos übertragen, auch auf eine Kameradatei
    h.state_mut().run(Cmd::Copy);
    let mine = Recipe { v: vec![0.0; photo::COUNT], areas: vec![pixelflop_core::area::Area::new(Form::Line { from: [0.0; 2], to: [1.0; 2] })] };
    h.state_mut().photo_apply(vec![d.join("DSC_0108.jpg")], mine.clone(), false);
    settle(&mut h);
    h.state_mut().run(Cmd::X(Extra::PicsGrid));
    let many = ["DSC_0108.jpg", "DSC_0109.jpg", "RAW_1.dng"];
    pick(&mut h, &many);
    h.state_mut().run(Cmd::X(Extra::PicsPaste));
    let Some(Dialog::Ask(Ask::Pics(PicsAsk::Paste { on, areas, add, .. }))) = &mut h.state_mut().dialog else { panic!() };
    assert!(*areas);
    (*on, *add) = ([false; 5], true);
    h.run_steps(3);
    shot(&mut h, "bereich-uebertragen");
    h.get_by_label("Übertragen").click();
    settle(&mut h);
    assert_eq!(recipe("DSC_0108.jpg").areas.len(), 4);
    assert!(recipe("DSC_0109.jpg").areas == r.areas && recipe("RAW_1.dng").areas == r.areas);
    assert!(recipe("RAW_1.dng").v[11] == 30.0, "Startwerte der Kameradatei bleiben");
    // Eine spätere Änderung trifft denselben Bereich auf allen markierten Fotos.
    h.get_by_label("Verlauf 1").click();
    h.run_steps(3);
    let old = recipe("DSC_0109.jpg").areas[1].clone();
    h.state_mut().pics.local.sel = Some(r.areas[1].id);
    h.run_steps(2);
    turn(&mut h, "Kontrast", 40.0);
    let new = recipe("DSC_0109.jpg").areas[1].clone();
    assert!(new.v[3] > 5.0 && old.v[3] == 0.0);
    assert!(recipe("RAW_1.dng").areas[1] == new && recipe("DSC_0108.jpg").area(new.id) == Some(&new) && recipe("DSC_0107.jpg") == r);
    shot(&mut h, "bereich-viele");
    // Ausgabe und Bildbearbeitung sehen die Bereiche ebenfalls.
    let side = shelf::side(&src);
    let (px, ..) = shelf::finished(&src, side.as_ref()).unwrap();
    let plain = shelf::finished(&src, None).unwrap().0;
    let (w, t) = (px.w as i32, px.h as i32);
    assert!(px.get(w / 2, 5)[0] + 20 < plain.get(w / 2, 5)[0]);
    assert!(px.get(w * 6 / 10, t * 65 / 100)[1] > plain.get(w * 6 / 10, t * 65 / 100)[1] + 10);
    assert_eq!(px.get(w - 3, t - 3), plain.get(w - 3, t - 3));
    pick(&mut h, &["RAW_1.dng"]);
    h.state_mut().run(Cmd::X(Extra::PicsEdit));
    settle(&mut h);
    assert_eq!(h.state().d().unwrap().raw.as_ref().unwrap().areas.len(), 3);
    shot(&mut h, "bereich-editor");
    assert_eq!(std::fs::read(&src).unwrap(), before, "Original unverändert");
}

#[test]
fn duplicates_go_to_the_trash_only_after_asking() {
    let d = folder("doppel");
    let far = home().join("doppel-archiv");
    std::fs::create_dir_all(&far).unwrap();
    // Eine genaue Kopie im anderen Ordner, eine kleine Fassung im Archiv.
    std::fs::copy(d.join("DSC_0107.jpg"), far.join("Kopie von 107.jpg")).unwrap();
    let small = pixelflop_core::transform::resample(&land(5, 1.0, 0.0), 480, 320, pixelflop_core::transform::Resample::Bicubic);
    std::fs::write(far.join("klein.jpg"), flat::encode(&small, &Default::default(), &flat::ExportOptions { format: flat::Format::Jpeg, quality: 70, ..Default::default() }).unwrap()).unwrap();
    let count = |d: &Path| pixelflop::photos::pictures(d, true).len();
    let (n, m) = (count(&d), count(&far));
    let bin = home().join("papierkorb");

    let mut h = app(Theme::Dark);
    h.state_mut().pics.bin = Some(bin.clone());
    h.state_mut().set.photo.folders = vec![d.clone(), far.clone()];
    h.state_mut().photo_folder(d.clone());
    settle(&mut h);
    // Eine Bewertung wandert mit in den Papierkorb, eine Sammlung zeigt danach auf das behaltene Foto.
    h.state_mut().photo_mark(&[d.join("DSC_0107.jpg")], |s| s.info.rating = 4);
    settle(&mut h);
    shot(&mut h, "fotos-spalte");
    h.state_mut().run(Cmd::X(Extra::PicsTwins));
    settle(&mut h);
    settle(&mut h);
    let t = h.state().pics.twins.as_ref().unwrap();
    assert!(t.out.is_empty(), "ohne Zutun ist nichts vorgemerkt");
    let exact: Vec<_> = t.list.iter().filter(|g| g.exact).collect();
    assert_eq!(exact.len(), 1);
    assert_eq!(t.items[exact[0].items[0]].path, d.join("DSC_0107.jpg"), "das bewertete bleibt");
    let has = |a: &str, b: &str| t.list.iter().any(|g| { let v: Vec<String> = g.items.iter().map(|i| pixelflop::files::file_name(&t.items[*i].path)).collect(); v.contains(&a.into()) && v.contains(&b.into()) });
    assert!(has("DSC_0106.jpg", "klein.jpg") || has("DSC_0109.jpg", "klein.jpg"), "{:?}", t.list);
    shot(&mut h, "doppel");
    h.get_by_label("Überzählige vormerken").click();
    h.run_steps(3);
    // Kopie und kleine Fassung ja, die Serie nicht.
    let t = h.state().pics.twins.as_ref().unwrap();
    let mut out: Vec<String> = t.out.iter().map(|i| pixelflop::files::file_name(&t.items[*i].path)).collect();
    out.sort();
    assert_eq!(out, ["Kopie von 107.jpg", "klein.jpg"]);
    shot(&mut h, "doppel-vorgemerkt");
    assert_eq!((count(&d), count(&far)), (n, m), "vormerken ändert nichts");
    // Das letzte Foto einer Gruppe lässt sich nicht auch noch vormerken.
    h.get_by_label("DSC_0107.jpg").click();
    h.run_steps(3);
    let t = h.state().pics.twins.as_ref().unwrap();
    assert!(!t.out.iter().any(|i| t.items[*i].path == d.join("DSC_0107.jpg")));
    h.get_by_label("In den Papierkorb …").click();
    h.run_steps(4);
    shot(&mut h, "doppel-frage");
    h.get_by_label("Abbrechen").click();
    h.run_steps(3);
    assert!(h.state().dialog.is_none() && (count(&d), count(&far)) == (n, m) && !bin.exists());
    let gone = h.state().pics.twins.as_ref().unwrap().out.len();
    h.get_by_label("In den Papierkorb …").click();
    h.run_steps(4);
    h.get_by_label("In den Papierkorb").click();
    h.run_steps(2);
    settle(&mut h);
    assert_eq!(count(&d) + count(&far) + gone, n + m);
    assert_eq!(count(&bin), gone);
    assert!(d.join("DSC_0107.jpg").exists() && !far.join("Kopie von 107.jpg").exists() && bin.join("Kopie von 107.jpg").exists());

    // Hat sich das behaltene Foto seit der Suche geändert, bleibt das Doppel liegen.
    std::fs::copy(d.join("DSC_0108.jpg"), far.join("acht.jpg")).unwrap();
    h.state_mut().run(Cmd::X(Extra::PicsTwins));
    settle(&mut h);
    h.state_mut().pics.twins.as_mut().unwrap().suggest();
    let t = h.state().pics.twins.as_ref().unwrap();
    let kept = t.list.iter().find(|g| g.exact).map(|g| t.items[g.items[0]].path.clone()).unwrap();
    std::fs::write(&kept, b"kaputt").unwrap();
    let all = count(&d) + count(&far);
    h.state_mut().trash_twins();
    settle(&mut h);
    assert!(d.join("DSC_0108.jpg").exists() && far.join("acht.jpg").exists());
    assert!(count(&d) + count(&far) <= all);
    // Ohne Treffer.
    h.state_mut().pics.twins.as_mut().unwrap().list.clear();
    h.run_steps(3);
    shot(&mut h, "doppel-keine");
    key(&mut h, Key::Escape, Modifiers::NONE);
    assert!(h.state().pics.twins.is_none());
}

#[test]
fn photos_come_from_a_card_and_get_a_backup() {
    let card = home().join("karte/EOS_DIGITAL");
    for s in ["DCIM/100CANON", "MISC"] {
        std::fs::create_dir_all(card.join(s)).unwrap();
    }
    let dcim = card.join("DCIM/100CANON");
    for (i, day) in [(1, "2025-08-14T09:12:01"), (2, "2025-08-14T10:30:00"), (3, "2025-08-15T06:00:00")] {
        write(&dcim, take(&format!("IMG_{i:04}.JPG"), i, day));
    }
    std::fs::write(dcim.join("MVI_0004.MP4"), b"film").unwrap();
    pixelflop_core::intake::set_time(&dcim.join("MVI_0004.MP4"), 1_755_259_200).unwrap();
    std::fs::write(card.join("MISC/INDEX.JPG"), b"nein").unwrap();
    let (to, safe) = (home().join("karte/Bilder"), home().join("karte/Sicherung"));
    for p in [&to, &safe] {
        std::fs::create_dir_all(p).unwrap();
    }
    let names = |d: &Path| {
        let mut v: Vec<String> = pixelflop_core::intake::files(d).iter().map(|p| p.strip_prefix(d).unwrap().to_string_lossy().replace('\\', "/")).collect();
        v.sort();
        v
    };
    let before: Vec<(String, Vec<u8>)> = names(&card).into_iter().map(|n| (n.clone(), std::fs::read(card.join(n)).unwrap())).collect();

    let mut h = app(Theme::Light);
    fn open(h: &mut H, to: &Path, safe: &Path) {
        h.state_mut().run(Cmd::X(Extra::PicsTake));
        for _ in 0..400 {
            h.run_steps(1);
            std::thread::sleep(std::time::Duration::from_millis(5));
            let Some(Dialog::Ask(Ask::Pics(PicsAsk::Take(a)))) = &mut h.state_mut().dialog else { panic!() };
            (a.rule.to, a.rule.backup, a.rule.twice) = (Some(to.into()), Some(safe.into()), true);
            if !a.waiting() {
                break;
            }
        }
        h.run_steps(3);
    }
    h.state_mut().pics.cards = Some(vec![]);
    h.state_mut().run(Cmd::X(Extra::PicsTake));
    h.run_steps(3);
    shot(&mut h, "karte-keine");
    h.get_by_label("Abbrechen").click();
    h.run_steps(3);
    h.state_mut().pics.cards = Some(vec![("EOS_DIGITAL".into(), card.clone())]);
    open(&mut h, &to, &safe);
    shot(&mut h, "karte");
    assert!(names(&to).is_empty());
    h.get_by_label("Übernehmen").click();
    h.run_steps(2);
    settle(&mut h);
    let want = ["2025/2025-08-14/IMG_0001.JPG", "2025/2025-08-14/IMG_0002.JPG", "2025/2025-08-15/IMG_0003.JPG", "2025/2025-08-15/MVI_0004.MP4"];
    assert_eq!(names(&to), want);
    assert_eq!(names(&safe), want);
    settle(&mut h);
    assert_eq!(h.state().pics.shown.len(), 3, "die neuen Fotos sind gleich zu sehen");
    shot(&mut h, "karte-fertig");
    // Noch einmal: nichts kommt doppelt. Fehlt etwas in der Sicherung, wird es dort ergänzt.
    std::fs::remove_file(safe.join(want[0])).unwrap();
    open(&mut h, &to, &safe);
    h.get_by_label("Übernehmen").click();
    h.run_steps(2);
    settle(&mut h);
    assert_eq!(names(&to), want);
    assert_eq!(names(&safe), want);
    // Ein Ziel auf der Karte selbst ist gesperrt.
    open(&mut h, &card.join("DCIM"), &safe);
    shot(&mut h, "karte-gesperrt");
    h.get_by_label("Übernehmen").click();
    h.run_steps(3);
    assert!(h.state().dialog.is_some());
    for (n, b) in before {
        assert!(std::fs::read(card.join(&n)).unwrap() == b, "{n} auf der Karte ist unverändert");
    }
    assert!(card.join("MISC/INDEX.JPG").exists());
}
