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
use pixelflop::photos::{Place, View};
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
        calm = if a.busy.is_empty() && !a.pics.waiting() { calm + 1 } else { 0 };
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
    let dev = |n: &str| shelf::side(&d.join(n)).and_then(|s| s.develop).unwrap_or(vec![0.0; photo::COUNT]);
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
    let raw = shelf::side(&d.join("RAW_1.dng")).unwrap().develop.unwrap();
    assert_eq!((raw[2], raw[4]), (v[2], v[4]));
    let j = shelf::side(&d.join("DSC_0109.jpg")).unwrap().develop.unwrap();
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
