//! Bedient das ganze Programm ohne Fenster: echte Mausbewegungen, echte Menüs, echte Grafikkarte.
//!
//! Mit `PIXELFLOP_SHOTS=<Ordner>` legen die Tests Bildschirmfotos ab.

use eframe::egui::*;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use pixelflop::app::App;
use pixelflop::commands::Cmd;
use pixelflop::dock::Pane;
use pixelflop::settings::Settings;
use pixelflop::theme::Theme;
use pixelflop::tools::Tool;
use pixelflop_core::adjust::GradientStop;
use pixelflop_core::buffer::PixelBuf;
use pixelflop_core::document::*;
use pixelflop_core::shape::{ShapeKind, ShapeSpec};
use pixelflop_core::text::TextSpec;
use std::sync::Once;

#[path = "../../pixelflop-core/tests/common/dng.rs"]
mod dng;

type H = Harness<'static, App>;

fn home() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let d = std::env::temp_dir().join(format!("pixelflop-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        // Vor dem ersten Thread der Oberfläche gesetzt über einen eigenen Einstellungsordner je Testlauf.
        pixelflop::settings::use_home(d);
    });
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
/// Lässt Bilder laufen, bis Hintergrundarbeit erledigt ist.
fn settle(h: &mut H) {
    // Nach Zeit statt nach Bildern: Testrechner ohne Grafikkarte sind sehr viel langsamer.
    let start = std::time::Instant::now();
    while start.elapsed().as_secs() < 90 {
        h.step();
        if h.state().busy.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(h.state().busy.is_empty(), "Hintergrundarbeit hängt: {:?}", h.state().busy);
    h.run_steps(6);
}
fn shot(h: &mut H, name: &str) {
    let Some(dir) = std::env::var_os("PIXELFLOP_SHOTS") else { return };
    h.run_steps(8);
    std::fs::create_dir_all(&dir).unwrap();
    h.render().unwrap().save(std::path::Path::new(&dir).join(format!("{name}.png"))).unwrap();
}
#[test]
fn start_page_has_no_menu_until_an_area_is_open() {
    let mut h = app(Theme::Dark);
    h.state_mut().set.window_menu = true;
    h.run_steps(3);
    assert!(h.state().at_start() && h.query_by_label("Datei").is_none());
    for c in [Cmd::X(pixelflop::more::Extra::Photos), Cmd::X(pixelflop::more::Extra::NewModel)] {
        h.state_mut().run(c);
        h.run_steps(4);
        assert!(!h.state().at_start() && h.query_by_label("Datei").is_some());
    }
}
/// Zuletzt verwendete Dateien stehen mit Bild, Ordner und Alter da, so viele wie eingestellt.
#[test]
fn start_page_shows_recent_files() {
    let mut h = app(Theme::Dark);
    let dir = std::env::temp_dir().join(format!("pixelflop-recent-{}", std::process::id())).join("Urlaub 2026");
    std::fs::create_dir_all(&dir).unwrap();
    let mut files: Vec<_> = (0..9u8)
        .map(|i| {
            let f = dir.join(format!("Strand mit Leuchtturm {i}.png"));
            let mut b = PixelBuf::new(300, 200);
            b.data.chunks_exact_mut(4).enumerate().for_each(|(n, p)| p.copy_from_slice(&[(n % 300 * 255 / 300) as u8, 40 + i * 20, (n / 300) as u8, 255]));
            std::fs::write(&f, pixelflop_core::io::flat::encode(&b, &Default::default(), &Default::default()).unwrap()).unwrap();
            f
        })
        .collect();
    files.insert(2, dir.join("Gelöscht.pf3d"));
    h.state_mut().set.recent = files.clone();
    let rows = |h: &H| h.query_all_by(|n| n.label().is_some_and(|l| l.starts_with("Strand") || l.starts_with("Gelöscht"))).count();
    for _ in 0..200 {
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(rows(&h), 5);
    let at = h.get_by_label("Strand mit Leuchtturm 1.png").rect().center();
    h.hover_at(at);
    shot(&mut h, "start-5-dark");
    h.state_mut().set.recent_shown = 10;
    h.state_mut().run(Cmd::SetTheme(Theme::Light));
    h.run_steps(4);
    assert_eq!(rows(&h), 10);
    h.get_by_label("GitHub");
    h.get_by_label("Issues");
    shot(&mut h, "start-10-light");
    h.remove_cursor();
    h.set_size(vec2(900.0, 700.0));
    h.run_steps(4);
    shot(&mut h, "start-10-small");
    h.state_mut().set.recent_shown = 0;
    h.set_size(vec2(1440.0, 900.0));
    h.run_steps(4);
    assert_eq!(rows(&h), 0);
    h.state_mut().set.recent_shown = 5;
    h.run_steps(4);
    h.get_by_label("Strand mit Leuchtturm 0.png").click();
    h.run_steps(2);
    settle(&mut h);
    assert_eq!(h.state().d().unwrap().path.as_ref(), Some(&files[0]));
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}
fn scr(h: &H, p: [f32; 2]) -> Pos2 {
    let a = h.state();
    let (r, v) = (a.ui.canvas.unwrap(), a.d().unwrap().view.unwrap());
    pixelflop::canvas::Map::new(r, v, 1.0).scr(p)
}
fn drag(h: &mut H, pts: &[[f32; 2]], mods: Modifiers) {
    let v: Vec<Pos2> = pts.iter().map(|p| scr(h, *p)).collect();
    h.event(Event::ModifiersChanged(mods));
    h.event(Event::PointerMoved(v[0]));
    h.step();
    h.event(Event::PointerButton { pos: v[0], button: PointerButton::Primary, pressed: true, modifiers: mods });
    h.step();
    for p in &v[1..] {
        h.event(Event::PointerMoved(*p));
        h.step();
    }
    let end = v[v.len() - 1];
    h.event(Event::PointerButton { pos: end, button: PointerButton::Primary, pressed: false, modifiers: mods });
    h.step();
    h.event(Event::ModifiersChanged(Modifiers::NONE));
    h.run_steps(2);
}
fn click(h: &mut H, p: [f32; 2]) {
    drag(h, &[p], Modifiers::NONE);
}
fn blank(h: &mut H, w: u32, he: u32) {
    h.state_mut().add_doc(Document::new(w, he, 72.0, Some([255; 4]), "Hintergrund"), "Test".into(), None, "Neu");
    h.run_steps(3);
}
fn px(h: &H, x: i32, y: i32) -> [u8; 4] {
    let d = h.state().d().unwrap();
    d.comp.render(&d.doc, pixelflop_core::buffer::IRect::from_size(x, y, 1, 1)).get(0, 0)
}
fn steps(h: &H) -> usize {
    h.state().d().unwrap().hist.entries.len()
}

/// Abendlandschaft aus Verläufen, Formen, Text und Einstellungsebenen.
fn scene() -> Document {
    let (w, h) = (1600u32, 1000u32);
    let mut b = PixelBuf::new(w, h);
    let hash = |x: i32, y: i32| pixelflop_core::filters::rnd(x, y, 3);
    let ridge = |x: f32, s: f32, a: f32| (x * 0.004 * s).sin() * a + (x * 0.011 * s + 1.7).sin() * a * 0.45 + (x * 0.031 * s + 0.4).sin() * a * 0.14;
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let (fx, fy) = (x as f32, y as f32 / h as f32);
            let mix = |a: [f32; 3], b: [f32; 3], t: f32| [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t.clamp(0.0, 1.0));
            let mut c = if fy < 0.45 { mix([34.0, 28.0, 82.0], [214.0, 92.0, 130.0], fy / 0.45) } else { mix([214.0, 92.0, 130.0], [255.0, 190.0, 120.0], (fy - 0.45) / 0.2) };
            let d = ((fx - 1080.0).powi(2) + (y as f32 - 520.0).powi(2)).sqrt();
            c = mix(c, [255.0, 236.0, 190.0], (1.0 - d / 420.0).max(0.0).powi(2) * 0.8);
            if d < 74.0 {
                c = [255.0, 246.0, 220.0];
            }
            if y < 330 && hash(x, y) > 0.9994 {
                c = [240.0; 3];
            }
            for (base, s, a, col) in [(620.0, 0.8, 70.0, [146.0, 78.0, 132.0]), (700.0, 1.3, 60.0, [92.0, 52.0, 112.0]), (800.0, 1.9, 46.0, [48.0, 32.0, 78.0]), (900.0, 2.6, 30.0, [22.0, 18.0, 44.0])] {
                let top = base + ridge(fx + base * 3.0, s, a);
                if y as f32 > top {
                    c = mix(col, [c[0] * 0.6, c[1] * 0.6, c[2] * 0.7], ((y as f32 - top) / 260.0).min(0.35));
                }
            }
            b.set(x, y, [c[0] as u8, c[1] as u8, c[2] as u8, 255]);
        }
    }
    let mut badge = Layer::shape(
        "Rahmen",
        ShapeSpec {
            kind: ShapeKind::Rect { radius: 28.0 },
            w: 620.0,
            h: 250.0,
            matrix: [1.0, 0.0, 0.0, 1.0, 110.0, 130.0],
            fill: Some(FillSpec::Gradient {
                gradient: GradientSpec { kind: GradientKind::Linear, stops: vec![GradientStop { pos: 0.0, color: [79, 140, 255, 235] }, GradientStop { pos: 1.0, color: [168, 85, 247, 235] }], reverse: false, dither: true },
                angle: 0.0,
                scale: 100.0,
            }),
            stroke: None,
            stroke_width: 2.0,
            stroke_pos: StrokePos::Inside,
            dash: 0.0,
        },
    );
    badge.style_mut().drop_shadow.on = true;
    let text = |s: &str, size: f32, y: f32| Layer::text(s, TextSpec { text: s.into(), size, bold: size > 60.0, color: [255; 4], matrix: [1.0, 0.0, 0.0, 1.0, 156.0, y], ..Default::default() });
    let mut adj = Layer::new("Dynamik", LayerKind::Adjustment(pixelflop_core::adjust::Adjustment::Vibrance { vibrance: 25.0, saturation: 4.0 }));
    adj.mask = Some(LayerMask::new(pixelflop_core::buffer::Mask::new(w, h, 255)));
    let title = Layer::group("Titel", vec![badge, text("Blaue Stunde", 88.0, 262.0), text("Fotoreise in die Berge", 36.0, 326.0)]);
    let title_id = title.children().unwrap()[1].id;
    let mut d = Document::from_layers(w, h, 144.0, vec![Layer::raster("Landschaft", b, 0, 0), adj, title]);
    d.select_layer(title_id);
    d
}

#[test]
fn screenshots_in_all_themes() {
    for th in Theme::ALL {
        let mut h = app(th);
        shot(&mut h, &format!("start-{}", th.name()));
        h.state_mut().add_doc(scene(), "Blaue Stunde.pfp".into(), None, "Öffnen");
        settle(&mut h);
        shot(&mut h, &format!("theme-{}", th.name()));
        assert_eq!(h.state().set.theme, th);
    }
}

#[test]
fn dialogs_open_and_close() {
    use pixelflop::more::Extra;
    let mut h = app(Theme::Dark);
    blank(&mut h, 200, 150);
    h.state_mut().run(Cmd::SelAll);
    for c in Cmd::all() {
        if matches!(c, Cmd::Open | Cmd::Place | Cmd::Save | Cmd::SaveAs | Cmd::SaveLayered(_) | Cmd::Quit | Cmd::Close | Cmd::CloseAll | Cmd::CheckUpdate | Cmd::Website | Cmd::X(Extra::Issues) | Cmd::Fullscreen | Cmd::Language(_) | Cmd::X(Extra::PicsFolder | Extra::Photos | Extra::PicsGrid | Extra::PicsSingle | Extra::PicsCompare | Extra::PicsReload | Extra::PicsTake | Extra::PicsTwins | Extra::PicsShow | Extra::PicsRename | Extra::PicsOutput | Extra::PicsCollect | Extra::PicsCopy | Extra::PicsPaste | Extra::PicsReset | Extra::PicsBest | Extra::PicsHdr | Extra::PicsPano | Extra::PicsEdit | Extra::SaveCopy | Extra::ExportLayer | Extra::PlaceLinked | Extra::LoadStack | Extra::Package | Extra::SmartReplace | Extra::SmartRelink | Extra::SmartExport | Extra::FramePlace | Extra::OpenSmart | Extra::LoadPresets)) {
            continue;
        }
        h.state_mut().run(c);
        settle(&mut h);
        if h.state().dialog.is_some() {
            h.event(Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE });
            h.run_steps(2);
            assert!(h.state().dialog.is_none(), "{c:?} blieb offen");
        }
        h.state_mut().finish_modes();
        settle(&mut h);
        if h.state().d().unwrap().doc.selection.is_none() {
            h.state_mut().run(Cmd::SelAll);
        }
    }
}

#[test]
fn brush_eraser_and_undo() {
    let mut h = app(Theme::Dark);
    blank(&mut h, 300, 200);
    h.state_mut().fg = [255, 0, 0, 255];
    h.state_mut().set_tool(Tool::Brush);
    drag(&mut h, &[[50.0, 100.0], [100.0, 100.0], [200.0, 100.0]], Modifiers::NONE);
    assert_eq!(px(&h, 120, 100), [255, 0, 0, 255]);
    assert_eq!(px(&h, 120, 10), [255; 4]);
    assert_eq!(steps(&h), 2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(2);
    assert_eq!(px(&h, 120, 100), [255; 4]);
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
    h.run_steps(2);
    assert_eq!(px(&h, 120, 100), [255, 0, 0, 255]);
    h.state_mut().set_tool(Tool::Eraser);
    drag(&mut h, &[[120.0, 80.0], [120.0, 120.0]], Modifiers::NONE);
    assert_eq!(px(&h, 120, 100)[3], 0);
}

#[test]
fn marquee_fill_and_move_selection_content() {
    let mut h = app(Theme::Light);
    blank(&mut h, 300, 200);
    h.key_press(Key::M);
    h.run_steps(2);
    assert_eq!(h.state().tool, Tool::MarqueeRect);
    drag(&mut h, &[[20.0, 20.0], [40.0, 50.0], [80.0, 60.0]], Modifiers::NONE);
    let b = h.state().d().unwrap().doc.selection_bounds();
    assert_eq!((b.x0, b.y0, b.x1, b.y1), (20, 20, 80, 60));
    h.state_mut().fg = [0, 0, 255, 255];
    h.state_mut().run(Cmd::FillFg);
    assert_eq!(px(&h, 50, 40), [0, 0, 255, 255]);
    // Umschalt erweitert die Auswahl.
    drag(&mut h, &[[100.0, 20.0], [120.0, 40.0], [140.0, 60.0]], Modifiers::SHIFT);
    assert_eq!(h.state().d().unwrap().doc.selection_bounds().x1, 140);
    h.state_mut().run(Cmd::Undo);
    h.state_mut().set.snap = false;
    h.state_mut().set_tool(Tool::Move);
    drag(&mut h, &[[50.0, 40.0], [100.0, 60.0], [150.0, 100.0]], Modifiers::NONE);
    assert_eq!(px(&h, 150, 100), [0, 0, 255, 255]);
    assert_eq!(px(&h, 50, 40)[3], 0);
    assert_eq!(h.state().d().unwrap().doc.layers.len(), 1);
    assert_eq!(h.state().d().unwrap().doc.selection_bounds().x0, 120);
}

#[test]
fn free_transform_scales_layer() {
    let mut h = app(Theme::Dark);
    blank(&mut h, 400, 300);
    h.state_mut().edit("Rechteck", |d, _| {
        d.insert_above_active(Layer::raster("R", PixelBuf::filled(100, 50, [0, 128, 0, 255]), 50, 50));
        true
    });
    h.key_press_modifiers(Modifiers::COMMAND, Key::T);
    h.run_steps(2);
    assert!(h.state().xf.is_some());
    drag(&mut h, &[[150.0, 100.0], [200.0, 125.0], [250.0, 150.0]], Modifiers::NONE);
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert!(h.state().xf.is_none());
    let b = h.state().d().unwrap().doc.active_layer().unwrap().content_bounds();
    assert!((b.w() - 200).abs() <= 2 && (b.h() - 100).abs() <= 2, "{b:?}");
}

#[test]
fn text_is_typed_and_edited() {
    let mut h = app(Theme::Modern);
    blank(&mut h, 600, 300);
    h.state_mut().set_tool(Tool::Text);
    click(&mut h, [60.0, 150.0]);
    assert!(h.state().text.is_some());
    h.run_steps(3);
    h.event(Event::Text("Hallo".into()));
    h.run_steps(2);
    shot(&mut h, "text");
    // Ein Klick daneben beendet die Eingabe, ohne neuen Text anzufangen.
    click(&mut h, [500.0, 40.0]);
    assert!(h.state().text.is_none());
    let d = h.state().d().unwrap();
    assert!(matches!(&d.doc.active_layer().unwrap().kind, LayerKind::Text(s) if s.text == "Hallo"));
    assert_eq!(d.hist.entries.len(), 2);
}

#[test]
fn shapes_crop_and_gradient() {
    let mut h = app(Theme::Lite);
    blank(&mut h, 400, 300);
    h.state_mut().fg = [200, 30, 30, 255];
    h.state_mut().set_tool(Tool::ShapeRect);
    drag(&mut h, &[[50.0, 50.0], [100.0, 90.0], [150.0, 120.0]], Modifiers::NONE);
    assert!(matches!(h.state().d().unwrap().doc.active_layer().unwrap().kind, LayerKind::Shape(_)));
    assert_eq!(px(&h, 100, 80), [200, 30, 30, 255]);
    h.state_mut().set_tool(Tool::Crop);
    h.run_steps(2);
    h.state_mut().set.snap = false;
    drag(&mut h, &[[400.0, 300.0], [300.0, 250.0], [200.0, 200.0]], Modifiers::NONE);
    shot(&mut h, "freistellen");
    h.key_press(Key::Enter);
    h.run_steps(3);
    let d = &h.state().d().unwrap().doc;
    assert_eq!((d.width, d.height), (200, 200));
    h.state_mut().run(Cmd::Flatten);
    h.state_mut().set_tool(Tool::Gradient);
    h.state_mut().opt.gradient_live = 1;
    (h.state_mut().fg, h.state_mut().bg) = ([0, 0, 0, 255], [255; 4]);
    drag(&mut h, &[[10.0, 100.0], [100.0, 100.0], [190.0, 100.0]], Modifiers::NONE);
    assert!(px(&h, 12, 100)[0] < 20 && px(&h, 188, 100)[0] > 235);
}

#[test]
fn mask_painting_hides_pixels() {
    let mut h = app(Theme::Dark);
    blank(&mut h, 300, 200);
    h.state_mut().run(Cmd::MaskReveal);
    h.state_mut().fg = [0, 0, 0, 255];
    h.state_mut().set_tool(Tool::Brush);
    drag(&mut h, &[[50.0, 100.0], [150.0, 100.0]], Modifiers::NONE);
    assert_eq!(px(&h, 100, 100)[3], 0);
    assert_eq!(h.state().d().unwrap().doc.active_layer().unwrap().pixels.get(100, 100), [255; 4]);
    h.state_mut().run(Cmd::MaskToggle);
    assert_eq!(px(&h, 100, 100), [255; 4]);
}

#[test]
fn quick_mask_paints_selection() {
    let mut h = app(Theme::Dark);
    blank(&mut h, 300, 200);
    h.key_press(Key::Q);
    h.run_steps(2);
    h.state_mut().fg = [0, 0, 0, 255];
    h.state_mut().set_tool(Tool::Brush);
    drag(&mut h, &[[50.0, 100.0], [150.0, 100.0]], Modifiers::NONE);
    shot(&mut h, "maskierungsmodus");
    h.key_press(Key::Q);
    h.run_steps(2);
    let s = h.state().d().unwrap().doc.selection.clone().unwrap();
    assert_eq!((s.get(100, 100), s.get(100, 10)), (0, 255));
}

#[test]
fn filter_preview_then_apply() {
    let mut h = app(Theme::Dark);
    h.state_mut().add_doc(scene(), "Szene".into(), None, "Öffnen");
    let id = h.state().d().unwrap().doc.layers[0].id;
    h.state_mut().dm().unwrap().select_layer(id);
    h.state_mut().run(Cmd::Filter("gaussian"));
    settle(&mut h);
    assert!(h.state().d().unwrap().preview.is_some());
    assert_eq!(steps(&h), 1);
    shot(&mut h, "filter");
    h.get_by_label("Anwenden").click();
    h.run_steps(2);
    settle(&mut h);
    assert_eq!(steps(&h), 2);
    assert!(h.state().d().unwrap().preview.is_none());
    // Abbrechen lässt nichts zurück.
    h.state_mut().run(Cmd::Adjust(2));
    settle(&mut h);
    shot(&mut h, "kurven");
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert!(h.state().dialog.is_none() && h.state().d().unwrap().preview.is_none());
    assert_eq!(steps(&h), 2);
}

#[test]
fn dialogs_look() {
    let mut h = app(Theme::Dark);
    h.state_mut().add_doc(scene(), "Blaue Stunde".into(), None, "Öffnen");
    for (c, n) in [(Cmd::New, "neu"), (Cmd::Prefs, "einstellungen"), (Cmd::Styles, "ebenenstil"), (Cmd::Export, "export"), (Cmd::Palette, "suche"), (Cmd::Shortcuts, "kuerzel"), (Cmd::About, "ueber"), (Cmd::ImageSize, "bildgroesse"), (Cmd::CanvasSize, "arbeitsflaeche"), (Cmd::ColorRange, "farbbereich")] {
        h.state_mut().run(c);
        settle(&mut h);
        shot(&mut h, &format!("dialog-{n}"));
        h.key_press(Key::Escape);
        settle(&mut h);
    }
}

#[test]
fn panels_and_menus() {
    let mut h = app(Theme::Light);
    h.state_mut().add_doc(scene(), "Blaue Stunde".into(), None, "Öffnen");
    for (i, tabs) in [[Pane::Swatches, Pane::Adjustments, Pane::Channels], [Pane::Navigator, Pane::Brushes, Pane::Paths], [Pane::Histogram, Pane::Properties, Pane::History]].into_iter().enumerate() {
        tabs.into_iter().for_each(|x| h.state_mut().show_pane(x));
        settle(&mut h);
        shot(&mut h, &format!("paneele-{i}"));
    }
    h.get_by_label("Filter").click();
    h.run_steps(3);
    shot(&mut h, "menue");
    // Ein Klick im Menü führt den Befehl wirklich aus.
    h.key_press(Key::Escape);
    h.run_steps(2);
    h.get_by_label("Ebene").click();
    h.run_steps(3);
    let n = h.state().d().unwrap().doc.all_layers().len();
    h.get_by_label_contains("Ebene duplizieren").click();
    h.run_steps(3);
    assert_eq!(h.state().d().unwrap().doc.all_layers().len(), n + 1);
}

#[test]
fn unsaved_documents_ask_before_closing() {
    let mut h = app(Theme::Dark);
    blank(&mut h, 100, 100);
    // Unverändert: schließt ohne Frage.
    h.state_mut().run(Cmd::Close);
    h.run_steps(2);
    assert!(h.state().docs.is_empty());
    blank(&mut h, 100, 100);
    h.state_mut().run(Cmd::NewLayer);
    h.state_mut().run(Cmd::Quit);
    h.run_steps(3);
    assert!(h.state().dialog.is_some() && !h.state().quit);
    shot(&mut h, "ungesichert");
    h.get_by_label("Nicht speichern").click();
    h.run_steps(3);
    assert!(h.state().quit);
}

#[test]
fn save_reopen_and_export_paths() {
    let mut h = app(Theme::Dark);
    let dir = std::env::temp_dir().join(format!("pixelflop-files-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("Szene.pfp");
    std::fs::write(&p, pixelflop_core::io::project::encode(&scene()).unwrap()).unwrap();
    h.state_mut().open_path(p.clone());
    settle(&mut h);
    assert_eq!(h.state().docs.len(), 1);
    assert!(!h.state().d().unwrap().dirty());
    h.state_mut().run(Cmd::NewLayer);
    assert!(h.state().d().unwrap().dirty());
    h.state_mut().run(Cmd::Save);
    assert!(!h.state().d().unwrap().dirty());
    let again = pixelflop_core::io::open(&p).unwrap();
    assert_eq!(again.doc.all_layers().len(), 7);
    // Dieselbe Datei öffnet keinen zweiten Tab, eine kaputte meldet sich.
    h.state_mut().open_path(p);
    settle(&mut h);
    assert_eq!(h.state().docs.len(), 1);
    let bad = dir.join("kaputt.png");
    std::fs::write(&bad, b"nichts").unwrap();
    h.state_mut().open_path(bad);
    settle(&mut h);
    assert_eq!(h.state().docs.len(), 1);
    assert!(h.state().toasts.iter().any(|t| t.bad));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn copy_and_paste_keeps_position() {
    let mut h = app(Theme::Dark);
    blank(&mut h, 200, 200);
    h.state_mut().edit("R", |d, _| {
        d.insert_above_active(Layer::raster("R", PixelBuf::filled(30, 20, [10, 200, 90, 255]), 120, 140));
        true
    });
    h.event(Event::Copy);
    h.run_steps(2);
    h.event(Event::Paste(String::new()));
    h.run_steps(2);
    let l = h.state().d().unwrap().doc.active_layer().unwrap().clone();
    assert_eq!((l.x, l.y, l.pixels.w, l.pixels.h), (120, 140, 30, 20));
}

#[test]
fn forced_quit_keeps_work_for_recovery() {
    // Eigener Ordner: Im gemeinsamen liegen womöglich Sicherungen anderer Tests.
    pixelflop::settings::use_home(std::env::temp_dir().join(format!("pixelflop-recovery-{}", std::process::id())));
    let mut h = app(Theme::Dark);
    blank(&mut h, 120, 80);
    h.state_mut().run(Cmd::NewLayer);
    h.state_mut().docs[0].title = "Dock-Test".into();
    h.state_mut().leave();
    // Solange das Fenster lebt, bietet ein zweites die Sicherung nicht an.
    let mut other = app(Theme::Dark);
    other.state_mut().offer_recovery();
    assert!(other.state().dialog.is_none());
    drop(h);
    other.state_mut().offer_recovery();
    other.run_steps(3);
    assert!(other.state().dialog.is_some());
    shot(&mut other, "wiederherstellen");
    other.get_by_label("Wiederherstellen").click();
    other.run_steps(2);
    settle(&mut other);
    let d = other.state().d().unwrap();
    assert_eq!((d.title.as_str(), d.doc.width, d.doc.layers.len()), ("Dock-Test", 120, 2));
    assert!(d.dirty());
}

/// Zeiten mit einem 24-Megapixel-Bild: `cargo test --release -p pixelflop --test ui -- --ignored --nocapture`
#[test]
#[ignore = "Messung"]
fn timing_24_megapixels() {
    for heavy in [false, true] {
        println!("{}", if heavy { "CMYK, 16 Bit" } else { "RGB, 8 Bit" });
        timing(heavy);
    }
}
fn timing(heavy: bool) {
    let mut h = app(Theme::Dark);
    let time = |n: &str, h: &mut H, f: &mut dyn FnMut(&mut H)| {
        let t = std::time::Instant::now();
        f(h);
        println!("{n}: {:.0} ms", t.elapsed().as_secs_f64() * 1000.0);
    };
    let mut d = Document::new(6000, 4000, 72.0, Some([90, 120, 200, 255]), "Hintergrund");
    for i in 0..4 {
        d.insert_above_active(Layer::raster("E", PixelBuf::filled(3000, 2000, [200, 40 * i, 90, 160]), 500 * i as i32, 400 * i as i32));
    }
    if heavy {
        d.set_depth(16);
        d.convert_profile(pixelflop_core::color::coated(), Default::default());
    }
    time("öffnen, erstes Bild", &mut h, &mut |h| {
        h.state_mut().add_doc(d.clone(), "Groß".into(), None, "Neu");
        h.step();
    });
    h.run_steps(30);
    h.state_mut().set_tool(Tool::Brush);
    let mut pts = vec![];
    for i in 0..40 {
        pts.push([1000.0 + 100.0 * i as f32, 1500.0 + 20.0 * i as f32]);
    }
    time("Pinselstrich mit 40 Bildern", &mut h, &mut |h| drag(h, &pts, Modifiers::NONE));
    time("Rückgängig", &mut h, &mut |h| {
        h.state_mut().run(Cmd::Undo);
        h.step();
    });
    h.state_mut().run(Cmd::Filter("gaussian"));
    time("Gauß mit Vorschau", &mut h, &mut settle);
    let v = h.state().d().unwrap().view.unwrap();
    time("20 Bilder verschieben", &mut h, &mut |h| {
        for i in 0..20 {
            h.state_mut().dm().unwrap().view = Some(pixelflop::doc::View { center: [v.center[0] + i as f32 * 20.0, v.center[1]], ..v });
            h.step();
        }
    });
}

/// Bildschirmfarbe eines Bildpunkts.
fn seen(h: &H, x: i32, y: i32) -> [u8; 4] {
    let d = h.state().d().unwrap();
    d.comp.view(&d.doc, pixelflop_core::buffer::IRect::from_size(x, y, 1, 1), &Default::default()).get(0, 0)
}

#[test]
fn cmyk_mode_paint_pick_and_plates() {
    let mut h = app(Theme::Dark);
    blank(&mut h, 300, 200);
    h.state_mut().run(Cmd::Depth16);
    h.state_mut().run(Cmd::ModeCmyk);
    settle(&mut h);
    let c = &h.state().d().unwrap().doc;
    assert!(c.color.is_cmyk() && c.deep());
    // Reines Schwarz wird nur mit Schwarz gedruckt, Weiß bleibt frei von Farbe.
    h.state_mut().fg = [0, 0, 0, 255];
    h.state_mut().set_tool(Tool::Brush);
    drag(&mut h, &[[50.0, 100.0], [250.0, 100.0]], Modifiers::NONE);
    let b = {
        let d = h.state().d().unwrap();
        d.comp.render(&d.doc, d.doc.rect())
    };
    assert_eq!(b.get(150, 100), [255; 4]);
    assert!(b.black(150, 100) < 1.0 && b.black(150, 20) > 254.0);
    // Gewählte Druckanteile kommen genau so im Bild an, auch über die Pipette.
    let ink = [10.0, 80.0, 60.0, 5.0];
    let rgb = h.state_mut().dm().unwrap().doc.color.remember(ink);
    h.state_mut().fg = [rgb[0], rgb[1], rgb[2], 255];
    drag(&mut h, &[[50.0, 50.0], [250.0, 50.0]], Modifiers::NONE);
    h.state_mut().fg = [1, 2, 3, 255];
    h.state_mut().set_tool(Tool::Eyedropper);
    click(&mut h, [150.0, 50.0]);
    let fg = h.state().fg;
    let got = h.state().d().unwrap().doc.color.cmyk_of([fg[0], fg[1], fg[2]]);
    assert!(got.iter().zip(ink).all(|(a, b)| (a - b).abs() < 0.6), "{got:?}");
    // Zurück nach RGB bleibt das Aussehen.
    let before = seen(&h, 150, 50);
    h.state_mut().run(Cmd::ModeRgb);
    settle(&mut h);
    assert!(!h.state().d().unwrap().doc.color.is_cmyk());
    let after = seen(&h, 150, 50);
    assert!(before.iter().zip(after).all(|(a, b)| a.abs_diff(b) <= 3), "{before:?} {after:?}");
    h.state_mut().run(Cmd::Undo);
    h.run_steps(3);
    assert!(h.state().d().unwrap().doc.color.is_cmyk());
}

#[test]
fn cmyk_copy_paste_and_shapes() {
    let mut h = app(Theme::Lite);
    blank(&mut h, 300, 200);
    h.state_mut().run(Cmd::ModeCmyk);
    settle(&mut h);
    h.state_mut().fg = [0, 0, 0, 255];
    h.state_mut().set_tool(Tool::ShapeRect);
    drag(&mut h, &[[50.0, 50.0], [100.0, 90.0], [150.0, 120.0]], Modifiers::NONE);
    h.state_mut().run(Cmd::SelAll);
    h.state_mut().run(Cmd::CopyMerged);
    // Einfügen in ein RGB-Bild rechnet um.
    blank(&mut h, 300, 200);
    h.event(Event::Paste(String::new()));
    settle(&mut h);
    let p = px(&h, 100, 80);
    assert!(p[0] < 60 && p[3] == 255, "{p:?}");
    assert_eq!(px(&h, 20, 20), [255; 4]);
}

#[test]
fn color_dialogs_and_proof() {
    use pixelflop::dialogs::{Dialog, ProfileUse};
    let mut h = app(Theme::LiteDark);
    h.state_mut().add_doc(scene(), "Bergsee.pfp".into(), None, "Öffnen");
    settle(&mut h);
    for (what, n) in [(ProfileUse::Assign, "profil-zuweisen"), (ProfileUse::Convert, "profil-umwandeln"), (ProfileUse::Proof, "proof-einrichten")] {
        h.state_mut().open_profile(what);
        shot(&mut h, n);
        assert!(matches!(h.state().dialog, Some(Dialog::Profile { .. })));
        h.state_mut().dialog = None;
        h.run_steps(2);
    }
    let same = h.state().d().unwrap().doc.clone();
    h.state_mut().run(Cmd::GamutWarning);
    h.run_steps(4);
    shot(&mut h, "farbumfang");
    assert!(h.state().d().unwrap().proofing);
    assert!(h.state().d().unwrap().doc == same, "der Proof darf das Bild nicht ändern");
    h.state_mut().run(Cmd::ProofColors);
    h.state_mut().run(Cmd::ModeCmyk);
    settle(&mut h);
    h.state_mut().show_pane(Pane::Channels);
    shot(&mut h, "cmyk");
    h.state_mut().run(Cmd::New);
    shot(&mut h, "neu");
    h.state_mut().dialog = None;
    h.state_mut().run(Cmd::Export);
    settle(&mut h);
    shot(&mut h, "export-cmyk");
}

#[test]
fn record_and_play_an_action() {
    use pixelflop::actions::Step;
    use pixelflop::dialogs::Op;
    let mut h = app(Theme::LiteDark);
    blank(&mut h, 300, 200);
    let n = h.state().actions.list.len();
    h.state_mut().actions.list.push(pixelflop::actions::Action { name: "Probe".into(), items: vec![] });
    h.state_mut().actions.sel = n;
    h.state_mut().run(Cmd::Record);
    h.state_mut().set_tool(Tool::MarqueeRect);
    drag(&mut h, &[[20.0, 20.0], [40.0, 50.0], [80.0, 60.0]], Modifiers::NONE);
    h.state_mut().fg = [200, 0, 0, 255];
    h.state_mut().run(Cmd::NewLayer);
    h.state_mut().run(Cmd::FillFg);
    h.state_mut().run(Cmd::Deselect);
    h.state_mut().dialog_ok(pixelflop::dialogs::Dialog::Rotate { deg: 90.0 });
    h.state_mut().run(Cmd::ModeCmyk);
    settle(&mut h);
    shot(&mut h, "aktionen");
    h.state_mut().run(Cmd::Record);
    let want = h.state().d().unwrap().doc.clone();
    let taped: Vec<Step> = h.state().actions.list[n].items.iter().map(|i| i.step.clone()).collect();
    assert!(matches!(&taped[..], [Step::Select { .. }, Step::Cmd(a), Step::Colors { .. }, Step::Cmd(b), Step::Cmd(_), Step::Rotate(_), Step::Cmd(_)] if a == "NewLayer" && b == "FillFg"), "{taped:?}");

    // Auf einem zweiten Bild entsteht dasselbe, und die Farben der Oberfläche bleiben.
    blank(&mut h, 300, 200);
    h.state_mut().fg = [9, 9, 9, 255];
    h.state_mut().run(Cmd::PlayAction);
    for _ in 0..400 {
        h.step();
        if !h.state().actions.playing() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(!h.state().actions.playing());
    let d = &h.state().d().unwrap().doc;
    assert_eq!((d.width, d.height, d.layers.len()), (want.width, want.height, want.layers.len()));
    assert!(d.color.is_cmyk());
    assert!(d.layers.iter().zip(&want.layers).all(|(a, b)| a.pixels == b.pixels && (a.x, a.y) == (b.x, b.y)));
    assert_eq!(h.state().fg, [9, 9, 9, 255]);

    // Ein Schritt, der nicht geht, hält die Aktion mit Begründung an.
    h.state_mut().actions.list[n].items = [Step::Layer("Gibt es nicht".into()), Step::Op(Op::Filter { id: "gaussian".into(), v: vec![5.0] })].map(|step| pixelflop::actions::Item { step, on: true }).into();
    let at = steps(&h);
    h.state_mut().run(Cmd::PlayAction);
    h.run_steps(8);
    assert!(!h.state().actions.playing());
    assert_eq!(steps(&h), at);
    assert!(h.state().toasts.iter().any(|t| t.text.contains("Gibt es nicht")));
}

#[test]
fn batch_runs_over_a_folder() {
    use pixelflop::actions::BatchSetup;
    use pixelflop_core::io::{self, flat};
    let mut h = app(Theme::Dark);
    let dir = std::env::temp_dir().join(format!("pixelflop-stapel-{}", std::process::id()));
    let (from, to) = (dir.join("a"), dir.join("b"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&from).unwrap();
    std::fs::create_dir_all(&to).unwrap();
    for (n, w, he) in [("eins", 3000, 1500), ("zwei", 1000, 2400)] {
        let b = flat::encode(&PixelBuf::filled(w, he, [200, 90, 30, 255]), &Default::default(), &Default::default()).unwrap();
        std::fs::write(from.join(format!("{n}.png")), b).unwrap();
    }
    std::fs::write(from.join("kaputt.png"), b"kein Bild").unwrap();
    std::fs::write(from.join("notiz.txt"), b"egal").unwrap();
    // Vorhandenes im Ziel darf nicht verloren gehen.
    std::fs::write(to.join("eins.jpg"), b"alt").unwrap();
    blank(&mut h, 50, 50);
    let s = BatchSetup { action: 0, from: Some(from), to: Some(to.clone()), ..Default::default() };
    h.state_mut().start_batch(s);
    h.step();
    for _ in 0..4000 {
        h.step();
        if !h.state().actions.batching() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(!h.state().actions.batching());
    assert_eq!(std::fs::read(to.join("eins.jpg")).unwrap(), b"alt");
    let size = |n: &str| io::open(&to.join(n)).map(|o| (o.doc.width, o.doc.height)).unwrap();
    assert_eq!(size("eins-2.jpg"), (1920, 960));
    assert_eq!(size("zwei.jpg"), (800, 1920));
    assert_eq!(h.state().docs.len(), 1);
    assert!(h.state().toasts.iter().any(|t| t.text.contains("2 von 3") && t.text.contains("kaputt.png")));
    let _ = std::fs::remove_dir_all(&dir);
}

fn mode(h: &H) -> pixelflop_core::color::Mode {
    h.state().d().unwrap().doc.color.mode
}

#[test]
fn every_color_mode_keeps_the_look() {
    use pixelflop_core::color::Mode;
    let mut h = app(Theme::LiteDark);
    h.state_mut().add_doc(scene(), "Szene".into(), None, "Neu");
    settle(&mut h);
    h.state_mut().run(Cmd::Flatten);
    let at = [(60, 60), (200, 150), (320, 260)];
    let before = at.map(|p| seen(&h, p.0, p.1));
    h.state_mut().run(Cmd::ModeLab);
    settle(&mut h);
    assert_eq!(mode(&h), Mode::Lab);
    for (b, p) in before.iter().zip(at) {
        let s = seen(&h, p.0, p.1);
        assert!(b.iter().zip(s).all(|(a, b)| a.abs_diff(b) <= 3), "{b:?} {s:?}");
    }
    h.state_mut().show_pane(Pane::Channels);
    settle(&mut h);
    shot(&mut h, "mode-lab");
    // In Lab gemalt sieht die Farbe aus wie gewählt, auch durch die Pipette.
    h.state_mut().fg = [200, 40, 90, 255];
    h.state_mut().set_tool(Tool::Brush);
    drag(&mut h, &[[50.0, 50.0], [200.0, 50.0]], Modifiers::NONE);
    h.state_mut().fg = [0, 0, 0, 255];
    h.state_mut().set_tool(Tool::Eyedropper);
    click(&mut h, [120.0, 50.0]);
    let fg = h.state().fg;
    assert!(fg.iter().zip([200, 40, 90, 255]).all(|(a, b)| a.abs_diff(b) <= 3), "{fg:?}");
    h.state_mut().run(Cmd::ModeGray);
    settle(&mut h);
    assert_eq!(mode(&h), Mode::Gray);
    let g = seen(&h, 120, 50);
    assert!(g[0] == g[1] && g[1] == g[2]);
    // Duplex zeigt seine Wirkung schon im Dialog und lässt die Tonwerte in Ruhe.
    h.state_mut().run(Cmd::ModeDuotone);
    settle(&mut h);
    assert!(h.state().d().unwrap().preview.is_some());
    shot(&mut h, "mode-duotone");
    h.event(Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE });
    settle(&mut h);
    assert_eq!(mode(&h), Mode::Duotone);
    assert_eq!(px(&h, 120, 50)[0], px(&h, 120, 50)[1]);
    let s = seen(&h, 120, 50);
    assert!(s[2] > s[0], "{s:?}");
    h.state_mut().run(Cmd::ModeGray);
    settle(&mut h);
    assert_eq!(seen(&h, 120, 50), g);
    h.state_mut().run(Cmd::ModeRgb);
    settle(&mut h);
    assert_eq!(mode(&h), Mode::Rgb);
}

#[test]
fn multichannel_and_spot_colors_are_painted() {
    use pixelflop_core::color::Mode;
    let mut h = app(Theme::Dark);
    blank(&mut h, 300, 200);
    // Neuer Volltonkanal aus einer Auswahl.
    h.state_mut().dm().unwrap().doc.selection = Some(std::sync::Arc::new(pixelflop_core::selection::rect(300, 200, pixelflop_core::buffer::IRect::new(20, 20, 80, 80))));
    h.state_mut().run(Cmd::NewSpot);
    h.run_steps(2);
    shot(&mut h, "spot-dialog");
    h.event(Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE });
    settle(&mut h);
    assert_eq!(seen(&h, 50, 50), [230, 60, 40, 255]);
    assert_eq!(px(&h, 50, 50), [255; 4]);
    // Schwarz malt Farbe, Weiß nimmt sie weg.
    h.state_mut().set_tool(Tool::Brush);
    h.state_mut().fg = [0, 0, 0, 255];
    drag(&mut h, &[[50.0, 150.0], [250.0, 150.0]], Modifiers::NONE);
    assert_eq!(seen(&h, 150, 150), [230, 60, 40, 255]);
    h.state_mut().fg = [255; 4];
    drag(&mut h, &[[50.0, 50.0], [70.0, 50.0]], Modifiers::NONE);
    assert_eq!(seen(&h, 60, 50), [255; 4]);
    h.state_mut().show_pane(Pane::Channels);
    settle(&mut h);
    shot(&mut h, "spot-channel");
    h.state_mut().run(Cmd::ModeMulti);
    settle(&mut h);
    assert_eq!(mode(&h), Mode::Multichannel);
    let n = h.state().d().unwrap().doc.channels.len();
    assert_eq!(n, 4);
    let s = seen(&h, 150, 150);
    assert!(s[0] > 200 && s[1] < 90, "{s:?}");
    shot(&mut h, "mode-multi");
    h.state_mut().run(Cmd::ModeRgb);
    settle(&mut h);
    let s = seen(&h, 150, 150);
    assert!(mode(&h) == Mode::Rgb && s[0] > 200 && s[1] < 90, "{s:?}");
}

#[test]
fn float_images_are_toned_when_leaving_32_bit() {
    let mut h = app(Theme::Light);
    blank(&mut h, 200, 100);
    h.state_mut().run(Cmd::Depth32);
    settle(&mut h);
    {
        let d = h.state_mut().dm().unwrap();
        let p = std::sync::Arc::make_mut(&mut d.doc.layers[0].pixels);
        for x in 0..100 {
            for y in 0..100 {
                p.put(x, y, [600.0, 500.0, 400.0, 255.0]);
            }
        }
        d.commit("hell");
        d.exposure = -3.0;
        d.touch_all();
    }
    // Dunkler angezeigt, werden die hellen Stellen unterscheidbar.
    let d = h.state().d().unwrap();
    let v = d.comp.view(&d.doc, d.doc.rect(), &d.proof()).get(10, 10);
    assert!(v[0] < 255 && v[0] > v[1] && v[1] > v[2], "{v:?}");
    shot(&mut h, "float-exposure");
    h.state_mut().run(Cmd::ModeCmyk);
    settle(&mut h);
    shot(&mut h, "float-toning");
    h.event(Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE });
    settle(&mut h);
    let d = &h.state().d().unwrap().doc;
    assert!(d.depth == 16 && d.color.is_cmyk());
}

// ---- Werkzeuge, Ebenen und Pfade aus 0.2.1 ----

fn tool(h: &mut H, t: Tool) {
    h.state_mut().set_tool(t);
    h.run_steps(2);
}
fn photo(h: &mut H) {
    h.state_mut().add_doc(scene(), "Abend.pfp".into(), None, "Öffnen");
    h.run_steps(4);
}
fn on_background(h: &mut H) {
    let id = h.state().d().unwrap().doc.layers[0].id;
    h.state_mut().dm().unwrap().select_layer(id);
    h.run_steps(2);
}

#[test]
fn new_brush_tools_paint() {
    let mut h = app(Theme::Dark);
    blank(&mut h, 400, 300);
    h.state_mut().fg = [200, 30, 30, 255];
    tool(&mut h, Tool::PatternStamp);
    h.state_mut().opt.pattern = 6;
    drag(&mut h, &[[40.0, 60.0], [200.0, 60.0], [360.0, 60.0]], Modifiers::NONE);
    assert_ne!(px(&h, 200, 60), [255; 4]);
    tool(&mut h, Tool::Mixer);
    drag(&mut h, &[[200.0, 40.0], [200.0, 120.0], [200.0, 260.0]], Modifiers::NONE);
    assert!(px(&h, 200, 160)[1] < 230);
    tool(&mut h, Tool::EraserBg);
    drag(&mut h, &[[60.0, 220.0], [90.0, 220.0]], Modifiers::NONE);
    assert_eq!(px(&h, 80, 220)[3], 0);
    // Muster festlegen und gleich damit stempeln.
    h.state_mut().run(Cmd::DefinePattern);
    h.run_steps(2);
    assert!(h.state_mut().patterns().last().unwrap().0.starts_with("Muster "));
    // Pinselspitze aus der Auswahl.
    tool(&mut h, Tool::MarqueeRect);
    drag(&mut h, &[[180.0, 40.0], [230.0, 80.0]], Modifiers::NONE);
    h.state_mut().run(Cmd::DefineTip);
    h.state_mut().run(Cmd::Deselect);
    assert!(h.state().opt.brush(Tool::Brush).tip.is_some());
    h.state_mut().show_pane(Pane::Brushes);
    tool(&mut h, Tool::Brush);
    let b = h.state_mut().opt.brush_mut(Tool::Brush);
    b.dual = Some(Default::default());
    b.wet = true;
    drag(&mut h, &[[250.0, 200.0], [340.0, 240.0]], Modifiers::NONE);
    h.state_mut().set.panels.right[1].share = 0.9;
    shot(&mut h, "tools-pinsel");
}

#[test]
fn object_patch_and_content_move() {
    let mut h = app(Theme::Dark);
    let mut p = PixelBuf::new(400, 300);
    for (x, y) in (0..300).flat_map(|y| (0..400).map(move |x| (x, y))) {
        let n = (pixelflop_core::filters::rnd(x, y, 1) * 14.0) as u8;
        let red = ((x - 120) as f32).hypot((y - 150) as f32) < 40.0;
        p.set(x, y, if red { [200 + n, 40 + n, 30, 255] } else { [60 + n, 110 + n, 70 + n, 255] });
    }
    let d = Document::from_layers(400, 300, 72.0, vec![Layer::raster("Bild", p, 0, 0)]);
    h.state_mut().add_doc(d, "Test".into(), None, "Neu");
    h.run_steps(3);
    tool(&mut h, Tool::ObjectSelect);
    drag(&mut h, &[[70.0, 100.0], [100.0, 180.0], [172.0, 202.0]], Modifiers::NONE);
    let b = h.state().d().unwrap().doc.selection_bounds();
    assert!((b.x0 - 80).abs() < 4 && (b.x1 - 160).abs() < 4 && (b.y0 - 110).abs() < 4, "{b:?}");
    shot(&mut h, "tools-objekt");
    tool(&mut h, Tool::ContentMove);
    drag(&mut h, &[[120.0, 150.0], [200.0, 150.0], [300.0, 150.0]], Modifiers::NONE);
    assert!(px(&h, 300, 150)[0] > 180 && px(&h, 120, 150)[0] < 110, "{:?} {:?}", px(&h, 300, 150), px(&h, 120, 150));
    // Ausbessern: den roten Kreis mit Grün überdecken.
    tool(&mut h, Tool::Patch);
    h.state_mut().run(Cmd::SelMod(pixelflop::commands::Modify::Grow));
    h.state_mut().dialog = None;
    let m = pixelflop_core::selection::rect(400, 300, pixelflop_core::buffer::IRect::new(250, 100, 350, 200));
    h.state_mut().select("Auswahl", m, pixelflop_core::selection::Combine::Replace);
    h.run_steps(2);
    drag(&mut h, &[[300.0, 150.0], [250.0, 150.0], [180.0, 150.0]], Modifiers::NONE);
    assert!(px(&h, 300, 150)[0] < 110, "{:?}", px(&h, 300, 150));
}

#[test]
fn boards_slices_notes_and_counts() {
    let mut h = app(Theme::Dark);
    photo(&mut h);
    tool(&mut h, Tool::Slice);
    drag(&mut h, &[[100.0, 100.0], [400.0, 300.0], [700.0, 500.0]], Modifiers::NONE);
    drag(&mut h, &[[800.0, 100.0], [900.0, 300.0], [1400.0, 500.0]], Modifiers::NONE);
    assert_eq!(h.state().d().unwrap().doc.slices.len(), 2);
    // Am rechten Griff ziehen.
    drag(&mut h, &[[1400.0, 300.0], [1450.0, 300.0], [1500.0, 300.0]], Modifiers::NONE);
    let r = h.state().d().unwrap().doc.slices[1].rect;
    assert!((r.x1 - 1500).abs() < 3 && r.x0 == 800, "{r:?}");
    shot(&mut h, "tools-slices");
    let dir = std::env::temp_dir().join(format!("pixelflop-slices-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    h.state_mut().write_areas(true, dir.clone());
    settle(&mut h);
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
    let img = pixelflop_core::io::open_bytes(&std::fs::read(dir.join("Abend_Slice 1.png")).unwrap(), "png", "").unwrap().doc;
    let r = h.state().d().unwrap().doc.slices[0].rect;
    assert_eq!((img.width as i32, img.height as i32), (r.w(), r.h()));
    std::fs::remove_dir_all(dir).unwrap();

    tool(&mut h, Tool::Count);
    for p in [[300.0, 700.0], [500.0, 720.0], [700.0, 690.0]] {
        click(&mut h, p);
    }
    drag(&mut h, &[[500.0, 720.0]], Modifiers::ALT);
    assert_eq!(h.state().d().unwrap().doc.tallies[0].points.len(), 2);
    tool(&mut h, Tool::Note);
    click(&mut h, [900.0, 300.0]);
    h.event(Event::Text("Himmel noch wärmer machen".into()));
    h.run_steps(3);
    assert_eq!(h.state().d().unwrap().doc.notes[0].text, "Himmel noch wärmer machen");
    tool(&mut h, Tool::Note);
    shot(&mut h, "tools-notiz");
    tool(&mut h, Tool::Count);
    shot(&mut h, "tools-zaehlen");

    let mut h = app(Theme::Dark);
    blank(&mut h, 400, 300);
    tool(&mut h, Tool::Artboard);
    drag(&mut h, &[[0.0, 0.0], [100.0, 100.0], [400.0, 300.0]], Modifiers::NONE);
    h.state_mut().board_beside(300, 300);
    h.run_steps(4);
    let d = &h.state().d().unwrap().doc;
    assert_eq!(d.layers.iter().filter(|l| l.board.is_some()).count(), 2);
    assert_eq!((d.width, d.height), (400 + 25 + 300, 300));
    // Neue Ebenen landen auf der aktiven Fläche und werden dort beschnitten.
    h.state_mut().set.snap = false;
    tool(&mut h, Tool::ShapeEllipse);
    drag(&mut h, &[[350.0, 50.0], [500.0, 100.0], [600.0, 250.0]], Modifiers::NONE);
    assert_eq!(h.state().d().unwrap().doc.layers[1].children().unwrap().len(), 1);
    assert_eq!(px(&h, 390, 150), [255; 4]);
    assert_eq!(px(&h, 410, 150)[3], 0);
    assert_eq!(px(&h, 480, 150), [0, 0, 0, 255]);
    tool(&mut h, Tool::Artboard);
    shot(&mut h, "tools-flaechen");
}

#[test]
fn perspective_crop_and_warp() {
    let mut h = app(Theme::Dark);
    photo(&mut h);
    on_background(&mut h);
    h.state_mut().run(Cmd::Warp);
    h.run_steps(2);
    assert!(h.state().warp.is_some());
    drag(&mut h, &[[0.0, 0.0], [100.0, 60.0], [200.0, 120.0]], Modifiers::NONE);
    shot(&mut h, "tools-verkruemmen");
    assert!(h.state_mut().canvas_key(Key::Enter, Modifiers::NONE));
    h.run_steps(2);
    assert!(h.state().warp.is_none());
    let l = &h.state().d().unwrap().doc.layers[0];
    assert!(l.is_raster() && l.pixels.get(3 - l.x, 3 - l.y)[3] == 0);
    h.state_mut().run(Cmd::Undo);
    tool(&mut h, Tool::PerspCrop);
    drag(&mut h, &[[200.0, 200.0], [600.0, 500.0], [1200.0, 800.0]], Modifiers::NONE);
    drag(&mut h, &[[200.0, 200.0], [300.0, 220.0], [320.0, 260.0]], Modifiers::NONE);
    assert!(h.state().x.persp.is_some());
    shot(&mut h, "tools-perspektive");
    assert!(h.state_mut().canvas_key(Key::Enter, Modifiers::NONE));
    h.run_steps(3);
    let d = &h.state().d().unwrap().doc;
    assert!(d.width < 1000 && d.width > 900 && d.height < 600, "{} {}", d.width, d.height);
}

#[test]
fn vector_masks_paths_and_combined_shapes() {
    let mut h = app(Theme::Dark);
    blank(&mut h, 400, 300);
    h.state_mut().fg = [30, 90, 220, 255];
    h.state_mut().set.snap = false;
    tool(&mut h, Tool::ShapeRect);
    drag(&mut h, &[[50.0, 50.0], [100.0, 100.0], [200.0, 200.0]], Modifiers::NONE);
    // Zweite Form direkt abziehen.
    h.state_mut().opt.path_op = Some(pixelflop_core::shape::BoolOp::Subtract);
    tool(&mut h, Tool::ShapeEllipse);
    drag(&mut h, &[[150.0, 150.0], [200.0, 200.0], [250.0, 250.0]], Modifiers::NONE);
    assert_eq!(h.state().d().unwrap().doc.layers.len(), 2);
    assert_eq!((px(&h, 80, 80), px(&h, 190, 190)), ([30, 90, 220, 255], [255; 4]));
    // Zwei Formebenen über das Menü vereinen.
    h.state_mut().opt.path_op = None;
    drag(&mut h, &[[260.0, 60.0], [300.0, 100.0], [360.0, 160.0]], Modifiers::NONE);
    let ids: Vec<_> = h.state().d().unwrap().doc.layers[1..].iter().map(|l| l.id).collect();
    h.state_mut().dm().unwrap().doc.selected = ids;
    // Bei mehreren markierten Ebenen heißt der Menüpunkt passend.
    assert_eq!(h.state().label(Cmd::Merge), "Ebenen zusammenführen");
    h.state_mut().run(Cmd::LinkLayers);
    h.run_steps(2);
    assert!(h.state().d().unwrap().doc.layers[1].link > 0);
    h.state_mut().run(Cmd::Combine(pixelflop_core::shape::BoolOp::Add));
    h.run_steps(2);
    assert_eq!(h.state().d().unwrap().doc.layers.len(), 2);
    assert_eq!((px(&h, 310, 110), px(&h, 80, 80), px(&h, 190, 190)), ([30, 90, 220, 255], [30, 90, 220, 255], [255; 4]));

    // Arbeitspfad als Vektormaske, danach einen Punkt verschieben.
    on_background(&mut h);
    h.state_mut().run(Cmd::FillFg);
    h.state_mut().opt.shape_mode = pixelflop::tools::ShapeMode::Path;
    tool(&mut h, Tool::ShapeRect);
    drag(&mut h, &[[100.0, 100.0], [200.0, 200.0], [300.0, 250.0]], Modifiers::NONE);
    h.state_mut().run(Cmd::VecFromPath);
    h.run_steps(3);
    assert_eq!((px(&h, 20, 280)[3], px(&h, 250, 220)[3]), (0, 255));
    tool(&mut h, Tool::PathSelect);
    drag(&mut h, &[[300.0, 250.0], [340.0, 260.0], [390.0, 290.0]], Modifiers::NONE);
    assert_eq!(px(&h, 340, 260)[3], 255);
    h.state_mut().show_pane(Pane::Paths);
    h.state_mut().save_path();
    h.run_steps(3);
    assert_eq!(h.state().d().unwrap().doc.paths.len(), 1);
    shot(&mut h, "tools-pfade");
    h.state_mut().show_pane(Pane::Layers);
    shot(&mut h, "tools-vektormaske");
}

fn key(h: &mut H, key: Key, mods: Modifiers) {
    h.event(Event::ModifiersChanged(mods));
    for pressed in [true, false] {
        h.event(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: mods });
    }
    h.event(Event::ModifiersChanged(Modifiers::NONE));
    h.run_steps(2);
}

#[test]
fn text_parts_get_their_own_format() {
    let mut h = app(Theme::Dark);
    blank(&mut h, 700, 360);
    h.state_mut().fg = [30, 30, 40, 255];
    tool(&mut h, Tool::Text);
    click(&mut h, [40.0, 100.0]);
    h.run_steps(3);
    h.event(Event::Text("Blaue Stunde\nمرحبا 2026".into()));
    h.run_steps(3);
    key(&mut h, Key::ArrowUp, Modifiers::NONE);
    key(&mut h, Key::Home, Modifiers::NONE);
    for _ in 0..5 {
        key(&mut h, Key::ArrowRight, Modifiers::SHIFT);
    }
    assert_eq!(h.state().text_sel, Some((0, 5)));
    // Der Knopf in der Optionsleiste ändert nur das Markierte.
    h.get_all_by_label("I").next().unwrap().click();
    h.run_steps(3);
    assert_eq!(h.state().text_sel, Some((0, 5)));
    let spec = |h: &H| match &h.state().d().unwrap().doc.active_layer().unwrap().kind {
        LayerKind::Text(s) => s.clone(),
        _ => panic!("kein Text"),
    };
    let s = spec(&h);
    assert_eq!((s.spans.len(), s.spans[0].from, s.spans[0].to, s.spans[0].look.italic, s.italic), (1, 0, 5, true, false));
    let (old, mut new) = (s.look_at(0), s.look_at(0));
    (new.color, new.size) = ([40, 110, 240, 255], old.size * 2.0);
    let mut s2 = s.clone();
    s2.restyle(Some((0, 5)), &old, &new);
    h.state_mut().set_text_spec(s2);
    shot(&mut h, "text-formate");
    h.state_mut().end_text();
    h.run_steps(2);
    assert_eq!(steps(&h), 2);
    // In Formen umgewandelt bleibt jede Farbe eine eigene Form.
    h.state_mut().convert_text();
    assert_eq!(h.state().d().unwrap().doc.active_layer().unwrap().children().unwrap().len(), 2);
}

#[test]
fn brush_strokes_are_recorded_and_replayed() {
    let mut h = app(Theme::Dark);
    blank(&mut h, 400, 300);
    h.state_mut().run(Cmd::NewLayer);
    let sel = h.state().actions.list.len();
    h.state_mut().actions.list.push(pixelflop::actions::Action::new("Striche", vec![]));
    h.state_mut().actions.sel = sel;
    h.state_mut().run(Cmd::Record);
    h.state_mut().set_tool(Tool::Brush);
    h.state_mut().fg = [200, 30, 30, 255];
    drag(&mut h, &[[60.0, 60.0], [150.0, 140.0], [300.0, 80.0]], Modifiers::NONE);
    // Stempel mit Quelle auf dem ersten Strich
    h.state_mut().set_tool(Tool::Stamp);
    h.state_mut().clone_from = Some([60.0, 60.0]);
    drag(&mut h, &[[60.0, 220.0], [200.0, 220.0]], Modifiers::NONE);
    h.state_mut().run(Cmd::MaskReveal);
    h.state_mut().set_tool(Tool::Brush);
    h.state_mut().fg = [0, 0, 0, 255];
    drag(&mut h, &[[150.0, 20.0], [150.0, 280.0]], Modifiers::NONE);
    h.state_mut().run(Cmd::Record);
    let want = h.state().d().unwrap().doc.clone();
    let n = h.state().actions.list[sel].steps().iter().filter(|s| matches!(s, pixelflop::actions::Step::Paint(_))).count();
    assert_eq!(n, 3);
    blank(&mut h, 400, 300);
    h.state_mut().run(Cmd::NewLayer);
    h.state_mut().set_tool(Tool::Move);
    h.state_mut().clone_from = None;
    h.state_mut().play(sel);
    for _ in 0..60 {
        h.step();
    }
    settle(&mut h);
    let got = h.state().d().unwrap().doc.clone();
    assert_eq!(h.state().tool, Tool::Move);
    let c = pixelflop_core::compose::Compositor::default();
    let (a, b) = (c.flatten(&want), c.flatten(&got));
    let far = a.data.iter().zip(&b.data).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
    assert!(far <= 2, "Unterschied {far}");
    assert!(b.get(60, 220)[1] < 60 && b.get(150, 140)[1] > 240, "{:?} {:?}", b.get(60, 220), b.get(150, 140));
}

#[test]
fn print_dialog_shows_the_sheet() {
    let mut h = app(Theme::Dark);
    let d = scene();
    h.state_mut().add_doc(d, "Bild".into(), None, "Neu");
    h.state_mut().run(Cmd::Print);
    settle(&mut h);
    assert!(h.query_by_label("Druckvorschau").is_some());
    shot(&mut h, "drucken");
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert!(h.state().dialog.is_none());
}

fn x(h: &mut H, e: pixelflop::more::Extra) {
    h.state_mut().run(Cmd::X(e));
    h.run_steps(2);
}

#[test]
fn liquify_and_symmetry_follow_the_brush() {
    use pixelflop_core::paint::{Liquify, Symmetry};
    let mut h = app(Theme::Dark);
    photo(&mut h);
    on_background(&mut h);
    let before = h.state().d().unwrap().doc.active_layer().unwrap().pixels.clone();
    tool(&mut h, Tool::Liquify);
    for (i, k) in [Liquify::Push, Liquify::TwirlCw, Liquify::TwirlCcw, Liquify::Pucker, Liquify::Bloat].into_iter().enumerate() {
        h.state_mut().opt.liquify = k;
        h.state_mut().opt.brush_mut(Tool::Liquify).size = 260.0;
        let x = 200.0 + i as f32 * 290.0;
        let pts: Vec<[f32; 2]> = (0..25).map(|j| [x + if k == Liquify::Push { j as f32 * 5.0 } else { (j % 2) as f32 * 3.0 }, 640.0]).collect();
        drag(&mut h, &pts, Modifiers::NONE);
        let now = h.state().d().unwrap().doc.active_layer().unwrap().pixels.clone();
        assert!(now.data != before.data, "{k:?}");
        // Außerhalb des Pinsels bleibt alles, wie es war.
        assert_eq!(now.get(5, 5), before.get(5, 5));
    }
    shot(&mut h, "verfluessigen");

    let mut h = app(Theme::Dark);
    blank(&mut h, 400, 400);
    tool(&mut h, Tool::Brush);
    for (s, list) in [
        (Symmetry::Vertical, vec![[300, 100]]),
        (Symmetry::Horizontal, vec![[100, 300]]),
        (Symmetry::Both, vec![[300, 100], [100, 300], [300, 300]]),
        (Symmetry::Radial(4), vec![[300, 100], [100, 300], [300, 300]]),
        (Symmetry::Off, vec![]),
    ] {
        h.state_mut().opt.symmetry = s;
        drag(&mut h, &[[95.0, 100.0], [105.0, 100.0]], Modifiers::NONE);
        assert_eq!(px(&h, 100, 100), [0, 0, 0, 255]);
        for q in [[300, 100], [100, 300], [300, 300]] {
            let want = if list.contains(&q) { 0 } else { 255 };
            assert_eq!(px(&h, q[0], q[1])[0], want, "{s:?} {q:?}");
        }
        h.state_mut().run(Cmd::Undo);
        h.run_steps(2);
    }
    h.state_mut().opt.symmetry = Symmetry::Mandala(8);
    h.state_mut().opt.brush_mut(Tool::Brush).color_jitter = 0.0;
    let pts: Vec<[f32; 2]> = (0..40).map(|i| [210.0 + i as f32 * 3.0, 190.0 - (i as f32 * 0.35).sin() * 40.0 - i as f32 * 2.0]).collect();
    drag(&mut h, &pts, Modifiers::NONE);
    shot(&mut h, "mandala");
}

#[test]
fn layer_and_selection_helpers_work() {
    use pixelflop::more::Extra as E;
    let mut h = app(Theme::Dark);
    blank(&mut h, 200, 100);
    h.state_mut().run(Cmd::NewLayer);
    h.state_mut().edit("Füllen", |d, _| d.fill_mask(&pixelflop_core::selection::rect(200, 100, pixelflop_core::buffer::IRect::new(20, 20, 60, 60)), [255, 0, 0, 255], 1.0));
    h.run_steps(2);
    let count = |h: &H| h.state().d().unwrap().doc.layers.len();
    let sel = |h: &H, x: i32, y: i32| h.state().d().unwrap().doc.selection.as_ref().map_or(0, |s| s.get(x, y));

    // Komposition merkt sich die Sichtbarkeit.
    x(&mut h, E::CompNew);
    h.get_by_label("OK").click();
    h.run_steps(3);
    x(&mut h, E::Hide);
    assert_eq!(px(&h, 30, 30), [255; 4]);
    x(&mut h, E::CompApply(0));
    assert_eq!(px(&h, 30, 30), [255, 0, 0, 255]);

    // Auswahl wächst über gleiche Farben und lässt sich ziehen.
    h.state_mut().edit("Auswahl", |d, _| {
        d.selection = Some(std::sync::Arc::new(pixelflop_core::selection::rect(200, 100, pixelflop_core::buffer::IRect::new(30, 30, 40, 40))));
        true
    });
    x(&mut h, E::Grow);
    assert_eq!((sel(&h, 58, 58), sel(&h, 70, 30)), (255, 0));
    x(&mut h, E::TransformSel);
    h.state_mut().nudge(100, 0);
    h.state_mut().commit_transform();
    h.run_steps(2);
    assert_eq!((sel(&h, 130, 30), sel(&h, 30, 30)), (255, 0));
    assert_eq!(px(&h, 30, 30), [255, 0, 0, 255], "Pixel bleiben liegen");

    // In die Auswahl einfügen legt eine Maske an.
    h.state_mut().run(Cmd::SelAll);
    h.state_mut().run(Cmd::CopyMerged);
    h.state_mut().edit("Auswahl", |d, _| {
        d.selection = Some(std::sync::Arc::new(pixelflop_core::selection::rect(200, 100, pixelflop_core::buffer::IRect::new(150, 50, 190, 90))));
        true
    });
    h.state_mut().paste_how = pixelflop::more::PasteHow::Into;
    h.state_mut().paste(None);
    h.run_steps(2);
    assert!(h.state().d().unwrap().doc.active_layer().unwrap().mask.is_some());

    // Verblassen mischt den Stand davor halb dazu.
    h.state_mut().run(Cmd::NewLayer);
    h.state_mut().fill_target("Füllen", [0, 0, 0, 255], 1.0);
    h.state_mut().fill_target("Füllen", [255; 4], 1.0);
    x(&mut h, E::Fade);
    h.get_by_label("OK").click();
    h.run_steps(3);
    assert!((px(&h, 5, 5)[0] as i32 - 128).abs() < 3, "{:?}", px(&h, 5, 5));

    // Leere Ebenen verschwinden, Schnappschüsse holen alles zurück.
    let n = count(&h);
    x(&mut h, E::Snapshot);
    h.state_mut().run(Cmd::NewLayer);
    x(&mut h, E::DeleteEmpty);
    assert_eq!(count(&h), n);
    h.state_mut().run(Cmd::Flatten);
    assert_eq!(count(&h), 1);
    h.state_mut().dm().unwrap().use_snapshot(0);
    h.run_steps(2);
    assert_eq!(count(&h), n);
    x(&mut h, E::AllLayers);
    assert_eq!(h.state().d().unwrap().doc.selected.len(), n);
    let first = h.state().d().unwrap().doc.layers[0].id;
    x(&mut h, E::Reverse);
    assert_eq!(h.state().d().unwrap().doc.layers[n - 1].id, first);

    // Hilfslinien: drei Spalten geben zwei Linien.
    x(&mut h, E::GuideLayout);
    shot(&mut h, "hilfslinienlayout");
    h.get_by_label("OK").click();
    h.run_steps(3);
    assert_eq!(h.state().d().unwrap().doc.guides_v.len(), 2);
    x(&mut h, E::SplitChannels);
    assert_eq!(h.state().docs.len(), 4);
    x(&mut h, E::NextDoc);
    assert_eq!(h.state().cur, 0);
    x(&mut h, E::MatchColor);
    shot(&mut h, "gleiche-farbe");
    h.get_by_label("OK").click();
    h.run_steps(3);
}

#[test]
fn text_becomes_shape_and_path() {
    use pixelflop::more::Extra as E;
    let mut h = app(Theme::Dark);
    blank(&mut h, 600, 200);
    let spec = TextSpec { text: "große Oboe & Bäder".into(), size: 60.0, matrix: [1.0, 0.0, 0.0, 1.0, 20.0, 110.0], ..Default::default() };
    h.state_mut().edit("Text", |d, _| {
        d.insert_above_active(Layer::text("Titel", spec));
        true
    });
    x(&mut h, E::Upper);
    let text = |h: &H| match &h.state().d().unwrap().doc.active_layer().unwrap().kind {
        LayerKind::Text(s) => s.text.clone(),
        _ => String::new(),
    };
    assert_eq!(text(&h), "GROSSE OBOE & BÄDER");
    x(&mut h, E::Title);
    assert_eq!(text(&h), "Grosse Oboe & Bäder");
    x(&mut h, E::TextPath);
    assert!(h.state().d().unwrap().path_work.len() > 15);
    let flat = |h: &H| {
        let d = h.state().d().unwrap();
        d.comp.flatten(&d.doc)
    };
    let a = flat(&h);
    x(&mut h, E::TextShape);
    assert!(matches!(h.state().d().unwrap().doc.active_layer().unwrap().kind, LayerKind::Shape(_)));
    let b = flat(&h);
    let off = a.data.iter().zip(&b.data).filter(|(a, b)| a.abs_diff(**b) > 40).count();
    assert!(off < 60, "{off} Pixel weichen ab");
    shot(&mut h, "text-form");
}

#[test]
fn subject_is_found() {
    let mut h = app(Theme::Dark);
    let mut p = PixelBuf::filled(300, 200, [90, 140, 200, 255]);
    for y in 50..150 {
        for x in 100..200 {
            if (x - 150i32).pow(2) + (y - 100i32).pow(2) < 45 * 45 {
                p.set(x, y, [200, 120, 40, 255]);
            }
        }
    }
    h.state_mut().add_doc(Document::from_layers(300, 200, 72.0, vec![Layer::raster("Foto", p, 0, 0)]), "Foto".into(), None, "Neu");
    h.run_steps(3);
    x(&mut h, pixelflop::more::Extra::Subject);
    let s = h.state().d().unwrap().doc.selection.clone().unwrap();
    assert_eq!((s.get(150, 100), s.get(20, 20)), (255, 0));
}

#[test]
fn own_designs_change_colors_font_and_shape() {
    use pixelflop::design::Look;
    let mut h = app(Theme::Dark);
    h.state_mut().add_doc(scene(), "Blaue Stunde".into(), None, "Öffnen");
    settle(&mut h);
    h.state_mut().run(Cmd::Prefs);
    h.run_steps(3);
    shot(&mut h, "einstellungen-allgemein");
    h.state_mut().open_prefs(pixelflop::prefs::Page::Power);
    h.run_steps(3);
    h.get_by_label("Protokoll gespeicherter Bilder nach dem Schließen behalten");
    shot(&mut h, "einstellungen-speicher");
    h.state_mut().open_prefs(pixelflop::prefs::Page::General);
    h.run_steps(3);
    h.get_by_label("Design").click();
    h.run_steps(3);
    shot(&mut h, "einstellungen-design");
    let font = pixelflop_core::text::readable_families().iter().find(|f| *f == "Georgia" || *f == "DejaVu Serif").cloned().unwrap_or_default();
    let look = Look { accent: Some([0xf0, 0x70, 0x3c]), base: Some([0xf6, 0xef, 0xe2]), canvas: Some([0xe4, 0xd9, 0xc4]), radius: Some(14), density: Some(1.18), font, font_size: 1.1, still: true, ..Default::default() };
    h.state_mut().set.look = look.clone();
    pixelflop::theme::fonts(&h.ctx, &look);
    h.run_steps(4);
    assert_eq!(pixelflop::theme::tk().accent, Color32::from_rgb(0xf0, 0x70, 0x3c));
    shot(&mut h, "design-eigen");
    // Hell und dunkel folgen dem System, die Wahl eines Themes beendet das.
    h.state_mut().run(Cmd::FollowSystem);
    h.input_mut().system_theme = Some(eframe::egui::Theme::Light);
    h.run_steps(3);
    assert_eq!(h.state().set.theme, Theme::Light);
    h.state_mut().run(Cmd::SetTheme(Theme::Modern));
    h.run_steps(2);
    assert_eq!((h.state().set.theme, h.state().set.follow_system), (Theme::Modern, false));
}

#[test]
fn simple_view_shows_only_the_essentials() {
    use pixelflop::more::Extra;
    let mut h = app(Theme::Dark);
    h.state_mut().add_doc(scene(), "Blaue Stunde.pfp".into(), None, "Öffnen");
    settle(&mut h);
    h.state_mut().set_tool(Tool::Pen);
    h.run_steps(2);
    assert!(h.query_by_label("Kanäle").is_some());
    h.state_mut().run(Cmd::X(Extra::Simple));
    h.run_steps(3);
    assert_eq!(h.state().tool, Tool::Brush);
    assert!(h.query_by_label("Kanäle").is_none() && h.query_by_label("Korrekturen").is_none() && h.query_by_label("Ebenen").is_some());
    shot(&mut h, "einfach");
    // Kürzel verborgener Befehle und Werkzeuge ruhen, die übrigen gehen weiter.
    let key = |h: &mut H, key: Key, modifiers: Modifiers| {
        h.event(Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers });
        h.run_steps(2);
    };
    key(&mut h, Key::L, Modifiers::COMMAND);
    assert!(h.state().dialog.is_none());
    key(&mut h, Key::P, Modifiers::NONE);
    assert_eq!(h.state().tool, Tool::Brush);
    key(&mut h, Key::A, Modifiers::COMMAND);
    assert!(h.state().d().unwrap().doc.selection.is_some());
    h.get_by_label("Filter").click();
    h.run_steps(3);
    shot(&mut h, "einfach-menu");
    assert!(h.query_by_label_contains("Mosaikeffekt").is_some() && h.query_by_label_contains("Kunstfilter").is_none());
    key(&mut h, Key::Escape, Modifiers::NONE);
    h.state_mut().run(Cmd::X(Extra::Expert));
    h.run_steps(3);
    assert!(h.query_by_label("Kanäle").is_some());
}

#[test]
fn assistant_window_and_its_settings() {
    use pixelflop::more::Extra;
    let mut h = app(Theme::Dark);
    h.state_mut().add_doc(scene(), "Blaue Stunde.pfp".into(), None, "Öffnen");
    settle(&mut h);
    h.state_mut().run(Cmd::X(Extra::Assistant));
    h.run_steps(3);
    let waited = |h: &mut H| {
        let start = std::time::Instant::now();
        while h.state().help.busy() && start.elapsed().as_secs() < 60 {
            h.step();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(!h.state().help.busy());
    };
    for c in ["/add_shape shape=star rect=[1100,120,260,260] fill=#ffd23f", "/gaussian Radius=2", "/view_image max_size=300", "Mach das Foto wärmer"] {
        h.state_mut().assist_send(c);
        waited(&mut h);
    }
    let n = h.state().d().unwrap().doc.layers.len();
    let bad: Vec<&str> = h.state().help.lines.iter().filter_map(|l| if let pixelflop::assist::Line::Error(e) = l { Some(e.as_str()) } else { None }).collect();
    // Der Filter passt nicht auf eine Form, und für die Frage fehlt hier ein Modell.
    assert_eq!((n, bad.len()), (3, 2), "{bad:?}");
    let n = steps(&h);
    // Das Eingabefeld nimmt Text und die Eingabetaste an.
    h.get_by_label("Nachricht").focus();
    h.run_steps(2);
    h.get_by_label("Nachricht").type_text("/NewLayer");
    h.run_steps(2);
    h.event(Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE });
    h.run_steps(2);
    waited(&mut h);
    assert_eq!(steps(&h), n + 1);
    shot(&mut h, "assistent");
    h.state_mut().run(Cmd::X(Extra::Scripts));
    h.run_steps(3);
    h.get_by_label("Ausführen").click();
    h.run_steps(2);
    waited(&mut h);
    shot(&mut h, "skripte");
    h.state_mut().set.ai.provider = pixelflop::ai::Provider::Claude;
    h.state_mut().set.ai.painter = pixelflop::ai::Provider::OpenRouter;
    h.state_mut().open_prefs(pixelflop::prefs::Page::Ai);
    h.run_steps(3);
    shot(&mut h, "einstellungen-ki");
    h.state_mut().set.ai.net_port = 20_000 + (std::process::id() % 20_000) as u16;
    h.get_by_label("Zugang über das Netzwerk (MCP über HTTP)").scroll_to_me();
    h.run_steps(4);
    h.get_by_label("Zugang über das Netzwerk (MCP über HTTP)").click();
    h.run_steps(4);
    assert!(h.state().net.is_some(), "{:?}", h.state().net_error);
    h.get_by_label("Eintrag mit Schlüssel kopieren").scroll_to_me();
    h.run_steps(4);
    h.get_by_label("Eintrag mit Schlüssel kopieren").click();
    h.run_steps(3);
    shot(&mut h, "einstellungen-netz");
    h.get_by_label("Zugang über das Netzwerk (MCP über HTTP)").click();
    h.run_steps(3);
    assert!(h.state().net.is_none());
    h.state_mut().dialog = None;
    h.state_mut().run(Cmd::SelAll);
    h.state_mut().run(Cmd::X(Extra::MakeFill));
    h.run_steps(3);
    shot(&mut h, "erzeugen");
}

// ---- Fotos und Auswahl aus 0.2.3 ----

fn live(h: &mut H) {
    settle(h);
    for _ in 0..400 {
        h.step();
        let busy = matches!(&h.state().dialog, Some(pixelflop::dialogs::Dialog::Live(l)) if l.busy());
        if !busy {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    h.run_steps(3);
}
fn ok(h: &mut H, name: &str) {
    h.get_by_label(name).click();
    h.run_steps(3);
    settle(h);
}
fn flat(h: &H) -> PixelBuf {
    let d = h.state().d().unwrap();
    d.comp.flatten(&d.doc)
}
fn diff(a: &PixelBuf, b: &PixelBuf) -> f64 {
    assert_eq!((a.w, a.h), (b.w, b.h));
    a.data.iter().zip(&b.data).map(|(a, b)| a.abs_diff(*b) as f64).sum::<f64>() / a.data.len() as f64
}

#[test]
fn raw_file_opens_in_the_develop_dialog() {
    use pixelflop::dialogs::{Dialog, Op};
    let mut h = app(Theme::Dark);
    let dir = std::env::temp_dir().join(format!("pixelflop-raw-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("IMG_1.dng");
    let pic = scene();
    let pic = pixelflop_core::compose::Compositor::default().flatten(&pic);
    let lin = |v: u8| (v as f32 / 255.0).powf(2.2) * 0.6;
    std::fs::write(&f, dng::dng(800, 500, 1, |x, y| { let c = pic.get(x as i32 * 2, y as i32 * 2); [lin(c[0]), lin(c[1]), lin(c[2])] })).unwrap();
    h.state_mut().open_path(f);
    settle(&mut h);
    live(&mut h);
    assert!(matches!(&h.state().dialog, Some(Dialog::Live(l)) if matches!(&l.op, Op::Develop { raw, .. } if raw.0.is_some())));
    shot(&mut h, "foto-entwickeln");
    let before = flat(&h);
    if let Some(Dialog::Live(l)) = &mut h.state_mut().dialog {
        if let Op::Develop { v, .. } = &mut l.op {
            v[2] += 1.0;
        }
        l.touch();
    }
    live(&mut h);
    ok(&mut h, "Anwenden");
    let d = h.state().d().unwrap();
    assert_eq!((d.doc.depth, steps(&h)), (16, 2));
    let after = flat(&h);
    let mean = |p: &PixelBuf| p.data.iter().map(|v| *v as f64).sum::<f64>() / p.data.len() as f64;
    assert!(mean(&after) > mean(&before) + 10.0, "{} {}", mean(&before), mean(&after));
    // Beim nächsten Mal stehen dieselben Werte wieder da.
    let was = h.state().d().unwrap().raw.as_ref().unwrap().values.clone();
    x(&mut h, pixelflop::more::Extra::Develop);
    assert!(matches!(&h.state().dialog, Some(Dialog::Live(l)) if matches!(&l.op, Op::Develop { v, .. } if *v == was)));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn gallery_carve_and_calculations() {
    use pixelflop::dialogs::{Dialog, Op};
    use pixelflop::more::Extra;
    let mut h = app(Theme::Dark);
    photo(&mut h);
    on_background(&mut h);
    let before = flat(&h);
    x(&mut h, Extra::Gallery);
    if let Some(Dialog::Live(l)) = &mut h.state_mut().dialog {
        if let Op::Gallery(s) = &mut l.op {
            s.push(pixelflop::photo::Stage { id: "gaussian".into(), v: vec![3.0], on: true });
        }
        l.touch();
    }
    live(&mut h);
    shot(&mut h, "foto-galerie");
    ok(&mut h, "Anwenden");
    assert!(steps(&h) == 2 && diff(&flat(&h), &before) > 0.05, "{} {}", steps(&h), diff(&flat(&h), &before));
    x(&mut h, Extra::Develop);
    live(&mut h);
    shot(&mut h, "foto-entwickeln-ebene");
    h.key_press(Key::Escape);
    h.run_steps(3);
    x(&mut h, Extra::ApplyImage);
    live(&mut h);
    shot(&mut h, "foto-bildberechnungen");
    ok(&mut h, "Anwenden");
    assert_eq!(steps(&h), 3);
    x(&mut h, Extra::Calculations);
    shot(&mut h, "foto-kanalberechnungen");
    ok(&mut h, "OK");
    assert_eq!(h.state().d().unwrap().doc.channels.len(), 1);
    x(&mut h, Extra::Carve);
    if let Some(Dialog::Live(l)) = &mut h.state_mut().dialog {
        if let Op::Carve(c) = &mut l.op {
            c.w = 80.0;
        }
        l.touch();
    }
    live(&mut h);
    shot(&mut h, "foto-skalieren");
    ok(&mut h, "Anwenden");
    let d = &h.state().d().unwrap().doc;
    assert_eq!((d.width, d.height), (1280, 1000));
}

#[test]
fn puppet_perspective_warp_and_vanishing_point() {
    use pixelflop::more::Extra;
    let mut h = app(Theme::Dark);
    photo(&mut h);
    on_background(&mut h);
    let start = flat(&h);
    x(&mut h, Extra::Puppet);
    click(&mut h, [200.0, 800.0]);
    click(&mut h, [1400.0, 800.0]);
    drag(&mut h, &[[800.0, 500.0], [820.0, 420.0], [840.0, 340.0]], Modifiers::NONE);
    shot(&mut h, "foto-formgitter");
    assert!(h.state_mut().canvas_key(Key::Enter, Modifiers::NONE));
    h.run_steps(2);
    assert!(steps(&h) == 2 && diff(&flat(&h), &start) > 1.0);
    h.state_mut().run(Cmd::Undo);
    h.run_steps(2);
    on_background(&mut h);
    x(&mut h, Extra::PerspWarp);
    h.get_by_label("Fläche anbauen").click();
    h.run_steps(2);
    shot(&mut h, "foto-flaechen");
    h.state_mut().cancel_warp();
    h.run_steps(2);
    assert!(diff(&flat(&h), &start) == 0.0);
    // Neue Ebene mit Muster in Perspektive legen
    h.state_mut().run(Cmd::NewLayer);
    let mut p = PixelBuf::filled(400, 200, [250, 210, 60, 255]);
    (0..200).for_each(|y| (0..400).for_each(|x| if (x / 40 + y / 40) % 2 == 0 { p.set(x, y, [30, 60, 120, 255]) }));
    h.state_mut().edit("Muster", |d, _| {
        d.active_mut().unwrap().pixels = std::sync::Arc::new(p);
        true
    });
    x(&mut h, Extra::Vanish);
    drag(&mut h, &[[1280.0, 250.0], [1280.0, 330.0], [1280.0, 400.0]], Modifiers::NONE);
    drag(&mut h, &[[800.0, 500.0], [700.0, 520.0]], Modifiers::NONE);
    shot(&mut h, "foto-fluchtpunkt");
    h.get_by_label("Übernehmen").click();
    h.run_steps(3);
    assert!(h.state().warp.is_none() && h.state().d().unwrap().plane.is_some());
    // Der Stempel folgt danach der Fläche.
    h.state_mut().opt.in_plane = true;
    tool(&mut h, Tool::Stamp);
    h.state_mut().clone_from = Some([600.0, 520.0]);
    let n = steps(&h);
    let was = flat(&h);
    drag(&mut h, &[[1150.0, 520.0], [1200.0, 530.0]], Modifiers::NONE);
    shot(&mut h, "foto-stempel");
    assert!(steps(&h) == n + 1 && diff(&flat(&h), &was) > 0.0);
}

#[test]
fn layers_are_aligned_and_blended() {
    use pixelflop::more::Extra;
    let mut h = app(Theme::Dark);
    let all = pixelflop_core::compose::Compositor::default().flatten(&scene());
    let cut = |x: i32, y: i32| all.crop(pixelflop_core::buffer::IRect::from_size(x, y, 900, 800));
    let d = Document::from_layers(900, 800, 72.0, vec![Layer::raster("Links", cut(100, 100), 0, 0), Layer::raster("Rechts", cut(500, 140), 0, 0)]);
    h.state_mut().add_doc(d, "Reihe".into(), None, "Neu");
    h.run_steps(3);
    x(&mut h, Extra::AutoAlign);
    assert!(h.state().dialog.is_none());
    let ids: Vec<_> = h.state().d().unwrap().doc.layers.iter().map(|l| l.id).collect();
    h.state_mut().dm().unwrap().doc.selected = ids;
    x(&mut h, Extra::AutoAlign);
    shot(&mut h, "foto-ausrichten");
    ok(&mut h, "OK");
    let l = &h.state().d().unwrap().doc.layers[1];
    assert!((l.x - 400).abs() <= 2 && (l.y - 40).abs() <= 2, "{} {}", l.x, l.y);
    let ids: Vec<_> = h.state().d().unwrap().doc.layers.iter().map(|l| l.id).collect();
    h.state_mut().dm().unwrap().doc.selected = ids;
    x(&mut h, Extra::AutoBlend);
    ok(&mut h, "OK");
    let d = &h.state().d().unwrap().doc;
    assert!(d.layers.len() == 3 && !d.layers[0].visible && d.layers[2].visible && d.layers[2].pixels.w > 1250);
    // Dasselbe aus Dateien
    let dir = std::env::temp_dir().join(format!("pixelflop-pano-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut files = vec![];
    for (i, x) in [100, 500].iter().enumerate() {
        let f = dir.join(format!("p{i}.pfp"));
        let d = Document::from_layers(900, 800, 72.0, vec![Layer::raster("B", cut(*x, 100), 0, 0)]);
        std::fs::write(&f, pixelflop_core::io::project::encode(&d).unwrap()).unwrap();
        files.push(f);
    }
    h.state_mut().combine_files(files.clone(), pixelflop::photo::PhotoAsk::Panorama { crop: true });
    settle(&mut h);
    assert!(h.state().docs.len() == 2 && h.state().d().unwrap().doc.width > 1250);
    shot(&mut h, "foto-panorama");
    h.state_mut().combine_files(vec![files[0].clone(), files[0].clone()], pixelflop::photo::PhotoAsk::Hdr { align: false, ghosts: true });
    settle(&mut h);
    assert_eq!((h.state().docs.len(), h.state().d().unwrap().doc.depth), (3, 32));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn adjustment_brush_paints_its_mask() {
    let mut h = app(Theme::Dark);
    photo(&mut h);
    on_background(&mut h);
    let was = px(&h, 600, 900);
    tool(&mut h, Tool::Correct);
    drag(&mut h, &[[500.0, 900.0], [600.0, 900.0], [900.0, 900.0]], Modifiers::NONE);
    shot(&mut h, "foto-korrekturpinsel");
    let d = &h.state().d().unwrap().doc;
    assert!(d.layers.len() == 4 && matches!(d.active_layer().unwrap().kind, LayerKind::Adjustment(_)));
    let light = px(&h, 600, 900);
    assert!(light[2] > was[2] + 8, "{was:?} {light:?}");
    // Ein zweiter Strich bleibt auf derselben Ebene, Alt nimmt weg.
    drag(&mut h, &[[500.0, 900.0], [600.0, 900.0], [900.0, 900.0]], Modifiers::ALT);
    assert_eq!(h.state().d().unwrap().doc.layers.len(), 4);
    assert!(px(&h, 600, 900)[2] < light[2]);
    h.state_mut().opt.correct = 6;
    drag(&mut h, &[[500.0, 200.0], [600.0, 200.0]], Modifiers::NONE);
    assert_eq!(h.state().d().unwrap().doc.layers.len(), 5);
}

#[test]
fn selection_brush_paints_a_selection() {
    let mut h = app(Theme::Dark);
    photo(&mut h);
    let n = steps(&h);
    let was = px(&h, 600, 600);
    tool(&mut h, Tool::SelectBrush);
    h.state_mut().opt.brush_mut(Tool::SelectBrush).size = 200.0;
    let sel = |h: &H, x: i32| h.state().d().unwrap().doc.selection.as_ref().map_or(0, |s| s.get(x, 600));
    drag(&mut h, &[[500.0, 600.0], [700.0, 560.0], [900.0, 600.0]], Modifiers::NONE);
    drag(&mut h, &[[1100.0, 600.0], [1101.0, 600.0]], Modifiers::NONE);
    shot(&mut h, "auswahlpinsel");
    assert_eq!((sel(&h, 600), sel(&h, 1100), sel(&h, 200)), (255, 255, 0));
    // Die Fläche ist nur Anzeige, der Rand ist weich.
    assert_eq!(px(&h, 600, 600), was);
    let s = h.state().d().unwrap().doc.selection.clone().unwrap();
    assert!((300..500).any(|x| (20..235).contains(&s.get(x, 600))));
    assert_eq!(steps(&h), n + 2);
    drag(&mut h, &[[1100.0, 600.0], [1101.0, 600.0]], Modifiers::ALT);
    assert_eq!((sel(&h, 600), sel(&h, 1100)), (255, 0));
    // Ist alles wieder weg, bleibt keine leere Auswahl zurück.
    h.state_mut().opt.brush_mut(Tool::SelectBrush).size = 900.0;
    drag(&mut h, &[[400.0, 600.0], [700.0, 600.0], [1000.0, 600.0]], Modifiers::ALT);
    assert!(h.state().d().unwrap().doc.selection.is_none());
    h.state_mut().run(Cmd::Undo);
    h.run_steps(2);
    assert_eq!(sel(&h, 600), 255);
}

#[test]
fn curve_pen_rounds_by_itself() {
    let mut h = app(Theme::Dark);
    blank(&mut h, 800, 600);
    tool(&mut h, Tool::PenCurve);
    for p in [[200.0, 300.0], [400.0, 100.0], [600.0, 300.0]] {
        click(&mut h, p);
    }
    let last = |h: &H| h.state().d().unwrap().path_work.last().unwrap().clone();
    let on = scr(&h, [400.0, 480.0]);
    h.event(Event::PointerMoved(on));
    h.run_steps(2);
    shot(&mut h, "kurvenstift");
    assert!(last(&h).anchors[1].hout[0] > 450.0 && (last(&h).anchors[1].hout[1] - 100.0).abs() < 1.0);
    click(&mut h, [400.0, 500.0]);
    click(&mut h, [200.0, 300.0]);
    // Vier Punkte auf einem Kreis ergeben ihn auch.
    let s = last(&h);
    assert!(s.closed && s.anchors.len() == 4 && !h.state().d().unwrap().pen_open);
    let e = 200.0 * std::f32::consts::FRAC_1_SQRT_2;
    let (_, d) = s.nearest([400.0 + e, 300.0 - e]).unwrap();
    assert!(d < 1.0, "{d}");
    // Ein Punkt auf der Linie kommt dazu, Ziehen verschiebt ihn, Alt macht eine Ecke.
    drag(&mut h, &[[400.0 + e, 300.0 - e], [580.0, 120.0]], Modifiers::NONE);
    let s = last(&h);
    assert!(s.anchors.len() == 5 && (s.anchors[2].p[0] - 580.0).abs() < 1.5, "{s:?}");
    drag(&mut h, &[[580.0, 120.0]], Modifiers::ALT);
    let a = last(&h).anchors[2];
    assert!(a.hin == a.p && a.hout == a.p);
    shot(&mut h, "kurvenstift-ecke");
    h.key_press(Key::Backspace);
    h.run_steps(2);
    assert_eq!(last(&h).anchors.len(), 4);
}

#[test]
fn eyedropper_has_a_loupe_and_local_layers_have_sliders() {
    let mut h = app(Theme::Dark);
    photo(&mut h);
    on_background(&mut h);
    tool(&mut h, Tool::Eyedropper);
    let q = scr(&h, [1080.0, 595.0]);
    h.event(Event::PointerMoved(q));
    h.run_steps(2);
    shot(&mut h, "pipette-lupe");
    let was = px(&h, 600, 700);
    for i in 16..20 {
        h.state_mut().run(Cmd::AdjLayer(i));
        h.run_steps(4);
        assert!(matches!(h.state().d().unwrap().doc.active_layer().unwrap().kind, LayerKind::Adjustment(_)));
        shot(&mut h, &format!("lokal-{i}"));
    }
    let l = h.state().d().unwrap().doc.active_layer().unwrap().clone();
    let LayerKind::Adjustment(a) = &l.kind else { panic!() };
    assert!(pixelflop_core::near::is_local(a));
    // Körnung wirkt von Anfang an.
    assert!((0..20).any(|i| px(&h, 600 + i, 700) != was));
}

#[test]
fn sky_focus_hair_and_scans() {
    use pixelflop::more::Extra;
    let mut h = app(Theme::Dark);
    photo(&mut h);
    for e in [Extra::Sky, Extra::Hair] {
        x(&mut h, e);
        settle(&mut h);
        assert!(h.state().d().unwrap().doc.selection.is_some(), "{e:?}");
        shot(&mut h, &format!("foto-{e:?}"));
    }
    let mut p = PixelBuf::filled(900, 600, [250, 250, 248, 255]);
    let mut put = |x0: i32, y0: i32, w: i32, he: i32| {
        for y in 0..he {
            for x in 0..w {
                let v = pixelflop_core::filters::rnd(x / 9, y / 9, 5);
                p.set(x0 + x, y0 + y, [(40.0 + v * 150.0) as u8, 90, (150.0 - v * 90.0) as u8, 255]);
            }
        }
    };
    put(60, 70, 330, 240);
    put(500, 260, 300, 260);
    h.state_mut().add_doc(Document::from_layers(900, 600, 72.0, vec![Layer::raster("Scan", p, 0, 0)]), "Scan".into(), None, "Neu");
    h.run_steps(3);
    x(&mut h, Extra::SplitScans);
    settle(&mut h);
    assert_eq!(h.state().docs.len(), 4);
    let w = h.state().docs[2].doc.width;
    assert!((w as i32 - 330).abs() < 12, "{w}");
}

fn text_of(h: &H) -> TextSpec {
    match &h.state().d().unwrap().doc.active_layer().unwrap().kind {
        LayerKind::Text(s) => s.clone(),
        k => panic!("{k:?}"),
    }
}

#[test]
fn text_runs_along_paths_and_into_shapes() {
    use pixelflop::more::Extra;
    use pixelflop_core::text::Flow;
    let mut h = app(Theme::Dark);
    blank(&mut h, 900, 600);
    // Form aufziehen, dann Text hinein
    h.state_mut().set_tool(Tool::ShapeEllipse);
    h.state_mut().fg = [225, 235, 255, 255];
    drag(&mut h, &[[480.0, 100.0], [600.0, 300.0], [860.0, 480.0]], Modifiers::NONE);
    h.state_mut().fg = [30, 40, 90, 255];
    h.state_mut().run(Cmd::X(Extra::InShape));
    h.run_steps(4);
    assert!(h.state().text.is_some());
    h.event(Event::Text("Text füllt jede Form. Er bricht so um, dass jede Zeile genau in die Breite passt, die gerade frei ist. Oben schmal, in der Mitte breit.".into()));
    h.run_steps(3);
    let s = text_of(&h);
    assert!(matches!(s.flow, Some(Flow::In { .. })) && s.text.starts_with("Text füllt"));
    h.state_mut().end_text();
    h.run_steps(2);
    // Ein Klick mit dem Textwerkzeug auf den Arbeitspfad
    h.state_mut().set_tool(Tool::Pen);
    drag(&mut h, &[[60.0, 400.0], [140.0, 240.0]], Modifiers::NONE);
    drag(&mut h, &[[400.0, 400.0], [480.0, 560.0]], Modifiers::NONE);
    h.state_mut().set_tool(Tool::Text);
    let d = h.state().d().unwrap();
    let on = pixelflop_core::text::nearest(&d.path_work, [70.0, 380.0]).unwrap();
    assert!(on.0 < 10.0, "{}", on.0);
    click(&mut h, [62.0, 397.0]);
    h.run_steps(3);
    h.event(Event::Text("Schrift folgt der Kurve".into()));
    h.run_steps(3);
    assert!(matches!(text_of(&h).flow, Some(Flow::On { at, .. }) if at < 0.05));
    shot(&mut h, "text-pfad");
    // Feinheiten aufklappen und einen Wert ändern
    h.get_by_label("Zeichen").scroll_to_me();
    h.run_steps(10);
    h.get_by_label("Zeichen").click();
    h.run_steps(20);
    h.get_by_label("x₂").scroll_to_me();
    h.run_steps(10);
    h.get_by_label("x²").click();
    h.run_steps(3);
    assert_eq!(text_of(&h).fine.script, 1);
    shot(&mut h, "text-zeichen");
    h.state_mut().end_text();
    h.state_mut().run(Cmd::X(Extra::Unflow));
    h.run_steps(2);
    assert!(text_of(&h).flow.is_none());
    h.state_mut().run(Cmd::X(Extra::ToBox));
    assert!(text_of(&h).box_width.is_some());
    h.state_mut().run(Cmd::X(Extra::ToPoint));
    assert!(text_of(&h).box_width.is_none());
}

#[test]
fn styles_glyphs_and_search_change_text() {
    use pixelflop::more::Extra;
    let mut h = app(Theme::Dark);
    blank(&mut h, 900, 600);
    let id = h.state_mut().dm().unwrap().doc.insert_above_active(Layer::text("A", TextSpec { text: "Haus und Garten\nHausboot".into(), size: 60.0, matrix: [1.0, 0.0, 0.0, 1.0, 60.0, 120.0], ..Default::default() }));
    h.state_mut().dm().unwrap().commit("Text");
    h.state_mut().run(Cmd::X(Extra::Styles));
    h.run_steps(3);
    h.get_by_label("Neues Zeichenformat aus dem Text").click();
    h.run_steps(3);
    assert_eq!(text_of(&h).fine.style.as_deref(), Some("Zeichenformat 1"));
    // Text ändern, Format nachziehen: Ein zweiter Text mit dem Format folgt.
    let mut two = text_of(&h);
    (two.text, two.matrix[5]) = ("Zweiter".into(), 400.0);
    h.state_mut().dm().unwrap().doc.insert_above_active(Layer::text("B", two));
    h.state_mut().dm().unwrap().commit("Text");
    h.key_press(Key::Enter);
    h.run_steps(3);
    let mut s = text_of(&h);
    s.color = [220, 40, 40, 255];
    s.fine.shift = 20.0;
    h.state_mut().set_text_spec(s);
    h.run_steps(3);
    shot(&mut h, "text-formate");
    h.get_by_label("Format an den Text anpassen").click();
    h.run_steps(3);
    let d = &h.state().d().unwrap().doc;
    assert!(matches!(&d.layer(id).unwrap().kind, LayerKind::Text(s) if s.color == [220, 40, 40, 255] && s.fine.shift == 20.0));

    // Suchen, einzeln und alles ersetzen
    h.state_mut().run(Cmd::X(Extra::FindText));
    h.run_steps(3);
    let f = h.get_by(|n| n.placeholder() == Some("Suchen nach"));
    f.click();
    h.run_steps(2);
    h.event(Event::Text("Haus".into()));
    h.run_steps(2);
    h.get_by(|n| n.placeholder() == Some("Ersetzen durch")).click();
    h.run_steps(2);
    h.event(Event::Text("Heim".into()));
    h.run_steps(2);
    h.get_by_label("Weitersuchen").click();
    h.run_steps(4);
    assert_eq!((h.state().text, h.state().text_sel), (Some(id), Some((0, 4))));
    shot(&mut h, "text-suchen");
    h.get_by_label("Ersetzen").click();
    h.run_steps(4);
    assert_eq!(text_of(&h).text, "Heim und Garten\nHausboot");
    h.get_by_label("Alle ersetzen").click();
    h.run_steps(4);
    assert!(matches!(&h.state().d().unwrap().doc.layer(id).unwrap().kind, LayerKind::Text(s) if s.text == "Heim und Garten\nHeimboot"));

    // Glyphe an der Schreibmarke
    h.state_mut().dm().unwrap().select_layer(id);
    h.state_mut().run(Cmd::X(Extra::Glyphs));
    h.run_steps(4);
    shot(&mut h, "text-glyphen");
    h.get_by_label("&").click();
    h.run_steps(3);
    assert!(text_of(&h).text.ends_with('&'));
    h.state_mut().run(Cmd::X(Extra::Spelling));
    h.run_steps(20);
    settle(&mut h);
    shot(&mut h, "text-rechtschreibung");
}
#[test]
fn own_shapes_and_missing_fonts() {
    use pixelflop::more::Extra;
    let mut h = app(Theme::Light);
    blank(&mut h, 600, 400);
    h.state_mut().show_pane(Pane::Shapes);
    h.run_steps(3);
    h.get_by_label("Zahnrad").scroll_to_me();
    h.run_steps(10);
    h.get_by_label("Zahnrad").click();
    h.run_steps(2);
    assert_eq!(h.state().tool, Tool::ShapeOwn);
    drag(&mut h, &[[50.0, 50.0], [200.0, 150.0], [250.0, 210.0]], Modifiers::SHIFT);
    let r = h.state().d().unwrap().doc.active_layer().unwrap().rect();
    assert!((r.w() - r.h()).abs() < 5 && r.w() > 150, "{r:?}");
    let n = h.state().lib.shapes.len();
    h.state_mut().run(Cmd::X(Extra::KeepShape));
    h.run_steps(3);
    h.get_by_label("OK").click();
    h.run_steps(3);
    assert_eq!(h.state().lib.shapes.len(), n + 1);
    // Auswahl wird Form
    h.state_mut().set_tool(Tool::MarqueeRect);
    drag(&mut h, &[[300.0, 100.0], [420.0, 200.0]], Modifiers::NONE);
    h.state_mut().run(Cmd::X(Extra::SelShape));
    let l = h.state().d().unwrap().doc.active_layer().unwrap();
    assert!(matches!(l.kind, LayerKind::Shape(_)) && (l.content_bounds().w() - 120).abs() <= 1);
    for x in [Extra::CopyCss, Extra::CopySvg] {
        h.state_mut().run(Cmd::X(x));
    }
    shot(&mut h, "formen");
    // Datei mit fremder Schrift
    let p = std::env::temp_dir().join(format!("pixelflop-schrift-{}.pfp", std::process::id()));
    let mut d = Document::new(300, 200, 72.0, Some([255; 4]), "H");
    d.insert_above_active(Layer::text("T", TextSpec { text: "Fremd".into(), family: "Gibt es nicht".into(), matrix: [1.0, 0.0, 0.0, 1.0, 20.0, 90.0], ..Default::default() }));
    std::fs::write(&p, pixelflop_core::io::project::encode(&d).unwrap()).unwrap();
    h.state_mut().open_path(p.clone());
    settle(&mut h);
    assert!(h.state().dialog.is_some());
    shot(&mut h, "schriften");
    h.get_by_label("Ersetzen").click();
    h.run_steps(3);
    assert_eq!(text_of(&h).family, pixelflop_core::text::default_family());
    let _ = std::fs::remove_file(p);
}

#[test]
fn spelling_finds_and_corrects_words() {
    use pixelflop::more::Extra;
    let mut h = app(Theme::Dark);
    let dir = pixelflop::settings::dirs().unwrap().data.join("dictionaries");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("de_Test.aff"), "SET UTF-8\nTRY esianrtolcdugmphbyfvkwzäöü\n").unwrap();
    std::fs::write(dir.join("de_Test.dic"), "3\nHaus\nund\nGarten\n").unwrap();
    blank(&mut h, 900, 600);
    h.state_mut().set.dictionary = "de_Test".into();
    h.state_mut().dm().unwrap().doc.insert_above_active(Layer::text("A", TextSpec { text: "Huas und Garten Pixelo".into(), size: 60.0, matrix: [1.0, 0.0, 0.0, 1.0, 60.0, 120.0], ..Default::default() }));
    h.state_mut().dm().unwrap().commit("Text");
    h.state_mut().run(Cmd::X(Extra::Spelling));
    h.run_steps(3);
    settle(&mut h);
    shot(&mut h, "text-rechtschreibung");
    h.get_by_label("Wörterbuch aus dem Internet").click();
    h.run_steps(8);
    shot(&mut h, "text-woerterbuch");
    h.get_by_label("Haus").click();
    h.run_steps(4);
    assert_eq!(text_of(&h).text, "Haus und Garten Pixelo");
    h.get_by_label("Wort merken").click();
    h.run_steps(4);
    assert!(h.state().set.words.contains("Pixelo"));
    h.get_by_label("Keine Fehler gefunden.");
}

// ---- Smartobjekte, Rahmen, Paneele, Vorgaben und Anpassung ----

fn temp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("pixelflop-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}
fn png(p: &std::path::Path, w: u32, h: u32, c: [u8; 4]) {
    std::fs::write(p, pixelflop_core::io::flat::encode(&PixelBuf::filled(w, h, c), &Default::default(), &Default::default()).unwrap()).unwrap();
}
fn active(h: &H) -> Layer {
    h.state().d().unwrap().doc.active_layer().unwrap().clone()
}

#[test]
fn smart_objects_open_follow_files_and_are_packaged() {
    use pixelflop::more::Extra;
    let mut h = app(Theme::Dark);
    let dir = temp("smart");
    blank(&mut h, 400, 300);
    let file = dir.join("rot.png");
    png(&file, 100, 80, [255, 0, 0, 255]);
    h.state_mut().place_file(file.clone(), true);
    settle(&mut h);
    key(&mut h, Key::Enter, Modifiers::NONE);
    settle(&mut h);
    let id = active(&h).id;
    assert_eq!(px(&h, 200, 150), [255, 0, 0, 255]);
    h.state_mut().show_pane(Pane::Properties);
    shot(&mut h, "smart-verknuepft");
    // Die Datei ändert sich, das Bild folgt.
    png(&file, 100, 80, [0, 0, 255, 255]);
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
    std::fs::File::options().write(true).open(&file).unwrap().set_modified(later).unwrap();
    x(&mut h, Extra::LinksUpdate);
    settle(&mut h);
    assert_eq!(px(&h, 200, 150), [0, 0, 255, 255]);
    // Paket mit allen Dateien
    let out = dir.join("paket");
    std::fs::create_dir_all(&out).unwrap();
    h.state_mut().package_to(out.clone());
    settle(&mut h);
    let mut found = vec![];
    let mut todo = vec![out];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            if e.path().is_dir() { todo.push(e.path()) } else { found.push(e.file_name().into_string().unwrap()) }
        }
    }
    assert!(found.contains(&"rot.png".to_string()) && found.iter().any(|f| f.ends_with(".pfp")), "{found:?}");
    // Eingebettet lässt sich der Inhalt als eigenes Bild bearbeiten.
    x(&mut h, Extra::SmartEmbed);
    let n = h.state().docs.len();
    h.state_mut().smart_edit(id);
    settle(&mut h);
    assert_eq!(h.state().docs.len(), n + 1);
    h.state_mut().fg = [0, 255, 0, 255];
    h.state_mut().run(Cmd::SelAll);
    h.state_mut().run(Cmd::FillFg);
    settle(&mut h);
    let i = h.state().cur;
    assert_eq!(h.state_mut().smart_store(i), Some(true));
    h.state_mut().cur = h.state().docs.iter().position(|d| d.doc.layer(id).is_some()).unwrap();
    h.run_steps(3);
    assert_eq!(px(&h, 200, 150), [0, 255, 0, 255]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn stacks_remove_what_is_on_one_picture_only() {
    use pixelflop::more::Extra;
    let mut h = app(Theme::Dark);
    let dir = temp("stapel");
    let files: Vec<_> = [40u8, 90, 100].iter().map(|v| { let p = dir.join(format!("{v}.png")); png(&p, 60, 40, [*v, *v, *v, 255]); p }).collect();
    h.state_mut().load_layers(files);
    settle(&mut h);
    assert_eq!(h.state().d().unwrap().doc.selected.len(), 3);
    let i = pixelflop_core::smart::StackMode::ALL.iter().position(|m| m.name(false) == "Median").unwrap();
    x(&mut h, Extra::Stack(i + 1));
    settle(&mut h);
    assert_eq!(px(&h, 30, 20), [90, 90, 90, 255]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn frames_take_pictures() {
    use pixelflop::more::Extra;
    let mut h = app(Theme::Light);
    let dir = temp("rahmen");
    let file = dir.join("bild.png");
    png(&file, 300, 100, [255, 0, 0, 255]);
    blank(&mut h, 400, 300);
    tool(&mut h, Tool::Frame);
    drag(&mut h, &[[100.0, 100.0], [150.0, 150.0], [200.0, 200.0]], Modifiers::NONE);
    assert!(active(&h).frame);
    shot(&mut h, "rahmen-leer");
    h.state_mut().place_file(file, false);
    settle(&mut h);
    // Füllend: der ganze Rahmen ist rot, außerhalb bleibt es weiß.
    assert_eq!((px(&h, 105, 105), px(&h, 195, 195), px(&h, 90, 150), px(&h, 210, 150)), ([255, 0, 0, 255], [255, 0, 0, 255], [255; 4], [255; 4]));
    x(&mut h, Extra::FrameContain);
    settle(&mut h);
    assert_eq!((px(&h, 150, 150), px(&h, 150, 105)), ([255, 0, 0, 255], [255; 4]));
    shot(&mut h, "rahmen-bild");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn layers_are_searched() {
    let mut h = app(Theme::Dark);
    photo(&mut h);
    let all = h.state().d().unwrap().doc.all_layers().len();
    let eyes = |h: &H| h.query_all_by_label_contains("Sichtbarkeit:").count();
    let before = eyes(&h);
    h.get_by_label("Ebenen suchen und filtern").click();
    h.run_steps(3);
    h.state_mut().ui.find.as_mut().unwrap().kind = 4;
    h.run_steps(3);
    let n = h.state().d().unwrap().doc.all_layers().iter().filter(|l| matches!(l.kind, LayerKind::Text(_))).count();
    assert!(n > 0 && n < all && before >= n);
    assert_eq!(eyes(&h), n);
    shot(&mut h, "ebenen-suche");
    h.state_mut().ui.find.as_mut().unwrap().text = "gibt es nicht".into();
    h.run_steps(3);
    h.get_by_label("Keine passenden Ebenen.");
    h.get_by_label("Suche beenden").click();
    h.run_steps(3);
    assert!(h.state().ui.find.is_none());
    assert_eq!(eyes(&h), before);
}

fn point(h: &mut H, v: &[Pos2]) {
    for (i, p) in v.iter().enumerate() {
        h.event(Event::PointerMoved(*p));
        h.step();
        if i == 0 {
            h.event(Event::PointerButton { pos: *p, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
            h.step();
        }
    }
    h.event(Event::PointerButton { pos: v[v.len() - 1], button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.run_steps(4);
}

#[test]
fn panels_are_dragged_and_workspaces_kept() {
    use pixelflop::dock::Place;
    use pixelflop::more::Extra;
    let mut h = app(Theme::Dark);
    photo(&mut h);
    // Reiter „Felder“ in die Bildmitte ziehen: Das Paneel schwebt.
    let at = h.get_by_label("Felder").rect().center();
    point(&mut h, &[at, at - vec2(40.0, 0.0), pos2(500.0, 300.0), pos2(480.0, 300.0)]);
    assert!(matches!(h.state().set.panels.find(Pane::Swatches), Some((Place::Float(0), 0))), "{:?}", h.state().set.panels);
    shot(&mut h, "paneel-schwebt");
    // Von dort an den linken Rand
    let at = h.get_by_label("Felder").rect().center();
    let edge = h.state().ui.canvas.unwrap().min.x;
    point(&mut h, &[at, at - vec2(40.0, 0.0), pos2(edge + 30.0, 400.0), pos2(edge + 4.0, 400.0)]);
    assert!(matches!(h.state().set.panels.find(Pane::Swatches), Some((Place::Left(0), 0))), "{:?}", h.state().set.panels);
    shot(&mut h, "paneel-links");
    h.state_mut().save_workspace("Meiner");
    let mine = h.state().set.panels.clone();
    for i in 0..4 {
        x(&mut h, Extra::Workspace(i));
        h.run_steps(3);
        shot(&mut h, &format!("arbeitsbereich-{i}"));
    }
    assert!(h.state().set.panels.left.is_empty());
    x(&mut h, Extra::Workspace(4));
    assert_eq!(h.state().set.panels.find(Pane::Swatches), mine.find(Pane::Swatches));
    // Jedes Paneel lässt sich zeigen und schließen.
    for (i, p) in Pane::ALL.iter().enumerate() {
        h.state_mut().show_pane(*p);
        settle(&mut h);
        assert!(h.state().pane_shown(*p));
        if matches!(p, Pane::Info | Pane::CloneSource | Pane::Styles | Pane::Gradients | Pane::Patterns | Pane::ToolPresets) {
            shot(&mut h, &format!("paneel-{p:?}"));
        }
        x(&mut h, Extra::Pane(i));
        assert!(h.state().set.panels.find(*p).is_none());
    }
    x(&mut h, Extra::Workspace(0));
    assert!(h.state().pane_shown(Pane::Layers));
}

#[test]
fn presets_are_grouped_saved_and_loaded() {
    use pixelflop::library::Kind;
    use pixelflop::more::Extra;
    let mut h = app(Theme::Dark);
    let dir = temp("vorgaben");
    blank(&mut h, 300, 200);
    // Werkzeugvorgabe merkt sich Größe und Deckkraft.
    tool(&mut h, Tool::Brush);
    h.state_mut().opt.brush_mut(Tool::Brush).size = 77.0;
    let p = h.state_mut().tool_preset();
    h.state_mut().opt.brush_mut(Tool::Brush).size = 5.0;
    tool(&mut h, Tool::Move);
    h.state_mut().use_tool_preset(&p);
    assert_eq!((h.state().tool, h.state().opt.brush(Tool::Brush).size), (Tool::Brush, 77.0));
    h.state_mut().lib.tools.push(("Meine/Dick".into(), p));
    // Farbfelder als ASE hinaus und wieder herein
    h.state_mut().lib.swatches.push(("Marke/Blau".into(), [10, 20, 200]));
    let ase = dir.join("farben.ase");
    h.state_mut().export_presets(Kind::Swatches, Some("Marke"), ase.clone());
    let tools = dir.join("werkzeuge.pfset");
    h.state_mut().export_presets(Kind::Tools, None, tools.clone());
    h.state_mut().lib.swatches.clear();
    h.state_mut().lib.tools.clear();
    h.state_mut().open_path(ase);
    settle(&mut h);
    h.state_mut().open_path(tools);
    settle(&mut h);
    assert_eq!(h.state().lib.swatches.len(), 1);
    assert_eq!((h.state().lib.swatches[0].0.as_str(), h.state().lib.swatches[0].1), ("Marke/Blau", [10, 20, 200]));
    assert_eq!(h.state().lib.tools[0].0, "Meine/Dick");
    assert!(h.state().pane_shown(Pane::ToolPresets));
    // Gruppe umbenennen
    h.state_mut().preset_rename(Kind::Swatches, None, "", "Haus", "Marke");
    assert_eq!(h.state().lib.swatches[0].0, "Haus/Blau");
    // Ein Muster in eine Gruppe legen, es überlebt den Neustart als Datei.
    h.state_mut().run(Cmd::DefinePattern);
    settle(&mut h);
    let i = h.state_mut().own_patterns().len() - 1;
    h.state_mut().preset_rename(Kind::Patterns, Some(i), "Kachel", "Stoffe", "");
    assert_eq!(h.state_mut().own_patterns()[i].0, "Stoffe/Kachel");
    assert!(h.state_mut().own_patterns()[i].2.exists());
    h.state_mut().show_pane(Pane::Patterns);
    h.run_steps(4);
    h.get_by_label("Kachel").click();
    h.run_steps(3);
    // Stil auf eine Ebene
    h.state_mut().run(Cmd::DupLayer);
    h.state_mut().show_pane(Pane::Styles);
    h.run_steps(4);
    h.get_by_label("Neon").click();
    h.run_steps(3);
    assert!(active(&h).style.is_some_and(|s| s.outer_glow.on));
    // Eigener Verlauf steht auch bei den Einstellungen des Werkzeugs.
    h.state_mut().show_pane(Pane::Gradients);
    h.run_steps(3);
    h.get_by_label("Verlauf des Werkzeugs aufnehmen").click();
    h.run_steps(3);
    assert_eq!(h.state().lib.gradients.len(), 1);
    // Gesichert und wieder gelesen
    h.run_steps(3);
    let again = pixelflop::library::Library::load(&mut Settings::default());
    assert!(again.gradients.len() == 1 && again.tools[0].0 == "Meine/Dick");
    x(&mut h, Extra::Pane(0));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn info_and_clone_source_help_the_stamp() {
    let mut h = app(Theme::Dark);
    let mut p = PixelBuf::filled(400, 300, [255; 4]);
    for (x, y) in (40..60).flat_map(|y| (40..100).map(move |x| (x, y))) {
        p.set(x, y, [200, 0, 0, 255]);
    }
    h.state_mut().add_doc(Document::from_layers(400, 300, 72.0, vec![Layer::raster("Bild", p, 0, 0)]), "Test".into(), None, "Neu");
    h.run_steps(3);
    h.state_mut().show_pane(Pane::Info);
    h.event(Event::PointerMoved(scr(&h, [50.0, 50.0])));
    h.run_steps(3);
    h.get_by_label("RGB: 200  0  0");
    h.state_mut().show_pane(Pane::CloneSource);
    tool(&mut h, Tool::Stamp);
    let b = h.state_mut().opt.brush_mut(Tool::Stamp);
    (b.size, b.hardness, b.opacity) = (90.0, 1.0, 1.0);
    // Quelle ist die Mitte des liegenden Balkens, die Kopie steht hochkant.
    drag(&mut h, &[[70.0, 50.0]], Modifiers::ALT);
    h.state_mut().opt.clone_turn = 90.0;
    h.run_steps(2);
    click(&mut h, [250.0, 180.0]);
    settle(&mut h);
    let red = |h: &H, x, y| { let c = px(h, x, y); c[0] > 150 && c[1] < 60 };
    assert!(red(&h, 250, 180) && red(&h, 250, 205) && red(&h, 250, 155) && !red(&h, 275, 180), "{:?}", px(&h, 250, 205));
    shot(&mut h, "kopierquelle");
    // Jeder Platz merkt sich seine eigene Quelle.
    h.state_mut().clone_slot(1);
    assert!(h.state().clone_from.is_none() && h.state().opt.clone_turn == 0.0);
    h.state_mut().clone_slot(0);
    assert!(h.state().clone_from.is_some() && h.state().opt.clone_turn == 90.0);
}

#[test]
fn shortcuts_menus_and_toolbar_are_customized() {
    use pixelflop::more::Extra;
    let mut h = app(Theme::Dark);
    blank(&mut h, 300, 200);
    x(&mut h, Extra::Customize);
    h.run_steps(3);
    shot(&mut h, "anpassen-kuerzel");
    // Strg/Cmd+J gehört „Ebene durch Kopie“ und zieht zum Umkehren um.
    let inv = Cmd::Inverse.key();
    h.state_mut().cust.rec = Some(inv);
    h.run_steps(2);
    key(&mut h, Key::J, Modifiers::COMMAND);
    assert_eq!(Cmd::Inverse.shortcut().map(|k| k.1), Some(Key::J));
    assert_eq!(Cmd::ViaCopy.shortcut(), None);
    h.state_mut().assign("Tool.Brush", Some((Modifiers::NONE, Key::Y)));
    assert_eq!(Tool::Brush.key(), "Y");
    h.state_mut().open_prefs(pixelflop::prefs::Page::Menus);
    shot(&mut h, "anpassen-menues");
    h.state_mut().hide_command(Cmd::DupLayer, true);
    h.state_mut().open_prefs(pixelflop::prefs::Page::Toolbar);
    shot(&mut h, "anpassen-leiste");
    key(&mut h, Key::Escape, Modifiers::NONE);
    assert!(h.state().dialog.is_none());
    tool(&mut h, Tool::Move);
    key(&mut h, Key::Y, Modifiers::NONE);
    assert_eq!(h.state().tool, Tool::Brush);
    h.get_by_label("Ebene").click();
    h.run_steps(3);
    assert!(h.query_by_label_contains("Ebene duplizieren").is_none());
    key(&mut h, Key::Escape, Modifiers::NONE);
    h.state_mut().set_toolbar(Some(vec![vec![Tool::Move, Tool::Hand], vec![Tool::Brush]]));
    h.run_steps(3);
    shot(&mut h, "eigene-leiste");
    // Werkzeuge außerhalb der Leiste bleiben über ihre Taste erreichbar.
    key(&mut h, Key::T, Modifiers::NONE);
    assert_eq!(h.state().tool, Tool::Text);
}

// ---- 0.2.7 ----

use pixelflop::more::Extra;

#[test]
fn turned_and_mirrored_views_still_paint_where_you_point() {
    let mut h = app(Theme::Dark);
    h.state_mut().add_doc(scene(), "Abend".into(), None, "Neu");
    h.run_steps(3);
    x(&mut h, Extra::TurnCw);
    x(&mut h, Extra::TurnCw);
    x(&mut h, Extra::MirrorView);
    let v = h.state().d().unwrap().view.unwrap();
    assert!(v.flip && (v.angle.to_degrees() + 30.0).abs() < 0.01);
    x(&mut h, Extra::Vision(1));
    h.state_mut().set.guides = true;
    h.state_mut().dm().unwrap().doc.guides_v.push(400.0);
    h.state_mut().set_tool(Tool::Crop);
    h.run_steps(4);
    shot(&mut h, "ansicht-gedreht");
    h.state_mut().set_tool(Tool::MarqueeRect);
    x(&mut h, Extra::Vision(1));
    drag(&mut h, &[[300.0, 300.0], [420.0, 380.0], [500.0, 400.0]], Modifiers::NONE);
    let b = h.state().d().unwrap().doc.selection_bounds();
    assert!((b.x0 - 300).abs() <= 3 && (b.x1 - 500).abs() <= 3 && (b.y1 - 400).abs() <= 3, "{b:?}");
    h.state_mut().run(Cmd::Deselect);
    // Das Werkzeug dreht um die Mitte des Fensters.
    h.state_mut().set_tool(Tool::RotateView);
    drag(&mut h, &[[1200.0, 500.0], [1200.0, 900.0]], Modifiers::NONE);
    assert!((h.state().d().unwrap().view.unwrap().angle - v.angle).abs() > 0.1);
    x(&mut h, Extra::TurnReset);
    assert!(!h.state().d().unwrap().view.unwrap().turned());
}

#[test]
fn pattern_preview_wraps_strokes() {
    let mut h = app(Theme::Dark);
    blank(&mut h, 200, 120);
    h.state_mut().run(Cmd::NewLayer);
    x(&mut h, Extra::Repeat);
    h.state_mut().set_tool(Tool::Brush);
    h.state_mut().opt.brush_mut(Tool::Brush).size = 30.0;
    h.state_mut().fg = [200, 30, 40, 255];
    // Über den rechten Rand hinaus und danach ganz in der Nachbarkachel.
    drag(&mut h, &[[170.0, 60.0], [198.0, 60.0]], Modifiers::NONE);
    assert_eq!(px(&h, 5, 60), [200, 30, 40, 255]);
    let n = steps(&h);
    drag(&mut h, &[[250.0, 20.0], [260.0, 20.0]], Modifiers::NONE);
    assert_eq!(steps(&h), n + 1);
    assert_eq!(px(&h, 55, 20), [200, 30, 40, 255]);
    h.state_mut().zoom_to(0.7, None);
    shot(&mut h, "mustervorschau");
}

#[test]
fn images_side_by_side() {
    let mut h = app(Theme::Dark);
    h.state_mut().add_doc(scene(), "Abend".into(), None, "Neu");
    blank(&mut h, 400, 300);
    x(&mut h, Extra::TileColumns);
    assert_eq!(h.state().wins.len(), 2);
    // Ein Klick holt das andere Bild nach vorn, ohne zu malen.
    let r = h.state().ui.canvas.unwrap();
    let left = r.min.x > 500.0;
    let at = pos2(if left { r.min.x - 200.0 } else { r.max.x + 200.0 }, r.center().y);
    let old = h.state().d().unwrap().uid;
    for pressed in [true, false] {
        h.event(Event::PointerMoved(at));
        h.event(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
        h.step();
    }
    h.run_steps(3);
    assert_ne!(h.state().d().unwrap().uid, old);
    x(&mut h, Extra::NewWindow);
    x(&mut h, Extra::TileGrid);
    assert_eq!(h.state().wins.len(), 3);
    h.state_mut().zoom_to(2.0, None);
    h.run_steps(3);
    shot(&mut h, "fenster");
    let uid = h.state().d().unwrap().uid;
    let i = h.state().docs.iter().position(|d| d.uid != uid).unwrap();
    h.state_mut().close(i);
    h.run_steps(3);
    assert_eq!(h.state().wins.len(), 2);
    x(&mut h, Extra::TileOff);
    assert!(h.state().wins.is_empty());
}

fn accept(h: &mut H) {
    let d = h.state_mut().dialog.take().unwrap();
    h.state_mut().dialog_ok(d);
    settle(h);
}

#[test]
fn indexed_bitmap_and_color_table() {
    use pixelflop::dialogs::Dialog;
    use pixelflop::more::Ask;
    use pixelflop::plus::PlusAsk;
    let mut h = app(Theme::Dark);
    h.state_mut().add_doc(scene(), "Abend".into(), None, "Neu");
    h.run_steps(3);
    x(&mut h, Extra::Indexed);
    h.run_steps(3);
    shot(&mut h, "indiziert");
    if let Some(Dialog::Ask(Ask::Plus(PlusAsk::Indexed { count, .. }))) = &mut h.state_mut().dialog {
        *count = 32;
    }
    accept(&mut h);
    let t = h.state().d().unwrap().doc.color.table.clone().unwrap();
    assert_eq!(t.colors.len(), 32);
    // Gemalt wird nur noch mit Farben aus der Tabelle.
    h.state_mut().set_tool(Tool::Brush);
    h.state_mut().fg = [255, 0, 255, 255];
    drag(&mut h, &[[100.0, 100.0], [200.0, 100.0]], Modifiers::NONE);
    let c = px(&h, 150, 100);
    assert!(t.colors.contains(&[c[0], c[1], c[2]]), "{c:?}");
    x(&mut h, Extra::ColorTable);
    if let Some(Dialog::Ask(Ask::Plus(PlusAsk::Colors { list, sel }))) = &mut h.state_mut().dialog {
        let i = t.colors.iter().position(|k| *k == [c[0], c[1], c[2]]).unwrap();
        (list[i], *sel) = ([1, 200, 3], i);
    }
    h.run_steps(3);
    shot(&mut h, "farbtabelle");
    accept(&mut h);
    assert_eq!(px(&h, 150, 100), [1, 200, 3, 255]);
    h.state_mut().run(Cmd::Undo);
    assert_eq!(px(&h, 150, 100), c);
    x(&mut h, Extra::Bitmap);
    if let Some(Dialog::Ask(Ask::Plus(PlusAsk::Bitmap { how, .. }))) = &mut h.state_mut().dialog {
        *how = 3;
    }
    h.run_steps(2);
    shot(&mut h, "bitmap");
    accept(&mut h);
    assert!(h.state().d().unwrap().doc.color.is_bitmap());
    assert!([[0, 0, 0, 255], [255; 4]].contains(&px(&h, 333, 222)));
    h.state_mut().run(Cmd::ModeGray);
    settle(&mut h);
    assert!(!h.state().d().unwrap().doc.color.is_bitmap());
}

#[test]
fn measuring_sampling_and_file_info() {
    let mut h = app(Theme::Dark);
    h.state_mut().add_doc(scene(), "Abend".into(), None, "Neu");
    h.run_steps(3);
    h.state_mut().set_tool(Tool::Sampler);
    click(&mut h, [200.0, 150.0]);
    click(&mut h, [600.0, 300.0]);
    drag(&mut h, &[[600.0, 300.0], [700.0, 350.0]], Modifiers::NONE);
    let s = h.state().d().unwrap().doc.samplers.clone();
    assert!(s.len() == 2 && (s[1][0] - 700.0).abs() < 2.0, "{s:?}");
    h.run_steps(2);
    shot(&mut h, "farbaufnehmer");
    h.state_mut().set_tool(Tool::Ruler);
    drag(&mut h, &[[100.0, 100.0], [300.0, 100.0]], Modifiers::NONE);
    x(&mut h, Extra::SetScale);
    h.run_steps(2);
    shot(&mut h, "massstab");
    accept(&mut h);
    x(&mut h, Extra::Measure);
    let m = h.state().d().unwrap().doc.measured.clone();
    assert!((m[0].length.unwrap() - 1.0).abs() < 0.02 && m[0].unit == "mm", "{m:?}");
    h.state_mut().dialog = None;
    h.state_mut().set_tool(Tool::MarqueeRect);
    drag(&mut h, &[[100.0, 100.0], [200.0, 200.0], [300.0, 300.0]], Modifiers::NONE);
    x(&mut h, Extra::Measure);
    let m = h.state().d().unwrap().doc.measured.clone();
    assert!((m[1].area.unwrap() - 1.0).abs() < 0.03, "{m:?}");
    h.run_steps(3);
    shot(&mut h, "messprotokoll");
    h.state_mut().dialog = None;
    x(&mut h, Extra::FileInfo);
    if let Some(pixelflop::dialogs::Dialog::Ask(pixelflop::more::Ask::Plus(pixelflop::plus::PlusAsk::Info(i, k)))) = &mut h.state_mut().dialog {
        (i.title, *k, i.rating) = ("Abend am See".into(), "See, Abend".into(), 4);
        i.shot = Some(Box::new(pixelflop_core::meta::Shot { make: "Kamera".into(), model: "X1".into(), time: 0.004, aperture: 2.8, iso: 200, focal: 35.0, place: Some([47.1, 9.2]), ..Default::default() }));
    }
    h.run_steps(3);
    shot(&mut h, "dateiinfo");
    accept(&mut h);
    assert_eq!(h.state().d().unwrap().doc.info.keywords, ["See", "Abend"]);
    h.state_mut().run(Cmd::Export);
    h.run_steps(3);
    shot(&mut h, "export-info");
}

#[test]
fn a_timeline_is_built_played_and_exported() {
    use pixelflop::timeline::{AnimAsk, encode_frames};
    use pixelflop_core::io::flat::Format;
    let mut h = app(Theme::Dark);
    blank(&mut h, 300, 200);
    x(&mut h, Extra::Timeline);
    h.state_mut().run(Cmd::NewLayer);
    h.state_mut().set_tool(Tool::Brush);
    h.state_mut().opt.brush_mut(Tool::Brush).size = 40.0;
    h.state_mut().fg = [200, 30, 40, 255];
    drag(&mut h, &[[50.0, 100.0], [60.0, 100.0]], Modifiers::NONE);
    h.run_steps(3);
    shot(&mut h, "zeitleiste-leer");
    h.state_mut().edit("Bildfolge", |d, _| {
        d.new_frame();
        true
    });
    // Im zweiten Bild liegt der Punkt woanders, im ersten bleibt er, wo er war.
    h.state_mut().edit("Verschieben", |d, _| {
        d.active_mut().unwrap().translate(180, 0);
        true
    });
    assert_eq!(px(&h, 235, 100), [200, 30, 40, 255]);
    h.state_mut().go_frame(0);
    assert_eq!(px(&h, 55, 100), [200, 30, 40, 255]);
    h.state_mut().edit("Übergang", |d, _| d.tween(0, 3));
    assert_eq!(h.state().d().unwrap().doc.timeline.as_ref().unwrap().frames.len(), 5);
    h.state_mut().go_frame(2);
    assert_eq!(px(&h, 145, 100), [200, 30, 40, 255]);
    for _ in 0..200 {
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    shot(&mut h, "zeitleiste");
    x(&mut h, Extra::PlayFrames);
    h.run_steps(5);
    assert!(h.state().tl.playing());
    shot(&mut h, "zeitleiste-spielt");
    x(&mut h, Extra::PlayFrames);
    x(&mut h, Extra::ExportAnim);
    h.run_steps(2);
    shot(&mut h, "bewegt-export");
    h.state_mut().dialog = None;
    for f in [Format::Gif, Format::WebP, Format::Png] {
        let d = h.state().d().unwrap();
        let b = encode_frames(&d.doc, &d.comp, &AnimAsk { format: f, opt: Default::default(), scale: 50.0 }).unwrap();
        let o = pixelflop_core::anim::decode(&b).unwrap();
        assert_eq!((o.width, o.timeline.unwrap().frames.len()), (150, 5));
    }
    h.state_mut().run(Cmd::Undo);
    h.run_steps(2);
}

#[test]
fn data_sets_fill_a_template() {
    let mut h = app(Theme::Dark);
    let dir = std::env::temp_dir().join(format!("pixelflop-daten-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("aus")).unwrap();
    blank(&mut h, 600, 300);
    h.state_mut().edit("Text", |d, _| {
        let s = pixelflop_core::text::TextSpec { text: "Name".into(), size: 60.0, matrix: [1.0, 0.0, 0.0, 1.0, 60.0, 100.0], ..Default::default() };
        let mut l = pixelflop_core::document::Layer::new("Name", pixelflop_core::document::LayerKind::Text(s));
        l.rerender();
        d.insert_above_active(l);
        true
    });
    let csv = dir.join("gaeste.csv");
    std::fs::write(&csv, "\u{feff}Datei;Name\nkarte-1;Ada\nkarte-2;Grace\n").unwrap();
    let mut doc = h.state().d().unwrap().doc.clone();
    assert_eq!(pixelflop::plus::load_sets(&mut doc, &csv), Some(2));
    let v = doc.variables.clone();
    h.state_mut().show_set(v, 1);
    let text = |h: &H| h.state().d().unwrap().doc.all_layers().iter().find_map(|l| if let pixelflop_core::document::LayerKind::Text(t) = &l.kind { Some(t.text.clone()) } else { None }).unwrap();
    assert_eq!(text(&h), "Grace");
    x(&mut h, Extra::Variables);
    h.run_steps(3);
    shot(&mut h, "variablen");
    if let Some(pixelflop::dialogs::Dialog::Ask(pixelflop::more::Ask::Plus(pixelflop::plus::PlusAsk::Vars { tab, .. }))) = &mut h.state_mut().dialog {
        *tab = 1;
    }
    h.run_steps(3);
    shot(&mut h, "datensaetze");
    h.state_mut().dialog = None;
    h.state_mut().export_sets(dir.join("aus"), "png");
    settle(&mut h);
    let a = pixelflop_core::io::open(&dir.join("aus/karte-1.png")).unwrap().doc;
    let b = pixelflop_core::io::open(&dir.join("aus/karte-2.png")).unwrap().doc;
    assert_ne!(a.layers[0].pixels.data, b.layers[0].pixels.data);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn processor_contact_sheet_and_conditions() {
    use pixelflop::actions::{Action, BatchFormat, BatchSetup, Step};
    use pixelflop::serial::{Cond, Contact};
    use pixelflop_core::io::{self, flat};
    let mut h = app(Theme::Dark);
    let dir = std::env::temp_dir().join(format!("pixelflop-serie-{}", std::process::id()));
    let (from, to) = (dir.join("a"), dir.join("b"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&from).unwrap();
    for (i, (n, w, he)) in [("quer", 900, 400), ("hoch", 400, 900), ("ein ziemlich langer Dateiname", 600, 600)].into_iter().enumerate() {
        let b = flat::encode(&PixelBuf::filled(w, he, [60 + 60 * i as u8, 90, 150, 255]), &Default::default(), &Default::default()).unwrap();
        std::fs::write(from.join(format!("{n}.png")), b).unwrap();
    }
    let turn = |h: &mut H, name: &str, c: Cmd| h.state_mut().actions.list.push(Action::new(name, vec![Step::Cmd(c.key())]));
    turn(&mut h, "Drehen", Cmd::RotCw);
    h.state_mut().actions.list.push(Action::new("Alles quer", vec![Step::If { cond: Cond::Portrait, yes: Some("Drehen".into()), no: None }]));
    // Zwei Aktionen, die sich gegenseitig aufrufen, dürfen nicht ewig laufen.
    h.state_mut().actions.list.push(Action::new("Kreis", vec![Step::If { cond: Cond::Rgb, yes: Some("Kreis".into()), no: None }]));
    let n = h.state().actions.list.len();
    let s = BatchSetup { action: n - 2, from: Some(from.clone()), to: Some(to.clone()), formats: vec![BatchFormat::Flat(flat::Format::Jpeg), BatchFormat::Psd], fit: Some([300, 300]), copyright: "Jan".into(), ..Default::default() };
    x(&mut h, Extra::Processor);
    if let Some(pixelflop::dialogs::Dialog::Ask(pixelflop::more::Ask::Serial(pixelflop::serial::SerialAsk::Process(p)))) = &mut h.state_mut().dialog {
        *p = s.clone();
    }
    h.run_steps(3);
    shot(&mut h, "bildprozessor");
    accept(&mut h);
    for _ in 0..4000 {
        h.step();
        if !h.state().actions.batching() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(3));
    }
    let o = io::open(&to.join("JPG/hoch.jpg")).unwrap().doc;
    assert_eq!((o.width, o.height, o.info.copyright.as_str()), (300, 133, "Jan"));
    assert!(to.join("PSD/quer.psd").is_file());
    blank(&mut h, 40, 40);
    h.state_mut().play(n - 1);
    let mut told = false;
    for _ in 0..300 {
        h.step();
        told |= h.state().toasts.iter().any(|t| t.text.contains("endlos"));
    }
    assert!(told && !h.state().actions.playing());
    h.state_mut().toasts.clear();
    x(&mut h, Extra::Condition);
    h.run_steps(3);
    shot(&mut h, "bedingung");
    h.state_mut().dialog = None;
    x(&mut h, Extra::ContactSheet);
    h.run_steps(3);
    shot(&mut h, "kontaktabzug-dialog");
    h.state_mut().dialog = None;
    h.state_mut().contact(Contact { from: Some(from), cols: 2, rows: 2, ..Default::default() });
    settle(&mut h);
    h.run_steps(4);
    shot(&mut h, "kontaktabzug");
    let d = &h.state().d().unwrap().doc;
    assert_eq!((d.layers.len(), d.width), (7, 1240));
    h.state_mut().open_smart(to.join("PSD/quer.psd"));
    settle(&mut h);
    let d = &h.state().d().unwrap().doc;
    assert!(matches!(d.layers[0].kind, pixelflop_core::document::LayerKind::Smart(_)) && d.width == 300);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn art_history_paints_the_marked_state() {
    let mut h = app(Theme::Dark);
    h.state_mut().add_doc(scene(), "Abend".into(), None, "Neu");
    h.run_steps(3);
    h.state_mut().run(Cmd::NewLayer);
    h.state_mut().edit("Weiß", |d, _| d.fill_active([255; 4], 1.0));
    h.state_mut().set_tool(Tool::ArtHistory);
    h.state_mut().opt.brush_mut(Tool::ArtHistory).size = 10.0;
    let v: Vec<[f32; 2]> = (0..12).map(|i| [900.0 + 40.0 * i as f32, 480.0 + 60.0 * (i % 3) as f32]).collect();
    drag(&mut h, &v, Modifiers::NONE);
    let hit = (0..44).filter(|i| px(&h, 900 + i * 10, 540) != [255; 4]).count();
    assert!(hit > 15, "{hit}");
    h.run_steps(3);
    shot(&mut h, "kunstprotokoll");
}

#[test]
fn history_survives_closing() {
    let mut h = app(Theme::Dark);
    let dir = std::env::temp_dir().join(format!("pixelflop-kept-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("Verlauf.pfp");
    std::fs::write(&p, pixelflop_core::io::project::encode(&scene()).unwrap()).unwrap();
    h.state_mut().open_path(p.clone());
    settle(&mut h);
    let layers = h.state().d().unwrap().doc.all_layers().len();
    h.state_mut().run(Cmd::NewLayer);
    h.state_mut().run(Cmd::NewLayer);
    h.state_mut().run(Cmd::Save);
    settle(&mut h);
    h.state_mut().close(0);
    settle(&mut h);
    assert!(h.state().docs.is_empty());
    h.state_mut().open_path(p.clone());
    settle(&mut h);
    let d = h.state().d().unwrap();
    assert!(!d.dirty() && d.hist.can_undo());
    assert_eq!(d.doc.all_layers().len(), layers + 2);
    h.state_mut().run(Cmd::Undo);
    h.state_mut().run(Cmd::Undo);
    assert_eq!(h.state().d().unwrap().doc.all_layers().len(), layers);
    // Wurde die Datei anderswo geändert, passt das Protokoll nicht mehr.
    h.state_mut().docs.clear();
    std::fs::write(&p, pixelflop_core::io::project::encode(&scene()).unwrap()).unwrap();
    h.state_mut().open_path(p);
    settle(&mut h);
    assert!(!h.state().d().unwrap().hist.can_undo());
    std::fs::remove_dir_all(dir).unwrap();
}

/// Alle Finger kommen im selben Bild an wie im echten Fenster.
fn fingers(h: &mut H, phase: TouchPhase, pts: &[Pos2]) {
    for (i, p) in pts.iter().enumerate() {
        h.input_mut().events.push(Event::Touch { device_id: TouchDeviceId(7), id: TouchId(i as u64), phase, pos: *p, force: None });
        // Der erste Finger bewegt wie im echten Fenster auch den Zeiger.
        if i == 0 {
            if phase == TouchPhase::Move {
                h.input_mut().events.push(Event::PointerMoved(*p));
            } else {
                h.input_mut().events.push(Event::PointerButton { pos: *p, button: PointerButton::Primary, pressed: phase == TouchPhase::Start, modifiers: Default::default() });
            }
        }
    }
    h.step();
}

#[test]
fn fingers_move_the_view_and_undo() {
    let mut h = app(Theme::Dark);
    blank(&mut h, 400, 300);
    h.state_mut().tool = Tool::Brush;
    let c = scr(&h, [200.0, 150.0]);
    h.event(Event::PointerMoved(c));
    h.run_steps(2);
    let before = h.state().d().unwrap().view.unwrap();
    let steps = h.state().d().unwrap().hist.current().id;
    let at = |r: f32, a: f32, o: Vec2| [c + o + Vec2::angled(a) * r, c + o - Vec2::angled(a) * r];
    fingers(&mut h, TouchPhase::Start, &at(60.0, 0.0, Vec2::ZERO));
    for i in 1..=10 {
        let k = i as f32 / 10.0;
        fingers(&mut h, TouchPhase::Move, &at(60.0 + 60.0 * k, 0.7 * k, vec2(30.0 * k, 0.0)));
    }
    fingers(&mut h, TouchPhase::End, &at(120.0, 0.7, vec2(30.0, 0.0)));
    h.run_steps(3);
    let v = h.state().d().unwrap().view.unwrap();
    assert!((v.zoom / before.zoom - 2.0).abs() < 0.1, "{} {}", v.zoom, before.zoom);
    // Der Anlauf bis zum Greifen der Drehung fehlt.
    assert!((v.angle - 0.55).abs() < 0.12, "{}", v.angle);
    // Dabei darf nichts gemalt werden.
    assert_eq!(h.state().d().unwrap().hist.current().id, steps);
    let white = |h: &H| h.state().d().unwrap().doc.active_layer().unwrap().pixels.data.iter().all(|v| *v == 255);
    assert!(white(&h));
    // Kurzes Tippen mit zwei Fingern nimmt den letzten Schritt zurück.
    h.state_mut().run(Cmd::NewLayer);
    let now = h.state().d().unwrap().hist.now().layers.len();
    fingers(&mut h, TouchPhase::Start, &at(30.0, 0.0, Vec2::ZERO));
    fingers(&mut h, TouchPhase::End, &at(30.0, 0.0, Vec2::ZERO));
    h.run_steps(3);
    assert_eq!(h.state().d().unwrap().doc.layers.len(), now - 1);
}

#[test]
fn trackpad_turns_the_view_and_snaps() {
    let mut h = app(Theme::Dark);
    blank(&mut h, 400, 300);
    let c = scr(&h, [200.0, 150.0]);
    h.event(Event::PointerMoved(c));
    h.step();
    let turn = |h: &mut H, a: f32| {
        h.event(Event::Rotate(a));
        h.step();
        h.state().d().unwrap().view.unwrap().angle
    };
    // Ein leichtes Verdrehen beim Zoomen zählt nicht.
    assert_eq!(turn(&mut h, 0.05), 0.0);
    turn(&mut h, 0.15);
    assert!(turn(&mut h, 0.3) > 0.3);
    let mut a = 0.0;
    for _ in 0..40 {
        a = turn(&mut h, 0.05);
        if (a - std::f32::consts::FRAC_PI_2).abs() < 1e-4 {
            break;
        }
    }
    assert!((a - std::f32::consts::FRAC_PI_2).abs() < 1e-4, "{a}");
    h.state_mut().set.turn_gesture = false;
    assert_eq!(turn(&mut h, 0.6), a);
}

#[test]
fn rope_holds_the_brush_back_and_actions_keep_the_pen() {
    let mut h = app(Theme::Dark);
    blank(&mut h, 400, 300);
    h.state_mut().tool = Tool::Brush;
    {
        let b = h.state_mut().opt.brush_mut(Tool::Brush);
        (b.size, b.hardness, b.rope, b.catch_up, b.tilt) = (10.0, 1.0, 60.0, false, 1.0);
    }
    drag(&mut h, &[[100.0, 150.0], [150.0, 150.0], [250.0, 150.0], [300.0, 150.0]], Modifiers::NONE);
    let ink = |h: &H, x: i32| h.state().d().unwrap().doc.active_layer().unwrap().pixels.get(x, 150)[0] < 128;
    assert!(ink(&h, 200) && !ink(&h, 280));
    h.state_mut().run(Cmd::Undo);
    h.state_mut().opt.brush_mut(Tool::Brush).catch_up = true;
    drag(&mut h, &[[100.0, 150.0], [150.0, 150.0], [250.0, 150.0], [300.0, 150.0]], Modifiers::NONE);
    assert!(ink(&h, 200) && ink(&h, 295));
    h.state_mut().show_pane(Pane::Brushes);
    h.state_mut().set.panels.right[1].share = 0.9;
    // Mitten im Strich ist die Schnur zu sehen.
    let v: Vec<Pos2> = [[80.0, 60.0], [200.0, 80.0], [300.0, 60.0]].iter().map(|p| scr(&h, *p)).collect();
    h.event(Event::PointerMoved(v[0]));
    h.event(Event::PointerButton { pos: v[0], button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.event(Event::PointerMoved(v[1]));
    h.event(Event::PointerMoved(v[2]));
    h.run_steps(4);
    shot(&mut h, "pinsel-stift");
}

/// Misst die Bedienung an einem Bild mit 300 Megapixeln: `cargo test --release -p pixelflop --test ui huge -- --ignored --nocapture`
#[test]
#[ignore]
fn huge_image_stays_usable() {
    let mut h = app(Theme::Dark);
    let time = |n: &str, h: &mut H, f: &mut dyn FnMut(&mut H)| {
        let t = std::time::Instant::now();
        f(h);
        h.step();
        println!("{n}: {:?}, Speicher und Auslagerung {:?} MB", t.elapsed(), pixelflop_core::swap::used().map(|b| b >> 20));
    };
    time("Anlegen", &mut h, &mut |h| blank(h, 20_000, 15_000));
    time("Ebene", &mut h, &mut |h| h.state_mut().run(Cmd::NewLayer));
    h.state_mut().tool = Tool::Brush;
    h.state_mut().opt.brush_mut(Tool::Brush).size = 800.0;
    time("Strich über das ganze Bild", &mut h, &mut |h| drag(h, &[[2000.0, 2000.0], [8000.0, 9000.0], [15000.0, 6000.0], [18000.0, 13000.0]], Modifiers::NONE));
    time("Bild danach", &mut h, &mut |_| ());
    time("Rückgängig", &mut h, &mut |h| h.state_mut().run(Cmd::Undo));
    time("Wiederholen", &mut h, &mut |h| h.state_mut().run(Cmd::Redo));
    time("Originalgröße", &mut h, &mut |h| h.state_mut().run(Cmd::Zoom100));
    h.state_mut().opt.brush_mut(Tool::Brush).size = 40.0;
    for _ in 0..2 {
        let v = [[10000.0, 7500.0], [10100.0, 7500.0], [10200.0, 7600.0]].map(|p| scr(&h, p));
        time("Pinsel ansetzen", &mut h, &mut |h| {
            h.event(Event::PointerMoved(v[0]));
            h.event(Event::PointerButton { pos: v[0], button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
        });
        time("Ein Stück malen", &mut h, &mut |h| h.event(Event::PointerMoved(v[1])));
        time("Noch ein Stück", &mut h, &mut |h| h.event(Event::PointerMoved(v[2])));
        time("Pinsel abheben", &mut h, &mut |h| h.event(Event::PointerButton { pos: v[2], button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }));
        time("Bild danach", &mut h, &mut |_| ());
    }
    time("Hundert ruhige Bilder", &mut h, &mut |h| h.run_steps(100));
    settle(&mut h);
}

// ---- Layout und Druck ----

fn run(h: &mut H, x: pixelflop::more::Extra) {
    h.state_mut().run(Cmd::X(x));
    h.run_steps(4);
}
#[test]
fn a_brochure_goes_to_print_and_comes_back() {
    use pixelflop::more::Extra;
    let mut h = app(Theme::Dark);
    run(&mut h, Extra::Templates);
    h.get_by_label("Broschüre").click();
    h.run_steps(2);
    shot(&mut h, "l-vorlagen");
    h.get_by_label("Anlegen").click();
    h.run_steps(4);
    {
        let d = &h.state().d().unwrap().doc;
        assert_eq!(d.pages().len(), 8);
        assert!(d.book.unwrap().facing);
    }
    // Eine Seite anwählen, löschen, zurücknehmen; die Zahlen ziehen nach.
    h.get_by_role_and_label(egui::accesskit::Role::ListItem, "Seite 3").click();
    h.run_steps(3);
    shot(&mut h, "l-seite3");
    h.run_steps(3);
    run(&mut h, Extra::PageCopy);
    let texts = |h: &H| -> Vec<String> { h.state().d().unwrap().doc.all_layers().iter().filter(|l| l.name == "Seitenzahl").filter_map(|l| if let LayerKind::Text(t) = &l.kind { Some(t.text.clone()) } else { None }).collect() };
    assert_eq!(texts(&h), (2..=9).map(|n| n.to_string()).collect::<Vec<_>>());
    run(&mut h, Extra::PageDelete);
    assert_eq!(texts(&h), (2..=8).map(|n| n.to_string()).collect::<Vec<_>>());
    settle(&mut h);
    shot(&mut h, "l-broschuere");
    run(&mut h, Extra::PdfOut);
    shot(&mut h, "l-pdf-aus");
    h.state_mut().dialog = None;
    let p = std::env::temp_dir().join(format!("pixelflop-heft-{}.pdf", std::process::id()));
    let j = pixelflop_core::io::book::Job { bleed: 3.0, marks: true, ..Default::default() };
    h.state_mut().write_pdf(j, p.clone());
    settle(&mut h);
    h.state_mut().open_path(p.clone());
    settle(&mut h);
    settle(&mut h);
    shot(&mut h, "l-pdf-ein");
    h.state_mut().docs.clear();
    if let Some(pixelflop::dialogs::Dialog::Ask(pixelflop::more::Ask::Press(pixelflop::press::PressAsk::In(d)))) = &mut h.state_mut().dialog {
        d.dpi = 50.0;
    }
    h.run_steps(2);
    h.get_all_by_label("Öffnen").last().unwrap().click();
    h.run_steps(2);
    settle(&mut h);
    let _ = std::fs::remove_file(p);
    assert_eq!(h.state().d().unwrap().doc.pages().len(), 8);
}
#[test]
fn text_runs_through_frames_tables_and_codes_are_made() {
    use pixelflop::more::Extra;
    let mut h = app(Theme::Light);
    let mut d = Document::new(1240, 1754, 150.0, Some([255; 4]), "Hintergrund");
    let word = "Der Text läuft von einem Rahmen in den nächsten und findet seinen Platz von selbst. ";
    d.insert_above_active(Layer::text("Text", TextSpec { text: word.repeat(40), size: 26.0, color: [30, 34, 45, 255], box_width: Some(420.0), matrix: [1.0, 0.0, 0.0, 1.0, 100.0, 140.0], ..Default::default() }));
    h.state_mut().add_doc(d, "Layout".into(), None, "Neu");
    h.run_steps(3);
    run(&mut h, Extra::ChainNext);
    let count = |h: &H| h.state().d().unwrap().doc.all_layers().iter().filter(|l| matches!(&l.kind, LayerKind::Text(t) if t.chain.is_some() && !t.text.is_empty())).count();
    assert_eq!(count(&h), 2);
    run(&mut h, Extra::TableNew);
    if let Some(pixelflop::dialogs::Dialog::Ask(pixelflop::more::Ask::Press(pixelflop::press::PressAsk::Table(t)))) = &mut h.state_mut().dialog {
        t.table.rows = pixelflop_core::table::Table::parse("Artikel\tMenge\tPreis\nÄpfel\t4 kg\t11,60 €\nBirnen\t2 kg\t6,40 €\nQuitten\t1 kg\t4,90 €");
    }
    h.run_steps(3);
    shot(&mut h, "l-tabelle");
    h.get_by_label("Einfügen").click();
    h.run_steps(3);
    assert!(h.state().d().unwrap().doc.all_layers().iter().any(|l| l.table.is_some()));
    run(&mut h, Extra::CodeNew);
    if let Some(pixelflop::dialogs::Dialog::Ask(pixelflop::more::Ask::Press(pixelflop::press::PressAsk::Code(c)))) = &mut h.state_mut().dialog {
        c.text = "https://github.com/jayjojayson/PixelFlop".into();
    }
    h.run_steps(3);
    shot(&mut h, "l-code");
    h.get_by_label("Einfügen").click();
    h.run_steps(3);
    h.state_mut().refit(true);
    settle(&mut h);
    shot(&mut h, "l-layout");
    assert_eq!(h.state().d().unwrap().doc.active_layer().unwrap().children().unwrap().len(), 2);
    run(&mut h, Extra::PageSetup);
    shot(&mut h, "l-seiten");
}

/// Eigenes AVI mit Ton: ein roter Balken wandert nach rechts.
fn small_film(name: &str) -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!("pixelflop-ui-{}-{name}.avi", std::process::id()));
    let tone: Vec<i16> = (0..96_000).flat_map(|i| [((i as f32 * 0.05).sin() * (8000.0 + (i / 9600 % 3) as f32 * 8000.0)) as i16; 2]).collect();
    let mut w = pixelflop_core::io::avi::Writer::create(&p, 320, 180, 25.0, 90, Some(&tone)).unwrap();
    for f in 0..50u32 {
        let px: Vec<u8> = (0..180u32).flat_map(|y| (0..320u32).flat_map(move |x| if x / 6 == f { [220, 40, 40, 255] } else { [30, (y) as u8, 120, 255] })).collect();
        w.push(&px).unwrap();
    }
    w.finish().unwrap();
    p
}

#[test]
fn keyframes_videos_and_sound_share_one_timeline() {
    use pixelflop::more::Extra;
    use pixelflop::motion::{FilmAsk, What};
    use pixelflop_core::motion::Channel;
    let film = small_film("a");
    let mut h = app(Theme::Dark);
    h.state_mut().open_path(film.clone());
    settle(&mut h);
    let d = h.state().d().unwrap();
    assert_eq!((d.doc.width, d.doc.height), (320, 180));
    let m = d.doc.motion.as_ref().unwrap();
    assert_eq!((m.length, m.fps), (50, 25.0));
    // Text darüber bewegen: Spur an, Marke ans Ende, verschieben
    h.state_mut().edit("Text", |d, _| {
        let l = Layer::text("Titel", TextSpec { text: "Hallo".into(), size: 40.0, color: [255; 4], matrix: [1.0, 0.0, 0.0, 1.0, 20.0, 80.0], ..Default::default() });
        d.insert_above_active(l);
        true
    });
    settle(&mut h);
    h.get_by_label("Spur: Titel").click();
    settle(&mut h);
    h.get_by_label("Lage bewegen: Titel").click();
    settle(&mut h);
    h.state_mut().go_time(40);
    h.state_mut().edit("Verschieben", |d, _| {
        let id = d.active;
        d.layer_mut(id).unwrap().translate(150, 60);
        true
    });
    settle(&mut h);
    let id = h.state().d().unwrap().doc.active;
    assert_eq!(h.state().d().unwrap().doc.motion.as_ref().unwrap().track(id, Channel::Place).unwrap().keys.len(), 2);
    h.state_mut().add_sound(film.clone());
    settle(&mut h);
    h.state_mut().go_time(20);
    h.state_mut().mo.onion.on = true;
    settle(&mut h);
    h.get_by_label("Schlüsselbild Lage 0:01.15").click();
    settle(&mut h);
    assert_eq!(h.state().mo.sel, Some((id, Channel::Place, 40)));
    settle(&mut h);
    shot(&mut h, "m-bewegung");
    // Ton teilen
    h.state_mut().go_time(45);
    h.state_mut().mo.tone = Some(0);
    run(&mut h, Extra::CutClip);
    assert_eq!(h.state().d().unwrap().doc.motion.as_ref().unwrap().sounds.len(), 2);
    // Die Videoebene zeigt zu jeder Zeit das passende Bild.
    let seen = |h: &H, f: u32| {
        let d = h.state().d().unwrap();
        let mut c = d.doc.clone();
        c.show_time(f);
        let p = c.plain(&d.comp);
        (0..53).find(|i| p.get(i * 6 + 3, 170)[0] > 160)
    };
    assert_eq!((seen(&h, 0), seen(&h, 33)), (Some(0), Some(33)));
    // Hinaus als Video und wieder hinein
    let out = std::env::temp_dir().join(format!("pixelflop-ui-{}-aus.avi", std::process::id()));
    run(&mut h, Extra::ExportFilm);
    shot(&mut h, "m-export");
    h.state_mut().dialog = None;
    h.state_mut().export_film(FilmAsk { what: What::Film(pixelflop::film::Kind::Avi), scale: 50.0, quality: 90.0, sound: true, range: [11, 50] }, out.clone());
    let t0 = std::time::Instant::now();
    while h.state().exporting() && t0.elapsed().as_secs() < 60 {
        h.state_mut().export_tick();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let mut a = pixelflop_core::io::avi::Avi::open(&out).unwrap();
    assert_eq!((a.w, a.h, a.len()), (160, 90, 40));
    assert!(a.frame(0).unwrap().get(31, 85)[0] > 120);
    assert!((pixelflop_core::audio::length(&out).unwrap() - 1.6).abs() < 0.05);
    let _ = std::fs::remove_file(film);
    let _ = std::fs::remove_file(out);
}

// ---- Steuerung und Einstellungen ----

fn drag_with(h: &mut H, b: PointerButton, at: Pos2, by: Vec2, modifiers: Modifiers) {
    h.event(Event::ModifiersChanged(modifiers));
    h.event(Event::PointerMoved(at));
    h.run_steps(2);
    h.event(Event::PointerButton { pos: at, button: b, pressed: true, modifiers });
    h.step();
    for i in (1..=5).filter(|_| by != Vec2::ZERO) {
        h.event(Event::PointerMoved(at + by * (i as f32 / 5.0)));
        h.step();
    }
    h.event(Event::PointerButton { pos: at + by, button: b, pressed: false, modifiers });
    h.event(Event::ModifiersChanged(Modifiers::NONE));
    h.run_steps(3);
}

#[test]
fn mouse_buttons_are_assigned_in_the_preferences() {
    use pixelflop::mouse::{Btn, Grip, Job, Mouse, Place, SHIFT, Tap, Wheel};
    use pixelflop::prefs::Page;
    let mut h = app(Theme::Dark);
    h.state_mut().add_doc(scene(), "Blaue Stunde".into(), None, "Öffnen");
    settle(&mut h);
    h.state_mut().open_prefs(Page::Mouse);
    h.run_steps(3);
    shot(&mut h, "steuerung");
    // Umschalt und rechts wird dem Zoomen im Bild zugeordnet.
    h.get_all_by_label("Zoomen: Maustaste hinzufügen").next().unwrap().click();
    h.run_steps(3);
    shot(&mut h, "steuerung-feld");
    let pad = h.get_by_label("Feld für die neue Maustaste").rect().center();
    drag_with(&mut h, PointerButton::Secondary, pad, Vec2::ZERO, Modifiers::SHIFT);
    assert_eq!(h.state().set.mouse.grips(Place::Image, Job::Zoom).collect::<Vec<_>>(), [Grip::new(Btn::Right, SHIFT)]);
    assert_eq!((h.state().set.mouse.which(), h.state().prefs.grab), (Mouse::PRESETS, None));
    // Die linke Taste bleibt im Bild den Werkzeugen, Esc bricht nur die Eingabe ab.
    h.get_all_by_label("Drehen: Maustaste hinzufügen").next().unwrap().click();
    h.run_steps(3);
    let pad = h.get_by_label("Feld für die neue Maustaste").rect().center();
    drag_with(&mut h, PointerButton::Primary, pad, Vec2::ZERO, Modifiers::NONE);
    assert!(h.state().prefs.grab.is_some() && h.state().set.mouse.grips(Place::Image, Job::Turn).next().is_none());
    key(&mut h, Key::Escape, Modifiers::NONE);
    assert!(h.state().prefs.grab.is_none() && h.state().dialog.is_some());
    // Die mittlere Taste wechselt vom Verschieben zum Drehen.
    h.get_all_by_label("Drehen: Maustaste hinzufügen").next().unwrap().click();
    h.run_steps(3);
    let pad = h.get_by_label("Feld für die neue Maustaste").rect().center();
    drag_with(&mut h, PointerButton::Middle, pad, Vec2::ZERO, Modifiers::NONE);
    h.get_by_label("„Mitte“ gehörte bisher zu „Verschieben“ und ist dort jetzt frei.");
    shot(&mut h, "steuerung-eigen");
    h.state_mut().set.mouse.taps[0] = Tap::Full;
    h.state_mut().set.mouse.wheel[Place::Image as usize] = Wheel::Zoom;
    h.run_steps(2);
    h.get_by_label("Fertig").click();
    h.run_steps(3);
    assert!(h.state().dialog.is_none());

    // Und so wirkt es auf der Leinwand.
    let c = h.state().ui.canvas.unwrap().center();
    let view = |h: &H| h.state().d().unwrap().view.unwrap();
    let was = view(&h);
    drag_with(&mut h, PointerButton::Middle, c + vec2(100.0, 0.0), vec2(0.0, 80.0), Modifiers::NONE);
    assert!(view(&h).angle > 0.3 && view(&h).zoom == was.zoom);
    drag_with(&mut h, PointerButton::Secondary, c, vec2(80.0, 0.0), Modifiers::SHIFT);
    let big = view(&h).zoom;
    assert!(big > was.zoom * 1.5, "{big}");
    h.event(Event::PointerMoved(c));
    h.event(Event::MouseWheel { unit: MouseWheelUnit::Point, delta: vec2(0.0, 60.0), phase: TouchPhase::Move, modifiers: Modifiers::NONE, source: MouseWheelSource::Wheel });
    h.run_steps(20);
    assert!(view(&h).zoom > big * 1.1);
    drag_with(&mut h, PointerButton::Secondary, c, Vec2::ZERO, Modifiers::NONE);
    assert_eq!(view(&h).zoom, 1.0);

    // Zurücksetzen fragt nach und stellt alles wieder her.
    h.state_mut().open_prefs(Page::Mouse);
    h.run_steps(3);
    h.get_by_label("Standard dieser Seite wiederherstellen").click();
    h.run_steps(3);
    assert_ne!(h.state().set.mouse, Mouse::default());
    h.get_by_label("Wirklich zurücksetzen?").click();
    h.run_steps(3);
    assert_eq!(h.state().set.mouse, Mouse::default());
    assert_eq!(*pixelflop::mouse::now(), Mouse::default());
}

#[test]
fn preferences_have_pages_and_a_search() {
    use pixelflop::prefs::Page;
    let mut h = app(Theme::Light);
    h.state_mut().add_doc(scene(), "Blaue Stunde".into(), None, "Öffnen");
    h.state_mut().run(Cmd::Prefs);
    h.run_steps(3);
    for (i, p) in Page::ALL.into_iter().enumerate() {
        h.get_by_role_and_label(Role::Button, p.name()).click();
        h.run_steps(3);
        assert_eq!(h.state().prefs.page, p);
        shot(&mut h, &format!("prefs-{i}"));
    }
    key(&mut h, Key::F, Modifiers::COMMAND);
    h.event(Event::Text("zoomt".into()));
    h.run_steps(3);
    shot(&mut h, "prefs-suche");
    h.get_by_label("Steuerung: Zoomtempo").click();
    h.run_steps(3);
    assert_eq!(h.state().prefs.page, Page::Mouse);
    // Ein Abschnitt lässt sich zuklappen.
    assert!(h.query_by_label("Zoomrichtung umkehren").is_some());
    let head = h.get_by_label("Rad, Trackpad und Tempo");
    head.scroll_to_me();
    h.run_steps(5);
    shot(&mut h, "prefs-tempo");
    h.get_by_label("Rad, Trackpad und Tempo").click();
    h.run_steps(3);
    assert!(h.query_by_label("Zoomrichtung umkehren").is_none());
    key(&mut h, Key::F, Modifiers::COMMAND);
    h.event(Event::Text("neue ebene".into()));
    h.run_steps(3);
    key(&mut h, Key::Enter, Modifiers::NONE);
    assert_eq!((h.state().prefs.page, h.state().cust.q.is_empty()), (Page::Keys, false));
    // Auch im kleinsten Fenster passt alles hinein.
    h.set_size(vec2(600.0, 400.0));
    h.state_mut().open_prefs(Page::Mouse);
    h.run_steps(5);
    shot(&mut h, "prefs-klein");
    assert!(h.get_by_label("Fertig").rect().max.y < 400.0);
    key(&mut h, Key::Escape, Modifiers::NONE);
    assert!(h.state().dialog.is_none());
}

// ---- 0.3.5 ----

#[test]
fn menu_settings_follow_the_real_menus() {
    use pixelflop::prefs::Page;
    let mut h = app(Theme::Dark);
    blank(&mut h, 300, 200);
    h.state_mut().open_prefs(Page::Menus);
    h.run_steps(4);
    shot(&mut h, "einstellungen-menues");
    for n in ["Datei", "Bearbeiten", "Bild", "Ebene", "Auswahl", "Filter", "Ansicht", "Fenster", "Hilfe", "Weitere Befehle"] {
        assert!(h.query_all_by_role_and_label(egui::accesskit::Role::Button, n).next().is_some(), "{n} fehlt");
    }
    // Filter aufklappen und als Ganzes abschalten.
    let press = |h: &mut H, n: &str| {
        h.query_all_by_role_and_label(egui::accesskit::Role::Button, n).last().unwrap().click();
        h.run_steps(4);
    };
    press(&mut h, "Filter");
    shot(&mut h, "einstellungen-menues-filter");
    h.get_by_role_and_label(egui::accesskit::Role::CheckBox, "Filter ganz zeigen").click();
    h.run_steps(4);
    h.state_mut().dialog = None;
    h.run_steps(3);
    // Ein leeres Menü verschwindet aus der Leiste, die übrigen bleiben.
    assert!(h.query_by_label("Filter").is_none() && h.query_by_label("Ebene").is_some());
    h.state_mut().open_prefs(Page::Menus);
    h.run_steps(4);
    shot(&mut h, "einstellungen-menues-ohne-filter");
    h.get_by_role_and_label(egui::accesskit::Role::CheckBox, "Filter ganz zeigen").click();
    h.run_steps(4);
    assert!(h.state().set.hidden.is_empty(), "{:?}", h.state().set.hidden);
    // Die Suche zeigt Treffer samt Überschrift.
    h.state_mut().cust.q = "duplizieren".into();
    h.run_steps(4);
    shot(&mut h, "einstellungen-menues-suche");
    assert!(h.query_all_by_role_and_label(egui::accesskit::Role::Button, "Ebene").count() >= 1);
    for (th, n) in [(Theme::Dark, "dunkel"), (Theme::Light, "hell")] {
        h.state_mut().set_theme(th);
        h.state_mut().open_prefs(Page::Toolbar);
        h.run_steps(4);
        shot(&mut h, &format!("einstellungen-leiste-{n}"));
    }
    assert!(h.state().set.color_tools);
    h.state_mut().dialog = None;
    h.run_steps(3);
    shot(&mut h, "leiste-farbig");
}
#[test]
fn short_extensions_and_older_files() {
    use pixelflop::files::{encode_file, with_ext};
    use pixelflop_core::io;
    let dir = std::env::temp_dir().join(format!("pixelflop-endung-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut h = app(Theme::Dark);
    blank(&mut h, 40, 30);
    let doc = h.state().d().unwrap().doc.clone();
    let bytes = encode_file(&doc, &Default::default(), io::OWN, &Default::default()).unwrap().0;
    let old = dir.join("Alt.pixelflop");
    std::fs::write(&old, &bytes).unwrap();
    let open = |h: &mut H, p: &std::path::Path| {
        h.state_mut().open_path(p.into());
        for _ in 0..200 {
            std::thread::sleep(std::time::Duration::from_millis(5));
            h.run_steps(1);
            if h.state().d().is_some_and(|d| d.path.as_deref() == Some(p)) || h.state().m().is_some_and(|d| d.path.as_deref() == Some(p)) {
                break;
            }
        }
    };
    // Eine Datei mit der alten Endung behält beim Speichern ihren Namen.
    open(&mut h, &old);
    let i = h.state().cur;
    assert_eq!(h.state().d().unwrap().path.as_deref(), Some(&*old));
    std::fs::write(&old, b"").unwrap();
    assert!(h.state_mut().save(i, false));
    assert_eq!(std::fs::read(&old).unwrap()[..9], *io::project::MAGIC);
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    // Neue Namen bekommen die kurze Endung, eine alte wird nicht verdoppelt.
    assert_eq!(with_ext("a".into(), io::OWN), std::path::Path::new("a.pfp"));
    assert_eq!(with_ext("a.pixelflop".into(), io::OWN), std::path::Path::new("a.pixelflop"));
    assert_eq!((pixelflop::files::stem("a.pfp"), pixelflop::cad::cad_stem("b.pf3d"), pixelflop::cad::cad_stem("b.pixelflop3d")), ("a".into(), "b".into(), "b".into()));
    // Der Inhalt entscheidet, wenn Bild und Modell vertauscht sind.
    let swapped = dir.join("Bild.pf3d");
    std::fs::write(&swapped, &bytes).unwrap();
    open(&mut h, &swapped);
    assert!(h.state().m().is_none() && h.state().d().unwrap().path.as_deref() == Some(&*swapped));
    let model = dir.join("Teil.pfp");
    std::fs::write(&model, pixelflop_cad::io::save(&Default::default(), None).unwrap()).unwrap();
    open(&mut h, &model);
    assert_eq!(h.state().m().unwrap().path.as_deref(), Some(&*model));
    // Fremde Dateien mit unserer Endung bekommen eine klare Meldung.
    for n in ["fremd.pfp", "fremd.pf3d"] {
        std::fs::write(dir.join(n), b"etwas ganz anderes").unwrap();
        h.state_mut().open_path(dir.join(n));
        let seen = (0..200).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(5));
            h.run_steps(1);
            h.query_by_label_contains(&format!("{n}: Das ist keine Datei von PixelFlop")).is_some()
        });
        assert!(seen, "{n}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
#[test]
fn connecting_an_ai_app_is_explained() {
    use pixelflop::connect::Client;
    let mut h = app(Theme::Dark);
    x(&mut h, Extra::Connect);
    h.run_steps(8);
    h.get_by_label("So verbindest du deine KI-App");
    assert!(h.query_by_label_contains("claude mcp add --scope user pixelflop -- ").is_some());
    shot(&mut h, "ki-app-verbinden");
    for c in Client::ALL {
        h.state_mut().help.client = c;
        h.run_steps(3);
        h.get_by_label("Kopieren");
    }
    h.state_mut().help.client = Client::Antigravity;
    h.state_mut().help.guide = true;
    h.run_steps(8);
    shot(&mut h, "ki-app-verbinden-datei");
}

/// Ziehen neben dem Bild verschiebt die Ansicht, ein Klick dort wirkt weiter wie das Werkzeug.
#[test]
fn dragging_beside_the_image_pans() {
    use pixelflop::tools::Tool;
    let mut h = app(Theme::Dark);
    blank(&mut h, 300, 200);
    let pan = |h: &H| h.state().d().unwrap().view.unwrap().center;
    let with = |h: &mut H, tool: Tool, at: [f32; 2], by: Vec2| {
        h.state_mut().set_tool(tool);
        h.state_mut().zoom_to(1.0, None);
        h.state_mut().dm().unwrap().view.as_mut().unwrap().center = [150.0, 100.0];
        h.run_steps(2);
        let (old, n) = (pan(h), steps(h));
        let at = scr(h, at);
        drag_with(h, PointerButton::Primary, at, by, Modifiers::NONE);
        h.run_steps(2);
        (pan(h) != old, steps(h) - n)
    };
    let by = vec2(60.0, 40.0);
    for tool in [Tool::Move, Tool::Brush, Tool::MarqueeRect, Tool::Lasso, Tool::Eyedropper, Tool::ShapeRect, Tool::Hand] {
        assert_eq!(with(&mut h, tool, [-150.0, 100.0], by), (true, 0), "{tool:?}");
    }
    shot(&mut h, "neben-dem-bild");
    // Knapp neben dem Bild und beim Verlauf bleibt alles beim Alten.
    assert_eq!(with(&mut h, Tool::MarqueeRect, [-10.0, -10.0], by), (false, 1));
    assert!(h.state().d().unwrap().doc.selection.is_some());
    // Ein Klick daneben hebt die Auswahl auf, ohne die Ansicht zu bewegen.
    assert_eq!(with(&mut h, Tool::MarqueeRect, [-150.0, 100.0], Vec2::ZERO), (false, 1));
    assert!(h.state().d().unwrap().doc.selection.is_none());
    assert_eq!(with(&mut h, Tool::Brush, [-150.0, 100.0], Vec2::ZERO), (false, 0));
    assert_eq!(with(&mut h, Tool::Gradient, [-150.0, 100.0], vec2(200.0, 0.0)), (false, 1));
    assert_eq!(with(&mut h, Tool::Brush, [-10.0, 100.0], by), (false, 1));
}
/// In einem niedrigen Fenster lassen sich auch die letzten Einträge langer Menüs erreichen.
#[test]
fn long_menus_scroll_in_small_windows() {
    let mut h = app(Theme::Dark);
    h.state_mut().set.window_menu = true;
    blank(&mut h, 300, 200);
    h.set_size(vec2(1000.0, 420.0));
    h.run_steps(4);
    for (menu, last) in [("Datei", "PixelFlop beenden"), ("Bild", ""), ("Ebene", "")] {
        h.get_by_label(menu).click();
        h.run_steps(4);
        shot(&mut h, &format!("menue-klein-{menu}"));
        if !last.is_empty() {
            h.event(Event::PointerMoved(pos2(240.0, 250.0)));
            h.run_steps(2);
            for _ in 0..12 {
                h.event(Event::MouseWheel { unit: MouseWheelUnit::Point, delta: vec2(0.0, -120.0), modifiers: Modifiers::NONE, phase: TouchPhase::Move, source: MouseWheelSource::Wheel });
                h.run_steps(3);
            }
            h.run_steps(20);
            let r = h.query_all_by(|n| n.label().is_some_and(|l| l.starts_with(last))).next().unwrap().rect();
            assert!(r.max.y <= 420.0, "{r:?}");
            shot(&mut h, "menue-klein-unten");
        }
        h.key_press(Key::Escape);
        h.run_steps(4);
    }
    h.set_size(vec2(1440.0, 900.0));
    h.run_steps(4);
    h.get_by_label("Datei").click();
    h.run_steps(4);
    h.get_by_label_contains("Weitere Exporte").hover();
    h.run_steps(20);
    shot(&mut h, "menue-datei");
    h.key_press(Key::Escape);
    h.run_steps(4);
    // Der Knopf in der Optionsleiste führt in den 3D-Bereich.
    h.query_all_by_role_and_label(egui::accesskit::Role::Button, "Als Vorlage im 3D-Bereich").next().unwrap().click();
    h.run_steps(10);
    assert!(h.state().m().is_some());
    shot(&mut h, "vorlage-3d");
}

#[test]
fn one_click_fills_and_outlines_a_drawing() {
    use pixelflop::tools::BucketKind as FillKind;
    let mut h = app(Theme::Dark);
    blank(&mut h, 200, 120);
    // Zwei Felder, dazwischen eine Linie mit einer Lücke von 6 Pixeln
    let lines = pixelflop_core::buffer::Mask { w: 200, h: 120, data: (0..200 * 120).map(|i| (i % 200, i / 200)).map(|(x, y)| if x < 4 || y < 4 || x > 195 || y > 115 || ((98..102).contains(&x) && !(57..63).contains(&y)) { 255 } else { 0 }).collect::<Vec<u8>>().into() };
    h.state_mut().edit("Linien", |d, _| d.fill_mask(&lines, [0, 0, 0, 255], 1.0));
    let a = h.state_mut();
    a.set_tool(Tool::Bucket);
    (a.fg, a.bg) = ([255, 200, 0, 255], [200, 0, 0, 255]);
    (a.opt.fill_gap, a.opt.fill_under) = (10.0, 1.0);
    let n = steps(&h);
    click(&mut h, [40.0, 60.0]);
    assert_eq!((px(&h, 40, 60), px(&h, 5, 5), steps(&h)), ([255, 200, 0, 255], [255, 200, 0, 255], n + 1));
    assert_eq!(px(&h, 150, 60), [255; 4], "die Lücke hält die Farbe auf");
    let a = h.state_mut();
    (a.opt.fill_kind, a.opt.fill_rim, a.opt.fill_under) = (FillKind::Both, 3.0, 0.0);
    click(&mut h, [150.0, 60.0]);
    assert_eq!((px(&h, 150, 60), px(&h, 100, 30)), ([255, 200, 0, 255], [200, 0, 0, 255]));
    shot(&mut h, "fuellen-umranden");
}

// ---- 0.3.8 ----

/// Rechtsklick an einer Stelle des Bilds.
fn right_click(h: &mut H, p: [f32; 2]) {
    let at = scr(h, p);
    h.event(Event::PointerMoved(at));
    h.step();
    for pressed in [true, false] {
        h.event(Event::PointerButton { pos: at, button: PointerButton::Secondary, pressed, modifiers: Modifiers::NONE });
        h.step();
    }
    h.run_steps(4);
}
fn pick(h: &mut H, tool: Tool) {
    h.state_mut().set_tool(tool);
    h.run_steps(2);
}

#[test]
fn selection_border_stays_while_painting() {
    let mut h = app(Theme::Dark);
    blank(&mut h, 400, 300);
    pick(&mut h, Tool::MarqueeRect);
    drag(&mut h, &[[100.0, 80.0], [200.0, 150.0], [300.0, 220.0]], Modifiers::NONE);
    pick(&mut h, Tool::Brush);
    h.state_mut().fg = [255, 0, 0, 255];
    let (a, b) = (scr(&h, [200.0, 150.0]), scr(&h, [230.0, 150.0]));
    h.event(Event::PointerMoved(a));
    h.step();
    h.event(Event::PointerButton { pos: a, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    h.event(Event::PointerMoved(b));
    h.run_steps(3);
    assert!(matches!(h.state().act, pixelflop::canvas::Act::Paint(_)));
    shot(&mut h, "ameisen-beim-malen");
    // Auf der oberen Kante wechseln sich auch beim Malen dunkle Striche und heller Grund ab.
    let img = h.render().unwrap();
    let (l, r) = (scr(&h, [110.0, 80.0]), scr(&h, [290.0, 80.0]));
    let dark = (l.x as u32..r.x as u32).filter(|x| (-1..=1).any(|d| img.get_pixel(*x, (l.y as i32 + d) as u32)[0] < 90)).count();
    assert!(dark > 30, "{dark}");
    h.event(Event::PointerButton { pos: b, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.run_steps(2);
}

#[test]
fn right_click_menu_works_on_a_selection() {
    let mut h = app(Theme::Dark);
    blank(&mut h, 400, 300);
    pick(&mut h, Tool::MarqueeRect);
    right_click(&mut h, [50.0, 50.0]);
    h.get_by_label("Alles auswählen");
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert!(h.state().ui.quick.is_none());
    drag(&mut h, &[[100.0, 80.0], [200.0, 150.0], [300.0, 220.0]], Modifiers::NONE);
    right_click(&mut h, [200.0, 150.0]);
    shot(&mut h, "rechtsklick-auswahl");
    for n in ["Ausschneiden", "Kopieren", "Einfügen", "Auswahl umkehren", "Neue Ebene durch Ausschneiden"] {
        h.get_by_label(n);
    }
    h.get_by_label("Neue Ebene durch Kopie").click();
    h.run_steps(4);
    assert!(h.state().ui.quick.is_none());
    assert_eq!(h.state().d().unwrap().doc.layers.len(), 2);
    // Ein Klick daneben schließt nur das Menü und hebt die Auswahl nicht auf.
    drag(&mut h, &[[100.0, 80.0], [200.0, 150.0], [300.0, 220.0]], Modifiers::NONE);
    right_click(&mut h, [200.0, 150.0]);
    click(&mut h, [20.0, 20.0]);
    assert!(h.state().ui.quick.is_none() && h.state().d().unwrap().doc.selection.is_some());
}

#[test]
fn right_click_menu_sets_the_brush_with_sliders() {
    let mut h = app(Theme::Dark);
    blank(&mut h, 400, 300);
    pick(&mut h, Tool::Brush);
    let n = steps(&h);
    right_click(&mut h, [60.0, 40.0]);
    shot(&mut h, "rechtsklick-pinsel");
    let old = h.state().opt.brush(Tool::Brush).size;
    // Die Schiene liegt unter der Beschriftung im Menü; die Optionsleiste hat dasselbe Wort weiter oben.
    let menu = scr(&h, [60.0, 40.0]);
    let low = h.get_all_by_label("Größe").map(|n| n.rect()).find(|r| r.top() > menu.y && (0.0..280.0).contains(&(r.left() - menu.x))).unwrap();
    let at = pos2(menu.x + 200.0, low.bottom() + 8.0);
    h.event(Event::PointerMoved(at));
    h.step();
    for pressed in [true, false] {
        h.event(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
        h.step();
    }
    h.run_steps(3);
    let new = h.state().opt.brush(Tool::Brush).size;
    assert!(new > old * 2.0, "{old} {new}");
    assert!(h.state().ui.quick.is_some() && steps(&h) == n, "Regler schließen das Menü nicht und malen nicht");
}

#[test]
fn right_click_menu_exists_for_every_tool() {
    let mut h = app(Theme::Dark);
    h.state_mut().add_doc(scene(), "Szene".into(), None, "Neu");
    h.run_steps(3);
    settle(&mut h);
    for x in Tool::ALL {
        pick(&mut h, *x);
        right_click(&mut h, [420.0, 300.0]);
        assert!(h.state().ui.quick.is_some(), "{x:?}");
        if matches!(x, Tool::Move | Tool::Eyedropper | Tool::Text | Tool::ShapeRect | Tool::Gradient | Tool::Crop | Tool::Hand | Tool::Pen | Tool::Stamp | Tool::Wand | Tool::Bucket | Tool::Liquify) {
            shot(&mut h, &format!("rechtsklick-{x:?}"));
        }
        h.key_press(Key::Escape);
        h.run_steps(2);
        assert!(h.state().ui.quick.is_none(), "{x:?}");
    }
    // Beim Transformieren zeigt es dessen Befehle.
    pick(&mut h, Tool::Move);
    h.state_mut().run(Cmd::Transform);
    h.run_steps(2);
    right_click(&mut h, [420.0, 300.0]);
    shot(&mut h, "rechtsklick-transformieren");
    let w = h.state().xf.as_ref().unwrap().values();
    h.get_by_label("Horizontal spiegeln").click();
    h.run_steps(3);
    let v = h.state().xf.as_ref().unwrap().values();
    assert!((v[3] + w[3]).abs() < 0.5 && (v[4].abs() - 180.0).abs() < 0.5, "{w:?} {v:?}");
}

#[test]
fn the_introduction_leads_to_an_example_and_the_guide() {
    use pixelflop::guide::topics;
    use pixelflop::samples::Sample;
    let mut h = app(Theme::Dark);
    assert!(h.state().dialog.is_none());
    h.state_mut().set.intro = true;
    h.run_steps(4);
    for i in 1..=4 {
        shot(&mut h, &format!("einfuehrung-{i}"));
        if i < 4 {
            h.get_by_label("Weiter").click();
            h.run_steps(4);
        }
    }
    h.get_by_label(Sample::Poster.name()).click();
    h.run_steps(4);
    settle(&mut h);
    assert!(h.state().dialog.is_none() && !h.state().set.intro && h.state().guide.open);
    assert!(h.state().d().unwrap().doc.layers.len() > 7);
    shot(&mut h, "hilfe-plakat");
    h.get_by_label("Alle Themen").click();
    h.run_steps(4);
    assert!(h.state().guide.at.is_none());
    shot(&mut h, "hilfe-themen");
    // Jedes Thema und jedes Beispiel lässt sich öffnen.
    for i in 0..topics().len() {
        h.state_mut().open_guide(Some(i));
        h.run_steps(2);
    }
    for (s, n) in Sample::ALL.into_iter().zip(["plakat", "auswahl", "halterung", "vase", "haus"]) {
        let old = h.state().toasts.len();
        h.state_mut().sample(s);
        let at = topics().iter().position(|t| t.sample == Some(s));
        h.state_mut().open_guide(at);
        h.run_steps(4);
        settle(&mut h);
        for _ in 0..40 {
            h.step();
        }
        assert_eq!(h.state().toasts.len(), old, "{s:?}");
        if let Some(d) = h.state().m() {
            let st = d.design.state();
            assert!(!st.bodies.is_empty() && d.design.errors.iter().all(Option::is_none), "{s:?}: {:?}", d.design.errors);
        }
        shot(&mut h, &format!("beispiel-{n}"));
    }
    // Das Beispiel hält sein Versprechen: Mit der Breite wächst das ganze Teil.
    h.state_mut().sample(Sample::Part);
    let size = |h: &H| h.state().m().unwrap().design.state().bodies[0].solid.bounds().size();
    assert!((size(&h)[0] - 80.0).abs() < 1e-6 && size(&h)[2] > 40.0);
    let holes = |h: &H| h.state().m().unwrap().design.state().bodies[0].solid.mass().volume;
    let was = holes(&h);
    h.state_mut().mm().unwrap().design.edit("x", |m| m.params[0].expr = "120".into());
    assert!((size(&h)[0] - 120.0).abs() < 1e-6 && holes(&h) > was * 1.3);
}
